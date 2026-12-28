use crate::codegen::regions::normalize_lf;
use crate::model::{
    new_id, CanvasPosition, ChannelKind, CodeLocation, CustomQos, ImportedPackageMeta, ItemOrigin,
    LaunchEntry, LaunchFile, NodeOwnership, Package, PackageLang, Param, ParamType, ParamValue,
    Port, PortKind, Project, QosDurability, QosHistory, QosPreset, QosReliability, RosChannel,
    RosNode, Timer,
};
use crate::parse::cmake::parse_cmakelists_targets;
use crate::parse::launch_py::{
    parse_python_launch_file, ParsedLaunchNodeEntry, ParsedPythonLaunchFile,
};
use crate::parse::package_xml::{parse_package_xml, PackageBuildType};
use crate::parse::setup_py::parse_setup_py_entry_points;
use crate::parse::{
    channel_kind_for_port, parse_source_for_lang, ParsedNode, ParsedParam, ParsedPort, ParsedTimer,
};
use crate::project::{expand_tilde, save_project};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub scanned_path: String,
    pub discovered_packages: Vec<String>,
    pub discovered_nodes: Vec<String>,
    pub discovered_channels: Vec<String>,
    pub discovered_launch_files: Vec<String>,
    pub warnings: Vec<String>,
    pub skipped: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportPackagesResult {
    pub project: Project,
    pub report: ImportReport,
}

const IGNORED_SCAN_DIRS: &[&str] = &[
    ".git",
    ".rosforge",
    ".vscode",
    ".agents",
    "__pycache__",
    "build",
    "install",
    "log",
    "node_modules",
    "target",
    "dist",
    "meshes",
    "rviz",
    "urdf",
    "config",
    "worlds",
    "models",
];

/// Recursively scans `scan_root` for directories containing `package.xml` (`F5.1`),
/// honoring `COLCON_IGNORE` / `AMENT_IGNORE` markers.
pub fn scan_for_package_dirs(scan_root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    collect_package_dirs_rec(scan_root, 0, &mut found);
    // Packages in a colcon workspace (`.../src/...`) win over stray copies with the same name elsewhere.
    found.sort_by_key(|p| {
        let in_src = p.strip_prefix(scan_root).unwrap_or(p).components().any(|c| c.as_os_str() == "src");
        (!in_src, p.clone())
    });
    found
}

fn collect_package_dirs_rec(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 6 || !dir.is_dir() {
        return;
    }
    if dir.join("COLCON_IGNORE").exists() || dir.join("AMENT_IGNORE").exists() {
        return;
    }
    if dir.join("package.xml").is_file() {
        out.push(dir.to_path_buf());
        return;
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|name| !name.starts_with('.') && !IGNORED_SCAN_DIRS.contains(&name))
        })
        .collect();
    subdirs.sort();

    for sub in subdirs {
        collect_package_dirs_rec(&sub, depth + 1, out);
    }
}

/// Scans `scan_folder` (defaulting to `project.workspace_path`) for existing ROS 2 packages (`package.xml`),
/// parses `setup.py` / `CMakeLists.txt` executables, parses Python & C++ node sources, imports Python launch
/// files (`launch_py.rs`) with warnings for unparsed actions & XML/YAML launch files, applies launch remappings
/// (`F5.3`), auto-places discovered graph items, and returns the updated `Project` + `ImportReport` (`F5.1`–`F5.4`).
pub fn import_packages_from_folder(
    base_project: &Project,
    scan_folder: Option<&str>,
    persist: bool,
) -> Result<ImportPackagesResult, String> {
    let mut project = base_project.clone();
    let ws_root = expand_tilde(&project.workspace_path);
    let target_root = match scan_folder.map(str::trim).filter(|s| !s.is_empty()) {
        Some(folder) => {
            let expanded = expand_tilde(folder);
            if expanded.is_absolute() {
                expanded
            } else {
                ws_root.join(expanded)
            }
        }
        None => ws_root.clone(),
    };

    if !target_root.exists() {
        return Err(format!(
            "Scan directory does not exist: '{}'",
            target_root.display()
        ));
    }

    let canon_ws = fs::canonicalize(&ws_root).unwrap_or_else(|_| ws_root.clone());
    let pkg_dirs = scan_for_package_dirs(&target_root);

    let mut report = ImportReport {
        scanned_path: target_root.display().to_string(),
        ..ImportReport::default()
    };

    if pkg_dirs.is_empty() {
        return Ok(ImportPackagesResult { project, report });
    }

    struct PendingLaunchBundle {
        host_pkg_idx: usize,
        ws_rel_launch: String,
        parsed: ParsedPythonLaunchFile,
    }
    let mut pending_launches: Vec<PendingLaunchBundle> = Vec::new();
    let before_channel_ids: HashSet<String> =
        project.channels.iter().map(|c| c.id.clone()).collect();

    // Pass 1: Import packages and their source-defined nodes
    for pkg_dir in pkg_dirs {
        let pkg_xml_path = pkg_dir.join("package.xml");
        let Ok(xml_raw) = fs::read_to_string(&pkg_xml_path) else {
            report
                .skipped
                .push(format!("Unreadable package.xml at {}", pkg_xml_path.display()));
            continue;
        };

        let parsed_xml = match parse_package_xml(&xml_raw) {
            Ok(p) => p,
            Err(err) => {
                report
                    .skipped
                    .push(format!("{}: {err}", pkg_xml_path.display()));
                continue;
            }
        };

        let has_setup_py = pkg_dir.join("setup.py").is_file();
        let Some(lang) = parsed_xml.build_type.to_package_lang(has_setup_py) else {
            let why = match &parsed_xml.build_type {
                PackageBuildType::Other(t) if t == "catkin" => "is a ROS 1 (catkin) package, not buildable with ROS 2".to_string(),
                other => format!("uses unsupported build type {other:?}"),
            };
            report.skipped.push(format!("Package '{}' at {} {why}", parsed_xml.name, pkg_dir.display()));
            continue;
        };

        if let Some(existing) = project.packages.iter().find(|p| p.name == parsed_xml.name) {
            let msg = match project.imported_packages.get(&existing.id) {
                Some(meta) => format!(
                    "Duplicate package name '{}' at {} (already imported from '{}'). colcon refuses to build a tree with duplicate names: open the colcon workspace folder instead, or add COLCON_IGNORE to the copy you don't use",
                    parsed_xml.name, pkg_dir.display(), meta.rel_dir
                ),
                None => format!("Package '{}' already exists in project", parsed_xml.name),
            };
            report.skipped.push(msg);
            continue;
        }

        let canon_pkg = fs::canonicalize(&pkg_dir).unwrap_or_else(|_| pkg_dir.clone());
        let rel_pkg_dir = canon_pkg
            .strip_prefix(&canon_ws)
            .or_else(|_| pkg_dir.strip_prefix(&ws_root))
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| canon_pkg.to_string_lossy().replace('\\', "/"));

        let pkg_id = new_id();
        let pkg_pos = CanvasPosition {
            x: 40.0 + (project.packages.len() as f64) * 760.0,
            y: 60.0,
        };
        project.canvas.positions.insert(pkg_id.clone(), pkg_pos);

        let mut pkg_nodes: Vec<RosNode> = Vec::new();
        match lang {
            PackageLang::Python => {
                discover_python_package_nodes(
                    &mut project,
                    &pkg_id,
                    &parsed_xml.name,
                    &pkg_dir,
                    &rel_pkg_dir,
                    &mut pkg_nodes,
                    &mut report,
                );
            }
            PackageLang::Cpp => {
                discover_cpp_package_nodes(
                    &mut project,
                    &pkg_id,
                    &pkg_dir,
                    &rel_pkg_dir,
                    &mut pkg_nodes,
                    &mut report,
                );
            }
        }

        for n in &pkg_nodes {
            report
                .discovered_nodes
                .push(format!("{}/{}", parsed_xml.name, n.name));
        }

        // Discover launch files in `<pkg_dir>/launch/`
        let mut unparsed_launch_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let pkg_idx = project.packages.len();
        let launch_dir = pkg_dir.join("launch");
        if launch_dir.is_dir() {
            let mut launch_entries: Vec<PathBuf> = fs::read_dir(&launch_dir)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .collect();
            launch_entries.sort();

            for lf_path in launch_entries {
                let Some(fname) = lf_path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let ws_rel_lf = format!("{rel_pkg_dir}/launch/{fname}");
                let lower = fname.to_ascii_lowercase();
                if lower.ends_with(".py") {
                    if let Ok(lf_src) = fs::read_to_string(&lf_path) {
                        let parsed_lf = parse_python_launch_file(&normalize_lf(&lf_src), fname);
                        if !parsed_lf.unparsed_items.is_empty() {
                            for item in &parsed_lf.unparsed_items {
                                report
                                    .warnings
                                    .push(format!("{ws_rel_lf}: {item} (unparsed read-only)"));
                            }
                            unparsed_launch_map
                                .insert(fname.to_string(), parsed_lf.unparsed_items.clone());
                        }
                        report.discovered_launch_files.push(ws_rel_lf.clone());
                        pending_launches.push(PendingLaunchBundle {
                            host_pkg_idx: pkg_idx,
                            ws_rel_launch: ws_rel_lf,
                            parsed: parsed_lf,
                        });
                    }
                } else if lower.ends_with(".xml")
                    || lower.ends_with(".yaml")
                    || lower.ends_with(".yml")
                    || lower.ends_with(".launch")
                {
                    let msg = format!(
                        "XML/YAML launch file '{ws_rel_lf}' is not parsed in v1 (warning only)"
                    );
                    report.warnings.push(msg.clone());
                    unparsed_launch_map.insert(fname.to_string(), vec![msg]);
                }
            }
        }

        let extra_deps: Vec<String> = parsed_xml
            .dependencies
            .into_iter()
            .filter(|d| !matches!(d.as_str(), "rclpy" | "rclcpp" | "rclcpp_action" | "launch" | "launch_ros"))
            .collect();

        let pkg = Package {
            id: pkg_id.clone(),
            name: parsed_xml.name.clone(),
            lang,
            version: parsed_xml.version,
            description: parsed_xml.description,
            maintainer: parsed_xml.maintainer,
            license: parsed_xml.license,
            nodes: pkg_nodes,
            launch_files: Vec::new(),
            extra_deps,
        };

        project.imported_packages.insert(
            pkg_id,
            ImportedPackageMeta {
                rel_dir: rel_pkg_dir,
                unparsed_launch_items: unparsed_launch_map,
                external_node_packages: BTreeMap::new(),
            },
        );
        report.discovered_packages.push(parsed_xml.name);
        project.packages.push(pkg);
    }

    // Packages under `<prefix>/src/` mean the colcon workspace is `<prefix>`, not the folder that was opened.
    let mut nested_ws: Vec<String> = project
        .imported_packages
        .values()
        .filter_map(|m| m.rel_dir.split_once("/src/").map(|(prefix, _)| prefix.to_string()))
        .filter(|prefix| !prefix.is_empty() && !prefix.starts_with('/'))
        .collect();
    nested_ws.sort();
    nested_ws.dedup();
    for prefix in nested_ws {
        report.warnings.push(format!(
            "'{prefix}/src' looks like a colcon workspace: open '{prefix}' as the RosForge workspace so Build and Run use its build/ and install/"
        ));
    }

    // Pass 2: Resolve Python launch files, external ROS 2 system nodes, and launch remappings (`F5.2`, `F5.3`)
    for bundle in pending_launches {
        let host_pkg_id = project.packages[bundle.host_pkg_idx].id.clone();
        let host_pkg_name = project.packages[bundle.host_pkg_idx].name.clone();
        let mut lf_entries: Vec<LaunchEntry> = Vec::new();

        for lnode in &bundle.parsed.nodes {
            let resolved_node_id = resolve_or_create_launch_target_node(
                &mut project,
                bundle.host_pkg_idx,
                &bundle.ws_rel_launch,
                lnode,
                &mut report,
            );

            // Apply F5.3 launch remappings to the target node's ports!
            if !lnode.remappings.is_empty() {
                apply_launch_remaps_to_node(&mut project, &resolved_node_id, &lnode.remappings);
            }

            // Apply default namespace from launch if the node did not specify one in source
            if let Some(ref ns) = lnode.namespace {
                if !ns.is_empty() {
                    for pkg in &mut project.packages {
                        if let Some(n) = pkg.nodes.iter_mut().find(|n| n.id == resolved_node_id) {
                            if n.namespace.is_empty() {
                                n.namespace = ns.clone();
                            }
                        }
                    }
                }
            }

            lf_entries.push(LaunchEntry {
                node_id: resolved_node_id,
                name_override: lnode.name_override.clone(),
                namespace: lnode.namespace.clone(),
                remaps: lnode.remappings.clone(),
                param_overrides: lnode.parameters.clone(),
            });
        }

        let _ = (host_pkg_id, host_pkg_name);
        project.packages[bundle.host_pkg_idx]
            .launch_files
            .push(LaunchFile {
                id: new_id(),
                name: bundle.parsed.file_name,
                entries: lf_entries,
            });
    }

    // Prune any orphan temporary channels that became completely unreferenced after F5.3 remap application
    prune_unreferenced_new_channels(&mut project, &before_channel_ids);

    for ch in &project.channels {
        if !before_channel_ids.contains(&ch.id) {
            report
                .discovered_channels
                .push(format!("{} ({})", ch.name, ch.interface_type));
        }
    }

    if persist && !project.workspace_path.trim().is_empty() && !report.discovered_packages.is_empty()
    {
        save_project(&project).map_err(|e| e.to_string())?;
    }

    Ok(ImportPackagesResult { project, report })
}

fn to_pascal_case(input: &str) -> String {
    let mut out = String::new();
    for part in input
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() {
        "ImportedNode".to_string()
    } else if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("Node{out}")
    } else {
        out
    }
}

fn get_or_create_import_channel(
    project: &mut Project,
    anchor_pkg_id: &str,
    kind: ChannelKind,
    name: &str,
    interface_type: &str,
) -> String {
    if name == "?" {
        if let Some(existing) = project
            .channels
            .iter()
            .find(|c| c.kind == kind && c.name == "?" && c.interface_type == interface_type)
        {
            return existing.id.clone();
        }
    } else if let Some(existing) = project
        .channels
        .iter()
        .find(|c| c.kind == kind && c.name == name)
    {
        return existing.id.clone();
    }

    let id = new_id();
    let pkg_pos = project
        .canvas
        .positions
        .get(anchor_pkg_id)
        .copied()
        .unwrap_or(CanvasPosition { x: 40.0, y: 60.0 });
    let pos = CanvasPosition {
        x: pkg_pos.x + 380.0,
        y: pkg_pos.y + 40.0 + (project.channels.len() as f64) * 86.0,
    };
    project.channels.push(RosChannel {
        id: id.clone(),
        kind,
        name: name.to_string(),
        interface_type: interface_type.to_string(),
    });
    project.canvas.positions.insert(id.clone(), pos);
    id
}

fn build_handwritten_ros_node(
    project: &mut Project,
    anchor_pkg_id: &str,
    existing_nodes: &[RosNode],
    parsed: &ParsedNode,
    preferred_exec: &str,
    rel_in_pkg: &str,
) -> RosNode {
    let base_name = parsed
        .node_name
        .as_deref()
        .filter(|n| *n != "?" && !n.trim().is_empty())
        .unwrap_or(preferred_exec);
    let mut node_name = base_name.to_string();
    let mut idx = 2usize;
    while existing_nodes.iter().any(|n| n.name == node_name) {
        node_name = format!("{base_name}_{idx}");
        idx += 1;
    }

    let mut executable = preferred_exec.to_string();
    let mut eidx = 2usize;
    while existing_nodes.iter().any(|n| n.executable == executable) {
        executable = format!("{preferred_exec}_{eidx}");
        eidx += 1;
    }

    let ports: Vec<Port> = parsed
        .ports
        .iter()
        .map(|pp: &ParsedPort| {
            let ch_id = get_or_create_import_channel(
                project,
                anchor_pkg_id,
                channel_kind_for_port(pp.kind),
                &pp.channel_name,
                &pp.interface_type,
            );
            Port {
                id: new_id(),
                kind: pp.kind,
                channel_id: ch_id,
                qos: pp.qos.clone(),
                behavior: None,
                origin: ItemOrigin::Code,
                code_location: Some(pp.code_location.clone()),
            }
        })
        .collect();

    let params: Vec<Param> = parsed
        .params
        .iter()
        .map(|pp: &ParsedParam| Param {
            id: new_id(),
            name: pp.name.clone(),
            param_type: pp.param_type,
            default: pp.default.clone(),
            description: String::new(),
            origin: ItemOrigin::Code,
        })
        .collect();

    let timers: Vec<Timer> = parsed
        .timers
        .iter()
        .map(|pt: &ParsedTimer| Timer {
            id: new_id(),
            name: pt.name.clone(),
            period_ms: pt.period_ms,
            behavior: None,
            origin: ItemOrigin::Code,
        })
        .collect();

    let id = new_id();
    project.canvas.positions.insert(
        id.clone(),
        CanvasPosition {
            x: 24.0,
            y: 56.0 + (existing_nodes.len() as f64) * 165.0,
        },
    );

    let class_name = if parsed.class_name.trim().is_empty() {
        to_pascal_case(&node_name)
    } else {
        parsed.class_name.clone()
    };

    RosNode {
        id,
        name: node_name,
        executable,
        class_name,
        namespace: parsed.namespace.clone().unwrap_or_default(),
        ownership: NodeOwnership::Handwritten,
        ports,
        params,
        timers,
        source_file: Some(rel_in_pkg.to_string()),
    }
}

fn discover_python_package_nodes(
    project: &mut Project,
    pkg_id: &str,
    pkg_name: &str,
    pkg_dir: &Path,
    rel_pkg_dir: &str,
    pkg_nodes: &mut Vec<RosNode>,
    report: &mut ImportReport,
) {
    let mut visited_rel_sources: HashSet<String> = HashSet::new();
    let setup_py = fs::read_to_string(pkg_dir.join("setup.py")).unwrap_or_default();
    let setup_cfg = fs::read_to_string(pkg_dir.join("setup.cfg")).ok();
    let entry_points = parse_setup_py_entry_points(&setup_py, setup_cfg.as_deref());

    for ep in entry_points {
        let direct = pkg_dir.join(&ep.rel_source);
        let under_src = pkg_dir.join("src").join(&ep.rel_source);
        let (full_src, rel_in_pkg) = if direct.is_file() {
            (direct, ep.rel_source.clone())
        } else if under_src.is_file() {
            (under_src, format!("src/{}", ep.rel_source))
        } else {
            report.warnings.push(format!(
                "Entry point '{}' in package '{}' references missing file '{}'",
                ep.executable, pkg_name, ep.rel_source
            ));
            continue;
        };

        visited_rel_sources.insert(rel_in_pkg.clone());
        let Ok(raw_code) = fs::read_to_string(&full_src) else {
            continue;
        };
        let ws_rel = format!("{rel_pkg_dir}/{rel_in_pkg}");
        let parsed = parse_source_for_lang(PackageLang::Python, &normalize_lf(&raw_code), &ws_rel);
        for d in &parsed.diagnostics {
            report.warnings.push(d.message.clone());
        }

        if parsed.nodes.is_empty() {
            let stub = ParsedNode {
                class_name: to_pascal_case(&ep.executable),
                node_name: Some(ep.executable.clone()),
                namespace: None,
                ports: Vec::new(),
                params: Vec::new(),
                timers: Vec::new(),
                line: 1,
            };
            let node = build_handwritten_ros_node(
                project,
                pkg_id,
                pkg_nodes,
                &stub,
                &ep.executable,
                &rel_in_pkg,
            );
            pkg_nodes.push(node);
        } else {
            for pn in &parsed.nodes {
                let node = build_handwritten_ros_node(
                    project,
                    pkg_id,
                    pkg_nodes,
                    pn,
                    &ep.executable,
                    &rel_in_pkg,
                );
                pkg_nodes.push(node);
            }
        }
    }

    // Fallback scan for Python Node classes in `<pkg_dir>/<pkg_name>/*.py` or `<pkg_dir>/scripts/*.py`
    for sub in [pkg_name, "scripts"] {
        let sub_dir = pkg_dir.join(sub);
        if !sub_dir.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&sub_dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        files.sort();
        for path in files {
            if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("py") {
                continue;
            }
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if fname == "__init__.py" || fname.ends_with(".launch.py") {
                continue;
            }
            let rel_in_pkg = format!("{sub}/{fname}");
            if visited_rel_sources.contains(&rel_in_pkg) {
                continue;
            }
            let Ok(raw_code) = fs::read_to_string(&path) else {
                continue;
            };
            let ws_rel = format!("{rel_pkg_dir}/{rel_in_pkg}");
            let parsed =
                parse_source_for_lang(PackageLang::Python, &normalize_lf(&raw_code), &ws_rel);
            if parsed.nodes.is_empty() {
                continue;
            }
            for d in &parsed.diagnostics {
                report.warnings.push(d.message.clone());
            }
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("py_node");
            for pn in &parsed.nodes {
                let node =
                    build_handwritten_ros_node(project, pkg_id, pkg_nodes, pn, stem, &rel_in_pkg);
                pkg_nodes.push(node);
            }
        }
    }
}

fn discover_cpp_package_nodes(
    project: &mut Project,
    pkg_id: &str,
    pkg_dir: &Path,
    rel_pkg_dir: &str,
    pkg_nodes: &mut Vec<RosNode>,
    report: &mut ImportReport,
) {
    let mut visited_rel_sources: HashSet<String> = HashSet::new();
    let cmake_raw = fs::read_to_string(pkg_dir.join("CMakeLists.txt")).unwrap_or_default();
    let targets = parse_cmakelists_targets(&cmake_raw);

    for target in targets {
        let mut target_parsed_nodes: Vec<(ParsedNode, String)> = Vec::new();
        let mut first_existing_rel: Option<String> = None;

        for rel_src in &target.sources {
            let full = pkg_dir.join(rel_src);
            if !full.is_file() {
                report.warnings.push(format!(
                    "CMake target '{}' references missing source '{}'",
                    target.executable, rel_src
                ));
                continue;
            }
            if first_existing_rel.is_none() {
                first_existing_rel = Some(rel_src.clone());
            }
            visited_rel_sources.insert(rel_src.clone());

            let Ok(raw_code) = fs::read_to_string(&full) else {
                continue;
            };
            let ws_rel = format!("{rel_pkg_dir}/{rel_src}");
            let parsed = parse_source_for_lang(PackageLang::Cpp, &normalize_lf(&raw_code), &ws_rel);
            for d in &parsed.diagnostics {
                report.warnings.push(d.message.clone());
            }
            for pn in parsed.nodes {
                target_parsed_nodes.push((pn, rel_src.clone()));
            }
        }

        if target_parsed_nodes.is_empty() {
            // Check matching headers under `include/` if class was header-only in this target
            for hdr_rel in collect_cpp_files_in_subdir(pkg_dir, "include") {
                let full_hdr = pkg_dir.join(&hdr_rel);
                let Ok(raw_hdr) = fs::read_to_string(&full_hdr) else {
                    continue;
                };
                let ws_rel = format!("{rel_pkg_dir}/{hdr_rel}");
                let parsed_hdr =
                    parse_source_for_lang(PackageLang::Cpp, &normalize_lf(&raw_hdr), &ws_rel);
                for pn in parsed_hdr.nodes {
                    target_parsed_nodes.push((
                        pn,
                        first_existing_rel
                            .clone()
                            .unwrap_or_else(|| hdr_rel.clone()),
                    ));
                }
            }
        }

        if target_parsed_nodes.is_empty() {
            if let Some(rel_src) = first_existing_rel {
                let stub = ParsedNode {
                    class_name: to_pascal_case(&target.executable),
                    node_name: Some(target.executable.clone()),
                    namespace: None,
                    ports: Vec::new(),
                    params: Vec::new(),
                    timers: Vec::new(),
                    line: 1,
                };
                let node = build_handwritten_ros_node(
                    project,
                    pkg_id,
                    pkg_nodes,
                    &stub,
                    &target.executable,
                    &rel_src,
                );
                pkg_nodes.push(node);
            }
        } else {
            for (pn, rel_src) in target_parsed_nodes {
                let node = build_handwritten_ros_node(
                    project,
                    pkg_id,
                    pkg_nodes,
                    &pn,
                    &target.executable,
                    &rel_src,
                );
                pkg_nodes.push(node);
            }
        }
    }

    // Fallback scan of `src/*.cpp` (e.g. `ament_auto_add_executable` packages)
    for rel_cpp in collect_cpp_files_in_subdir(pkg_dir, "src") {
        if visited_rel_sources.contains(&rel_cpp) {
            continue;
        }
        let full = pkg_dir.join(&rel_cpp);
        let Ok(raw_code) = fs::read_to_string(&full) else {
            continue;
        };
        let ws_rel = format!("{rel_pkg_dir}/{rel_cpp}");
        let parsed = parse_source_for_lang(PackageLang::Cpp, &normalize_lf(&raw_code), &ws_rel);
        if parsed.nodes.is_empty() {
            continue;
        }
        for d in &parsed.diagnostics {
            report.warnings.push(d.message.clone());
        }
        let stem = full
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("cpp_node");
        for pn in &parsed.nodes {
            let node =
                build_handwritten_ros_node(project, pkg_id, pkg_nodes, pn, stem, &rel_cpp);
            pkg_nodes.push(node);
        }
    }
}

fn collect_cpp_files_in_subdir(pkg_dir: &Path, sub: &str) -> Vec<String> {
    let mut out = Vec::new();
    let root = pkg_dir.join(sub);
    if !root.is_dir() {
        return out;
    }
    fn walk(pkg_dir: &Path, cur: &Path, out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(cur) else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk(pkg_dir, &p, out);
            } else if p.is_file() {
                if matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("cpp" | "cc" | "cxx" | "hpp" | "h")
                ) {
                    if let Ok(rel) = p.strip_prefix(pkg_dir) {
                        out.push(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
        }
    }
    walk(pkg_dir, &root, &mut out);
    out.sort();
    out
}

/// Resolves a launch `Node(package=..., executable=...)` to an existing workspace node, or
/// synthesizes a launch-referenced external system node (e.g. `robot_state_publisher`,
/// `joint_state_publisher_gui`, `rviz2` in `kutra_description/launch/display.launch.py`).
fn resolve_or_create_launch_target_node(
    project: &mut Project,
    host_pkg_idx: usize,
    ws_rel_launch: &str,
    lnode: &ParsedLaunchNodeEntry,
    report: &mut ImportReport,
) -> String {
    // 1. Match a node inside a workspace package with `pkg.name == lnode.package`
    if let Some(target_pkg) = project.packages.iter().find(|p| p.name == lnode.package) {
        if let Some(existing_node) = target_pkg
            .nodes
            .iter()
            .find(|n| n.executable == lnode.executable || n.name == lnode.executable)
        {
            return existing_node.id.clone();
        }
    }

    // 2. Reuse if this external `(package, executable, name_override)` was already added to `host_pkg`
    let desired_name = lnode
        .name_override
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&lnode.executable);
    let host_pkg_id = project.packages[host_pkg_idx].id.clone();
    if let Some(existing) = project.packages[host_pkg_idx]
        .nodes
        .iter()
        .find(|n| n.name == desired_name && n.executable == lnode.executable)
    {
        return existing.id.clone();
    }

    // 3. Synthesize external ROS 2 node with standard interface ports (if well-known) + launch params
    let loc = CodeLocation {
        file: ws_rel_launch.to_string(),
        line: lnode.line,
    };
    let spec_ports = well_known_external_ros_node_ports(&lnode.package, &lnode.executable, &loc);

    let mut parsed_params: Vec<ParsedParam> = lnode
        .parameters
        .iter()
        .map(|(k, v)| ParsedParam {
            name: k.clone(),
            is_non_literal_name: false,
            param_type: param_type_of_value(v),
            default: v.clone(),
            code_location: loc.clone(),
            enclosing_user_region: None,
        })
        .collect();
    parsed_params.sort_by(|a, b| a.name.cmp(&b.name));

    let synthetic = ParsedNode {
        class_name: to_pascal_case(desired_name),
        node_name: Some(desired_name.to_string()),
        namespace: lnode.namespace.clone(),
        ports: spec_ports,
        params: parsed_params,
        timers: Vec::new(),
        line: lnode.line,
    };

    let rel_launch_in_pkg = ws_rel_launch
        .find("/launch/")
        .map(|idx| &ws_rel_launch[idx + 1..])
        .unwrap_or(ws_rel_launch);

    let existing_snapshot = project.packages[host_pkg_idx].nodes.clone();
    let new_node = build_handwritten_ros_node(
        project,
        &host_pkg_id,
        &existing_snapshot,
        &synthetic,
        &lnode.executable,
        rel_launch_in_pkg,
    );
    let node_id = new_node.id.clone();
    report
        .discovered_nodes
        .push(format!("{}::{}", lnode.package, new_node.name));

    project.packages[host_pkg_idx].nodes.push(new_node);
    if let Some(meta) = project.imported_packages.get_mut(&host_pkg_id) {
        meta.external_node_packages
            .insert(node_id.clone(), lnode.package.clone());
    }
    node_id
}

fn param_type_of_value(v: &ParamValue) -> ParamType {
    match v {
        ParamValue::Bool(_) => ParamType::Bool,
        ParamValue::Int(_) => ParamType::Int,
        ParamValue::Double(_) => ParamType::Double,
        ParamValue::String(_) => ParamType::String,
        ParamValue::BoolArray(_) => ParamType::BoolArray,
        ParamValue::IntArray(_) => ParamType::IntArray,
        ParamValue::DoubleArray(_) => ParamType::DoubleArray,
        ParamValue::StringArray(_) => ParamType::StringArray,
    }
}

/// Standard ROS 2 interface contracts for widely used system nodes commonly invoked from launch files
/// (such as `robot_state_publisher`, `joint_state_publisher_gui`, `rviz2`, `tf2_ros`, `joy`, `teleop_twist_keyboard`).
fn well_known_external_ros_node_ports(
    package: &str,
    executable: &str,
    loc: &CodeLocation,
) -> Vec<ParsedPort> {
    let transient_qos = QosPreset::Custom(CustomQos {
        depth: 1,
        reliability: QosReliability::Reliable,
        durability: QosDurability::TransientLocal,
        history: QosHistory::KeepLast,
    });

    let mk = |kind: PortKind, ch: &str, iface: &str, qos: QosPreset| ParsedPort {
        kind,
        channel_name: ch.to_string(),
        is_non_literal_name: false,
        interface_type: iface.to_string(),
        qos,
        code_location: loc.clone(),
        enclosing_user_region: None,
    };

    match (package, executable) {
        ("robot_state_publisher", _) => vec![
            mk(
                PortKind::Sub,
                "/joint_states",
                "sensor_msgs/msg/JointState",
                QosPreset::Default,
            ),
            mk(
                PortKind::Pub,
                "/robot_description",
                "std_msgs/msg/String",
                transient_qos.clone(),
            ),
            mk(
                PortKind::Pub,
                "/tf",
                "tf2_msgs/msg/TFMessage",
                QosPreset::Default,
            ),
            mk(
                PortKind::Pub,
                "/tf_static",
                "tf2_msgs/msg/TFMessage",
                transient_qos,
            ),
        ],
        ("joint_state_publisher" | "joint_state_publisher_gui", _) => vec![
            mk(
                PortKind::Pub,
                "/joint_states",
                "sensor_msgs/msg/JointState",
                QosPreset::Default,
            ),
            mk(
                PortKind::Sub,
                "/robot_description",
                "std_msgs/msg/String",
                transient_qos,
            ),
        ],
        ("rviz2", _) => vec![
            mk(
                PortKind::Sub,
                "/tf",
                "tf2_msgs/msg/TFMessage",
                QosPreset::Default,
            ),
            mk(
                PortKind::Sub,
                "/tf_static",
                "tf2_msgs/msg/TFMessage",
                transient_qos.clone(),
            ),
            mk(
                PortKind::Sub,
                "/robot_description",
                "std_msgs/msg/String",
                transient_qos,
            ),
        ],
        ("tf2_ros", "static_transform_publisher") => vec![mk(
            PortKind::Pub,
            "/tf_static",
            "tf2_msgs/msg/TFMessage",
            transient_qos,
        )],
        ("joy" | "joy_linux", _) => vec![mk(
            PortKind::Pub,
            "/joy",
            "sensor_msgs/msg/Joy",
            QosPreset::SensorData,
        )],
        ("teleop_twist_keyboard" | "teleop_twist_joy", _) => vec![mk(
            PortKind::Pub,
            "/cmd_vel",
            "geometry_msgs/msg/Twist",
            QosPreset::Default,
        )],
        _ => Vec::new(),
    }
}

/// F5.3: Applies launch file `remappings` when resolving which `RosChannel` each port on `node_id` connects to.
fn apply_launch_remaps_to_node(
    project: &mut Project,
    node_id: &str,
    remappings: &[(String, String)],
) {
    let remap_table: HashMap<&str, &str> = remappings
        .iter()
        .map(|(from, to)| (from.as_str(), to.as_str()))
        .collect();

    let Some((pkg_idx, node_idx)) = project.packages.iter().enumerate().find_map(|(pi, p)| {
        p.nodes
            .iter()
            .position(|n| n.id == node_id)
            .map(|ni| (pi, ni))
    }) else {
        return;
    };

    let anchor_pkg_id = project.packages[pkg_idx].id.clone();
    let ports_len = project.packages[pkg_idx].nodes[node_idx].ports.len();

    for port_idx in 0..ports_len {
        let cur_ch_id = project.packages[pkg_idx].nodes[node_idx].ports[port_idx]
            .channel_id
            .clone();
        let Some(cur_ch) = project.channels.iter().find(|c| c.id == cur_ch_id).cloned() else {
            continue;
        };
        if let Some(&target_name) = remap_table.get(cur_ch.name.as_str()) {
            if target_name != cur_ch.name {
                let new_ch_id = get_or_create_import_channel(
                    project,
                    &anchor_pkg_id,
                    cur_ch.kind,
                    target_name,
                    &cur_ch.interface_type,
                );
                project.packages[pkg_idx].nodes[node_idx].ports[port_idx].channel_id = new_ch_id;
            }
        }
    }
}

fn prune_unreferenced_new_channels(project: &mut Project, keep_ids: &HashSet<String>) {
    let referenced: HashSet<String> = project
        .packages
        .iter()
        .flat_map(|p| p.nodes.iter())
        .flat_map(|n| n.ports.iter())
        .map(|pt| pt.channel_id.clone())
        .collect();

    let removed_ids: Vec<String> = project
        .channels
        .iter()
        .filter(|c| !keep_ids.contains(&c.id) && !referenced.contains(&c.id))
        .map(|c| c.id.clone())
        .collect();

    for rid in &removed_ids {
        project.canvas.positions.remove(rid);
    }
    project
        .channels
        .retain(|c| keep_ids.contains(&c.id) || referenced.contains(&c.id));
}
