//! M6 live view: polls a real ROS 2 graph (skipped when ROS 2 Jazzy is not installed).

use rosforge_lib::live::poll_live_graph;
use rosforge_lib::model::ChannelKind;
use rosforge_lib::ros_env::{signal_process_group, spawn_in_ros_process_group, RosEnvConfig};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[tokio::test(flavor = "multi_thread")]
async fn live_poll_sees_external_talker() {
    if !Path::new("/opt/ros/jazzy/setup.bash").exists() {
        eprintln!("skipping: /opt/ros/jazzy/setup.bash not found");
        return;
    }
    let config = RosEnvConfig {
        ros_setup_path: PathBuf::from("/opt/ros/jazzy/setup.bash"),
        workspace_path: None,
        ros_domain_id: 71,
        wsl_distro: None,
    };

    let talker = spawn_in_ros_process_group(&config, "exec ros2 run demo_nodes_cpp talker", None)
        .expect("spawn talker");
    let pid = talker.id().expect("talker pid");

    let deadline = Instant::now() + Duration::from_secs(30);
    let mut last = None;
    while Instant::now() < deadline {
        let graph = poll_live_graph(&config).await;
        let found = graph
            .nodes
            .iter()
            .any(|n| n.name == "/talker" && n.publishers.iter().any(|p| p.name == "/chatter"));
        if found {
            assert!(graph
                .channels
                .iter()
                .any(|c| c.name == "/chatter" && c.kind == ChannelKind::Topic
                    && c.types == vec!["std_msgs/msg/String".to_string()]));
            assert!(graph.polled_at_ms > 0.0);
            signal_process_group(pid, "INT");
            return;
        }
        last = Some(graph);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    signal_process_group(pid, "KILL");
    panic!("talker never showed up in live graph; last poll: {last:#?}");
}
