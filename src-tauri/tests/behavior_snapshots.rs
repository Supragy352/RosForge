use insta::assert_snapshot;
use rosforge_lib::codegen::{apply_generate, preview_generate};
use rosforge_lib::model::{
    Behavior, CanvasState, ChannelKind, ItemOrigin, LogLevel, Maintainer, NodeOwnership, Package,
    PackageLang, Port, PortKind, Project, QosPreset, RosChannel, RosNode, ThresholdOp, Timer,
    WaveformMode, CURRENT_SCHEMA_VERSION, DEFAULT_ROS_DISTRO,
};
use std::collections::BTreeMap;
use std::path::Path;
use tempfile::TempDir;

fn maintainer() -> Maintainer {
    Maintainer {
        name: "RosForge CI".to_string(),
        email: "ci@rosforge.dev".to_string(),
    }
}

fn render_node_source(project: &Project) -> String {
    let preview = preview_generate(project);
    assert!(
        !preview.has_errors,
        "behavior fixture '{}' must have zero validation errors, got: {:?}",
        project.name, preview.diagnostics
    );
    let node_file = preview
        .files
        .iter()
        .find(|f| f.node_id.is_some())
        .expect("fixture has a generated node file");
    format!("=== {} ===\n{}", node_file.rel_path, node_file.content)
}

fn single_node_project(
    name: &str,
    lang: PackageLang,
    node: RosNode,
    channels: Vec<RosChannel>,
) -> Project {
    let suffix = match lang {
        PackageLang::Python => "py",
        PackageLang::Cpp => "cpp",
    };
    let pkg_name = format!("beh_{name}_{suffix}");
    let pkg = Package {
        id: format!("pkg-{pkg_name}"),
        name: pkg_name.clone(),
        lang,
        version: "0.1.0".into(),
        description: format!("Behavior fixture {name} ({suffix})"),
        maintainer: maintainer(),
        license: "Apache-2.0".into(),
        nodes: vec![node],
        launch_files: Vec::new(),
        extra_deps: Vec::new(),
    };
    Project {
        schema_version: CURRENT_SCHEMA_VERSION,
        name: pkg_name,
        workspace_path: format!("/tmp/rosforge_beh_{name}_{suffix}"),
        ros_distro: DEFAULT_ROS_DISTRO.to_string(),
        packages: vec![pkg],
        channels,
        canvas: CanvasState::default(),
        generated_file_hashes: BTreeMap::new(),
        imported_packages: BTreeMap::new(),
    }
}

fn make_port(id: &str, kind: PortKind, channel_id: &str, behavior: Option<Behavior>) -> Port {
    Port {
        id: id.into(),
        kind,
        channel_id: channel_id.into(),
        qos: QosPreset::Default,
        behavior,
        origin: ItemOrigin::Ui,
        code_location: None,
    }
}

fn log_message_fixture(lang: PackageLang) -> Project {
    let channels = vec![
        RosChannel {
            id: "ch-str".into(),
            kind: ChannelKind::Topic,
            name: "/chatter".into(),
            interface_type: "std_msgs/msg/String".into(),
        },
        RosChannel {
            id: "ch-twist".into(),
            kind: ChannelKind::Topic,
            name: "/cmd_vel".into(),
            interface_type: "geometry_msgs/msg/Twist".into(),
        },
    ];
    let node = RosNode {
        id: "node-logger".into(),
        name: "logger_node".into(),
        executable: "logger_node".into(),
        class_name: "LoggerNode".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![
            make_port(
                "pt-sub-all",
                PortKind::Sub,
                "ch-str",
                Some(Behavior::LogMessage {
                    level: LogLevel::Info,
                    fields: Vec::new(),
                }),
            ),
            make_port(
                "pt-sub-fields",
                PortKind::Sub,
                "ch-twist",
                Some(Behavior::LogMessage {
                    level: LogLevel::Warn,
                    fields: vec!["linear.x".into(), "angular.z".into()],
                }),
            ),
        ],
        params: Vec::new(),
        timers: Vec::new(),
        source_file: None,
    };
    single_node_project("log_message", lang, node, channels)
}

fn republish_fixture(lang: PackageLang) -> Project {
    let channels = vec![
        RosChannel {
            id: "ch-in".into(),
            kind: ChannelKind::Topic,
            name: "/raw".into(),
            interface_type: "std_msgs/msg/Float64".into(),
        },
        RosChannel {
            id: "ch-out".into(),
            kind: ChannelKind::Topic,
            name: "/throttled".into(),
            interface_type: "std_msgs/msg/Float64".into(),
        },
    ];
    let node = RosNode {
        id: "node-repub".into(),
        name: "relay_node".into(),
        executable: "relay_node".into(),
        class_name: "RelayNode".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![
            make_port("pt-pub", PortKind::Pub, "ch-out", None),
            make_port(
                "pt-sub",
                PortKind::Sub,
                "ch-in",
                Some(Behavior::Republish {
                    target_port_id: "pt-pub".into(),
                    throttle_hz: Some(5.0),
                }),
            ),
        ],
        params: Vec::new(),
        timers: Vec::new(),
        source_file: None,
    };
    single_node_project("republish", lang, node, channels)
}

fn publish_constant_fixture(lang: PackageLang) -> Project {
    let channels = vec![RosChannel {
        id: "ch-cmd".into(),
        kind: ChannelKind::Topic,
        name: "/cmd_vel".into(),
        interface_type: "geometry_msgs/msg/Twist".into(),
    }];
    let mut fields = BTreeMap::new();
    fields.insert("linear.x".into(), "0.5".into());
    fields.insert("angular.z".into(), "-0.25".into());
    let node = RosNode {
        id: "node-const".into(),
        name: "const_pub".into(),
        executable: "const_pub".into(),
        class_name: "ConstPub".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![make_port("pt-pub", PortKind::Pub, "ch-cmd", None)],
        params: Vec::new(),
        timers: vec![Timer {
            id: "t-const".into(),
            name: "send_cmd".into(),
            period_ms: 100,
            behavior: Some(Behavior::PublishConstant {
                target_port_id: "pt-pub".into(),
                fields,
            }),
            origin: ItemOrigin::Ui,
        }],
        source_file: None,
    };
    single_node_project("publish_constant", lang, node, channels)
}

fn waveform_fixture(lang: PackageLang) -> Project {
    let channels = vec![
        RosChannel {
            id: "ch-cnt".into(),
            kind: ChannelKind::Topic,
            name: "/counter".into(),
            interface_type: "std_msgs/msg/Int32".into(),
        },
        RosChannel {
            id: "ch-sin".into(),
            kind: ChannelKind::Topic,
            name: "/sine".into(),
            interface_type: "std_msgs/msg/Float64".into(),
        },
        RosChannel {
            id: "ch-ramp".into(),
            kind: ChannelKind::Topic,
            name: "/ramp".into(),
            interface_type: "std_msgs/msg/Float64".into(),
        },
    ];
    let node = RosNode {
        id: "node-wf".into(),
        name: "wave_gen".into(),
        executable: "wave_gen".into(),
        class_name: "WaveGen".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![
            make_port("pt-pub-cnt", PortKind::Pub, "ch-cnt", None),
            make_port("pt-pub-sin", PortKind::Pub, "ch-sin", None),
            make_port("pt-pub-ramp", PortKind::Pub, "ch-ramp", None),
        ],
        params: Vec::new(),
        timers: vec![
            Timer {
                id: "t-cnt".into(),
                name: "counter_tick".into(),
                period_ms: 200,
                behavior: Some(Behavior::Waveform {
                    target_port_id: "pt-pub-cnt".into(),
                    field: "data".into(),
                    mode: WaveformMode::Counter,
                    amplitude: 1.0,
                    frequency_hz: 1.0,
                    step: 1.0,
                }),
                origin: ItemOrigin::Ui,
            },
            Timer {
                id: "t-sin".into(),
                name: "sine_tick".into(),
                period_ms: 50,
                behavior: Some(Behavior::Waveform {
                    target_port_id: "pt-pub-sin".into(),
                    field: "data".into(),
                    mode: WaveformMode::Sine,
                    amplitude: 2.5,
                    frequency_hz: 0.5,
                    step: 0.1,
                }),
                origin: ItemOrigin::Ui,
            },
            Timer {
                id: "t-ramp".into(),
                name: "ramp_tick".into(),
                period_ms: 100,
                behavior: Some(Behavior::Waveform {
                    target_port_id: "pt-pub-ramp".into(),
                    field: "data".into(),
                    mode: WaveformMode::Ramp,
                    amplitude: 10.0,
                    frequency_hz: 1.0,
                    step: 0.5,
                }),
                origin: ItemOrigin::Ui,
            },
        ],
        source_file: None,
    };
    single_node_project("waveform", lang, node, channels)
}

fn field_math_fixture(lang: PackageLang) -> Project {
    let channels = vec![
        RosChannel {
            id: "ch-in".into(),
            kind: ChannelKind::Topic,
            name: "/twist_in".into(),
            interface_type: "geometry_msgs/msg/Twist".into(),
        },
        RosChannel {
            id: "ch-out".into(),
            kind: ChannelKind::Topic,
            name: "/speed_out".into(),
            interface_type: "std_msgs/msg/Float64".into(),
        },
    ];
    let node = RosNode {
        id: "node-math".into(),
        name: "math_node".into(),
        executable: "math_node".into(),
        class_name: "MathNode".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![
            make_port("pt-pub", PortKind::Pub, "ch-out", None),
            make_port(
                "pt-sub",
                PortKind::Sub,
                "ch-in",
                Some(Behavior::FieldMath {
                    target_port_id: "pt-pub".into(),
                    output_field: "data".into(),
                    expression: "clamp(abs(linear.x) * 2.0 + angular.z, 0, 5)".into(),
                }),
            ),
        ],
        params: Vec::new(),
        timers: Vec::new(),
        source_file: None,
    };
    single_node_project("field_math", lang, node, channels)
}

fn threshold_fixture(lang: PackageLang) -> Project {
    let channels = vec![
        RosChannel {
            id: "ch-in".into(),
            kind: ChannelKind::Topic,
            name: "/temp".into(),
            interface_type: "std_msgs/msg/Float64".into(),
        },
        RosChannel {
            id: "ch-out".into(),
            kind: ChannelKind::Topic,
            name: "/overheat".into(),
            interface_type: "std_msgs/msg/Bool".into(),
        },
    ];
    let node = RosNode {
        id: "node-thresh".into(),
        name: "threshold_node".into(),
        executable: "threshold_node".into(),
        class_name: "ThresholdNode".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![
            make_port("pt-pub", PortKind::Pub, "ch-out", None),
            make_port(
                "pt-sub",
                PortKind::Sub,
                "ch-in",
                Some(Behavior::Threshold {
                    target_port_id: "pt-pub".into(),
                    input_field: "data".into(),
                    operator: ThresholdOp::Gte,
                    value: 75.5,
                }),
            ),
        ],
        params: Vec::new(),
        timers: Vec::new(),
        source_file: None,
    };
    single_node_project("threshold", lang, node, channels)
}

fn echo_service_fixture(lang: PackageLang) -> Project {
    let channels = vec![
        RosChannel {
            id: "ch-trigger".into(),
            kind: ChannelKind::Service,
            name: "/reset".into(),
            interface_type: "std_srvs/srv/Trigger".into(),
        },
        RosChannel {
            id: "ch-add".into(),
            kind: ChannelKind::Service,
            name: "/add_const".into(),
            interface_type: "example_interfaces/srv/AddTwoInts".into(),
        },
    ];
    let mut add_fields = BTreeMap::new();
    add_fields.insert("sum".into(), "42".into());
    let node = RosNode {
        id: "node-echo-srv".into(),
        name: "echo_srv_node".into(),
        executable: "echo_srv_node".into(),
        class_name: "EchoSrvNode".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![
            make_port(
                "pt-srv-trigger",
                PortKind::SrvServer,
                "ch-trigger",
                Some(Behavior::EchoService {
                    fields: BTreeMap::new(),
                }),
            ),
            make_port(
                "pt-srv-add",
                PortKind::SrvServer,
                "ch-add",
                Some(Behavior::EchoService { fields: add_fields }),
            ),
        ],
        params: Vec::new(),
        timers: Vec::new(),
        source_file: None,
    };
    single_node_project("echo_service", lang, node, channels)
}

fn fake_action_fixture(lang: PackageLang) -> Project {
    let channels = vec![RosChannel {
        id: "ch-fib".into(),
        kind: ChannelKind::Action,
        name: "/fibonacci".into(),
        interface_type: "action_tutorials_interfaces/action/Fibonacci".into(),
    }];
    let node = RosNode {
        id: "node-fake-act".into(),
        name: "fake_act_node".into(),
        executable: "fake_act_node".into(),
        class_name: "FakeActNode".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![make_port(
            "pt-act-srv",
            PortKind::ActionServer,
            "ch-fib",
            Some(Behavior::FakeAction {
                steps: 4,
                step_delay_ms: 250,
            }),
        )],
        params: Vec::new(),
        timers: Vec::new(),
        source_file: None,
    };
    single_node_project("fake_action", lang, node, channels)
}

// ============================================================================
// 16 Snapshot Tests: 8 Behavior Templates x 2 Languages (Python & C++)
// ============================================================================

#[test]
fn snapshot_behavior_log_message_py() {
    assert_snapshot!("behavior_log_message_py", render_node_source(&log_message_fixture(PackageLang::Python)));
}
#[test]
fn snapshot_behavior_log_message_cpp() {
    assert_snapshot!("behavior_log_message_cpp", render_node_source(&log_message_fixture(PackageLang::Cpp)));
}

#[test]
fn snapshot_behavior_republish_py() {
    assert_snapshot!("behavior_republish_py", render_node_source(&republish_fixture(PackageLang::Python)));
}
#[test]
fn snapshot_behavior_republish_cpp() {
    assert_snapshot!("behavior_republish_cpp", render_node_source(&republish_fixture(PackageLang::Cpp)));
}

#[test]
fn snapshot_behavior_publish_constant_py() {
    assert_snapshot!("behavior_publish_constant_py", render_node_source(&publish_constant_fixture(PackageLang::Python)));
}
#[test]
fn snapshot_behavior_publish_constant_cpp() {
    assert_snapshot!("behavior_publish_constant_cpp", render_node_source(&publish_constant_fixture(PackageLang::Cpp)));
}

#[test]
fn snapshot_behavior_waveform_py() {
    assert_snapshot!("behavior_waveform_py", render_node_source(&waveform_fixture(PackageLang::Python)));
}
#[test]
fn snapshot_behavior_waveform_cpp() {
    assert_snapshot!("behavior_waveform_cpp", render_node_source(&waveform_fixture(PackageLang::Cpp)));
}

#[test]
fn snapshot_behavior_field_math_py() {
    assert_snapshot!("behavior_field_math_py", render_node_source(&field_math_fixture(PackageLang::Python)));
}
#[test]
fn snapshot_behavior_field_math_cpp() {
    assert_snapshot!("behavior_field_math_cpp", render_node_source(&field_math_fixture(PackageLang::Cpp)));
}

#[test]
fn snapshot_behavior_threshold_py() {
    assert_snapshot!("behavior_threshold_py", render_node_source(&threshold_fixture(PackageLang::Python)));
}
#[test]
fn snapshot_behavior_threshold_cpp() {
    assert_snapshot!("behavior_threshold_cpp", render_node_source(&threshold_fixture(PackageLang::Cpp)));
}

#[test]
fn snapshot_behavior_echo_service_py() {
    assert_snapshot!("behavior_echo_service_py", render_node_source(&echo_service_fixture(PackageLang::Python)));
}
#[test]
fn snapshot_behavior_echo_service_cpp() {
    assert_snapshot!("behavior_echo_service_cpp", render_node_source(&echo_service_fixture(PackageLang::Cpp)));
}

#[test]
fn snapshot_behavior_fake_action_py() {
    assert_snapshot!("behavior_fake_action_py", render_node_source(&fake_action_fixture(PackageLang::Python)));
}
#[test]
fn snapshot_behavior_fake_action_cpp() {
    assert_snapshot!("behavior_fake_action_cpp", render_node_source(&fake_action_fixture(PackageLang::Cpp)));
}

// ============================================================================
// End-to-End ROS 2 Jazzy colcon build verification for ALL 8 templates (Py + C++)
// ============================================================================

#[test]
fn all_behavior_templates_build_with_colcon_when_jazzy_installed() {
    if !Path::new("/opt/ros/jazzy/setup.bash").exists() {
        return;
    }

    let dir = TempDir::new().expect("temp dir");
    let ws_str = dir.path().display().to_string();

    // Combine all 8 behavior fixtures (Python + C++) into one workspace and build with colcon.
    let fixtures = vec![
        log_message_fixture(PackageLang::Python),
        log_message_fixture(PackageLang::Cpp),
        republish_fixture(PackageLang::Python),
        republish_fixture(PackageLang::Cpp),
        publish_constant_fixture(PackageLang::Python),
        publish_constant_fixture(PackageLang::Cpp),
        waveform_fixture(PackageLang::Python),
        waveform_fixture(PackageLang::Cpp),
        field_math_fixture(PackageLang::Python),
        field_math_fixture(PackageLang::Cpp),
        threshold_fixture(PackageLang::Python),
        threshold_fixture(PackageLang::Cpp),
        echo_service_fixture(PackageLang::Python),
        echo_service_fixture(PackageLang::Cpp),
        fake_action_fixture(PackageLang::Python),
        fake_action_fixture(PackageLang::Cpp),
    ];

    for mut proj in fixtures {
        proj.workspace_path = ws_str.clone();
        apply_generate(&proj, &BTreeMap::new())
            .unwrap_or_else(|e| panic!("failed to generate {}: {e}", proj.name));
    }

    let output = std::process::Command::new("bash")
        .arg("-lc")
        .arg(format!(
            "source /opt/ros/jazzy/setup.bash && cd '{}' && export CMAKE_BUILD_PARALLEL_LEVEL=2 && (colcon build --symlink-install --parallel-workers 2 || colcon build --symlink-install --parallel-workers 1)",
            dir.path().display()
        ))
        .output()
        .expect("spawn colcon build");

    assert!(
        output.status.success(),
        "colcon build of all 16 M3 behavior packages failed!\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    // Quick runtime smoke test: launch Python waveform node briefly to ensure no runtime crash.
    let run_out = std::process::Command::new("bash")
        .arg("-lc")
        .arg(format!(
            "source /opt/ros/jazzy/setup.bash && source '{0}/install/setup.bash' && export ROS_DOMAIN_ID=43 PYTHONUNBUFFERED=1 && timeout --foreground -k 2s -s INT 2s ros2 launch beh_waveform_py beh_waveform_py.launch.py; true",
            dir.path().display()
        ))
        .output()
        .expect("run waveform py launch");
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
    assert!(
        combined.contains("Node wave_gen initialized")
            && !combined.contains("Traceback")
            && !combined.contains("process has died"),
        "Python waveform node did not launch cleanly!\n{combined}"
    );
}
