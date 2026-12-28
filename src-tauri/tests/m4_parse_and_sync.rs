use rosforge_lib::codegen::{apply_generate, apply_generate_with_sync, preview_generate};
use rosforge_lib::model::{
    Behavior, CanvasState, ChannelKind, CustomQos, DiagnosticSeverity, ItemOrigin, LogLevel,
    Maintainer, NodeOwnership, Package, PackageLang, Param, ParamType, ParamValue, Port, PortKind,
    Project, QosDurability, QosHistory, QosPreset, QosReliability, RosChannel, RosNode, Timer,
    CURRENT_SCHEMA_VERSION, DEFAULT_ROS_DISTRO,
};
use rosforge_lib::parse::{cpp::parse_cpp_source, parse_source_for_lang, python::parse_python_source};
use rosforge_lib::project::build_talker_listener_example;
use rosforge_lib::sync::{
    add_handwritten_node, convert_node_to_handwritten, list_package_source_candidates,
    node_workspace_rel_source, sync_project_from_disk, AddHandwrittenNodeRequest,
    ConvertHandwrittenRequest, SyncManager,
};
use rosforge_lib::validate::{has_errors, validate_project};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

// ============================================================================
// 1. Parser Fixture Tests (F4.2, F4.3, F4.4 & SPEC §6.3)
// ============================================================================

#[test]
fn parses_python_tutorial_and_non_literal_fixtures() {
    let fixture_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/tutorial_minimal_py/minimal_nodes.py");
    let source = fs::read_to_string(&fixture_path).expect("read python tutorial fixture");
    let parsed = parse_python_source(&source, "src/py_pkg/py_pkg/minimal_nodes.py");

    assert_eq!(parsed.nodes.len(), 2);

    // Node 1: MinimalTutorialNode
    let tutorial = &parsed.nodes[0];
    assert_eq!(tutorial.class_name, "MinimalTutorialNode");
    assert_eq!(tutorial.node_name.as_deref(), Some("minimal_tutorial"));
    assert_eq!(tutorial.namespace.as_deref(), Some("/robot1"));

    assert_eq!(tutorial.params.len(), 5);
    assert_eq!(tutorial.params[0].name, "my_parameter");
    assert_eq!(
        tutorial.params[0].default,
        ParamValue::String("world".to_string())
    );
    assert_eq!(tutorial.params[1].default, ParamValue::Int(25));
    assert_eq!(tutorial.params[2].default, ParamValue::Double(-1.25));
    assert_eq!(tutorial.params[3].default, ParamValue::Bool(true));
    assert_eq!(
        tutorial.params[4].default,
        ParamValue::DoubleArray(vec![0.5, 1.5, 2.5])
    );

    assert_eq!(tutorial.ports.len(), 7);
    assert_eq!(tutorial.ports[0].kind, PortKind::Pub);
    assert_eq!(tutorial.ports[0].channel_name, "/topic");
    assert_eq!(tutorial.ports[0].interface_type, "std_msgs/msg/String");
    assert_eq!(tutorial.ports[0].qos, QosPreset::Default);

    assert_eq!(tutorial.ports[1].kind, PortKind::Sub);
    assert_eq!(tutorial.ports[1].channel_name, "/cmd_vel");
    assert_eq!(tutorial.ports[1].interface_type, "geometry_msgs/msg/Twist");
    assert_eq!(tutorial.ports[1].qos, QosPreset::SensorData);

    assert_eq!(tutorial.ports[2].kind, PortKind::Pub);
    assert_eq!(tutorial.ports[2].channel_name, "/status");
    assert_eq!(
        tutorial.ports[2].qos,
        QosPreset::Custom(CustomQos {
            depth: 5,
            reliability: QosReliability::BestEffort,
            durability: QosDurability::TransientLocal,
            history: QosHistory::KeepLast,
        })
    );

    assert_eq!(tutorial.ports[3].kind, PortKind::SrvServer);
    assert_eq!(tutorial.ports[3].channel_name, "/add_two_ints");
    assert_eq!(
        tutorial.ports[3].interface_type,
        "example_interfaces/srv/AddTwoInts"
    );
    assert_eq!(tutorial.ports[3].qos, QosPreset::ServicesDefault);

    assert_eq!(tutorial.ports[4].kind, PortKind::SrvClient);
    assert_eq!(tutorial.ports[4].channel_name, "/remote_add");

    assert_eq!(tutorial.ports[5].kind, PortKind::ActionServer);
    assert_eq!(tutorial.ports[5].channel_name, "/fibonacci");
    assert_eq!(
        tutorial.ports[5].interface_type,
        "action_tutorials_interfaces/action/Fibonacci"
    );

    assert_eq!(tutorial.ports[6].kind, PortKind::ActionClient);
    assert_eq!(tutorial.ports[6].channel_name, "/fib_goal");

    assert_eq!(tutorial.timers.len(), 1);
    assert_eq!(tutorial.timers[0].name, "timer");
    assert_eq!(tutorial.timers[0].period_ms, 50);

    // Node 2: DynamicNamesNode (F4.4 non-literal names -> `?` + warning + codeLocation)
    let dyn_node = &parsed.nodes[1];
    assert_eq!(dyn_node.class_name, "DynamicNamesNode");
    assert_eq!(dyn_node.node_name.as_deref(), Some("?"));
    assert_eq!(dyn_node.params.len(), 1);
    assert_eq!(dyn_node.params[0].name, "?");
    assert!(dyn_node.params[0].is_non_literal_name);

    assert_eq!(dyn_node.ports.len(), 3);
    for pt in &dyn_node.ports {
        assert_eq!(pt.channel_name, "?");
        assert!(pt.is_non_literal_name);
        assert_eq!(pt.code_location.file, "src/py_pkg/py_pkg/minimal_nodes.py");
        assert!(pt.code_location.line >= 65);
    }

    let non_lit_warnings: Vec<_> = parsed
        .diagnostics
        .iter()
        .filter(|d| d.severity == DiagnosticSeverity::Warning && d.message.contains("surfaced as '?'"))
        .collect();
    // 1 non-literal node name + 1 non-literal param + 3 non-literal ports = 5 warnings
    assert_eq!(non_lit_warnings.len(), 5);
}

#[test]
fn parses_cpp_tutorial_out_of_line_and_non_literal_fixtures() {
    let fixture_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/tutorial_minimal_cpp/minimal_nodes.cpp");
    let source = fs::read_to_string(&fixture_path).expect("read cpp tutorial fixture");
    let parsed = parse_cpp_source(&source, "src/cpp_pkg/src/minimal_nodes.cpp");

    assert_eq!(parsed.nodes.len(), 2);

    // Node 1: MinimalCppTutorial
    let tutorial = &parsed.nodes[0];
    assert_eq!(tutorial.class_name, "MinimalCppTutorial");
    assert_eq!(tutorial.node_name.as_deref(), Some("minimal_cpp_tutorial"));
    assert_eq!(tutorial.namespace.as_deref(), Some("/ugv"));

    assert_eq!(tutorial.params.len(), 5);
    assert_eq!(
        tutorial.params[0].default,
        ParamValue::String("odom".to_string())
    );
    assert_eq!(tutorial.params[1].default, ParamValue::Int(16));
    assert_eq!(tutorial.params[2].default, ParamValue::Double(2.75));
    assert_eq!(tutorial.params[3].default, ParamValue::Bool(false));
    assert_eq!(
        tutorial.params[4].default,
        ParamValue::IntArray(vec![10, 20, 30])
    );

    assert_eq!(tutorial.ports.len(), 7);
    assert_eq!(tutorial.ports[0].kind, PortKind::Pub);
    assert_eq!(tutorial.ports[0].channel_name, "/topic");
    assert_eq!(tutorial.ports[0].interface_type, "std_msgs/msg/String");

    assert_eq!(tutorial.ports[1].kind, PortKind::Sub);
    assert_eq!(tutorial.ports[1].channel_name, "/cmd_vel");
    assert_eq!(tutorial.ports[1].interface_type, "geometry_msgs/msg/Twist");
    assert_eq!(tutorial.ports[1].qos, QosPreset::SensorData);

    assert_eq!(tutorial.ports[2].kind, PortKind::Pub);
    assert_eq!(tutorial.ports[2].channel_name, "/latched_state");
    assert_eq!(
        tutorial.ports[2].qos,
        QosPreset::Custom(CustomQos {
            depth: 4,
            reliability: QosReliability::BestEffort,
            durability: QosDurability::TransientLocal,
            history: QosHistory::KeepLast,
        })
    );

    assert_eq!(tutorial.ports[3].kind, PortKind::SrvServer);
    assert_eq!(tutorial.ports[3].channel_name, "/add_two_ints");
    assert_eq!(tutorial.ports[4].kind, PortKind::SrvClient);
    assert_eq!(tutorial.ports[4].channel_name, "/upstream_adder");
    assert_eq!(tutorial.ports[5].kind, PortKind::ActionServer);
    assert_eq!(tutorial.ports[5].channel_name, "/fibonacci");
    assert_eq!(tutorial.ports[6].kind, PortKind::ActionClient);
    assert_eq!(tutorial.ports[6].channel_name, "/fib_remote");

    assert_eq!(tutorial.timers.len(), 2);
    assert_eq!(tutorial.timers[0].name, "control_tick");
    assert_eq!(tutorial.timers[0].period_ms, 500);
    assert_eq!(tutorial.timers[1].name, "slow_timer");
    assert_eq!(tutorial.timers[1].period_ms, 2000);

    // Node 2: OutOfLineCppNode (out-of-line constructor + non-literal publisher topic)
    let out_of_line = &parsed.nodes[1];
    assert_eq!(out_of_line.class_name, "OutOfLineCppNode");
    assert_eq!(out_of_line.node_name.as_deref(), Some("out_of_line_node"));
    assert_eq!(out_of_line.ports.len(), 2);
    assert_eq!(out_of_line.ports[0].kind, PortKind::Pub);
    assert_eq!(out_of_line.ports[0].channel_name, "?");
    assert!(out_of_line.ports[0].is_non_literal_name);
    assert_eq!(out_of_line.ports[1].kind, PortKind::Sub);
    assert_eq!(out_of_line.ports[1].channel_name, "/diagnostics_in");
    assert_eq!(out_of_line.ports[1].qos, QosPreset::SystemDefault);
}

// ============================================================================
// 2. CI-Gating Generate -> Parse Structural Roundtrip Test (F4.9 & SPEC §6.4)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct StructuralPort {
    kind_rank: u8,
    channel_name: String,
    interface_type: String,
    qos_repr: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct StructuralParam {
    name: String,
    type_repr: String,
    default_repr: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct StructuralTimer {
    name: String,
    period_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct StructuralNode {
    name: String,
    class_name: String,
    ports: Vec<StructuralPort>,
    params: Vec<StructuralParam>,
    timers: Vec<StructuralTimer>,
}

fn port_kind_rank(k: PortKind) -> u8 {
    match k {
        PortKind::Pub => 0,
        PortKind::Sub => 1,
        PortKind::SrvServer => 2,
        PortKind::SrvClient => 3,
        PortKind::ActionServer => 4,
        PortKind::ActionClient => 5,
    }
}

fn canonicalize_param_value(v: &ParamValue) -> String {
    match v {
        ParamValue::Bool(b) => format!("bool:{b}"),
        ParamValue::Int(i) => format!("int:{i}"),
        ParamValue::Double(d) => format!("double:{d:.6}"),
        ParamValue::String(s) => format!("str:{s}"),
        ParamValue::BoolArray(a) => format!("bool[]:{a:?}"),
        ParamValue::IntArray(a) => format!("int[]:{a:?}"),
        ParamValue::DoubleArray(a) => {
            let items: Vec<String> = a.iter().map(|d| format!("{d:.6}")).collect();
            format!("double[]:[{}]", items.join(","))
        }
        ParamValue::StringArray(a) => format!("str[]:{a:?}"),
    }
}

fn structural_nodes_from_model(project: &Project) -> Vec<(String, StructuralNode)> {
    let ch_map: HashMap<&str, &RosChannel> = project
        .channels
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();

    let mut out = Vec::new();
    for pkg in &project.packages {
        for node in &pkg.nodes {
            let mut ports: Vec<StructuralPort> = node
                .ports
                .iter()
                .map(|pt| {
                    let ch = ch_map.get(pt.channel_id.as_str()).expect("valid channel");
                    StructuralPort {
                        kind_rank: port_kind_rank(pt.kind),
                        channel_name: ch.name.clone(),
                        interface_type: ch.interface_type.clone(),
                        qos_repr: format!("{:?}", pt.qos),
                    }
                })
                .collect();
            ports.sort();

            let mut params: Vec<StructuralParam> = node
                .params
                .iter()
                .map(|pr| StructuralParam {
                    name: pr.name.clone(),
                    type_repr: format!("{:?}", pr.param_type),
                    default_repr: canonicalize_param_value(&pr.default),
                })
                .collect();
            params.sort();

            let mut timers: Vec<StructuralTimer> = node
                .timers
                .iter()
                .map(|tm| StructuralTimer {
                    name: tm.name.clone(),
                    period_ms: tm.period_ms,
                })
                .collect();
            timers.sort();

            out.push((
                pkg.name.clone(),
                StructuralNode {
                    name: node.name.clone(),
                    class_name: node.class_name.clone(),
                    ports,
                    params,
                    timers,
                },
            ));
        }
    }
    out.sort();
    out
}

fn structural_nodes_from_generated_code(project: &Project) -> Vec<(String, StructuralNode)> {
    let preview = preview_generate(project);
    assert!(
        !preview.has_errors,
        "fixture '{}' failed validation: {:?}",
        project.name, preview.diagnostics
    );

    let pkg_by_id: HashMap<&str, &Package> = project
        .packages
        .iter()
        .map(|p| (p.id.as_str(), p))
        .collect();

    let mut out = Vec::new();
    for file in &preview.files {
        if file.node_id.is_none() {
            continue;
        }
        let pkg = pkg_by_id
            .get(file.package_id.as_str())
            .expect("package exists");
        let parsed = parse_source_for_lang(pkg.lang, &file.content, &file.rel_path);
        assert!(
            parsed.diagnostics.is_empty(),
            "generated file '{}' produced parser diagnostics: {:?}",
            file.rel_path,
            parsed.diagnostics
        );
        assert_eq!(
            parsed.nodes.len(),
            1,
            "expected exactly 1 node class in '{}'",
            file.rel_path
        );
        let pn = &parsed.nodes[0];

        let mut ports: Vec<StructuralPort> = pn
            .ports
            .iter()
            .map(|pt| StructuralPort {
                kind_rank: port_kind_rank(pt.kind),
                channel_name: pt.channel_name.clone(),
                interface_type: pt.interface_type.clone(),
                qos_repr: format!("{:?}", pt.qos),
            })
            .collect();
        ports.sort();

        let mut params: Vec<StructuralParam> = pn
            .params
            .iter()
            .map(|pr| StructuralParam {
                name: pr.name.clone(),
                type_repr: format!("{:?}", pr.param_type),
                default_repr: canonicalize_param_value(&pr.default),
            })
            .collect();
        params.sort();

        let mut timers: Vec<StructuralTimer> = pn
            .timers
            .iter()
            .map(|tm| StructuralTimer {
                name: tm.name.clone(),
                period_ms: tm.period_ms,
            })
            .collect();
        timers.sort();

        out.push((
            pkg.name.clone(),
            StructuralNode {
                name: pn.node_name.clone().unwrap_or_default(),
                class_name: pn.class_name.clone(),
                ports,
                params,
                timers,
            },
        ));
    }
    out.sort();
    out
}

fn maintainer() -> Maintainer {
    Maintainer {
        name: "RosForge CI".to_string(),
        email: "ci@rosforge.dev".to_string(),
    }
}

fn build_roundtrip_fixtures() -> Vec<Project> {
    let mut fixtures = Vec::new();

    // 1. M1 Acceptance Talker/Listener (Python + C++ mixed pub/sub/srv/action/param/timer)
    fixtures.push(build_talker_listener_example(
        "/tmp/rt_example",
        "RosForge CI",
        "ci@rosforge.dev",
    ));

    // 2. Service Pair (Python + C++) & Action Pair (Python + C++)
    for (lang, suffix) in [(PackageLang::Python, "py"), (PackageLang::Cpp, "cpp")] {
        let srv_pkg = Package {
            id: format!("pkg-srv-{suffix}"),
            name: format!("service_pair_{suffix}"),
            lang,
            version: "0.1.0".into(),
            description: "Service roundtrip".into(),
            maintainer: maintainer(),
            license: "Apache-2.0".into(),
            nodes: vec![
                RosNode {
                    id: "srv-s".into(),
                    name: "adder_server".into(),
                    executable: "adder_server".into(),
                    class_name: "AdderServer".into(),
                    namespace: String::new(),
                    ownership: NodeOwnership::Generated,
                    ports: vec![Port {
                        id: "p1".into(),
                        kind: PortKind::SrvServer,
                        channel_id: "ch-srv".into(),
                        qos: QosPreset::ServicesDefault,
                        behavior: Some(Behavior::EchoService {
                            fields: BTreeMap::new(),
                        }),
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    }],
                    params: Vec::new(),
                    timers: Vec::new(),
                    source_file: None,
                },
                RosNode {
                    id: "srv-c".into(),
                    name: "adder_client".into(),
                    executable: "adder_client".into(),
                    class_name: "AdderClient".into(),
                    namespace: String::new(),
                    ownership: NodeOwnership::Generated,
                    ports: vec![Port {
                        id: "p2".into(),
                        kind: PortKind::SrvClient,
                        channel_id: "ch-srv".into(),
                        qos: QosPreset::ServicesDefault,
                        behavior: None,
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    }],
                    params: Vec::new(),
                    timers: Vec::new(),
                    source_file: None,
                },
            ],
            launch_files: Vec::new(),
            extra_deps: Vec::new(),
        };
        fixtures.push(Project {
            schema_version: CURRENT_SCHEMA_VERSION,
            name: format!("rt_srv_{suffix}"),
            workspace_path: format!("/tmp/rt_srv_{suffix}"),
            ros_distro: DEFAULT_ROS_DISTRO.into(),
            packages: vec![srv_pkg],
            channels: vec![RosChannel {
                id: "ch-srv".into(),
                kind: ChannelKind::Service,
                name: "/add_two_ints".into(),
                interface_type: "example_interfaces/srv/AddTwoInts".into(),
            }],
            canvas: CanvasState::default(),
            generated_file_hashes: BTreeMap::new(),
            imported_packages: BTreeMap::new(),
        });

        let act_pkg = Package {
            id: format!("pkg-act-{suffix}"),
            name: format!("action_pair_{suffix}"),
            lang,
            version: "0.1.0".into(),
            description: "Action roundtrip".into(),
            maintainer: maintainer(),
            license: "Apache-2.0".into(),
            nodes: vec![
                RosNode {
                    id: "act-s".into(),
                    name: "fib_server".into(),
                    executable: "fib_server".into(),
                    class_name: "FibServer".into(),
                    namespace: String::new(),
                    ownership: NodeOwnership::Generated,
                    ports: vec![Port {
                        id: "pa1".into(),
                        kind: PortKind::ActionServer,
                        channel_id: "ch-act".into(),
                        qos: QosPreset::Default,
                        behavior: Some(Behavior::FakeAction {
                            steps: 3,
                            step_delay_ms: 50,
                        }),
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    }],
                    params: Vec::new(),
                    timers: Vec::new(),
                    source_file: None,
                },
                RosNode {
                    id: "act-c".into(),
                    name: "fib_client".into(),
                    executable: "fib_client".into(),
                    class_name: "FibClient".into(),
                    namespace: String::new(),
                    ownership: NodeOwnership::Generated,
                    ports: vec![Port {
                        id: "pa2".into(),
                        kind: PortKind::ActionClient,
                        channel_id: "ch-act".into(),
                        qos: QosPreset::Default,
                        behavior: None,
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    }],
                    params: Vec::new(),
                    timers: Vec::new(),
                    source_file: None,
                },
            ],
            launch_files: Vec::new(),
            extra_deps: Vec::new(),
        };
        fixtures.push(Project {
            schema_version: CURRENT_SCHEMA_VERSION,
            name: format!("rt_act_{suffix}"),
            workspace_path: format!("/tmp/rt_act_{suffix}"),
            ros_distro: DEFAULT_ROS_DISTRO.into(),
            packages: vec![act_pkg],
            channels: vec![RosChannel {
                id: "ch-act".into(),
                kind: ChannelKind::Action,
                name: "/fibonacci".into(),
                interface_type: "action_tutorials_interfaces/action/Fibonacci".into(),
            }],
            canvas: CanvasState::default(),
            generated_file_hashes: BTreeMap::new(),
            imported_packages: BTreeMap::new(),
        });
    }

    // 3. Params + Timers + Custom QoS + SensorData QoS + M3 Behaviors (Python + C++)
    let all_params = vec![
        Param {
            id: "p1".into(),
            name: "enabled".into(),
            param_type: ParamType::Bool,
            default: ParamValue::Bool(true),
            description: String::new(),
            origin: ItemOrigin::Ui,
        },
        Param {
            id: "p2".into(),
            name: "max_count".into(),
            param_type: ParamType::Int,
            default: ParamValue::Int(-42),
            description: String::new(),
            origin: ItemOrigin::Ui,
        },
        Param {
            id: "p3".into(),
            name: "gain".into(),
            param_type: ParamType::Double,
            default: ParamValue::Double(1.5),
            description: String::new(),
            origin: ItemOrigin::Ui,
        },
        Param {
            id: "p4".into(),
            name: "frame_id".into(),
            param_type: ParamType::String,
            default: ParamValue::String("base_link".into()),
            description: String::new(),
            origin: ItemOrigin::Ui,
        },
        Param {
            id: "p5".into(),
            name: "flags".into(),
            param_type: ParamType::BoolArray,
            default: ParamValue::BoolArray(vec![true, false]),
            description: String::new(),
            origin: ItemOrigin::Ui,
        },
        Param {
            id: "p6".into(),
            name: "bins".into(),
            param_type: ParamType::IntArray,
            default: ParamValue::IntArray(vec![1, 2, 3]),
            description: String::new(),
            origin: ItemOrigin::Ui,
        },
        Param {
            id: "p7".into(),
            name: "scales".into(),
            param_type: ParamType::DoubleArray,
            default: ParamValue::DoubleArray(vec![0.25, 2.0]),
            description: String::new(),
            origin: ItemOrigin::Ui,
        },
        Param {
            id: "p8".into(),
            name: "labels".into(),
            param_type: ParamType::StringArray,
            default: ParamValue::StringArray(vec!["front".into(), "rear".into()]),
            description: String::new(),
            origin: ItemOrigin::Ui,
        },
    ];

    let custom_qos = QosPreset::Custom(CustomQos {
        depth: 5,
        reliability: QosReliability::BestEffort,
        durability: QosDurability::TransientLocal,
        history: QosHistory::KeepLast,
    });

    let py_cfg_pkg = Package {
        id: "pkg-cfg-py".into(),
        name: "params_timers_py".into(),
        lang: PackageLang::Python,
        version: "0.2.0".into(),
        description: "Py params timers".into(),
        maintainer: maintainer(),
        license: "MIT".into(),
        nodes: vec![RosNode {
            id: "n-py-cfg".into(),
            name: "py_controller".into(),
            executable: "py_controller".into(),
            class_name: "PyController".into(),
            namespace: "/robot".into(),
            ownership: NodeOwnership::Generated,
            ports: vec![
                Port {
                    id: "pt-py-sub".into(),
                    kind: PortKind::Sub,
                    channel_id: "ch-scan".into(),
                    qos: QosPreset::SensorData,
                    behavior: Some(Behavior::LogMessage {
                        level: LogLevel::Info,
                        fields: Vec::new(),
                    }),
                    origin: ItemOrigin::Ui,
                    code_location: None,
                },
                Port {
                    id: "pt-py-pub".into(),
                    kind: PortKind::Pub,
                    channel_id: "ch-scan".into(),
                    qos: custom_qos.clone(),
                    behavior: None,
                    origin: ItemOrigin::Ui,
                    code_location: None,
                },
            ],
            params: all_params.clone(),
            timers: vec![
                Timer {
                    id: "tm-1".into(),
                    name: "control_loop".into(),
                    period_ms: 50,
                    behavior: None,
                    origin: ItemOrigin::Ui,
                },
                Timer {
                    id: "tm-2".into(),
                    name: "heartbeat".into(),
                    period_ms: 1000,
                    behavior: None,
                    origin: ItemOrigin::Ui,
                },
            ],
            source_file: None,
        }],
        launch_files: Vec::new(),
        extra_deps: Vec::new(),
    };

    let cpp_cfg_pkg = Package {
        id: "pkg-cfg-cpp".into(),
        name: "params_timers_cpp".into(),
        lang: PackageLang::Cpp,
        version: "0.2.0".into(),
        description: "Cpp params timers".into(),
        maintainer: maintainer(),
        license: "MIT".into(),
        nodes: vec![RosNode {
            id: "n-cpp-cfg".into(),
            name: "cpp_driver".into(),
            executable: "cpp_driver".into(),
            class_name: "CppDriver".into(),
            namespace: "/robot".into(),
            ownership: NodeOwnership::Generated,
            ports: vec![
                Port {
                    id: "pt-cpp-pub".into(),
                    kind: PortKind::Pub,
                    channel_id: "ch-scan".into(),
                    qos: custom_qos,
                    behavior: None,
                    origin: ItemOrigin::Ui,
                    code_location: None,
                },
                Port {
                    id: "pt-cpp-sub".into(),
                    kind: PortKind::Sub,
                    channel_id: "ch-scan".into(),
                    qos: QosPreset::SystemDefault,
                    behavior: Some(Behavior::LogMessage {
                        level: LogLevel::Debug,
                        fields: Vec::new(),
                    }),
                    origin: ItemOrigin::Ui,
                    code_location: None,
                },
            ],
            params: all_params,
            timers: vec![Timer {
                id: "tm-cpp".into(),
                name: "poll_sensor".into(),
                period_ms: 100,
                behavior: None,
                origin: ItemOrigin::Ui,
            }],
            source_file: None,
        }],
        launch_files: Vec::new(),
        extra_deps: Vec::new(),
    };

    fixtures.push(Project {
        schema_version: CURRENT_SCHEMA_VERSION,
        name: "rt_params_timers".into(),
        workspace_path: "/tmp/rt_params_timers".into(),
        ros_distro: DEFAULT_ROS_DISTRO.into(),
        packages: vec![py_cfg_pkg, cpp_cfg_pkg],
        channels: vec![RosChannel {
            id: "ch-scan".into(),
            kind: ChannelKind::Topic,
            name: "/robot/scan".into(),
            interface_type: "sensor_msgs/msg/LaserScan".into(),
        }],
        canvas: CanvasState::default(),
        generated_file_hashes: BTreeMap::new(),
        imported_packages: BTreeMap::new(),
    });

    fixtures
}

#[test]
fn roundtrip_generate_then_parse_preserves_structural_equality() {
    for fixture in build_roundtrip_fixtures() {
        let expected = structural_nodes_from_model(&fixture);
        let actual = structural_nodes_from_generated_code(&fixture);
        assert_eq!(
            actual, expected,
            "F4.9 generate -> parse roundtrip mismatch on fixture '{}'",
            fixture.name
        );
    }
}

// ============================================================================
// 3. Two-Way Merge Rules, Convert/Add Handwritten & File Watcher (F4.1, F4.5–F4.7)
// ============================================================================

#[test]
fn two_way_merge_rules_generated_user_regions_vs_handwritten_and_non_literal_warnings() {
    let dir = TempDir::new().expect("temp workspace");
    let ws = dir.path().display().to_string();
    let initial = build_talker_listener_example(&ws, "Dev", "dev@rosforge.local");
    let applied = apply_generate(&initial, &BTreeMap::new()).expect("initial generate");

    let talker_rel = node_workspace_rel_source(
        &applied.project.packages[0],
        &applied.project.packages[0].nodes[0],
    );
    let talker_full = dir.path().join(&talker_rel);
    let orig_py = fs::read_to_string(&talker_full).expect("read talker.py");
    let talker_id = applied.project.packages[0].nodes[0].id.clone();

    // Inject new publisher, non-literal subscriber, param, and timer INSIDE `# >>> rosforge:user <id>:init`
    let init_marker = format!("# >>> rosforge:user {talker_id}:init");
    let injected_code = format!(
        "{init_marker}\n        self.declare_parameter('extra_rate', 12.5)\n        self.debug_pub = self.create_publisher(String, '/debug_out', 10)\n        dyn_name = '/runtime_topic'\n        self.dyn_sub = self.create_subscription(String, dyn_name, lambda m: None, 10)\n        self.timer_watchdog = self.create_timer(0.25, lambda: None)"
    );
    let edited_py = orig_py.replace(&init_marker, &injected_code);
    fs::write(&talker_full, &edited_py).expect("write user-region edit");

    let synced = sync_project_from_disk(&applied.project).expect("sync workspace");
    assert!(synced.synced_files.contains(&talker_rel));
    // `/debug_out` and `?` auto-created
    assert_eq!(synced.created_channels, 2);

    let talker = &synced.project.packages[0].nodes[0];
    // Original 3 UI ports remain `ItemOrigin::Ui` (with `code_location` populated) + 2 new `ItemOrigin::Code` ports
    let ui_ports: Vec<_> = talker
        .ports
        .iter()
        .filter(|p| p.origin == ItemOrigin::Ui)
        .collect();
    let code_ports: Vec<_> = talker
        .ports
        .iter()
        .filter(|p| p.origin == ItemOrigin::Code)
        .collect();
    assert_eq!(ui_ports.len(), 3);
    assert!(ui_ports.iter().all(|p| p.code_location.is_some()));
    assert_eq!(code_ports.len(), 2);
    assert!(code_ports.iter().all(|p| p.code_location.is_some()));

    assert!(talker
        .params
        .iter()
        .any(|p| p.name == "extra_rate" && p.origin == ItemOrigin::Code));
    assert!(talker
        .timers
        .iter()
        .any(|t| t.name == "watchdog" && t.period_ms == 250 && t.origin == ItemOrigin::Code));

    // Validate project: `?` channel produces Warning (with file + line), ZERO blocking Errors!
    let diags = validate_project(&synced.project);
    assert!(
        !has_errors(&diags),
        "non-literal '?' channel must not block generation with Error: {diags:?}"
    );
    assert!(diags.iter().any(|d| {
        d.severity == DiagnosticSeverity::Warning
            && d.message.contains("'?'")
            && d.file.as_deref() == Some(talker_rel.as_str())
            && d.line.is_some()
    }));

    // Removing the user-region code removes the `origin: Code` items while preserving `origin: Ui` items
    fs::write(&talker_full, &orig_py).expect("restore original generated file");
    let resynced = sync_project_from_disk(&synced.project).expect("resync after removal");
    let talker_after = &resynced.project.packages[0].nodes[0];
    assert_eq!(talker_after.ports.len(), 3);
    assert!(talker_after.ports.iter().all(|p| p.origin == ItemOrigin::Ui));
    assert_eq!(talker_after.params.len(), 1);
    assert_eq!(talker_after.timers.len(), 1);
}

#[test]
fn convert_to_handwritten_strips_markers_and_add_handwritten_node_registers_build_targets() {
    let dir = TempDir::new().expect("temp workspace");
    let ws = dir.path().display().to_string();
    let initial = build_talker_listener_example(&ws, "Dev", "dev@rosforge.local");
    let applied = apply_generate(&initial, &BTreeMap::new()).expect("initial generate");

    let py_pkg_id = applied.project.packages[0].id.clone();
    let talker_id = applied.project.packages[0].nodes[0].id.clone();
    let cpp_pkg_id = applied.project.packages[1].id.clone();

    // 1. F4.6: Convert generated Python `talker` node to handwritten and strip region markers
    let converted = convert_node_to_handwritten(
        ConvertHandwrittenRequest {
            project: applied.project.clone(),
            package_id: py_pkg_id.clone(),
            node_id: talker_id.clone(),
            remove_region_markers: true,
        },
        None,
    )
    .expect("convert talker to handwritten");

    let hw_talker = &converted.packages[0].nodes[0];
    assert_eq!(hw_talker.ownership, NodeOwnership::Handwritten);
    assert_eq!(hw_talker.source_file.as_deref(), Some("py_pubsub/talker.py"));
    assert!(hw_talker.ports.iter().all(|p| p.origin == ItemOrigin::Code));

    let talker_disk = fs::read_to_string(dir.path().join("src/py_pubsub/py_pubsub/talker.py"))
        .expect("read stripped talker.py");
    assert!(!talker_disk.contains("rosforge:user"));

    // 2. F4.7: Drop new handwritten `.py` and `.cpp` files into the packages, discover candidates, and register them
    let custom_py_path = dir.path().join("src/py_pubsub/py_pubsub/monitor_node.py");
    fs::write(
        &custom_py_path,
        r#"import rclpy
from rclpy.node import Node
from std_msgs.msg import String

class MonitorNode(Node):
    def __init__(self):
        super().__init__('health_monitor')
        self.declare_parameter('interval_label', 'fast')
        self.pub = self.create_publisher(String, '/system_health', 10)
        self.timer_check = self.create_timer(0.5, self.on_tick)

    def on_tick(self):
        pass

def main(args=None):
    rclpy.init(args=args)
    node = MonitorNode()
    rclpy.spin_once(node, timeout_sec=0.01)
    node.destroy_node()
    rclpy.try_shutdown()
"#,
    )
    .expect("write monitor_node.py");

    let py_candidates =
        list_package_source_candidates(&converted, &py_pkg_id).expect("list py candidates");
    assert_eq!(py_candidates.files, vec!["py_pubsub/monitor_node.py"]);

    let with_py_hw = add_handwritten_node(
        AddHandwrittenNodeRequest {
            project: converted,
            package_id: py_pkg_id.clone(),
            source_path: "py_pubsub/monitor_node.py".to_string(),
        },
        None,
    )
    .expect("add python handwritten node");

    let added_py = with_py_hw.packages[0]
        .nodes
        .iter()
        .find(|n| n.name == "health_monitor")
        .expect("health_monitor registered");
    assert_eq!(added_py.ownership, NodeOwnership::Handwritten);
    assert_eq!(added_py.executable, "monitor_node");
    assert_eq!(added_py.ports.len(), 1);
    assert_eq!(added_py.params.len(), 1);
    assert_eq!(added_py.timers.len(), 1);

    let setup_py =
        fs::read_to_string(dir.path().join("src/py_pubsub/setup.py")).expect("read setup.py");
    assert!(setup_py.contains("'monitor_node = py_pubsub.monitor_node:main'"));

    // C++ handwritten node registration in CMakeLists.txt
    let custom_cpp_path = dir.path().join("src/cpp_pubsub/src/watchdog.cpp");
    fs::write(
        &custom_cpp_path,
        r#"#include <chrono>
#include <memory>
#include "rclcpp/rclcpp.hpp"
#include "std_msgs/msg/string.hpp"

class WatchdogNode : public rclcpp::Node {
public:
  WatchdogNode() : Node("watchdog_cpp") {
    sub_ = this->create_subscription<std_msgs::msg::String>(
      "/system_health",
      rclcpp::QoS(10),
      [](const std_msgs::msg::String::SharedPtr) {});
  }
private:
  rclcpp::Subscription<std_msgs::msg::String>::SharedPtr sub_;
};

int main(int argc, char ** argv) {
  rclcpp::init(argc, argv);
  rclcpp::shutdown();
  return 0;
}
"#,
    )
    .expect("write watchdog.cpp");

    let cpp_candidates =
        list_package_source_candidates(&with_py_hw, &cpp_pkg_id).expect("list cpp candidates");
    assert_eq!(cpp_candidates.files, vec!["src/watchdog.cpp"]);

    let with_both_hw = add_handwritten_node(
        AddHandwrittenNodeRequest {
            project: with_py_hw,
            package_id: cpp_pkg_id,
            source_path: "src/watchdog.cpp".to_string(),
        },
        None,
    )
    .expect("add cpp handwritten node");

    let cmakelists = fs::read_to_string(dir.path().join("src/cpp_pubsub/CMakeLists.txt"))
        .expect("read CMakeLists.txt");
    assert!(cmakelists.contains("add_executable(watchdog src/watchdog.cpp)"));

    // Re-running apply_generate preserves handwritten files untouched while keeping build files valid
    fs::write(
        &custom_py_path,
        format!(
            "# HANDWRITTEN HEADER PRESERVED\n{}",
            fs::read_to_string(&custom_py_path).unwrap()
        ),
    )
    .unwrap();
    let regen = apply_generate(&with_both_hw, &BTreeMap::new()).expect("regenerate with handwritten");
    assert!(!regen
        .written_files
        .contains(&"src/py_pubsub/py_pubsub/monitor_node.py".to_string()));
    assert!(fs::read_to_string(&custom_py_path)
        .unwrap()
        .starts_with("# HANDWRITTEN HEADER PRESERVED"));
}

#[test]
fn file_watcher_debounces_burst_edits_and_ignores_rosforge_self_writes() {
    let dir = TempDir::new().expect("temp workspace");
    let ws_str = dir.path().display().to_string();
    let initial = build_talker_listener_example(&ws_str, "Dev", "dev@rosforge.local");

    let sync_mgr = SyncManager::new();
    let shared_project = Arc::new(Mutex::new(initial.clone()));
    let synced_events: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));

    let mgr_for_cb = sync_mgr.clone();
    let proj_for_cb = shared_project.clone();
    let events_for_cb = synced_events.clone();

    sync_mgr
        .watch_workspace_with_debounce(
            dir.path(),
            Duration::from_millis(300),
            move |paths: Vec<PathBuf>| {
                let mut guard = proj_for_cb.lock().unwrap();
                if let Some(ev) = mgr_for_cb.process_changed_paths(&mut guard, &paths) {
                    events_for_cb.lock().unwrap().push(ev.changed_files);
                }
            },
        )
        .expect("start watcher");

    // 1. RosForge's own `apply_generate_with_sync` writes MUST be ignored via self-write hash check
    let applied = apply_generate_with_sync(&initial, &BTreeMap::new(), Some(&sync_mgr))
        .expect("apply_generate_with_sync");
    {
        *shared_project.lock().unwrap() = applied.project.clone();
    }
    std::thread::sleep(Duration::from_millis(520));
    assert!(
        synced_events.lock().unwrap().is_empty(),
        "self-writes from apply_generate_with_sync must be ignored by watcher"
    );

    // 2. Rapid external burst writes (3 saves 40ms apart) coalesce into a single debounced sync event
    let talker_path = dir.path().join("src/py_pubsub/py_pubsub/talker.py");
    let base_src = fs::read_to_string(&talker_path).expect("read talker.py");
    let talker_id = applied.project.packages[0].nodes[0].id.clone();
    let marker = format!("# >>> rosforge:user {talker_id}:init");

    for idx in 1..=3 {
        let burst = base_src.replace(
            &marker,
            &format!(
                "{marker}\n        self.burst_pub = self.create_publisher(String, '/burst_topic_{idx}', 10)"
            ),
        );
        fs::write(&talker_path, burst).expect("burst write");
        std::thread::sleep(Duration::from_millis(40));
    }

    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        if !synced_events.lock().unwrap().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    sync_mgr.stop_watching();

    let recorded = synced_events.lock().unwrap().clone();
    assert_eq!(
        recorded.len(),
        1,
        "3 rapid writes within 120ms must coalesce into 1 debounced sync batch"
    );
    assert_eq!(recorded[0], vec!["src/py_pubsub/py_pubsub/talker.py"]);

    let final_proj = shared_project.lock().unwrap().clone();
    assert!(final_proj
        .channels
        .iter()
        .any(|c| c.name == "/burst_topic_3"));
}
