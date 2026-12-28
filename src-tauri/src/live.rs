//! M6 live view: polls the running ROS 2 graph through the `ros2` CLI (F6.1).

use crate::model::ChannelKind;
use crate::ros_env::{self, shell_quote, RosEnvConfig};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

const CLI_TIMEOUT: Duration = Duration::from_secs(10);
/// Max concurrent `ros2 node info` processes per poll.
const NODE_INFO_CONCURRENCY: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LiveEndpoint {
    pub name: String,
    #[serde(rename = "type")]
    pub interface_type: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LiveNode {
    /// Fully qualified name, e.g. `/ns/talker`.
    pub name: String,
    pub publishers: Vec<LiveEndpoint>,
    pub subscribers: Vec<LiveEndpoint>,
    pub service_servers: Vec<LiveEndpoint>,
    pub service_clients: Vec<LiveEndpoint>,
    pub action_servers: Vec<LiveEndpoint>,
    pub action_clients: Vec<LiveEndpoint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LiveChannel {
    pub name: String,
    pub kind: ChannelKind,
    pub types: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LiveGraph {
    pub nodes: Vec<LiveNode>,
    pub channels: Vec<LiveChannel>,
    /// Unix time in ms when the poll finished.
    pub polled_at_ms: f64,
    pub duration_ms: u32,
    /// CLI failures (F6.7); a poll can be partial.
    pub errors: Vec<String>,
}

/// Parses `ros2 node list`.
pub fn parse_node_list(out: &str) -> Vec<String> {
    let mut names: Vec<String> = out
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with('/'))
        .map(str::to_string)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Parses `ros2 {topic,service,action} list -t` lines like `/chatter [std_msgs/msg/String]`.
pub fn parse_typed_list(out: &str, kind: ChannelKind) -> Vec<LiveChannel> {
    out.lines()
        .map(str::trim)
        .filter(|l| l.starts_with('/'))
        .map(|line| match line.split_once(" [") {
            Some((name, rest)) => LiveChannel {
                name: name.trim().to_string(),
                kind,
                types: rest
                    .trim_end_matches(']')
                    .split(',')
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
                    .collect(),
            },
            None => LiveChannel {
                name: line.to_string(),
                kind,
                types: Vec::new(),
            },
        })
        .collect()
}

/// Parses `ros2 node info <name>` output.
pub fn parse_node_info(name: &str, out: &str) -> LiveNode {
    let mut node = LiveNode {
        name: name.to_string(),
        ..LiveNode::default()
    };
    let mut section: Option<&mut Vec<LiveEndpoint>> = None;
    for raw in out.lines() {
        let line = raw.trim();
        match line {
            "Subscribers:" => section = Some(&mut node.subscribers),
            "Publishers:" => section = Some(&mut node.publishers),
            "Service Servers:" => section = Some(&mut node.service_servers),
            "Service Clients:" => section = Some(&mut node.service_clients),
            "Action Servers:" => section = Some(&mut node.action_servers),
            "Action Clients:" => section = Some(&mut node.action_clients),
            _ => {
                if let (Some(list), Some((ep, ty))) = (section.as_deref_mut(), line.split_once(": ")) {
                    if ep.starts_with('/') {
                        list.push(LiveEndpoint {
                            name: ep.to_string(),
                            interface_type: ty.trim().to_string(),
                        });
                    }
                }
            }
        }
    }
    node
}

async fn run_cli(config: &RosEnvConfig, cmd: &str) -> Result<String, String> {
    let child = ros_env::run_in_ros(config, cmd, None).map_err(|e| format!("{cmd}: {e}"))?;
    let output = tokio::time::timeout(CLI_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| format!("{cmd}: timed out after {}s", CLI_TIMEOUT.as_secs()))?
        .map_err(|e| format!("{cmd}: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let last = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no output");
        Err(format!("{cmd}: exited with {} ({})", output.status, last.trim()))
    }
}

/// Polls the live ROS graph once: four list commands in parallel, then
/// `ros2 node info` per node with bounded concurrency.
pub async fn poll_live_graph(config: &RosEnvConfig) -> LiveGraph {
    let started = Instant::now();
    let mut errors = Vec::new();

    let (nodes_out, topics_out, services_out, actions_out) = tokio::join!(
        run_cli(config, "ros2 node list"),
        run_cli(config, "ros2 topic list -t"),
        run_cli(config, "ros2 service list -t"),
        run_cli(config, "ros2 action list -t"),
    );

    let mut channels = Vec::new();
    for (out, kind) in [
        (topics_out, ChannelKind::Topic),
        (services_out, ChannelKind::Service),
        (actions_out, ChannelKind::Action),
    ] {
        match out {
            Ok(s) => channels.extend(parse_typed_list(&s, kind)),
            Err(e) => errors.push(e),
        }
    }

    let node_names = match nodes_out {
        Ok(s) => parse_node_list(&s),
        Err(e) => {
            errors.push(e);
            Vec::new()
        }
    };

    let semaphore = Arc::new(Semaphore::new(NODE_INFO_CONCURRENCY));
    let mut tasks = JoinSet::new();
    for name in node_names {
        let config = config.clone();
        let semaphore = semaphore.clone();
        tasks.spawn(async move {
            let _permit = semaphore.acquire_owned().await;
            let cmd = format!("ros2 node info {}", shell_quote(&name));
            let res = run_cli(&config, &cmd).await;
            (name, res)
        });
    }
    let mut nodes = BTreeMap::new();
    while let Some(joined) = tasks.join_next().await {
        match joined {
            Ok((name, Ok(out))) => {
                nodes.insert(name.clone(), parse_node_info(&name, &out));
            }
            // A node that exits between `node list` and `node info` is still shown, without ports.
            Ok((name, Err(e))) => {
                errors.push(e);
                nodes.insert(name.clone(), parse_node_info(&name, ""));
            }
            Err(e) => errors.push(format!("node info task failed: {e}")),
        }
    }

    LiveGraph {
        nodes: nodes.into_values().collect(),
        channels,
        polled_at_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as f64)
            .unwrap_or(0.0),
        duration_ms: started.elapsed().as_millis().min(u32::MAX as u128) as u32,
        errors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_node_list_ignoring_warnings() {
        let out = "WARNING: Be aware that there are nodes in the graph that share an exact name\n/talker\n/ns/listener\n/talker\n";
        assert_eq!(parse_node_list(out), vec!["/ns/listener", "/talker"]);
    }

    #[test]
    fn parses_typed_lists() {
        let out = "/chatter [std_msgs/msg/String]\n/multi [a/msg/A, b/msg/B]\n/untyped\n";
        let chans = parse_typed_list(out, ChannelKind::Topic);
        assert_eq!(chans.len(), 3);
        assert_eq!(chans[0].name, "/chatter");
        assert_eq!(chans[0].types, vec!["std_msgs/msg/String"]);
        assert_eq!(chans[1].types, vec!["a/msg/A", "b/msg/B"]);
        assert!(chans[2].types.is_empty());
    }

    #[test]
    fn parses_node_info_sections() {
        let out = "/talker\n  Subscribers:\n    /parameter_events: rcl_interfaces/msg/ParameterEvent\n  Publishers:\n    /chatter: std_msgs/msg/String\n    /rosout: rcl_interfaces/msg/Log\n  Service Servers:\n    /talker/get_parameters: rcl_interfaces/srv/GetParameters\n  Service Clients:\n\n  Action Servers:\n    /fibonacci: example_interfaces/action/Fibonacci\n  Action Clients:\n\n";
        let node = parse_node_info("/talker", out);
        assert_eq!(node.name, "/talker");
        assert_eq!(node.subscribers.len(), 1);
        assert_eq!(
            node.publishers.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            vec!["/chatter", "/rosout"]
        );
        assert_eq!(node.publishers[0].interface_type, "std_msgs/msg/String");
        assert_eq!(node.service_servers.len(), 1);
        assert!(node.service_clients.is_empty());
        assert_eq!(node.action_servers[0].name, "/fibonacci");
    }
}
