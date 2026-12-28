use crate::codegen::cpp::generate_cpp_package;
use crate::codegen::python::generate_python_package;
use crate::codegen::regions::{
    hash_plain_content, normalize_lf, strip_rosforge_markers, CommentStyle,
};
use crate::model::{
    new_id, CanvasPosition, ChannelKind, ItemOrigin, LaunchEntry, LaunchFile, NodeOwnership,
    Package, PackageLang, Param, Port, Project, RosChannel, RosNode, Timer,
};
use crate::parse::{
    channel_kind_for_port, parse_source_for_lang, ParsedNode, ParsedParam, ParsedPort,
    ParsedSourceFile, ParsedTimer,
};
use crate::project::{expand_tilde, save_project};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const SYNC_DEBOUNCE_MS: u64 = 300;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSyncedEvent {
    pub project: Project,
    pub changed_files: Vec<String>,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncWorkspaceResult {
    pub project: Project,
    pub synced_files: Vec<String>,
    pub created_channels: u32,
    pub updated_nodes: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConvertHandwrittenRequest {
    pub project: Project,
    pub package_id: String,
    pub node_id: String,
    pub remove_region_markers: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AddHandwrittenNodeRequest {
    pub project: Project,
    pub package_id: String,
    pub source_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PackageSourceCandidates {
    pub package_id: String,
    pub files: Vec<String>,
}

/// Returns the workspace-relative root directory for `pkg` (e.g. `src/py_pubsub` or `kutra_description`).
pub fn package_workspace_rel_dir(project: &Project, pkg: &Package) -> String {
    project
        .imported_packages
        .get(&pkg.id)
        .map(|m| m.rel_dir.trim_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("src/{}", pkg.name))
}

/// Returns the package-relative source path for `node` (e.g. `py_pubsub/talker.py` or `src/listener.cpp`).
pub fn node_package_rel_source(pkg: &Package, node: &RosNode) -> String {
    if let Some(ref sf) = node.source_file {
        let trimmed = sf.trim().replace('\\', "/");
        if !trimmed.is_empty() {
            let pkg_prefix = format!("src/{}/", pkg.name);
            return trimmed
                .strip_prefix(&pkg_prefix)
                .unwrap_or(&trimmed)
                .trim_start_matches('/')
                .to_string();
        }
    }
    match pkg.lang {
        PackageLang::Python => format!("{}/{}.py", pkg.name, node.name),
        PackageLang::Cpp => format!("src/{}.cpp", node.name),
    }
}

/// Returns the workspace-relative source path for `node` (e.g. `src/py_pubsub/py_pubsub/talker.py`).
pub fn node_workspace_rel_source(pkg: &Package, node: &RosNode) -> String {
    format!("src/{}/{}", pkg.name, node_package_rel_source(pkg, node))
}

pub fn node_workspace_rel_source_in_project(
    project: &Project,
    pkg: &Package,
    node: &RosNode,
) -> String {
    format!(
        "{}/{}",
        package_workspace_rel_dir(project, pkg),
        node_package_rel_source(pkg, node)
    )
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
        "HandwrittenNode".to_string()
    } else if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("Node{out}")
    } else {
        out
    }
}

fn find_or_create_channel(
    project: &mut Project,
    kind: ChannelKind,
    name: &str,
    interface_type: &str,
    anchor_pkg_id: &str,
    created_channels: &mut usize,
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
        .unwrap_or(CanvasPosition { x: 60.0, y: 60.0 });

    let mut pos = CanvasPosition {
        x: pkg_pos.x + 360.0,
        y: pkg_pos.y + 40.0 + (project.channels.len() as f64) * 86.0,
    };
    while project.canvas.positions.values().any(|p| {
        (p.x - pos.x).abs() < 40.0 && (p.y - pos.y).abs() < 48.0
    }) {
        pos.y += 68.0;
    }

    project.channels.push(RosChannel {
        id: id.clone(),
        kind,
        name: name.to_string(),
        interface_type: interface_type.to_string(),
    });
    project.canvas.positions.insert(id.clone(), pos);
    *created_channels += 1;
    id
}

/// Merges a single parsed AST node into an existing `RosNode` according to SPEC F4.5 rules.
/// Returns `true` if `project` changed structurally.
pub fn merge_parsed_node_into_model(
    project: &mut Project,
    pkg_idx: usize,
    node_idx: usize,
    parsed: &ParsedNode,
    created_channels: &mut usize,
) -> bool {
    let before = project.clone();
    let anchor_pkg_id = project.packages[pkg_idx].id.clone();
    let ownership = project.packages[pkg_idx].nodes[node_idx].ownership;

    match ownership {
        NodeOwnership::Generated => {
            // Preserve all UI-owned ports, params, and timers; reconcile only user-region code constructs.
            let existing_ports = project.packages[pkg_idx].nodes[node_idx].ports.clone();
            let mut ui_ports: Vec<Port> = existing_ports
                .iter()
                .filter(|p| p.origin == ItemOrigin::Ui)
                .cloned()
                .collect();
            let prev_code_ports: Vec<Port> = existing_ports
                .into_iter()
                .filter(|p| p.origin == ItemOrigin::Code)
                .collect();

            // 1. Refresh `code_location` on UI-owned generated ports from non-region parsed calls
            let mut matched_ui_port_indices: HashSet<usize> = HashSet::new();
            for pp in parsed
                .ports
                .iter()
                .filter(|pp| pp.enclosing_user_region.is_none())
            {
                if let Some((u_idx, ui_pt)) = ui_ports.iter_mut().enumerate().find(|(i, pt)| {
                    if matched_ui_port_indices.contains(i) || pt.kind != pp.kind {
                        return false;
                    }
                    project
                        .channels
                        .iter()
                        .find(|c| c.id == pt.channel_id)
                        .is_some_and(|ch| ch.name == pp.channel_name)
                }) {
                    matched_ui_port_indices.insert(u_idx);
                    ui_pt.code_location = Some(pp.code_location.clone());
                }
            }

            // 2. User-region ports that don't match an existing UI port become `origin: Code` ports
            let mut used_prev_code_ids: HashSet<String> = HashSet::new();
            let mut next_code_ports: Vec<Port> = Vec::new();
            for pp in parsed
                .ports
                .iter()
                .filter(|pp| pp.enclosing_user_region.is_some())
            {
                let matches_ui = ui_ports.iter().any(|pt| {
                    pt.kind == pp.kind
                        && project
                            .channels
                            .iter()
                            .find(|c| c.id == pt.channel_id)
                            .is_some_and(|ch| ch.name == pp.channel_name)
                });
                if matches_ui {
                    continue;
                }

                let ch_kind = channel_kind_for_port(pp.kind);
                let ch_id = find_or_create_channel(
                    project,
                    ch_kind,
                    &pp.channel_name,
                    &pp.interface_type,
                    &anchor_pkg_id,
                    created_channels,
                );

                let reused_id = prev_code_ports
                    .iter()
                    .find(|old| {
                        old.kind == pp.kind
                            && old.channel_id == ch_id
                            && !used_prev_code_ids.contains(&old.id)
                    })
                    .map(|old| {
                        used_prev_code_ids.insert(old.id.clone());
                        old.id.clone()
                    })
                    .unwrap_or_else(new_id);

                next_code_ports.push(Port {
                    id: reused_id,
                    kind: pp.kind,
                    channel_id: ch_id,
                    qos: pp.qos.clone(),
                    behavior: None,
                    origin: ItemOrigin::Code,
                    code_location: Some(pp.code_location.clone()),
                });
            }

            let existing_params = project.packages[pkg_idx].nodes[node_idx].params.clone();
            let ui_params: Vec<Param> = existing_params
                .iter()
                .filter(|p| p.origin == ItemOrigin::Ui)
                .cloned()
                .collect();
            let prev_code_params: Vec<Param> = existing_params
                .into_iter()
                .filter(|p| p.origin == ItemOrigin::Code)
                .collect();

            let mut used_param_ids: HashSet<String> = HashSet::new();
            let mut next_code_params: Vec<Param> = Vec::new();
            for pp in parsed
                .params
                .iter()
                .filter(|pp| pp.enclosing_user_region.is_some())
            {
                if ui_params.iter().any(|p| p.name == pp.name) {
                    continue;
                }
                let reused_id = prev_code_params
                    .iter()
                    .find(|old| old.name == pp.name && !used_param_ids.contains(&old.id))
                    .map(|old| {
                        used_param_ids.insert(old.id.clone());
                        old.id.clone()
                    })
                    .unwrap_or_else(new_id);
                next_code_params.push(Param {
                    id: reused_id,
                    name: pp.name.clone(),
                    param_type: pp.param_type,
                    default: pp.default.clone(),
                    description: String::new(),
                    origin: ItemOrigin::Code,
                });
            }

            let existing_timers = project.packages[pkg_idx].nodes[node_idx].timers.clone();
            let ui_timers: Vec<Timer> = existing_timers
                .iter()
                .filter(|t| t.origin == ItemOrigin::Ui)
                .cloned()
                .collect();
            let prev_code_timers: Vec<Timer> = existing_timers
                .into_iter()
                .filter(|t| t.origin == ItemOrigin::Code)
                .collect();

            let mut used_timer_ids: HashSet<String> = HashSet::new();
            let mut next_code_timers: Vec<Timer> = Vec::new();
            for pt in parsed
                .timers
                .iter()
                .filter(|pt| pt.enclosing_user_region.is_some())
            {
                if ui_timers.iter().any(|t| t.name == pt.name) {
                    continue;
                }
                let reused_id = prev_code_timers
                    .iter()
                    .find(|old| old.name == pt.name && !used_timer_ids.contains(&old.id))
                    .map(|old| {
                        used_timer_ids.insert(old.id.clone());
                        old.id.clone()
                    })
                    .unwrap_or_else(new_id);
                next_code_timers.push(Timer {
                    id: reused_id,
                    name: pt.name.clone(),
                    period_ms: pt.period_ms,
                    behavior: None,
                    origin: ItemOrigin::Code,
                });
            }

            ui_ports.extend(next_code_ports);
            let mut all_params = ui_params;
            all_params.extend(next_code_params);
            let mut all_timers = ui_timers;
            all_timers.extend(next_code_timers);

            let node = &mut project.packages[pkg_idx].nodes[node_idx];
            node.ports = ui_ports;
            node.params = all_params;
            node.timers = all_timers;
        }
        NodeOwnership::Handwritten => {
            // Parsed result IS the handwritten node's full structure, all marked `origin: Code`.
            let prev_ports = project.packages[pkg_idx].nodes[node_idx].ports.clone();
            let prev_params = project.packages[pkg_idx].nodes[node_idx].params.clone();
            let prev_timers = project.packages[pkg_idx].nodes[node_idx].timers.clone();

            let next_ports = build_code_ports_for_node(
                project,
                &parsed.ports,
                &prev_ports,
                &anchor_pkg_id,
                created_channels,
            );
            let next_params = build_code_params(&parsed.params, &prev_params);
            let next_timers = build_code_timers(&parsed.timers, &prev_timers);

            let node = &mut project.packages[pkg_idx].nodes[node_idx];
            if !parsed.class_name.trim().is_empty() {
                node.class_name = parsed.class_name.clone();
            }
            if let Some(ref nn) = parsed.node_name {
                if nn != "?" && !nn.trim().is_empty() {
                    node.name = nn.clone();
                }
            }
            if let Some(ref ns) = parsed.namespace {
                node.namespace = ns.clone();
            }
            node.ports = next_ports;
            node.params = next_params;
            node.timers = next_timers;
        }
    }

    *project != before
}

fn build_code_ports_for_node(
    project: &mut Project,
    parsed_ports: &[ParsedPort],
    prev_ports: &[Port],
    anchor_pkg_id: &str,
    created_channels: &mut usize,
) -> Vec<Port> {
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(parsed_ports.len());
    for pp in parsed_ports {
        let ch_kind = channel_kind_for_port(pp.kind);
        let ch_id = find_or_create_channel(
            project,
            ch_kind,
            &pp.channel_name,
            &pp.interface_type,
            anchor_pkg_id,
            created_channels,
        );
        let id = prev_ports
            .iter()
            .find(|old| old.kind == pp.kind && old.channel_id == ch_id && !used_ids.contains(&old.id))
            .map(|old| {
                used_ids.insert(old.id.clone());
                old.id.clone()
            })
            .unwrap_or_else(new_id);
        out.push(Port {
            id,
            kind: pp.kind,
            channel_id: ch_id,
            qos: pp.qos.clone(),
            behavior: None,
            origin: ItemOrigin::Code,
            code_location: Some(pp.code_location.clone()),
        });
    }
    out
}

fn build_code_params(parsed_params: &[ParsedParam], prev_params: &[Param]) -> Vec<Param> {
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(parsed_params.len());
    for pp in parsed_params {
        let id = prev_params
            .iter()
            .find(|old| old.name == pp.name && !used_ids.contains(&old.id))
            .map(|old| {
                used_ids.insert(old.id.clone());
                old.id.clone()
            })
            .unwrap_or_else(new_id);
        let desc = prev_params
            .iter()
            .find(|old| old.id == id)
            .map(|old| old.description.clone())
            .unwrap_or_default();
        out.push(Param {
            id,
            name: pp.name.clone(),
            param_type: pp.param_type,
            default: pp.default.clone(),
            description: desc,
            origin: ItemOrigin::Code,
        });
    }
    out
}

fn build_code_timers(parsed_timers: &[ParsedTimer], prev_timers: &[Timer]) -> Vec<Timer> {
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(parsed_timers.len());
    for pt in parsed_timers {
        let id = prev_timers
            .iter()
            .find(|old| old.name == pt.name && !used_ids.contains(&old.id))
            .map(|old| {
                used_ids.insert(old.id.clone());
                old.id.clone()
            })
            .unwrap_or_else(new_id);
        out.push(Timer {
            id,
            name: pt.name.clone(),
            period_ms: pt.period_ms,
            behavior: None,
            origin: ItemOrigin::Code,
        });
    }
    out
}

/// Parses and merges a single workspace-relative source file (`src/<pkg>/...`) into `project`.
pub fn sync_single_file(
    project: &mut Project,
    ws_rel_path: &str,
    source_content: &str,
    created_channels: &mut usize,
    updated_nodes: &mut usize,
) -> bool {
    let norm_rel = ws_rel_path.replace('\\', "/");
    let mut targets: Vec<(usize, usize, PackageLang)> = Vec::new();
    for (p_idx, pkg) in project.packages.iter().enumerate() {
        let pkg_dir = package_workspace_rel_dir(project, pkg);
        for (n_idx, node) in pkg.nodes.iter().enumerate() {
            // Skip virtual launch-only external system nodes (`source_file` pointing to `.launch.py`)
            if node
                .source_file
                .as_deref()
                .is_some_and(|sf| sf.ends_with(".launch.py") || sf.starts_with("launch/"))
            {
                continue;
            }
            let expected = format!("{pkg_dir}/{}", node_package_rel_source(pkg, node));
            if expected == norm_rel {
                targets.push((p_idx, n_idx, pkg.lang));
            }
        }
    }
    if targets.is_empty() {
        return false;
    }

    let lang = targets[0].2;
    let parsed_file: ParsedSourceFile = parse_source_for_lang(lang, source_content, &norm_rel);
    if parsed_file.nodes.is_empty() {
        // If a handwritten node had all ROS classes deleted, clear its code items
        let mut any_changed = false;
        for (p_idx, n_idx, _) in targets {
            let empty = ParsedNode {
                class_name: project.packages[p_idx].nodes[n_idx].class_name.clone(),
                node_name: Some(project.packages[p_idx].nodes[n_idx].name.clone()),
                namespace: None,
                ports: Vec::new(),
                params: Vec::new(),
                timers: Vec::new(),
                line: 1,
            };
            if merge_parsed_node_into_model(project, p_idx, n_idx, &empty, created_channels) {
                any_changed = true;
                *updated_nodes += 1;
            }
        }
        return any_changed;
    }

    let mut any_changed = false;
    for (p_idx, n_idx, _) in targets {
        let model_class = project.packages[p_idx].nodes[n_idx].class_name.clone();
        let model_name = project.packages[p_idx].nodes[n_idx].name.clone();
        let chosen = parsed_file
            .nodes
            .iter()
            .find(|pn| pn.class_name == model_class)
            .or_else(|| {
                parsed_file
                    .nodes
                    .iter()
                    .find(|pn| pn.node_name.as_deref() == Some(model_name.as_str()))
            })
            .or_else(|| parsed_file.nodes.first());

        if let Some(pn) = chosen {
            if merge_parsed_node_into_model(project, p_idx, n_idx, pn, created_channels) {
                any_changed = true;
                *updated_nodes += 1;
            }
        }
    }
    any_changed
}

/// Scans all existing node source files on disk for `project` and merges any code changes.
pub fn sync_project_from_disk(project: &Project) -> Result<SyncWorkspaceResult, String> {
    let mut updated = project.clone();
    if updated.workspace_path.trim().is_empty() {
        return Ok(SyncWorkspaceResult {
            project: updated,
            synced_files: Vec::new(),
            created_channels: 0,
            updated_nodes: 0,
        });
    }

    let ws_root = expand_tilde(&updated.workspace_path);
    let mut candidate_files: Vec<String> = Vec::new();
    for pkg in &updated.packages {
        for node in &pkg.nodes {
            if node
                .source_file
                .as_deref()
                .is_some_and(|sf| sf.ends_with(".launch.py") || sf.starts_with("launch/"))
            {
                continue;
            }
            let rel = node_workspace_rel_source_in_project(&updated, pkg, node);
            if !candidate_files.contains(&rel) {
                candidate_files.push(rel);
            }
        }
    }

    let mut synced_files = Vec::new();
    let mut created_channels = 0usize;
    let mut updated_nodes = 0usize;

    for rel in candidate_files {
        let full = ws_root.join(&rel);
        let Ok(raw) = fs::read_to_string(&full) else {
            continue;
        };
        let normalized = normalize_lf(&raw);
        if sync_single_file(
            &mut updated,
            &rel,
            &normalized,
            &mut created_channels,
            &mut updated_nodes,
        ) {
            synced_files.push(rel);
        }
    }

    if !synced_files.is_empty() {
        save_project(&updated).map_err(|e| e.to_string())?;
    }

    Ok(SyncWorkspaceResult {
        project: updated,
        synced_files,
        created_channels: created_channels as u32,
        updated_nodes: updated_nodes as u32,
    })
}

/// Writes generator-owned build/manifest files (`package.xml`, `setup.py` / `CMakeLists.txt`, etc.)
/// for a single package without overwriting handwritten node source files.
fn refresh_package_build_files_on_disk(
    project: &mut Project,
    package_id: &str,
    sync_mgr: Option<&SyncManager>,
) -> Result<Vec<String>, String> {
    if project.workspace_path.trim().is_empty() {
        return Ok(Vec::new());
    }
    let ws_root = expand_tilde(&project.workspace_path);
    let channels_map: HashMap<&str, &RosChannel> = project
        .channels
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();
    let Some(pkg) = project.packages.iter().find(|p| p.id == package_id) else {
        return Err(format!("Package '{package_id}' not found"));
    };

    let pkg_dir_exists = ws_root.join("src").join(&pkg.name).exists();
    if !pkg_dir_exists {
        return Ok(Vec::new());
    }

    let units = match pkg.lang {
        PackageLang::Python => generate_python_package(pkg, &channels_map),
        PackageLang::Cpp => generate_cpp_package(pkg, &channels_map),
    };

    let mut written = Vec::new();
    for unit in units {
        // Only write package-level build/manifest/launch files (node_id == None)
        if unit.node_id.is_some() {
            continue;
        }
        let full_path = ws_root.join(&unit.rel_path);
        if let Some(parent) = full_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
        }
        if let Some(mgr) = sync_mgr {
            mgr.record_self_write(&full_path, unit.content.as_bytes());
        }
        fs::write(&full_path, unit.content.as_bytes())
            .map_err(|e| format!("Failed to write {}: {e}", full_path.display()))?;
        project
            .generated_file_hashes
            .insert(unit.rel_path.clone(), hash_plain_content(&unit.content));
        written.push(unit.rel_path);
    }
    Ok(written)
}

/// F4.6: Converts a generated node to handwritten, optionally stripping `rosforge:*` markers,
/// stopping generator management of the node's source file while keeping `package.xml`, `setup.py`,
/// and `CMakeLists.txt` managed.
pub fn convert_node_to_handwritten(
    req: ConvertHandwrittenRequest,
    sync_mgr: Option<&SyncManager>,
) -> Result<Project, String> {
    let mut project = req.project;
    let ws_root = expand_tilde(&project.workspace_path);

    let (pkg_idx, node_idx) = project
        .packages
        .iter()
        .enumerate()
        .find_map(|(pi, p)| {
            if p.id != req.package_id {
                return None;
            }
            p.nodes
                .iter()
                .position(|n| n.id == req.node_id)
                .map(|ni| (pi, ni))
        })
        .ok_or_else(|| "Target package or node not found".to_string())?;

    let lang = project.packages[pkg_idx].lang;
    let rel_in_pkg = node_package_rel_source(
        &project.packages[pkg_idx],
        &project.packages[pkg_idx].nodes[node_idx],
    );
    let ws_rel = format!("src/{}/{rel_in_pkg}", project.packages[pkg_idx].name);
    let full_path = ws_root.join(&ws_rel);

    // Ensure the source file exists on disk before flipping ownership
    if !full_path.exists() && !project.workspace_path.trim().is_empty() {
        let channels_map: HashMap<&str, &RosChannel> = project
            .channels
            .iter()
            .map(|c| (c.id.as_str(), c))
            .collect();
        let pkg = &project.packages[pkg_idx];
        let units = match lang {
            PackageLang::Python => generate_python_package(pkg, &channels_map),
            PackageLang::Cpp => generate_cpp_package(pkg, &channels_map),
        };
        if let Some(node_unit) = units
            .into_iter()
            .find(|u| u.node_id.as_deref() == Some(req.node_id.as_str()))
        {
            if let Some(parent) = full_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
            }
            if let Some(mgr) = sync_mgr {
                mgr.record_self_write(&full_path, node_unit.content.as_bytes());
            }
            fs::write(&full_path, node_unit.content.as_bytes())
                .map_err(|e| format!("Failed to write {}: {e}", full_path.display()))?;
        }
    }

    let style = match lang {
        PackageLang::Python => CommentStyle::Hash,
        PackageLang::Cpp => CommentStyle::Slash,
    };

    if full_path.exists() && req.remove_region_markers {
        let raw = fs::read_to_string(&full_path)
            .map_err(|e| format!("Failed to read {}: {e}", full_path.display()))?;
        let stripped = strip_rosforge_markers(&raw, style);
        if let Some(mgr) = sync_mgr {
            mgr.record_self_write(&full_path, stripped.as_bytes());
        }
        fs::write(&full_path, stripped.as_bytes())
            .map_err(|e| format!("Failed to write stripped {}: {e}", full_path.display()))?;
    }

    {
        let node = &mut project.packages[pkg_idx].nodes[node_idx];
        node.ownership = NodeOwnership::Handwritten;
        node.source_file = Some(rel_in_pkg);
        for pt in &mut node.ports {
            pt.origin = ItemOrigin::Code;
            pt.behavior = None;
        }
        for pr in &mut node.params {
            pr.origin = ItemOrigin::Code;
        }
        for tm in &mut node.timers {
            tm.origin = ItemOrigin::Code;
            tm.behavior = None;
        }
    }
    project.generated_file_hashes.remove(&ws_rel);

    if full_path.exists() {
        if let Ok(disk_src) = fs::read_to_string(&full_path) {
            let mut created_ch = 0usize;
            let mut updated_nd = 0usize;
            sync_single_file(
                &mut project,
                &ws_rel,
                &normalize_lf(&disk_src),
                &mut created_ch,
                &mut updated_nd,
            );
        }
    }

    let _ = refresh_package_build_files_on_disk(&mut project, &req.package_id, sync_mgr)?;
    if !project.workspace_path.trim().is_empty() {
        save_project(&project).map_err(|e| e.to_string())?;
    }

    Ok(project)
}

/// Lists existing `.py` or `.cpp` files inside `<ws>/src/<pkg.name>/` that are not yet registered as nodes.
pub fn list_package_source_candidates(
    project: &Project,
    package_id: &str,
) -> Result<PackageSourceCandidates, String> {
    let pkg = project
        .packages
        .iter()
        .find(|p| p.id == package_id)
        .ok_or_else(|| format!("Package '{package_id}' not found"))?;
    let ws_root = expand_tilde(&project.workspace_path);
    let pkg_root = ws_root.join(package_workspace_rel_dir(project, pkg));
    if !pkg_root.is_dir() {
        return Ok(PackageSourceCandidates {
            package_id: package_id.to_string(),
            files: Vec::new(),
        });
    }

    let used: HashSet<String> = pkg
        .nodes
        .iter()
        .map(|n| node_package_rel_source(pkg, n))
        .collect();

    let mut files = Vec::new();
    collect_candidate_sources(&pkg_root, &pkg_root, pkg.lang, &used, &mut files);
    files.sort();
    Ok(PackageSourceCandidates {
        package_id: package_id.to_string(),
        files,
    })
}

fn collect_candidate_sources(
    pkg_root: &Path,
    dir: &Path,
    lang: PackageLang,
    used: &HashSet<String>,
    out: &mut Vec<String>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') || matches!(name, "__pycache__" | "launch" | "test" | "tests" | "build") {
            continue;
        }
        if path.is_dir() {
            collect_candidate_sources(pkg_root, &path, lang, used, out);
        } else if path.is_file() {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            let matches_lang = match lang {
                PackageLang::Python => {
                    ext == "py" && name != "setup.py" && name != "__init__.py" && !name.ends_with(".launch.py")
                }
                PackageLang::Cpp => matches!(ext, "cpp" | "cc" | "cxx"),
            };
            if !matches_lang {
                continue;
            }
            if let Ok(rel) = path.strip_prefix(pkg_root) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                if !used.contains(&rel_str) {
                    out.push(rel_str);
                }
            }
        }
    }
}

/// F4.7: Picks an existing `.py` or `.cpp` file in a package, parses it into handwritten node(s),
/// and registers its entry point (`setup.py`) or executable (`CMakeLists.txt`).
pub fn add_handwritten_node(
    req: AddHandwrittenNodeRequest,
    sync_mgr: Option<&SyncManager>,
) -> Result<Project, String> {
    let mut project = req.project;
    if project.workspace_path.trim().is_empty() {
        return Err("Project has no workspace path.".to_string());
    }
    let ws_root = expand_tilde(&project.workspace_path);
    let pkg_idx = project
        .packages
        .iter()
        .position(|p| p.id == req.package_id)
        .ok_or_else(|| format!("Package '{}' not found", req.package_id))?;

    let pkg_name = project.packages[pkg_idx].name.clone();
    let pkg_lang = project.packages[pkg_idx].lang;
    let pkg_root = ws_root.join("src").join(&pkg_name);

    let raw_input = req.source_path.trim();
    if raw_input.is_empty() {
        return Err("Source file path cannot be empty.".to_string());
    }

    let candidate_path = expand_tilde(raw_input);
    let full_path = if candidate_path.is_absolute() {
        candidate_path
    } else {
        let norm = raw_input.replace('\\', "/");
        let pkg_ws_prefix = format!("src/{pkg_name}/");
        if let Some(rel) = norm.strip_prefix(&pkg_ws_prefix) {
            pkg_root.join(rel)
        } else if ws_root.join(&norm).is_file() {
            ws_root.join(&norm)
        } else {
            pkg_root.join(&norm)
        }
    };

    if !full_path.is_file() {
        return Err(format!(
            "Source file not found at '{}'.",
            full_path.display()
        ));
    }

    let canon_pkg_root = fs::canonicalize(&pkg_root).unwrap_or_else(|_| pkg_root.clone());
    let canon_file = fs::canonicalize(&full_path).unwrap_or_else(|_| full_path.clone());
    let rel_in_pkg = canon_file
        .strip_prefix(&canon_pkg_root)
        .or_else(|_| full_path.strip_prefix(&pkg_root))
        .map_err(|_| {
            format!(
                "Source file '{}' must reside inside package directory '{}'.",
                full_path.display(),
                pkg_root.display()
            )
        })?
        .to_string_lossy()
        .replace('\\', "/");

    let ext = full_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match pkg_lang {
        PackageLang::Python if ext != "py" => {
            return Err(format!(
                "Python package '{pkg_name}' expects a .py file (got '.{ext}')."
            ));
        }
        PackageLang::Cpp if !matches!(ext.as_str(), "cpp" | "cc" | "cxx") => {
            return Err(format!(
                "C++ package '{pkg_name}' expects a .cpp/.cc/.cxx file (got '.{ext}')."
            ));
        }
        _ => {}
    }

    if project.packages[pkg_idx]
        .nodes
        .iter()
        .any(|n| node_package_rel_source(&project.packages[pkg_idx], n) == rel_in_pkg)
    {
        return Err(format!(
            "Source file '{rel_in_pkg}' is already registered in package '{pkg_name}'."
        ));
    }

    let ws_rel = format!("src/{pkg_name}/{rel_in_pkg}");
    let content = normalize_lf(
        &fs::read_to_string(&full_path)
            .map_err(|e| format!("Failed to read '{}': {e}", full_path.display()))?,
    );
    let parsed = parse_source_for_lang(pkg_lang, &content, &ws_rel);

    let file_stem = full_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("handwritten_node")
        .to_string();

    let parsed_nodes: Vec<ParsedNode> = if parsed.nodes.is_empty() {
        vec![ParsedNode {
            class_name: to_pascal_case(&file_stem),
            node_name: Some(file_stem.clone()),
            namespace: None,
            ports: Vec::new(),
            params: Vec::new(),
            timers: Vec::new(),
            line: 1,
        }]
    } else {
        parsed.nodes
    };

    let anchor_pkg_id = project.packages[pkg_idx].id.clone();
    let mut created_channels = 0usize;

    for (idx, pn) in parsed_nodes.iter().enumerate() {
        let base_name = pn
            .node_name
            .as_deref()
            .filter(|n| *n != "?" && !n.trim().is_empty())
            .unwrap_or(&file_stem);
        let mut node_name = base_name.to_string();
        let mut suffix = 2usize;
        while project.packages[pkg_idx]
            .nodes
            .iter()
            .any(|n| n.name == node_name)
        {
            node_name = format!("{base_name}_{suffix}");
            suffix += 1;
        }

        let base_exec = if idx == 0 {
            file_stem.as_str()
        } else {
            node_name.as_str()
        };
        let mut executable = base_exec.to_string();
        let mut exec_suffix = 2usize;
        while project.packages[pkg_idx]
            .nodes
            .iter()
            .any(|n| n.executable == executable)
        {
            executable = format!("{base_exec}_{exec_suffix}");
            exec_suffix += 1;
        }

        let ports = build_code_ports_for_node(
            &mut project,
            &pn.ports,
            &[],
            &anchor_pkg_id,
            &mut created_channels,
        );
        let params = build_code_params(&pn.params, &[]);
        let timers = build_code_timers(&pn.timers, &[]);

        let node_id = new_id();
        let pos = CanvasPosition {
            x: 24.0,
            y: 56.0 + (project.packages[pkg_idx].nodes.len() as f64) * 165.0,
        };
        project.canvas.positions.insert(node_id.clone(), pos);

        let class_name = if pn.class_name.trim().is_empty() {
            to_pascal_case(&node_name)
        } else {
            pn.class_name.clone()
        };

        let ros_node = RosNode {
            id: node_id.clone(),
            name: node_name,
            executable,
            class_name,
            namespace: pn.namespace.clone().unwrap_or_default(),
            ownership: NodeOwnership::Handwritten,
            ports,
            params,
            timers,
            source_file: Some(rel_in_pkg.clone()),
        };

        let pkg = &mut project.packages[pkg_idx];
        pkg.nodes.push(ros_node);
        if pkg.launch_files.is_empty() {
            pkg.launch_files.push(LaunchFile {
                id: new_id(),
                name: format!("{}.launch.py", pkg.name),
                entries: vec![LaunchEntry {
                    node_id,
                    name_override: None,
                    namespace: None,
                    remaps: Vec::new(),
                    param_overrides: Default::default(),
                }],
            });
        } else {
            pkg.launch_files[0].entries.push(LaunchEntry {
                node_id,
                name_override: None,
                namespace: None,
                remaps: Vec::new(),
                param_overrides: Default::default(),
            });
        }
    }

    let _ = refresh_package_build_files_on_disk(&mut project, &req.package_id, sync_mgr)?;
    save_project(&project).map_err(|e| e.to_string())?;
    Ok(project)
}

// ============================================================================
// F4.1 File Watcher (`notify`, 300ms debounce, self-write content-hash ignore)
// ============================================================================

enum WatcherMsg {
    Paths(Vec<PathBuf>),
    Shutdown,
}

struct ActiveWatcherHandle {
    watched_dir: PathBuf,
    _watcher: RecommendedWatcher,
    shutdown_tx: Sender<WatcherMsg>,
}

struct SyncManagerInner {
    /// Canonical/cleaned file path -> SHA-256 hex digest of the last bytes written by RosForge.
    self_writes: HashMap<PathBuf, String>,
    active_watcher: Option<ActiveWatcherHandle>,
}

#[derive(Clone)]
pub struct SyncManager {
    inner: Arc<Mutex<SyncManagerInner>>,
}

impl Default for SyncManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(SyncManagerInner {
                self_writes: HashMap::new(),
                active_watcher: None,
            })),
        }
    }

    fn normalize_key(path: &Path) -> PathBuf {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    }

    /// Records the full-content SHA-256 of a file written by RosForge so subsequent
    /// OS watcher notifications for that write are ignored (F4.1).
    pub fn record_self_write(&self, path: &Path, bytes: &[u8]) {
        let normalized_str = normalize_lf(&String::from_utf8_lossy(bytes));
        let digest = hash_plain_content(&normalized_str);
        if let Ok(mut guard) = self.inner.lock() {
            guard
                .self_writes
                .insert(Self::normalize_key(path), digest.clone());
            // Also insert the raw non-canonicalized key in case the file does not exist yet
            guard.self_writes.insert(path.to_path_buf(), digest);
        }
    }

    /// Checks whether `disk_content` matches RosForge's last self-write for `path`.
    /// When an external modification is detected (`digest != stored`), clears the stored token
    /// so later user edits (including undoing back to the original content) also sync cleanly.
    pub fn check_and_update_self_write(&self, path: &Path, disk_content: &str) -> bool {
        let digest = hash_plain_content(&normalize_lf(disk_content));
        let canon = Self::normalize_key(path);
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        let matched = guard.self_writes.get(&canon) == Some(&digest)
            || guard.self_writes.get(path) == Some(&digest);
        if matched {
            true
        } else {
            guard.self_writes.remove(&canon);
            guard.self_writes.remove(path);
            false
        }
    }

    pub fn stop_watching(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(prev) = guard.active_watcher.take() {
                let _ = prev.shutdown_tx.send(WatcherMsg::Shutdown);
            }
        }
    }

    /// Watches `<workspace_path>/src` recursively with a `debounce_ms` (300ms default) window,
    /// invoking `on_batch` with deduplicated modified source file paths.
    pub fn watch_workspace_with_debounce<F>(
        &self,
        workspace_path: &Path,
        debounce: Duration,
        on_batch: F,
    ) -> Result<(), String>
    where
        F: Fn(Vec<PathBuf>) + Send + Sync + 'static,
    {
        fs::create_dir_all(workspace_path)
            .map_err(|e| format!("Failed to create {}: {e}", workspace_path.display()))?;
        let _ = fs::create_dir_all(workspace_path.join("src"));
        let canon_ws = Self::normalize_key(workspace_path);

        if let Ok(guard) = self.inner.lock() {
            if let Some(ref active) = guard.active_watcher {
                if active.watched_dir == canon_ws {
                    return Ok(());
                }
            }
        }
        self.stop_watching();

        let (tx, rx) = mpsc::channel::<WatcherMsg>();
        let event_tx = tx.clone();

        let mut watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
            let Ok(event) = res else {
                return;
            };
            if !matches!(
                event.kind,
                EventKind::Create(_) | EventKind::Modify(_) | EventKind::Any
            ) {
                return;
            }
            let relevant: Vec<PathBuf> = event
                .paths
                .into_iter()
                .filter(|p| is_watchable_source_path(p))
                .collect();
            if !relevant.is_empty() {
                let _ = event_tx.send(WatcherMsg::Paths(relevant));
            }
        })
        .map_err(|e| format!("Failed to create file watcher: {e}"))?;

        watcher
            .watch(workspace_path, RecursiveMode::Recursive)
            .map_err(|e| format!("Failed to watch {}: {e}", workspace_path.display()))?;

        let callback = Arc::new(on_batch);
        thread::Builder::new()
            .name("rosforge-sync-debounce".to_string())
            .spawn(move || {
                let mut pending: HashSet<PathBuf> = HashSet::new();
                let mut batch_started: Option<Instant> = None;
                let max_wait = debounce.saturating_mul(5).max(Duration::from_millis(1200));

                loop {
                    let wait = if pending.is_empty() {
                        Duration::from_secs(3600)
                    } else {
                        debounce
                    };

                    match rx.recv_timeout(wait) {
                        Ok(WatcherMsg::Shutdown) => break,
                        Err(RecvTimeoutError::Disconnected) => break,
                        Ok(WatcherMsg::Paths(paths)) => {
                            if pending.is_empty() {
                                batch_started = Some(Instant::now());
                            }
                            pending.extend(paths);
                            if batch_started.is_some_and(|t| t.elapsed() >= max_wait) {
                                let mut batch: Vec<PathBuf> = pending.drain().collect();
                                batch.sort();
                                batch_started = None;
                                callback(batch);
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            if !pending.is_empty() {
                                let mut batch: Vec<PathBuf> = pending.drain().collect();
                                batch.sort();
                                batch_started = None;
                                callback(batch);
                            }
                        }
                    }
                }
            })
            .map_err(|e| format!("Failed to spawn sync debounce thread: {e}"))?;

        if let Ok(mut guard) = self.inner.lock() {
            guard.active_watcher = Some(ActiveWatcherHandle {
                watched_dir: canon_ws,
                _watcher: watcher,
                shutdown_tx: tx,
            });
        }

        Ok(())
    }

    /// Processes a batch of changed absolute disk paths against `project`, filtering out
    /// RosForge self-writes and merging external edits into `project`.
    pub fn process_changed_paths(
        &self,
        project: &mut Project,
        changed_paths: &[PathBuf],
    ) -> Option<ProjectSyncedEvent> {
        if project.workspace_path.trim().is_empty() {
            return None;
        }
        let ws_root = expand_tilde(&project.workspace_path);
        let canon_ws = Self::normalize_key(&ws_root);

        let mut changed_rel_files = Vec::new();
        let mut created_channels = 0usize;
        let mut updated_nodes = 0usize;

        for path in changed_paths {
            let Ok(raw) = fs::read_to_string(path) else {
                continue;
            };
            if self.check_and_update_self_write(path, &raw) {
                continue;
            }
            let canon_file = Self::normalize_key(path);
            let Ok(rel) = canon_file
                .strip_prefix(&canon_ws)
                .or_else(|_| path.strip_prefix(&ws_root))
            else {
                continue;
            };
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if sync_single_file(
                project,
                &rel_str,
                &normalize_lf(&raw),
                &mut created_channels,
                &mut updated_nodes,
            ) && !changed_rel_files.contains(&rel_str)
            {
                changed_rel_files.push(rel_str);
            }
        }

        if changed_rel_files.is_empty() {
            return None;
        }

        let _ = save_project(project);
        let summary = format!(
            "Synced {} file(s) from disk ({} node(s) updated, {} channel(s) created).",
            changed_rel_files.len(),
            updated_nodes,
            created_channels
        );
        Some(ProjectSyncedEvent {
            project: project.clone(),
            changed_files: changed_rel_files,
            summary,
        })
    }
}

fn is_watchable_source_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if name.starts_with('.') || name.ends_with('~') || name.ends_with(".tmp") || name.ends_with(".swp") {
        return false;
    }
    if path.components().any(|c| {
        matches!(
            c.as_os_str().to_str(),
            Some("__pycache__" | ".git" | "build" | "install" | "log" | "node_modules" | "target" | "dist")
        )
    }) {
        return false;
    }
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("py" | "cpp" | "cc" | "cxx" | "hpp" | "h")
    )
}
