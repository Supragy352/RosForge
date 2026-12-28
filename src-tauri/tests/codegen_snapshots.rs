use insta::assert_snapshot;
use rosforge_lib::codegen::preview_generate;
use rosforge_lib::model::{
    CanvasState, ChannelKind, CustomQos, ItemOrigin, LaunchEntry, LaunchFile, Maintainer,
    NodeOwnership, Package, PackageLang, Param, ParamType, ParamValue, Port, PortKind, Project,
    QosDurability, QosHistory, QosPreset, QosReliability, RosChannel, RosNode, Timer,
    CURRENT_SCHEMA_VERSION, DEFAULT_ROS_DISTRO,
};
use std::collections::BTreeMap;

fn maintainer() -> Maintainer {
    Maintainer {
        name: "RosForge CI".to_string(),
        email: "ci@rosforge.dev".to_string(),
    }
}

fn format_generated_files(project: &Project) -> String {
    let preview = preview_generate(project);
    assert!(
        !preview.has_errors,
        "fixture '{}' must have zero validation errors, got: {:?}",
        project.name, preview.diagnostics
    );

    let mut out = String::new();
    for file in &preview.files {
        out.push_str(&format!("=== {} ===\n", file.rel_path));
        out.push_str(&file.content);
        if !file.content.ends_with('\n') && !file.content.is_empty() {
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

fn base_project(name: &str, packages: Vec<Package>, channels: Vec<RosChannel>) -> Project {
    Project {
        schema_version: CURRENT_SCHEMA_VERSION,
        name: name.to_string(),
        workspace_path: format!("/tmp/rosforge_snap_{name}"),
        ros_distro: DEFAULT_ROS_DISTRO.to_string(),
        packages,
        channels,
        canvas: CanvasState::default(),
        generated_file_hashes: BTreeMap::new(),
        imported_packages: BTreeMap::new(),
    }
}

fn talker_listener_project(lang: PackageLang) -> Project {
    let pkg_name = match lang {
        PackageLang::Python => "talker_listener_py",
        PackageLang::Cpp => "talker_listener_cpp",
    };
    let ch_chatter = RosChannel {
        id: "ch-chatter".into(),
        kind: ChannelKind::Topic,
        name: "/chatter".into(),
        interface_type: "std_msgs/msg/String".into(),
    };
    let talker = RosNode {
        id: "node-talker".into(),
        name: "talker".into(),
        executable: "talker".into(),
        class_name: "TalkerNode".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![Port {
            id: "port-pub-chatter".into(),
            kind: PortKind::Pub,
            channel_id: "ch-chatter".into(),
            qos: QosPreset::Default,
            behavior: None,
            origin: ItemOrigin::Ui,
            code_location: None,
        }],
        params: Vec::new(),
        timers: vec![Timer {
            id: "timer-pub".into(),
            name: "publish_timer".into(),
            period_ms: 500,
            behavior: None,
            origin: ItemOrigin::Ui,
        }],
        source_file: None,
    };
    let listener = RosNode {
        id: "node-listener".into(),
        name: "listener".into(),
        executable: "listener".into(),
        class_name: "ListenerNode".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![Port {
            id: "port-sub-chatter".into(),
            kind: PortKind::Sub,
            channel_id: "ch-chatter".into(),
            qos: QosPreset::Default,
            behavior: None,
            origin: ItemOrigin::Ui,
            code_location: None,
        }],
        params: Vec::new(),
        timers: Vec::new(),
        source_file: None,
    };
    let pkg = Package {
        id: format!("pkg-{pkg_name}"),
        name: pkg_name.into(),
        lang,
        version: "0.1.0".into(),
        description: format!("Snapshot fixture {pkg_name}"),
        maintainer: maintainer(),
        license: "Apache-2.0".into(),
        nodes: vec![talker, listener],
        launch_files: Vec::new(),
        extra_deps: Vec::new(),
    };
    base_project(pkg_name, vec![pkg], vec![ch_chatter])
}

fn service_pair_project(lang: PackageLang) -> Project {
    let suffix = match lang {
        PackageLang::Python => "py",
        PackageLang::Cpp => "cpp",
    };
    let pkg_name = format!("service_pair_{suffix}");
    let ch_srv = RosChannel {
        id: "ch-add-two-ints".into(),
        kind: ChannelKind::Service,
        name: "/add_two_ints".into(),
        interface_type: "example_interfaces/srv/AddTwoInts".into(),
    };
    let server = RosNode {
        id: "node-srv-server".into(),
        name: "adder_server".into(),
        executable: "adder_server".into(),
        class_name: "AdderServer".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![Port {
            id: "port-srv-server".into(),
            kind: PortKind::SrvServer,
            channel_id: "ch-add-two-ints".into(),
            qos: QosPreset::ServicesDefault,
            behavior: None,
            origin: ItemOrigin::Ui,
            code_location: None,
        }],
        params: Vec::new(),
        timers: Vec::new(),
        source_file: None,
    };
    let client = RosNode {
        id: "node-srv-client".into(),
        name: "adder_client".into(),
        executable: "adder_client".into(),
        class_name: "AdderClient".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![Port {
            id: "port-srv-client".into(),
            kind: PortKind::SrvClient,
            channel_id: "ch-add-two-ints".into(),
            qos: QosPreset::ServicesDefault,
            behavior: None,
            origin: ItemOrigin::Ui,
            code_location: None,
        }],
        params: Vec::new(),
        timers: Vec::new(),
        source_file: None,
    };
    let pkg = Package {
        id: format!("pkg-{pkg_name}"),
        name: pkg_name.clone(),
        lang,
        version: "0.1.0".into(),
        description: format!("Service pair fixture ({suffix})"),
        maintainer: maintainer(),
        license: "Apache-2.0".into(),
        nodes: vec![server, client],
        launch_files: Vec::new(),
        extra_deps: Vec::new(),
    };
    base_project(&pkg_name, vec![pkg], vec![ch_srv])
}

fn action_pair_project(lang: PackageLang) -> Project {
    let suffix = match lang {
        PackageLang::Python => "py",
        PackageLang::Cpp => "cpp",
    };
    let pkg_name = format!("action_pair_{suffix}");
    let ch_act = RosChannel {
        id: "ch-fibonacci".into(),
        kind: ChannelKind::Action,
        name: "/fibonacci".into(),
        interface_type: "action_tutorials_interfaces/action/Fibonacci".into(),
    };
    let server = RosNode {
        id: "node-act-server".into(),
        name: "fib_server".into(),
        executable: "fib_server".into(),
        class_name: "FibServer".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![Port {
            id: "port-act-server".into(),
            kind: PortKind::ActionServer,
            channel_id: "ch-fibonacci".into(),
            qos: QosPreset::Default,
            behavior: None,
            origin: ItemOrigin::Ui,
            code_location: None,
        }],
        params: Vec::new(),
        timers: Vec::new(),
        source_file: None,
    };
    let client = RosNode {
        id: "node-act-client".into(),
        name: "fib_client".into(),
        executable: "fib_client".into(),
        class_name: "FibClient".into(),
        namespace: String::new(),
        ownership: NodeOwnership::Generated,
        ports: vec![Port {
            id: "port-act-client".into(),
            kind: PortKind::ActionClient,
            channel_id: "ch-fibonacci".into(),
            qos: QosPreset::Default,
            behavior: None,
            origin: ItemOrigin::Ui,
            code_location: None,
        }],
        params: Vec::new(),
        timers: Vec::new(),
        source_file: None,
    };
    let pkg = Package {
        id: format!("pkg-{pkg_name}"),
        name: pkg_name.clone(),
        lang,
        version: "0.1.0".into(),
        description: format!("Action pair fixture ({suffix})"),
        maintainer: maintainer(),
        license: "Apache-2.0".into(),
        nodes: vec![server, client],
        launch_files: Vec::new(),
        extra_deps: Vec::new(),
    };
    base_project(&pkg_name, vec![pkg], vec![ch_act])
}

fn params_timers_project() -> Project {
    let ch_scan = RosChannel {
        id: "ch-scan".into(),
        kind: ChannelKind::Topic,
        name: "/robot/scan".into(),
        interface_type: "sensor_msgs/msg/LaserScan".into(),
    };

    let sample_params = vec![
        Param {
            id: "p-bool".into(),
            name: "enabled".into(),
            param_type: ParamType::Bool,
            default: ParamValue::Bool(true),
            description: "Enable processing".into(),
            origin: ItemOrigin::Ui,
        },
        Param {
            id: "p-int".into(),
            name: "max_count".into(),
            param_type: ParamType::Int,
            default: ParamValue::Int(42),
            description: "Max iterations".into(),
            origin: ItemOrigin::Ui,
        },
        Param {
            id: "p-double".into(),
            name: "gain".into(),
            param_type: ParamType::Double,
            default: ParamValue::Double(1.5),
            description: "Scale factor".into(),
            origin: ItemOrigin::Ui,
        },
        Param {
            id: "p-str".into(),
            name: "frame_id".into(),
            param_type: ParamType::String,
            default: ParamValue::String("base_link".into()),
            description: "TF frame".into(),
            origin: ItemOrigin::Ui,
        },
        Param {
            id: "p-int-arr".into(),
            name: "bins".into(),
            param_type: ParamType::IntArray,
            default: ParamValue::IntArray(vec![1, 2, 3]),
            description: "Histogram bins".into(),
            origin: ItemOrigin::Ui,
        },
    ];

    let custom_qos = QosPreset::Custom(CustomQos {
        depth: 5,
        reliability: QosReliability::BestEffort,
        durability: QosDurability::TransientLocal,
        history: QosHistory::KeepLast,
    });

    let py_node = RosNode {
        id: "node-py-cfg".into(),
        name: "py_controller".into(),
        executable: "py_controller".into(),
        class_name: "PyController".into(),
        namespace: "/robot".into(),
        ownership: NodeOwnership::Generated,
        ports: vec![Port {
            id: "port-py-scan".into(),
            kind: PortKind::Sub,
            channel_id: "ch-scan".into(),
            qos: QosPreset::SensorData,
            behavior: None,
            origin: ItemOrigin::Ui,
            code_location: None,
        }],
        params: sample_params.clone(),
        timers: vec![
            Timer {
                id: "t-fast".into(),
                name: "control_loop".into(),
                period_ms: 50,
                behavior: None,
                origin: ItemOrigin::Ui,
            },
            Timer {
                id: "t-slow".into(),
                name: "heartbeat".into(),
                period_ms: 1000,
                behavior: None,
                origin: ItemOrigin::Ui,
            },
        ],
        source_file: None,
    };

    let cpp_node = RosNode {
        id: "node-cpp-cfg".into(),
        name: "cpp_driver".into(),
        executable: "cpp_driver".into(),
        class_name: "CppDriver".into(),
        namespace: "/robot".into(),
        ownership: NodeOwnership::Generated,
        ports: vec![Port {
            id: "port-cpp-scan".into(),
            kind: PortKind::Pub,
            channel_id: "ch-scan".into(),
            qos: custom_qos,
            behavior: None,
            origin: ItemOrigin::Ui,
            code_location: None,
        }],
        params: sample_params,
        timers: vec![Timer {
            id: "t-cpp-poll".into(),
            name: "poll_sensor".into(),
            period_ms: 100,
            behavior: None,
            origin: ItemOrigin::Ui,
        }],
        source_file: None,
    };

    let mut overrides = BTreeMap::new();
    overrides.insert("gain".to_string(), ParamValue::Double(2.5));

    let py_pkg = Package {
        id: "pkg-params-py".into(),
        name: "params_timers_py".into(),
        lang: PackageLang::Python,
        version: "0.2.0".into(),
        description: "Python params and timers fixture".into(),
        maintainer: maintainer(),
        license: "MIT".into(),
        nodes: vec![py_node],
        launch_files: vec![LaunchFile {
            id: "lf-py".into(),
            name: "params_timers_py.launch.py".into(),
            entries: vec![LaunchEntry {
                node_id: "node-py-cfg".into(),
                name_override: Some("controller_main".into()),
                namespace: Some("/robot_a".into()),
                remaps: vec![("/robot/scan".into(), "/robot_a/scan".into())],
                param_overrides: overrides.clone(),
            }],
        }],
        extra_deps: Vec::new(),
    };

    let cpp_pkg = Package {
        id: "pkg-params-cpp".into(),
        name: "params_timers_cpp".into(),
        lang: PackageLang::Cpp,
        version: "0.2.0".into(),
        description: "C++ params and timers fixture".into(),
        maintainer: maintainer(),
        license: "MIT".into(),
        nodes: vec![cpp_node],
        launch_files: vec![LaunchFile {
            id: "lf-cpp".into(),
            name: "params_timers_cpp.launch.py".into(),
            entries: vec![LaunchEntry {
                node_id: "node-cpp-cfg".into(),
                name_override: None,
                namespace: Some("/robot_a".into()),
                remaps: vec![("/robot/scan".into(), "/robot_a/scan".into())],
                param_overrides: overrides,
            }],
        }],
        extra_deps: Vec::new(),
    };

    base_project("params_timers", vec![py_pkg, cpp_pkg], vec![ch_scan])
}

#[test]
fn snapshot_talker_listener_py() {
    assert_snapshot!(
        "talker_listener_py",
        format_generated_files(&talker_listener_project(PackageLang::Python))
    );
}

#[test]
fn snapshot_talker_listener_cpp() {
    assert_snapshot!(
        "talker_listener_cpp",
        format_generated_files(&talker_listener_project(PackageLang::Cpp))
    );
}

#[test]
fn snapshot_service_pair_py() {
    assert_snapshot!(
        "service_pair_py",
        format_generated_files(&service_pair_project(PackageLang::Python))
    );
}

#[test]
fn snapshot_service_pair_cpp() {
    assert_snapshot!(
        "service_pair_cpp",
        format_generated_files(&service_pair_project(PackageLang::Cpp))
    );
}

#[test]
fn snapshot_action_pair_py() {
    assert_snapshot!(
        "action_pair_py",
        format_generated_files(&action_pair_project(PackageLang::Python))
    );
}

#[test]
fn snapshot_action_pair_cpp() {
    assert_snapshot!(
        "action_pair_cpp",
        format_generated_files(&action_pair_project(PackageLang::Cpp))
    );
}

#[test]
fn snapshot_params_timers() {
    assert_snapshot!(
        "params_timers",
        format_generated_files(&params_timers_project())
    );
}
