//! M5 (F5.1–F5.4): importing existing ROS 2 packages from disk.
use rosforge_lib::codegen::preview_generate;
use rosforge_lib::import::{import_packages_from_folder, ImportPackagesResult};
use rosforge_lib::model::{NodeOwnership, PackageLang, ParamValue, PortKind, Project};
use rosforge_lib::project::load_project;
use rosforge_lib::validate::validate_project;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

fn fixture_ws() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/m5_import_ws")
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let to = dst.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

fn import(ws: &Path, persist: bool) -> ImportPackagesResult {
    let p = Project::new("m5", ws.display().to_string());
    import_packages_from_folder(&p, None, persist).expect("import")
}

/// `(port kind, channel name)` pairs of a node, for compact assertions.
fn ports_of(r: &ImportPackagesResult, pkg: &str, node: &str) -> Vec<(PortKind, String)> {
    let n = r.project.packages.iter().find(|p| p.name == pkg).unwrap()
        .nodes.iter().find(|n| n.name == node).unwrap_or_else(|| panic!("{pkg}/{node} missing"));
    n.ports.iter().map(|pt| {
        let ch = r.project.channels.iter().find(|c| c.id == pt.channel_id).unwrap();
        (pt.kind, ch.name.clone())
    }).collect()
}

#[test]
fn imports_packages_nodes_launch_files_and_remaps() {
    let r = import(&fixture_ws(), false);
    let rep = &r.report;

    // F5.1: packages anywhere in the tree (root-level + src/), COLCON_IGNORE honored.
    assert_eq!(rep.discovered_packages, ["cpp_demo", "py_demo", "kutra_description"]);
    assert!(!rep.discovered_packages.iter().any(|p| p == "ignored_pkg"));
    let langs: Vec<_> = r.project.packages.iter().map(|p| (p.name.as_str(), p.lang)).collect();
    assert!(langs.contains(&("py_demo", PackageLang::Python)));
    assert!(langs.contains(&("cpp_demo", PackageLang::Cpp)));
    assert!(langs.contains(&("kutra_description", PackageLang::Cpp)));
    let kutra = r.project.packages.iter().find(|p| p.name == "kutra_description").unwrap();
    assert_eq!(r.project.imported_packages[&kutra.id].rel_dir, "kutra_description");
    let py = r.project.packages.iter().find(|p| p.name == "py_demo").unwrap();
    assert_eq!(r.project.imported_packages[&py.id].rel_dir, "src/py_demo");
    assert_eq!(py.extra_deps, ["std_msgs"], "rclpy filtered, std_msgs kept");

    // setup.py console_scripts / CMake add_executable(${VAR}) -> parsed handwritten nodes.
    let talker = py.nodes.iter().find(|n| n.name == "talker").unwrap();
    assert_eq!(talker.ownership, NodeOwnership::Handwritten);
    assert_eq!(talker.source_file.as_deref(), Some("py_demo/talker.py"));
    assert_eq!(talker.params[0].default, ParamValue::Double(2.0));
    assert_eq!(talker.timers.len(), 1);

    // F5.3: talker publishes `chatter`, remapped to `/talk` in demo.launch.py -> same channel as the C++ listener.
    assert_eq!(ports_of(&r, "py_demo", "talker"), [(PortKind::Pub, "/talk".into())]);
    assert_eq!(ports_of(&r, "cpp_demo", "listener"), [(PortKind::Sub, "/talk".into())]);
    assert!(!r.project.channels.iter().any(|c| c.name == "/chatter"), "pre-remap channel pruned");

    // F5.2: launch entries keep overrides; unparsed actions and XML launch files are warnings, not errors.
    let demo = py.launch_files.iter().find(|l| l.name == "demo.launch.py").unwrap();
    assert_eq!(demo.entries.len(), 2);
    assert_eq!(demo.entries[0].param_overrides["rate_hz"], ParamValue::Double(5.0));
    assert_eq!(demo.entries[0].remaps, [("/chatter".to_string(), "/talk".to_string())]);
    assert!(rep.warnings.iter().any(|w| w.contains("IncludeLaunchDescription")));
    assert!(rep.warnings.iter().any(|w| w.contains("legacy.launch.xml")));

    // External system nodes from kutra's display.launch.py, wired through well-known topics.
    let meta = &r.project.imported_packages[&kutra.id];
    let ext: Vec<_> = kutra.nodes.iter().map(|n| meta.external_node_packages[&n.id].as_str()).collect();
    assert_eq!(ext, ["robot_state_publisher", "joint_state_publisher_gui", "rviz2"]);
    assert!(ports_of(&r, "kutra_description", "joint_state_publisher_gui").contains(&(PortKind::Pub, "/joint_states".into())));
    assert!(ports_of(&r, "kutra_description", "robot_state_publisher").contains(&(PortKind::Sub, "/joint_states".into())));
    assert!(ports_of(&r, "kutra_description", "rviz2").contains(&(PortKind::Sub, "/tf".into())));

    // Imported graph is valid and Generate never overwrites the user's own files.
    let errors: Vec<_> = validate_project(&r.project).into_iter()
        .filter(|d| d.severity == rosforge_lib::model::DiagnosticSeverity::Error).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(preview_generate(&r.project).files.is_empty());
}

#[test]
fn import_persists_and_reimport_skips_existing_packages() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path().join("ws");
    copy_dir(&fixture_ws(), &ws);

    let first = import(&ws, true);
    let saved = load_project(&ws).expect("saved .rosforge.json");
    assert_eq!(saved.packages.len(), 3);
    assert_eq!(saved.imported_packages.len(), 3);

    let again = import_packages_from_folder(&first.project, None, true).unwrap();
    assert!(again.report.discovered_packages.is_empty());
    assert_eq!(again.report.skipped.len(), 3);
    assert_eq!(again.project.packages.len(), 3);
}

#[test]
fn rejects_missing_scan_folder_and_handles_empty_tree() {
    let tmp = TempDir::new().unwrap();
    let p = Project::new("empty", tmp.path().display().to_string());
    assert!(import_packages_from_folder(&p, Some("nope"), false).is_err());
    let r = import_packages_from_folder(&p, None, false).unwrap();
    assert!(r.report.discovered_packages.is_empty() && r.project.packages.is_empty());
}

/// Real-world check: `ROSFORGE_REAL_WS=~/path/to/ws cargo test --test m5_import real_workspace -- --nocapture`.
#[test]
fn real_workspace_imports_cleanly() {
    let Ok(ws) = std::env::var("ROSFORGE_REAL_WS") else { return };
    let r = import(Path::new(&ws), false);
    println!("{:#?}", r.report);
    assert!(!r.report.discovered_packages.is_empty(), "no packages found in {ws}");
    // Skips (ROS 1 packages, duplicate copies) are expected in a repo root; they're printed above.
    assert!(preview_generate(&r.project).files.is_empty(), "Generate must not touch imported packages");
}

/// Imported packages stay buildable: colcon builds the fixture untouched after import + save.
#[test]
fn live_colcon_builds_imported_workspace() {
    if !Path::new("/opt/ros/jazzy/setup.bash").exists() {
        return;
    }
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path().join("ws");
    copy_dir(&fixture_ws(), &ws);
    import(&ws, true);
    let out = Command::new("bash")
        .arg("-c")
        .arg("source /opt/ros/jazzy/setup.bash && colcon build --parallel-workers 2 --event-handlers console_direct-")
        .current_dir(&ws)
        .env("CMAKE_BUILD_PARALLEL_LEVEL", "2")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(ws.join("install/py_demo/lib/py_demo/talker").exists());
    assert!(ws.join("install/cpp_demo/lib/cpp_demo/listener").exists());
    assert!(ws.join("install/kutra_description/share/kutra_description/launch/display.launch.py").exists());
}

/// Mirrors the Kutra repo root: a nested colcon workspace, a stray duplicate package, and ROS 1 packages.
#[test]
fn repo_root_with_nested_ws_duplicates_and_catkin_is_reported_clearly() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let pkg = |dir: &str, name: &str, buildtool: &str| {
        let d = root.join(dir);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("package.xml"),
            format!("<package format=\"3\"><name>{name}</name><buildtool_depend>{buildtool}</buildtool_depend></package>"),
        )
        .unwrap();
        std::fs::write(d.join("CMakeLists.txt"), "project(x)\n").unwrap();
    };
    pkg("ws/ros2_ws/src/desc", "desc", "ament_cmake");
    pkg("old_copy/desc", "desc", "ament_cmake");
    pkg("cad/KUTRA", "KUTRA", "catkin");

    let r = import(root, false);
    assert_eq!(r.report.discovered_packages, ["desc"]);
    let skipped = r.report.skipped.join("\n");
    assert!(skipped.contains("'KUTRA'") && skipped.contains("ROS 1 (catkin)"), "{skipped}");
    assert!(skipped.contains("Duplicate package name 'desc'"), "{skipped}");
    assert!(r.report.warnings.iter().any(|w| w.contains("open 'ws/ros2_ws' as the RosForge workspace")), "{:?}", r.report.warnings);
}
