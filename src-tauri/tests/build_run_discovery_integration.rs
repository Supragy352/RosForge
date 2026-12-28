use rosforge_lib::codegen::apply_generate;
use rosforge_lib::model::{
    ChannelKind, DiagnosticSeverity, ItemOrigin, LaunchEntry, LaunchFile, Maintainer,
    NodeOwnership, Package, PackageLang, Port, PortKind, QosPreset, RosChannel, RosNode,
};
use rosforge_lib::project::open_or_init_workspace;
use rosforge_lib::ros_env::RosEnvConfig;
use rosforge_lib::runner::{
    BuildFinishedEvent, BuildMode, BuildOutputEvent, BuildRequest, ProjectLaunchTarget,
    RunExitedEvent, RunOutputEvent, RunRequest, RunTarget, RunnerEventSink, RunnerManager,
};
use rosforge_lib::settings::Settings;
use rosforge_lib::sync::{
    add_handwritten_node, list_package_source_candidates, AddHandwrittenNodeRequest,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

#[derive(Default)]
struct LiveEventCollector {
    build_outputs: Mutex<Vec<BuildOutputEvent>>,
    build_finished: Mutex<Vec<BuildFinishedEvent>>,
    run_outputs: Mutex<Vec<RunOutputEvent>>,
    run_exited: Mutex<Vec<RunExitedEvent>>,
}

impl LiveEventCollector {
    fn clear_build(&self) {
        self.build_outputs.lock().unwrap().clear();
        self.build_finished.lock().unwrap().clear();
    }

    fn clear_runs(&self) {
        self.run_outputs.lock().unwrap().clear();
        self.run_exited.lock().unwrap().clear();
    }
}

impl RunnerEventSink for LiveEventCollector {
    fn on_build_output(&self, event: BuildOutputEvent) {
        self.build_outputs.lock().unwrap().push(event);
    }
    fn on_build_finished(&self, event: BuildFinishedEvent) {
        self.build_finished.lock().unwrap().push(event);
    }
    fn on_run_output(&self, event: RunOutputEvent) {
        self.run_outputs.lock().unwrap().push(event);
    }
    fn on_run_exited(&self, event: RunExitedEvent) {
        self.run_exited.lock().unwrap().push(event);
    }
}

async fn wait_for_build_finished(
    collector: &LiveEventCollector,
    timeout: Duration,
) -> BuildFinishedEvent {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(ev) = collector.build_finished.lock().unwrap().first().cloned() {
            return ev;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("Timed out waiting for BuildFinishedEvent");
}

async fn wait_for_run_log_substring(
    collector: &LiveEventCollector,
    needle: &str,
    timeout: Duration,
) -> Vec<RunOutputEvent> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let snapshot = collector.run_outputs.lock().unwrap().clone();
        if snapshot.iter().any(|e| e.line.contains(needle)) {
            return snapshot;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let dump: Vec<String> = collector
        .run_outputs
        .lock()
        .unwrap()
        .iter()
        .map(|e| format!("[{}] {}", e.stream, e.line))
        .collect();
    panic!(
        "Timed out waiting for run output containing '{needle}'. Captured lines:\n{}",
        dump.join("\n")
    );
}

async fn wait_for_run_exited(
    collector: &LiveEventCollector,
    run_id: &str,
    timeout: Duration,
) -> RunExitedEvent {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(ev) = collector
            .run_exited
            .lock()
            .unwrap()
            .iter()
            .find(|e| e.run_id == run_id)
            .cloned()
        {
            return ev;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("Timed out waiting for RunExitedEvent for {run_id}");
}

/// End-to-end integration test exercising `RunnerManager` Build & Run + M4 Code Discovery & Parsing
/// on live ROS 2 Jazzy:
///   1. Real `colcon build` failure -> verifies GCC compiler error diagnostic extraction (`file`, `line`).
///   2. In-package source discovery (`list_package_source_candidates`) + tree-sitter AST parsing &
///      registration (`add_handwritten_node`) of handwritten Python & C++ ROS 2 nodes + regenerate launch files.
///   3. Real `RunnerManager::start_build_with_sink` (`colcon build --symlink-install --packages-select ...`)
///      succeeding with streamed output events.
///   4. Real `RunnerManager::start_run_with_sink` + `stop_run` across all 3 `RunTarget` modes:
///      - `RunTarget::SingleNode` (`ros2 run` on discovered handwritten Python node)
///      - `RunTarget::PackageLaunch` (`ros2 launch` on Python package)
///      - `RunTarget::WholeProject` (aggregated launch with cross-language Python -> C++ pub/sub verification)
#[tokio::test]
async fn live_runner_build_diagnostics_code_discovery_and_all_run_modes() {
    if !Path::new("/opt/ros/jazzy/setup.bash").exists() {
        return;
    }

    // Bound CMake compile parallelism on high-core hosts
    std::env::set_var("CMAKE_BUILD_PARALLEL_LEVEL", "2");

    let tmp = TempDir::new().expect("tempdir");
    let ws_path = tmp.path().join("runner_live_ws");
    let ws_str = ws_path.display().to_string();

    let mut settings = Settings::default();
    settings.ros_domain_id = 63;
    let ros_cfg = RosEnvConfig::from_settings(&settings, Some(PathBuf::from(&ws_str)));

    let mut project =
        open_or_init_workspace(&ws_path, Some("runner_live_ws")).expect("init workspace");
    let maint = Maintainer {
        name: "Runner Test".into(),
        email: "runner@rosforge.dev".into(),
    };

    project.channels = vec![RosChannel {
        id: "ch-base".into(),
        kind: ChannelKind::Topic,
        name: "/base_status".into(),
        interface_type: "std_msgs/msg/String".into(),
    }];

    project.packages = vec![
        Package {
            id: "pkg-py".into(),
            name: "py_telemetry".into(),
            lang: PackageLang::Python,
            version: "0.1.0".into(),
            description: "Python telemetry package".into(),
            maintainer: maint.clone(),
            license: "Apache-2.0".into(),
            nodes: vec![RosNode {
                id: "node-py-gen".into(),
                name: "py_base".into(),
                executable: "py_base".into(),
                class_name: "PyBaseNode".into(),
                namespace: String::new(),
                ownership: NodeOwnership::Generated,
                ports: vec![Port {
                    id: "pt-py-base".into(),
                    kind: PortKind::Pub,
                    channel_id: "ch-base".into(),
                    qos: QosPreset::Default,
                    behavior: None,
                    origin: ItemOrigin::Ui,
                    code_location: None,
                }],
                params: Vec::new(),
                timers: Vec::new(),
                source_file: None,
            }],
            launch_files: vec![LaunchFile {
                id: "lf-py".into(),
                name: "py_telemetry.launch.py".into(),
                entries: vec![LaunchEntry {
                    node_id: "node-py-gen".into(),
                    name_override: None,
                    namespace: None,
                    remaps: Vec::new(),
                    param_overrides: BTreeMap::new(),
                }],
            }],
            extra_deps: Vec::new(),
        },
        Package {
            id: "pkg-cpp".into(),
            name: "cpp_telemetry".into(),
            lang: PackageLang::Cpp,
            version: "0.1.0".into(),
            description: "C++ telemetry package".into(),
            maintainer: maint,
            license: "Apache-2.0".into(),
            nodes: vec![RosNode {
                id: "node-cpp-gen".into(),
                name: "cpp_base".into(),
                executable: "cpp_base".into(),
                class_name: "CppBaseNode".into(),
                namespace: String::new(),
                ownership: NodeOwnership::Generated,
                ports: vec![Port {
                    id: "pt-cpp-base".into(),
                    kind: PortKind::Sub,
                    channel_id: "ch-base".into(),
                    qos: QosPreset::Default,
                    behavior: None,
                    origin: ItemOrigin::Ui,
                    code_location: None,
                }],
                params: Vec::new(),
                timers: Vec::new(),
                source_file: None,
            }],
            launch_files: vec![LaunchFile {
                id: "lf-cpp".into(),
                name: "cpp_telemetry.launch.py".into(),
                entries: vec![LaunchEntry {
                    node_id: "node-cpp-gen".into(),
                    name_override: None,
                    namespace: None,
                    remaps: Vec::new(),
                    param_overrides: BTreeMap::new(),
                }],
            }],
            extra_deps: Vec::new(),
        },
    ];

    let applied = apply_generate(&project, &BTreeMap::new()).expect("initial generate");
    project = applied.project;

    let runner = RunnerManager::new();
    let collector = Arc::new(LiveEventCollector::default());

    // =========================================================================
    // 1. Inject a C++ compile error -> verify RunnerManager build fails with file:line Diagnostic
    // =========================================================================
    let cpp_base_file = ws_path.join("src/cpp_telemetry/src/cpp_base.cpp");
    let good_cpp = fs::read_to_string(&cpp_base_file).expect("read cpp_base.cpp");
    let broken_cpp = good_cpp.replace(
        "// <<< rosforge:user node-cpp-gen:init",
        "deliberate_undeclared_rosforge_symbol();\n    // <<< rosforge:user node-cpp-gen:init",
    );
    fs::write(&cpp_base_file, &broken_cpp).expect("write broken cpp");

    runner
        .start_build_with_sink(
            collector.clone(),
            ros_cfg.clone(),
            BuildRequest {
                workspace_path: ws_str.clone(),
                mode: BuildMode::Project,
                packages: vec!["cpp_telemetry".into()],
            },
        )
        .expect("start failing build");

    let fail_fin = wait_for_build_finished(&collector, Duration::from_secs(90)).await;
    assert!(!fail_fin.success, "broken C++ build must fail");
    assert!(!fail_fin.cancelled);
    assert!(
        fail_fin.diagnostics.iter().any(|d| {
            d.severity == DiagnosticSeverity::Error
                && d.file
                    .as_deref()
                    .is_some_and(|f| f.ends_with("cpp_base.cpp"))
                && d.line.is_some()
        }),
        "expected GCC file:line diagnostic on cpp_base.cpp, got: {:?}",
        fail_fin.diagnostics
    );

    // Restore valid C++ source
    fs::write(&cpp_base_file, &good_cpp).expect("restore valid cpp_base.cpp");
    collector.clear_build();

    // =========================================================================
    // 2. M4 Code Discovery & AST Parsing of Handwritten Python & C++ Nodes
    // =========================================================================
    let hw_py_path = ws_path.join("src/py_telemetry/py_telemetry/discovered_beacon.py");
    fs::write(
        &hw_py_path,
        r#"import rclpy
from rclpy.executors import ExternalShutdownException
from rclpy.node import Node
from std_msgs.msg import String


class DiscoveredBeacon(Node):
    def __init__(self):
        super().__init__('discovered_beacon')
        self.declare_parameter('beacon_tag', 'ALPHA')
        self.pub = self.create_publisher(String, '/beacon_stream', 10)
        self.timer_pulse = self.create_timer(0.15, self.on_pulse)
        self.get_logger().info('BEACON_NODE_BOOTED')

    def on_pulse(self):
        msg = String()
        msg.data = 'BEACON_ALPHA_PULSE'
        self.pub.publish(msg)
        self.get_logger().info('BEACON_PUBLISHED_PULSE')


def main(args=None):
    rclpy.init(args=args)
    node = DiscoveredBeacon()
    try:
        rclpy.spin(node)
    except (KeyboardInterrupt, ExternalShutdownException):
        pass
    finally:
        node.destroy_node()
        rclpy.try_shutdown()


if __name__ == '__main__':
    main()
"#,
    )
    .expect("write discovered_beacon.py");

    let hw_cpp_path = ws_path.join("src/cpp_telemetry/src/discovered_relay.cpp");
    fs::write(
        &hw_cpp_path,
        r#"#include <memory>
#include <string>
#include "rclcpp/rclcpp.hpp"
#include "std_msgs/msg/string.hpp"

class DiscoveredRelay : public rclcpp::Node {
public:
  DiscoveredRelay() : Node("discovered_relay") {
    sub_ = this->create_subscription<std_msgs::msg::String>(
      "/beacon_stream",
      rclcpp::QoS(10),
      [this](const std_msgs::msg::String::SharedPtr msg) {
        RCLCPP_INFO(this->get_logger(), "RELAY_RECEIVED:%s", msg->data.c_str());
      });
    RCLCPP_INFO(this->get_logger(), "RELAY_NODE_BOOTED");
  }

private:
  rclcpp::Subscription<std_msgs::msg::String>::SharedPtr sub_;
};

int main(int argc, char ** argv) {
  rclcpp::init(argc, argv);
  rclcpp::spin(std::make_shared<DiscoveredRelay>());
  rclcpp::shutdown();
  return 0;
}
"#,
    )
    .expect("write discovered_relay.cpp");

    // Discover unregistered candidate sources in both packages
    let py_cands = list_package_source_candidates(&project, "pkg-py").expect("discover py sources");
    assert_eq!(py_cands.files, vec!["py_telemetry/discovered_beacon.py"]);

    let cpp_cands =
        list_package_source_candidates(&project, "pkg-cpp").expect("discover cpp sources");
    assert_eq!(cpp_cands.files, vec!["src/discovered_relay.cpp"]);

    // Parse & register both handwritten nodes into project + build files
    project = add_handwritten_node(
        AddHandwrittenNodeRequest {
            project,
            package_id: "pkg-py".into(),
            source_path: "py_telemetry/discovered_beacon.py".into(),
        },
        None,
    )
    .expect("register discovered_beacon.py");

    project = add_handwritten_node(
        AddHandwrittenNodeRequest {
            project,
            package_id: "pkg-cpp".into(),
            source_path: "src/discovered_relay.cpp".into(),
        },
        None,
    )
    .expect("register discovered_relay.cpp");

    // Verify both discovered nodes wired to the auto-discovered `/beacon_stream` channel
    let beacon_ch = project
        .channels
        .iter()
        .find(|c| c.name == "/beacon_stream" && c.interface_type == "std_msgs/msg/String")
        .expect("auto-created /beacon_stream channel");
    let beacon_node = project.packages[0]
        .nodes
        .iter()
        .find(|n| n.name == "discovered_beacon")
        .expect("discovered_beacon node");
    let relay_node = project.packages[1]
        .nodes
        .iter()
        .find(|n| n.name == "discovered_relay")
        .expect("discovered_relay node");
    assert_eq!(beacon_node.ports[0].channel_id, beacon_ch.id);
    assert_eq!(relay_node.ports[0].channel_id, beacon_ch.id);

    // =========================================================================
    // 3. Real `RunnerManager` Build of Mixed Generated + Discovered Handwritten Packages
    // =========================================================================
    runner
        .start_build_with_sink(
            collector.clone(),
            ros_cfg.clone(),
            BuildRequest {
                workspace_path: ws_str.clone(),
                mode: BuildMode::Project,
                packages: vec!["py_telemetry".into(), "cpp_telemetry".into()],
            },
        )
        .expect("start full colcon build");

    let ok_fin = wait_for_build_finished(&collector, Duration::from_secs(90)).await;
    assert!(
        ok_fin.success,
        "mixed generated + handwritten build failed! diagnostics: {:?}\nlines:\n{}",
        ok_fin.diagnostics,
        collector
            .build_outputs
            .lock()
            .unwrap()
            .iter()
            .map(|l| l.line.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert_eq!(ok_fin.exit_code, Some(0));
    assert!(!collector.build_outputs.lock().unwrap().is_empty());

    // =========================================================================
    // 4A. Run Mode 1: `RunTarget::SingleNode` (`ros2 run` on discovered handwritten node)
    // =========================================================================
    collector.clear_runs();
    let single_resp = runner
        .start_run_with_sink(
            collector.clone(),
            ros_cfg.clone(),
            RunRequest {
                workspace_path: ws_str.clone(),
                label: "py_telemetry/discovered_beacon".into(),
                target: RunTarget::SingleNode {
                    package_name: "py_telemetry".into(),
                    executable: beacon_node.executable.clone(),
                    node_id: beacon_node.id.clone(),
                    node_name: beacon_node.name.clone(),
                },
            },
        )
        .expect("start SingleNode run");

    let single_logs =
        wait_for_run_log_substring(&collector, "BEACON_PUBLISHED_PULSE", Duration::from_secs(15))
            .await;
    assert!(single_logs
        .iter()
        .any(|e| e.node_prefix.as_deref() == Some("discovered_beacon")));

    assert!(runner.stop_run(&single_resp.run_id).expect("stop single run"));
    let single_exit =
        wait_for_run_exited(&collector, &single_resp.run_id, Duration::from_secs(10)).await;
    assert!(single_exit.stopped);

    // =========================================================================
    // 4B. Run Mode 2: `RunTarget::PackageLaunch` (`ros2 launch` on single package)
    // =========================================================================
    collector.clear_runs();
    let pkg_resp = runner
        .start_run_with_sink(
            collector.clone(),
            ros_cfg.clone(),
            RunRequest {
                workspace_path: ws_str.clone(),
                label: "py_telemetry.launch.py".into(),
                target: RunTarget::PackageLaunch {
                    package_name: "py_telemetry".into(),
                    launch_file: "py_telemetry.launch.py".into(),
                    node_ids: project.packages[0].nodes.iter().map(|n| n.id.clone()).collect(),
                },
            },
        )
        .expect("start PackageLaunch run");

    let pkg_logs =
        wait_for_run_log_substring(&collector, "BEACON_NODE_BOOTED", Duration::from_secs(15)).await;
    assert!(pkg_logs
        .iter()
        .any(|e| e.line.contains("Node py_base initialized")
            || e.line.contains("BEACON_NODE_BOOTED")));

    assert!(runner.stop_run(&pkg_resp.run_id).expect("stop package launch"));
    let pkg_exit =
        wait_for_run_exited(&collector, &pkg_resp.run_id, Duration::from_secs(10)).await;
    assert!(pkg_exit.stopped);

    // =========================================================================
    // 4C. Run Mode 3: `RunTarget::WholeProject` (cross-language Python -> C++ message flow)
    // =========================================================================
    collector.clear_runs();
    let whole_resp = runner
        .start_run_with_sink(
            collector.clone(),
            ros_cfg,
            RunRequest {
                workspace_path: ws_str,
                label: "Whole Project".into(),
                target: RunTarget::WholeProject {
                    packages: vec![
                        ProjectLaunchTarget {
                            package_name: "py_telemetry".into(),
                            launch_file: "py_telemetry.launch.py".into(),
                        },
                        ProjectLaunchTarget {
                            package_name: "cpp_telemetry".into(),
                            launch_file: "cpp_telemetry.launch.py".into(),
                        },
                    ],
                    node_ids: project
                        .packages
                        .iter()
                        .flat_map(|p| p.nodes.iter().map(|n| n.id.clone()))
                        .collect(),
                },
            },
        )
        .expect("start WholeProject run");

    let whole_logs = wait_for_run_log_substring(
        &collector,
        "RELAY_RECEIVED:BEACON_ALPHA_PULSE",
        Duration::from_secs(20),
    )
    .await;
    assert!(whole_logs
        .iter()
        .any(|e| e.line.contains("RELAY_RECEIVED:BEACON_ALPHA_PULSE")));

    assert!(runner.stop_run(&whole_resp.run_id).expect("stop whole project"));
    let whole_exit =
        wait_for_run_exited(&collector, &whole_resp.run_id, Duration::from_secs(10)).await;
    assert!(whole_exit.stopped);
    assert!(runner.status().active_runs.is_empty());
}
