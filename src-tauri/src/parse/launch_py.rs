use crate::model::ParamValue;
use crate::parse::{normalize_literal_channel_name, normalize_literal_namespace};
use std::collections::BTreeMap;
use streaming_iterator::StreamingIterator;
use tree_sitter::{Node, Parser, Query, QueryCursor};

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedLaunchNodeEntry {
    pub package: String,
    pub executable: String,
    pub name_override: Option<String>,
    pub namespace: Option<String>,
    /// Normalized `(from_channel, to_channel)` remappings (`F5.3`).
    pub remappings: Vec<(String, String)>,
    pub parameters: BTreeMap<String, ParamValue>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedPythonLaunchFile {
    pub file_name: String,
    pub nodes: Vec<ParsedLaunchNodeEntry>,
    /// Read-only descriptions of unparsed actions (`IncludeLaunchDescription`, conditions, substitutions) (`F5.2`).
    pub unparsed_items: Vec<String>,
}

const KNOWN_UNPARSED_LAUNCH_ACTIONS: &[&str] = &[
    "IncludeLaunchDescription",
    "DeclareLaunchArgument",
    "ExecuteProcess",
    "GroupAction",
    "TimerAction",
    "OpaqueFunction",
    "RegisterEventHandler",
    "SetEnvironmentVariable",
    "SetLaunchConfiguration",
    "SetParameter",
    "SetRemap",
    "PushRosNamespace",
    "LogInfo",
    "ComposableNodeContainer",
    "LoadComposableNodes",
];

/// Parses a ROS 2 Python launch file (`generate_launch_description()`) for `Node(...)` entries
/// and flags unrecognized launch constructs / substitutions as read-only unparsed warnings (`F5.2`).
pub fn parse_python_launch_file(source: &str, file_name: &str) -> ParsedPythonLaunchFile {
    let mut nodes = Vec::new();
    let mut unparsed_items = Vec::new();

    let mut parser = Parser::new();
    let lang: tree_sitter::Language = tree_sitter_python::LANGUAGE.into();
    if parser.set_language(&lang).is_err() {
        unparsed_items.push("Failed to initialize Python launch parser".to_string());
        return ParsedPythonLaunchFile {
            file_name: file_name.to_string(),
            nodes,
            unparsed_items,
        };
    }

    let Some(tree) = parser.parse(source, None) else {
        return ParsedPythonLaunchFile {
            file_name: file_name.to_string(),
            nodes,
            unparsed_items,
        };
    };

    let src = source.as_bytes();
    let call_query = Query::new(&lang, "(call) @call").expect("valid call query");
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&call_query, tree.root_node(), src);

    while let Some(m) = matches.next() {
        for cap in m.captures {
            let call = cap.node;
            let Some(fn_node) = call.child_by_field_name("function") else {
                continue;
            };
            let fn_text = text_of(fn_node, src).trim();
            let short_fn = fn_text.rsplit('.').next().unwrap_or(fn_text);
            let line = (call.start_position().row + 1) as u32;

            if short_fn == "Node" || short_fn == "LifecycleNode" || short_fn == "ComposableNode" {
                match parse_launch_node_call(call, src, line) {
                    Ok((entry, extra_warnings)) => {
                        nodes.push(entry);
                        unparsed_items.extend(extra_warnings);
                    }
                    Err(reason) => {
                        unparsed_items.push(format!("Line {line}: {short_fn} ({reason})"));
                    }
                }
            } else if KNOWN_UNPARSED_LAUNCH_ACTIONS.contains(&short_fn) {
                let preview = compact_call_preview(call, src);
                unparsed_items.push(format!("Line {line}: {preview}"));
            }
        }
    }

    ParsedPythonLaunchFile {
        file_name: file_name.to_string(),
        nodes,
        unparsed_items,
    }
}

fn text_of<'a>(node: Node<'_>, src: &'a [u8]) -> &'a str {
    node.utf8_text(src).unwrap_or("")
}

fn compact_call_preview(call: Node<'_>, src: &[u8]) -> String {
    let collapsed = text_of(call, src)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.chars().count() <= 88 {
        collapsed
    } else {
        format!("{}…)", collapsed.chars().take(85).collect::<String>())
    }
}

fn eval_literal_str(node: Node<'_>, src: &[u8]) -> Option<String> {
    match node.kind() {
        "string" => {
            let mut c = node.walk();
            for ch in node.children(&mut c) {
                if ch.kind() == "interpolation" {
                    return None;
                }
            }
            let raw = text_of(node, src).trim();
            let stripped = raw.trim_start_matches(['r', 'R', 'u', 'U', 'f', 'F']);
            let inner = stripped
                .strip_prefix("'''")
                .and_then(|s| s.strip_suffix("'''"))
                .or_else(|| stripped.strip_prefix("\"\"\"").and_then(|s| s.strip_suffix("\"\"\"")))
                .or_else(|| stripped.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .or_else(|| stripped.strip_prefix('"').and_then(|s| s.strip_suffix('"')))?;
            Some(inner.to_string())
        }
        "concatenated_string" => {
            let mut out = String::new();
            let mut c = node.walk();
            for ch in node.named_children(&mut c) {
                out.push_str(&eval_literal_str(ch, src)?);
            }
            Some(out)
        }
        _ => None,
    }
}

fn parse_launch_node_call(
    call: Node<'_>,
    src: &[u8],
    line: u32,
) -> Result<(ParsedLaunchNodeEntry, Vec<String>), String> {
    let Some(arg_list) = call.child_by_field_name("arguments") else {
        return Err("missing arguments".to_string());
    };

    let mut pkg: Option<String> = None;
    let mut exec: Option<String> = None;
    let mut name_override: Option<String> = None;
    let mut namespace: Option<String> = None;
    let mut remappings: Vec<(String, String)> = Vec::new();
    let mut parameters: BTreeMap<String, ParamValue> = BTreeMap::new();
    let mut warnings: Vec<String> = Vec::new();

    let mut cursor = arg_list.walk();
    for child in arg_list.named_children(&mut cursor) {
        if child.kind() != "keyword_argument" {
            continue;
        }
        let Some(k_node) = child.child_by_field_name("name") else {
            continue;
        };
        let Some(v_node) = child.child_by_field_name("value") else {
            continue;
        };
        let key = text_of(k_node, src).trim();

        match key {
            "package" => match eval_literal_str(v_node, src) {
                Some(s) => pkg = Some(s),
                None => {
                    return Err(format!(
                        "dynamic package substitution `{}`",
                        text_of(v_node, src).trim()
                    ));
                }
            },
            "executable" | "node_executable" => match eval_literal_str(v_node, src) {
                Some(s) => exec = Some(s),
                None => {
                    return Err(format!(
                        "dynamic executable substitution `{}`",
                        text_of(v_node, src).trim()
                    ));
                }
            },
            "name" | "node_name" => match eval_literal_str(v_node, src) {
                Some(s) if !s.trim().is_empty() => name_override = Some(s),
                None => warnings.push(format!(
                    "Line {line}: non-literal Node name `{}` ignored",
                    text_of(v_node, src).trim()
                )),
                _ => {}
            },
            "namespace" | "node_namespace" => match eval_literal_str(v_node, src) {
                Some(s) => namespace = Some(normalize_literal_namespace(&s)),
                None => warnings.push(format!(
                    "Line {line}: non-literal Node namespace `{}` ignored",
                    text_of(v_node, src).trim()
                )),
            },
            "condition" => {
                warnings.push(format!(
                    "Line {line}: Node condition `{}` (unparsed condition)",
                    text_of(v_node, src).trim()
                ));
            }
            "remappings" => {
                extract_launch_remappings(v_node, src, line, &mut remappings, &mut warnings);
            }
            "parameters" => {
                extract_launch_parameters(v_node, src, line, &mut parameters, &mut warnings);
            }
            _ => {}
        }
    }

    let package = pkg.ok_or_else(|| "missing `package=`".to_string())?;
    let executable = exec.ok_or_else(|| "missing `executable=`".to_string())?;

    Ok((
        ParsedLaunchNodeEntry {
            package,
            executable,
            name_override,
            namespace,
            remappings,
            parameters,
            line,
        },
        warnings,
    ))
}

fn extract_launch_remappings(
    list_node: Node<'_>,
    src: &[u8],
    line: u32,
    remappings: &mut Vec<(String, String)>,
    warnings: &mut Vec<String>,
) {
    if !matches!(list_node.kind(), "list" | "tuple") {
        warnings.push(format!(
            "Line {line}: non-list remappings `{}`",
            text_of(list_node, src).trim()
        ));
        return;
    }

    let mut c = list_node.walk();
    for item in list_node.named_children(&mut c) {
        if matches!(item.kind(), "tuple" | "list") {
            let mut ic = item.walk();
            let elems: Vec<_> = item
                .named_children(&mut ic)
                .filter(|n| n.kind() != "comment")
                .collect();
            if elems.len() == 2 {
                if let (Some(from_s), Some(to_s)) = (
                    eval_literal_str(elems[0], src),
                    eval_literal_str(elems[1], src),
                ) {
                    remappings.push((
                        normalize_literal_channel_name(&from_s),
                        normalize_literal_channel_name(&to_s),
                    ));
                    continue;
                }
            }
        }
        warnings.push(format!(
            "Line {line}: unparsed remap entry `{}`",
            text_of(item, src).trim()
        ));
    }
}

fn extract_launch_parameters(
    list_node: Node<'_>,
    src: &[u8],
    line: u32,
    parameters: &mut BTreeMap<String, ParamValue>,
    warnings: &mut Vec<String>,
) {
    if !matches!(list_node.kind(), "list" | "tuple") {
        warnings.push(format!(
            "Line {line}: non-list parameters `{}`",
            text_of(list_node, src).trim()
        ));
        return;
    }

    let mut c = list_node.walk();
    for item in list_node.named_children(&mut c) {
        if item.kind() == "dictionary" {
            let mut dc = item.walk();
            for pair in item.named_children(&mut dc) {
                if pair.kind() != "pair" {
                    continue;
                }
                let (Some(k), Some(v)) = (
                    pair.child_by_field_name("key"),
                    pair.child_by_field_name("value"),
                ) else {
                    continue;
                };
                if let Some(key_str) = eval_literal_str(k, src) {
                    let val = parse_launch_param_expr(v, src);
                    parameters.insert(key_str, val);
                }
            }
        } else if item.kind() != "comment" {
            warnings.push(format!(
                "Line {line}: parameter file/substitution `{}` (read-only)",
                text_of(item, src).trim()
            ));
        }
    }
}

fn parse_launch_param_expr(node: Node<'_>, src: &[u8]) -> ParamValue {
    match node.kind() {
        "true" => ParamValue::Bool(true),
        "false" => ParamValue::Bool(false),
        "integer" => {
            let i = text_of(node, src)
                .trim()
                .replace('_', "")
                .parse::<i64>()
                .unwrap_or(0)
                .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            ParamValue::Int(i)
        }
        "float" => {
            let d = text_of(node, src)
                .trim()
                .replace('_', "")
                .parse::<f64>()
                .unwrap_or(0.0);
            ParamValue::Double(d)
        }
        "string" | "concatenated_string" => {
            ParamValue::String(eval_literal_str(node, src).unwrap_or_default())
        }
        _ => ParamValue::String(format!("<expr:{}>", text_of(node, src).trim())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"
from launch import LaunchDescription
from launch.actions import DeclareLaunchArgument
from launch_ros.actions import Node

def generate_launch_description():
    desc = open('x').read()
    return LaunchDescription([
        DeclareLaunchArgument('use_sim_time', default_value='false', description='xÜnïcödé ✓ padding padding padding padding'),
        Node(package='demo', executable='talker', name='t1', namespace='robot',
             parameters=[{'rate': 5, 'frame': 'base', 'robot_description': desc}],
             remappings=[('chatter', '/talk')]),
        Node(package=pkg_var, executable='x'),
    ])
"#;

    #[test]
    fn parses_nodes_overrides_remaps_and_flags_unparsed() {
        let lf = parse_python_launch_file(SRC, "demo.launch.py");
        assert_eq!(lf.nodes.len(), 1);
        let n = &lf.nodes[0];
        assert_eq!((n.package.as_str(), n.executable.as_str()), ("demo", "talker"));
        assert_eq!(n.name_override.as_deref(), Some("t1"));
        assert_eq!(n.namespace.as_deref(), Some("/robot"));
        assert_eq!(n.remappings, [("/chatter".to_string(), "/talk".to_string())]);
        assert_eq!(n.parameters["rate"], ParamValue::Int(5));
        assert_eq!(n.parameters["frame"], ParamValue::String("base".into()));
        // Long multibyte preview must not panic, and both unparsed constructs are reported.
        assert!(lf.unparsed_items.iter().any(|u| u.contains("DeclareLaunchArgument")));
        assert!(lf.unparsed_items.iter().any(|u| u.contains("dynamic package")));
    }
}
