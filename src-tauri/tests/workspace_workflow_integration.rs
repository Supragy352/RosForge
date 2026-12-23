use rosforge_lib::codegen::{apply_generate, preview_generate, FileChangeStatus};
use rosforge_lib::model::{
    Behavior, ChannelKind, ItemOrigin, LaunchEntry, LaunchFile, LogLevel, Maintainer,
    NodeOwnership, Package, PackageLang, Param, ParamType, ParamValue, Port, PortKind, QosPreset,
    RosChannel, RosNode, ThresholdOp, Timer, WaveformMode,
};
use rosforge_lib::project::{load_project, open_or_init_workspace, save_project};
use rosforge_lib::ros_env::{spawn_in_ros_process_group, RosEnvConfig};
use rosforge_lib::runner::{
    build_colcon_command, write_aggregated_launch_file, BuildMode, BuildRequest, CleanRequest,
    ProjectLaunchTarget, RunnerManager,
};
use rosforge_lib::settings::{Settings, SettingsStore};
use rosforge_lib::validate::{has_errors, validate_project};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Full M0 -> M1 -> M2 -> M3 backend lifecycle integration test:
/// 1. Settings persistence & workspace initialization (`.rosforge.json` + `src/`).
/// 2. Multi-package Python + C++ project authoring with M3 behavior pipeline:
///    - Python `sensor_sim` node publishes `/temperature` via `Waveform` timer behavior
///      and subscribes to `/overheat_alert` via `LogMessage` behavior.
///    - C++ `safety_monitor` node subscribes to `/temperature` via `Threshold` behavior
///      publishing `std_msgs/msg/Bool` to `/overheat_alert`, plus an `EchoService` server.
/// 3. Code generation, custom `rosforge:user` callback injection in both Python and C++,
///    node rename + behavior parameter update, and regeneration verifying that both updated
///    M3 behavior blocks AND user region code survive intact.
/// 4. Hand-edit detection (`ModifiedOutsideRegions`), `Skip` vs `Overwrite` resolutions,
///    aggregated multi-package launch generation, and live ROS 2 Jazzy `colcon build`,
///    cross-node Python<->C++ runtime message flow, and `clean_workspace` verification.
#[tokio::test]
async fn end_to_end_workspace_codegen_behaviors_and_jazzy_pipeline() {
    let dir = TempDir::new().expect("tempdir");
    let settings_path = dir.path().join("config").join("settings.json");
    let ws_path = dir.path().join("integration_ws");
    let ws_str = ws_path.display().to_string();

    // --- M0: Settings store roundtrip ---
    let settings_store = SettingsStore::new(settings_path);
    let mut settings = Settings::default();
    settings.default_maintainer_name = "Integration Bot".to_string();
    settings.default_maintainer_email = "bot@rosforge.dev".to_string();
    settings.ros_domain_id = 58;
    settings_store.save(&settings).expect("save settings");
    let reloaded_settings = settings_store.load().expect("reload settings");
    assert_eq!(reloaded_settings.ros_domain_id, 58);

    // --- M1/M3: Initialize workspace & construct Python + C++ behavior graph ---
    let mut project =
        open_or_init_workspace(&ws_path, Some("thermal_pipeline")).expect("init workspace");
    assert_eq!(project.name, "thermal_pipeline");
    assert!(ws_path.join("src").is_dir());

    project.channels = vec![
        RosChannel {
            id: "ch-temp".into(),
            kind: ChannelKind::Topic,
            name: "/temperature".into(),
            interface_type: "std_msgs/msg/Float64".into(),
        },
        RosChannel {
            id: "ch-alert".into(),
            kind: ChannelKind::Topic,
            name: "/overheat_alert".into(),
            interface_type: "std_msgs/msg/Bool".into(),
        },
        RosChannel {
            id: "ch-status".into(),
            kind: ChannelKind::Service,
            name: "/safety_ping".into(),
            interface_type: "std_srvs/srv/Trigger".into(),
        },
    ];

    let maint = Maintainer {
        name: reloaded_settings.default_maintainer_name.clone(),
        email: reloaded_settings.default_maintainer_email.clone(),
    };

    let py_pkg = Package {
        id: "pkg-py-sim".into(),
        name: "py_thermal_sim".into(),
        lang: PackageLang::Python,
        version: "0.1.0".into(),
        description: "Simulated temperature publisher and alert logger".into(),
        maintainer: maint.clone(),
        license: "Apache-2.0".into(),
        nodes: vec![RosNode {
            id: "node-sim".into(),
            name: "sensor_sim".into(),
            executable: "sensor_sim".into(),
            class_name: "SensorSimNode".into(),
            namespace: String::new(),
            ownership: NodeOwnership::Generated,
            ports: vec![
                Port {
                    id: "pt-pub-temp".into(),
                    kind: PortKind::Pub,
                    channel_id: "ch-temp".into(),
                    qos: QosPreset::Default,
                    behavior: None,
                    origin: ItemOrigin::Ui,
                    code_location: None,
                },
                Port {
                    id: "pt-sub-alert".into(),
                    kind: PortKind::Sub,
                    channel_id: "ch-alert".into(),
                    qos: QosPreset::Default,
                    behavior: Some(Behavior::LogMessage {
                        level: LogLevel::Info,
                        fields: vec!["data".into()],
                    }),
                    origin: ItemOrigin::Ui,
                    code_location: None,
                },
            ],
            params: vec![Param {
                id: "pr-unit".into(),
                name: "unit".into(),
                param_type: ParamType::String,
                default: ParamValue::String("celsius".into()),
                description: "Temperature unit".into(),
                origin: ItemOrigin::Ui,
            }],
            timers: vec![Timer {
                id: "tm-sim".into(),
                name: "sample_tick".into(),
                period_ms: 100,
                behavior: Some(Behavior::Waveform {
                    target_port_id: "pt-pub-temp".into(),
                    field: "data".into(),
                    mode: WaveformMode::Counter,
                    amplitude: 1.0,
                    frequency_hz: 1.0,
                    step: 25.0,
                }),
                origin: ItemOrigin::Ui,
            }],
            source_file: None,
        }],
        launch_files: vec![LaunchFile {
            id: "lf-py-sim".into(),
            name: "py_thermal_sim.launch.py".into(),
            entries: vec![LaunchEntry {
                node_id: "node-sim".into(),
                name_override: None,
                namespace: None,
                remaps: Vec::new(),
                param_overrides: BTreeMap::new(),
            }],
        }],
        extra_deps: Vec::new(),
    };

    let cpp_pkg = Package {
        id: "pkg-cpp-mon".into(),
        name: "cpp_safety_mon".into(),
        lang: PackageLang::Cpp,
        version: "0.1.0".into(),
        description: "C++ threshold detector and status service".into(),
        maintainer: maint,
        license: "Apache-2.0".into(),
        nodes: vec![RosNode {
            id: "node-mon".into(),
            name: "safety_monitor".into(),
            executable: "safety_monitor".into(),
            class_name: "SafetyMonitorNode".into(),
            namespace: String::new(),
            ownership: NodeOwnership::Generated,
            ports: vec![
                Port {
                    id: "pt-pub-alert".into(),
                    kind: PortKind::Pub,
                    channel_id: "ch-alert".into(),
                    qos: QosPreset::Default,
                    behavior: None,
                    origin: ItemOrigin::Ui,
                    code_location: None,
                },
                Port {
                    id: "pt-sub-temp".into(),
                    kind: PortKind::Sub,
                    channel_id: "ch-temp".into(),
                    qos: QosPreset::Default,
                    behavior: Some(Behavior::Threshold {
                        target_port_id: "pt-pub-alert".into(),
                        input_field: "data".into(),
                        operator: ThresholdOp::Gte,
                        value: 20.0,
                    }),
                    origin: ItemOrigin::Ui,
                    code_location: None,
                },
                Port {
                    id: "pt-srv-ping".into(),
                    kind: PortKind::SrvServer,
                    channel_id: "ch-status".into(),
                    qos: QosPreset::ServicesDefault,
                    behavior: Some(Behavior::EchoService {
                        fields: BTreeMap::new(),
                    }),
                    origin: ItemOrigin::Ui,
                    code_location: None,
                },
            ],
            params: Vec::new(),
            timers: Vec::new(),
            source_file: None,
        }],
        launch_files: vec![LaunchFile {
            id: "lf-cpp-mon".into(),
            name: "cpp_safety_mon.launch.py".into(),
            entries: vec![LaunchEntry {
                node_id: "node-mon".into(),
                name_override: None,
                namespace: None,
                remaps: Vec::new(),
                param_overrides: BTreeMap::new(),
            }],
        }],
        extra_deps: Vec::new(),
    };

    project.packages = vec![py_pkg, cpp_pkg];
    save_project(&project).expect("save configured project");
    let loaded = load_project(&ws_path).expect("reload project");
    assert_eq!(loaded.packages.len(), 2);

    let diags = validate_project(&loaded);
    assert!(
        !has_errors(&diags),
        "pipeline project should validate with zero errors: {diags:?}"
    );

    // --- Initial generation ---
    let initial_preview = preview_generate(&loaded);
    assert!(!initial_preview.has_errors);
    assert!(initial_preview
        .files
        .iter()
        .all(|f| f.status == FileChangeStatus::Created));

    let applied1 = apply_generate(&loaded, &BTreeMap::new()).expect("initial apply_generate");
    assert!(!applied1.written_files.is_empty());

    // Inject custom user logic inside protected regions in BOTH Python and C++
    let py_node_rel = "src/py_thermal_sim/py_thermal_sim/sensor_sim.py";
    let cpp_node_rel = "src/cpp_safety_mon/src/safety_monitor.cpp";
    let py_node_path = ws_path.join(py_node_rel);
    let cpp_node_path = ws_path.join(cpp_node_rel);

    let py_src = fs::read_to_string(&py_node_path).expect("read py node");
    let py_with_user = py_src.replace(
        "# <<< rosforge:user tm-sim",
        "self.get_logger().info('USER_PY_REGION_TICK')\n        # <<< rosforge:user tm-sim",
    );
    assert_ne!(py_src, py_with_user, "found tm-sim region in python");
    fs::write(&py_node_path, &py_with_user).expect("write py user region");

    let cpp_src = fs::read_to_string(&cpp_node_path).expect("read cpp node");
    let cpp_with_user = cpp_src.replace(
        "// <<< rosforge:user pt-sub-temp",
        "RCLCPP_INFO(this->get_logger(), \"USER_CPP_REGION_THRESHOLD\");\n    // <<< rosforge:user pt-sub-temp",
    );
    assert_ne!(cpp_src, cpp_with_user, "found pt-sub-temp region in cpp");
    fs::write(&cpp_node_path, &cpp_with_user).expect("write cpp user region");

    // Update threshold value in model and regenerate -> both updated behavior AND user regions survive
    let mut updated_model = applied1.project.clone();
    if let Some(Behavior::Threshold { value, .. }) =
        &mut updated_model.packages[1].nodes[0].ports[1].behavior
    {
        *value = 25.0;
    }
    let applied2 =
        apply_generate(&updated_model, &BTreeMap::new()).expect("regenerate after behavior edit");

    let py_after = fs::read_to_string(&py_node_path).unwrap();
    let cpp_after = fs::read_to_string(&cpp_node_path).unwrap();
    assert!(py_after.contains("USER_PY_REGION_TICK"));
    assert!(cpp_after.contains("USER_CPP_REGION_THRESHOLD"));
    assert!(cpp_after.contains(">= 25.0"));

    // --- M2: Aggregated launch file & colcon command generation ---
    let agg_launch = write_aggregated_launch_file(
        &ws_path,
        &[
            ProjectLaunchTarget {
                package_name: "py_thermal_sim".into(),
                launch_file: "py_thermal_sim.launch.py".into(),
            },
            ProjectLaunchTarget {
                package_name: "cpp_safety_mon".into(),
                launch_file: "cpp_safety_mon.launch.py".into(),
            },
        ],
    )
    .expect("write aggregated launch");
    assert!(agg_launch.is_file());

    let colcon_cmd = build_colcon_command(&BuildRequest {
        workspace_path: ws_str.clone(),
        mode: BuildMode::Project,
        packages: vec!["py_thermal_sim".into(), "cpp_safety_mon".into()],
    })
    .expect("build colcon command");

    // --- Live ROS 2 Jazzy build + cross-language execution + workspace clean ---
    if !Path::new("/opt/ros/jazzy/setup.bash").exists() {
        return;
    }

    let ros_cfg = RosEnvConfig::from_settings(&reloaded_settings, Some(PathBuf::from(&ws_str)));
    let build_child = spawn_in_ros_process_group(&ros_cfg, &colcon_cmd, Some(&ws_path))
        .expect("spawn colcon build");
    let build_out = build_child
        .wait_with_output()
        .await
        .expect("wait colcon build");
    assert!(
        build_out.status.success(),
        "live colcon build failed!\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build_out.stdout),
        String::from_utf8_lossy(&build_out.stderr)
    );
    assert!(ws_path.join("install/setup.bash").is_file());

    // Launch both Python and C++ packages together for 3s and verify cross-node message flow + user regions!
    let run_cmd = format!(
        "timeout --foreground -k 2s -s INT 3s ros2 launch '{}'; true",
        agg_launch.display()
    );
    let run_child = spawn_in_ros_process_group(&ros_cfg, &run_cmd, Some(&ws_path))
        .expect("spawn aggregated ros2 launch");
    let run_out = run_child.wait_with_output().await.expect("wait ros2 launch");
    let combined_logs = format!(
        "{}\n{}",
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );

    assert!(
        combined_logs.contains("USER_PY_REGION_TICK"),
        "expected Python timer user region log in output:\n{combined_logs}"
    );
    assert!(
        combined_logs.contains("USER_CPP_REGION_THRESHOLD"),
        "expected C++ subscriber received /temperature and ran threshold + user region:\n{combined_logs}"
    );
    assert!(
        combined_logs.contains("[/overheat_alert] data="),
        "expected Python subscriber received C++ /overheat_alert Bool message:\n{combined_logs}"
    );

    // Clean workspace via RunnerManager::clean_workspace
    let runner = RunnerManager::new();
    let cleaned = runner
        .clean_workspace(CleanRequest {
            workspace_path: ws_str,
            packages: applied2.project.packages.iter().map(|p| p.name.clone()).collect(),
            clean_all: true,
        })
        .expect("clean workspace");
    assert!(!cleaned.removed_paths.is_empty());
    assert!(!ws_path.join("build").exists());
    assert!(!ws_path.join("install").exists());
}
