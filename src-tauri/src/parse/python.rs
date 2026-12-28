use crate::codegen::regions::CommentStyle;
use crate::model::{
    CodeLocation, CustomQos, Diagnostic, DiagnosticSeverity, ParamType, ParamValue, PortKind,
    QosDurability, QosHistory, QosPreset, QosReliability,
};
use crate::parse::{
    non_literal_warning, normalize_literal_channel_name, normalize_literal_namespace,
    resolve_bare_interface_type, ParsedNode, ParsedParam, ParsedPort, ParsedSourceFile,
    ParsedTimer, RegionSpanMap,
};
use std::collections::HashMap;
use streaming_iterator::StreamingIterator;
use tree_sitter::{Node, Parser, Query, QueryCursor};

#[derive(Default)]
struct PythonImportMap {
    /// Local type symbol -> `<pkg>/<kind>/<Type>`, e.g. `"String" -> "std_msgs/msg/String"`.
    types: HashMap<String, String>,
    /// Local module alias -> `<pkg>/<kind>`, e.g. `"std_msgs.msg" -> "std_msgs/msg"` or `"sm" -> "std_msgs/msg"`.
    modules: HashMap<String, String>,
}

impl PythonImportMap {
    fn resolve(&self, raw_expr: &str, kind: PortKind) -> (String, bool) {
        let trimmed = raw_expr.trim();
        if let Some(found) = self.types.get(trimmed) {
            return (found.clone(), true);
        }
        if let Some((mod_part, type_part)) = trimmed.rsplit_once('.') {
            if let Some(pkg_kind) = self.modules.get(mod_part.trim()) {
                return (format!("{pkg_kind}/{}", type_part.trim()), true);
            }
            // Direct `<pkg>.<msg|srv|action>.<Type>` reference
            let segs: Vec<&str> = trimmed.split('.').map(str::trim).collect();
            if segs.len() >= 3 && matches!(segs[1], "msg" | "srv" | "action") {
                return (format!("{}/{}/{}", segs[0], segs[1], segs[segs.len() - 1]), true);
            }
        }
        resolve_bare_interface_type(trimmed, kind)
    }
}

pub fn parse_python_source(source: &str, file: &str) -> ParsedSourceFile {
    let mut diagnostics = Vec::new();
    let region_map = RegionSpanMap::scan(source, CommentStyle::Hash);

    let mut parser = Parser::new();
    let lang: tree_sitter::Language = tree_sitter_python::LANGUAGE.into();
    if let Err(err) = parser.set_language(&lang) {
        diagnostics.push(Diagnostic {
            severity: DiagnosticSeverity::Error,
            message: format!("Failed to initialize Python tree-sitter grammar: {err}"),
            target_id: None,
            file: Some(file.to_string()),
            line: None,
        });
        return ParsedSourceFile {
            file: file.to_string(),
            nodes: Vec::new(),
            diagnostics,
        };
    }

    let Some(tree) = parser.parse(source, None) else {
        return ParsedSourceFile {
            file: file.to_string(),
            nodes: Vec::new(),
            diagnostics,
        };
    };

    let root = tree.root_node();
    let src_bytes = source.as_bytes();
    let imports = collect_python_imports(&lang, root, src_bytes, &region_map);

    let class_query = Query::new(
        &lang,
        r#"
        (class_definition
          name: (identifier) @class_name
          superclasses: (argument_list) @bases
          body: (block) @body) @class_def
        "#,
    )
    .expect("valid python class query");

    let call_query = Query::new(&lang, "(call) @call").expect("valid python call query");

    let idx_class_name = class_query.capture_index_for_name("class_name").unwrap();
    let idx_bases = class_query.capture_index_for_name("bases").unwrap();
    let idx_body = class_query.capture_index_for_name("body").unwrap();

    let mut parsed_nodes = Vec::new();
    let mut class_cursor = QueryCursor::new();
    let mut matches = class_cursor.matches(&class_query, root, src_bytes);

    while let Some(m) = matches.next() {
        let mut class_name_node = None;
        let mut bases_node = None;
        let mut body_node = None;
        for cap in m.captures {
            if cap.index == idx_class_name {
                class_name_node = Some(cap.node);
            } else if cap.index == idx_bases {
                bases_node = Some(cap.node);
            } else if cap.index == idx_body {
                body_node = Some(cap.node);
            }
        }

        let (Some(cn_node), Some(b_node), Some(bd_node)) =
            (class_name_node, bases_node, body_node)
        else {
            continue;
        };

        let class_line = (cn_node.start_position().row + 1) as u32;
        if region_map.is_in_orphaned(class_line) {
            continue;
        }
        if !bases_derive_from_ros_node(b_node, src_bytes) {
            continue;
        }

        let class_name = node_text(cn_node, src_bytes).trim().to_string();
        let mut parsed_node = ParsedNode {
            class_name,
            node_name: None,
            namespace: None,
            ports: Vec::new(),
            params: Vec::new(),
            timers: Vec::new(),
            line: class_line,
        };

        let mut call_cursor = QueryCursor::new();
        let mut call_matches = call_cursor.matches(&call_query, bd_node, src_bytes);
        while let Some(cm) = call_matches.next() {
            for cap in cm.captures {
                let call_node = cap.node;
                let line = (call_node.start_position().row + 1) as u32;
                if region_map.is_in_orphaned(line) {
                    continue;
                }
                inspect_python_call(
                    call_node,
                    src_bytes,
                    file,
                    &imports,
                    &region_map,
                    &mut parsed_node,
                    &mut diagnostics,
                );
            }
        }

        parsed_nodes.push(parsed_node);
    }

    ParsedSourceFile {
        file: file.to_string(),
        nodes: parsed_nodes,
        diagnostics,
    }
}

fn node_text<'a>(node: Node<'_>, src: &'a [u8]) -> &'a str {
    node.utf8_text(src).unwrap_or("")
}

fn collect_python_imports(
    lang: &tree_sitter::Language,
    root: Node<'_>,
    src: &[u8],
    region_map: &RegionSpanMap,
) -> PythonImportMap {
    let mut map = PythonImportMap::default();
    let import_query = Query::new(
        lang,
        r#"
        (import_from_statement) @from_stmt
        (import_statement) @imp_stmt
        "#,
    )
    .expect("valid python import query");

    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&import_query, root, src);
    while let Some(m) = matches.next() {
        for cap in m.captures {
            let stmt = cap.node;
            let line = (stmt.start_position().row + 1) as u32;
            if region_map.is_in_orphaned(line) {
                continue;
            }
            if stmt.kind() == "import_from_statement" {
                let Some(mod_node) = stmt.child_by_field_name("module_name") else {
                    continue;
                };
                let mod_text = node_text(mod_node, src).trim();
                let mod_parts: Vec<&str> = mod_text.split('.').map(str::trim).collect();

                let mut c = stmt.walk();
                for child in stmt.named_children(&mut c) {
                    if child.id() == mod_node.id() {
                        continue;
                    }
                    let (orig_name, local_alias) = match child.kind() {
                        "dotted_name" | "identifier" => {
                            let t = node_text(child, src).trim();
                            (t, t)
                        }
                        "aliased_import" => {
                            let orig = child
                                .child_by_field_name("name")
                                .map(|n| node_text(n, src).trim())
                                .unwrap_or("");
                            let alias = child
                                .child_by_field_name("alias")
                                .map(|n| node_text(n, src).trim())
                                .unwrap_or(orig);
                            (orig, alias)
                        }
                        _ => continue,
                    };
                    if orig_name.is_empty() || local_alias.is_empty() {
                        continue;
                    }

                    // Case 1: `from <pkg>.<msg|srv|action>[.<submod>] import <Type> [as <Alias>]`
                    if mod_parts.len() >= 2 && matches!(mod_parts[1], "msg" | "srv" | "action") {
                        map.types.insert(
                            local_alias.to_string(),
                            format!("{}/{}/{}", mod_parts[0], mod_parts[1], orig_name),
                        );
                    } else if mod_parts.len() == 1
                        && matches!(orig_name, "msg" | "srv" | "action")
                    {
                        // Case 2: `from <pkg> import msg [as std_msg]`
                        map.modules
                            .insert(local_alias.to_string(), format!("{}/{}", mod_parts[0], orig_name));
                    }
                }
            } else if stmt.kind() == "import_statement" {
                let mut c = stmt.walk();
                for child in stmt.named_children(&mut c) {
                    let (orig_mod, local_alias) = match child.kind() {
                        "dotted_name" => {
                            let t = node_text(child, src).trim();
                            (t, t)
                        }
                        "aliased_import" => {
                            let orig = child
                                .child_by_field_name("name")
                                .map(|n| node_text(n, src).trim())
                                .unwrap_or("");
                            let alias = child
                                .child_by_field_name("alias")
                                .map(|n| node_text(n, src).trim())
                                .unwrap_or(orig);
                            (orig, alias)
                        }
                        _ => continue,
                    };
                    let segs: Vec<&str> = orig_mod.split('.').map(str::trim).collect();
                    if segs.len() == 2 && matches!(segs[1], "msg" | "srv" | "action") {
                        map.modules
                            .insert(local_alias.to_string(), format!("{}/{}", segs[0], segs[1]));
                    }
                }
            }
        }
    }

    map
}

fn bases_derive_from_ros_node(bases: Node<'_>, src: &[u8]) -> bool {
    let mut cursor = bases.walk();
    for base in bases.named_children(&mut cursor) {
        let text = node_text(base, src).trim();
        if text == "Node" || text.ends_with(".Node") {
            return true;
        }
    }
    false
}

struct PyArgs<'a> {
    positional: Vec<Node<'a>>,
    keywords: HashMap<String, Node<'a>>,
}

impl<'a> PyArgs<'a> {
    fn extract(call_node: Node<'a>, src: &[u8]) -> Self {
        let mut positional = Vec::new();
        let mut keywords = HashMap::new();
        let Some(arg_list) = call_node.child_by_field_name("arguments") else {
            return Self {
                positional,
                keywords,
            };
        };

        let mut cursor = arg_list.walk();
        for child in arg_list.named_children(&mut cursor) {
            match child.kind() {
                "comment" => {}
                "keyword_argument" => {
                    if let (Some(k), Some(v)) = (
                        child.child_by_field_name("name"),
                        child.child_by_field_name("value"),
                    ) {
                        keywords.insert(node_text(k, src).trim().to_string(), v);
                    }
                }
                _ => positional.push(child),
            }
        }
        Self {
            positional,
            keywords,
        }
    }

    fn get(&self, pos: usize, kw_names: &[&str]) -> Option<Node<'a>> {
        for kw in kw_names {
            if let Some(n) = self.keywords.get(*kw) {
                return Some(*n);
            }
        }
        self.positional.get(pos).copied()
    }
}

enum PyStrEval {
    Literal(String),
    NonLiteral(String),
}

fn eval_py_string(node: Node<'_>, src: &[u8]) -> PyStrEval {
    match node.kind() {
        "string" => {
            let mut cursor = node.walk();
            let mut start_token = "";
            let mut has_interpolation = false;
            for child in node.children(&mut cursor) {
                match child.kind() {
                    "string_start" => start_token = node_text(child, src),
                    "interpolation" => has_interpolation = true,
                    _ => {}
                }
            }
            if has_interpolation {
                return PyStrEval::NonLiteral(node_text(node, src).to_string());
            }
            let raw = node_text(node, src).trim();
            let is_raw = start_token.contains('r') || start_token.contains('R');
            match unquote_python_string(raw, is_raw) {
                Some(val) => PyStrEval::Literal(val),
                None => PyStrEval::NonLiteral(raw.to_string()),
            }
        }
        "concatenated_string" => {
            let mut out = String::new();
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match eval_py_string(child, src) {
                    PyStrEval::Literal(piece) => out.push_str(&piece),
                    PyStrEval::NonLiteral(_) => {
                        return PyStrEval::NonLiteral(node_text(node, src).to_string());
                    }
                }
            }
            PyStrEval::Literal(out)
        }
        "parenthesized_expression" => {
            let mut cursor = node.walk();
            let inner: Vec<_> = node.named_children(&mut cursor).collect();
            if inner.len() == 1 {
                eval_py_string(inner[0], src)
            } else {
                PyStrEval::NonLiteral(node_text(node, src).to_string())
            }
        }
        _ => PyStrEval::NonLiteral(node_text(node, src).to_string()),
    }
}

fn unquote_python_string(raw: &str, is_raw: bool) -> Option<String> {
    let stripped_prefix = raw.trim_start_matches(['r', 'R', 'u', 'U', 'f', 'F', 'b', 'B']);
    let body = if let Some(inner) = stripped_prefix
        .strip_prefix("'''")
        .and_then(|s| s.strip_suffix("'''"))
    {
        inner
    } else if let Some(inner) = stripped_prefix
        .strip_prefix("\"\"\"")
        .and_then(|s| s.strip_suffix("\"\"\""))
    {
        inner
    } else if let Some(inner) = stripped_prefix
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
    {
        inner
    } else if let Some(inner) = stripped_prefix
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
    {
        inner
    } else {
        return None;
    };

    if is_raw {
        return Some(body.to_string());
    }

    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some('\'') => out.push('\''),
                Some('"') => out.push('"'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

fn parse_py_qos(qos_node: Option<Node<'_>>, src: &[u8], default_qos: QosPreset) -> QosPreset {
    let Some(node) = qos_node else {
        return default_qos;
    };
    let text = node_text(node, src).trim();
    if let Ok(depth) = text.parse::<u32>() {
        if depth == 10 {
            return QosPreset::Default;
        }
        return QosPreset::Custom(CustomQos {
            depth,
            reliability: QosReliability::Reliable,
            durability: QosDurability::Volatile,
            history: QosHistory::KeepLast,
        });
    }

    if text.ends_with("qos_profile_sensor_data") {
        return QosPreset::SensorData;
    }
    if text.ends_with("qos_profile_services_default") {
        return QosPreset::ServicesDefault;
    }
    if text.ends_with("qos_profile_system_default") {
        return QosPreset::SystemDefault;
    }

    if node.kind() == "call" {
        if let Some(fn_node) = node.child_by_field_name("function") {
            let fn_text = node_text(fn_node, src).trim();
            if fn_text == "QoSProfile" || fn_text.ends_with(".QoSProfile") {
                let args = PyArgs::extract(node, src);
                let depth = args
                    .get(0, &["depth"])
                    .and_then(|n| node_text(n, src).trim().parse::<u32>().ok())
                    .unwrap_or(10);
                let reliability = args
                    .keywords
                    .get("reliability")
                    .map(|n| node_text(*n, src))
                    .map(|s| {
                        if s.contains("BEST_EFFORT") {
                            QosReliability::BestEffort
                        } else if s.contains("SYSTEM_DEFAULT") {
                            QosReliability::SystemDefault
                        } else {
                            QosReliability::Reliable
                        }
                    })
                    .unwrap_or(QosReliability::Reliable);
                let durability = args
                    .keywords
                    .get("durability")
                    .map(|n| node_text(*n, src))
                    .map(|s| {
                        if s.contains("TRANSIENT_LOCAL") {
                            QosDurability::TransientLocal
                        } else if s.contains("SYSTEM_DEFAULT") {
                            QosDurability::SystemDefault
                        } else {
                            QosDurability::Volatile
                        }
                    })
                    .unwrap_or(QosDurability::Volatile);
                let history = args
                    .keywords
                    .get("history")
                    .map(|n| node_text(*n, src))
                    .map(|s| {
                        if s.contains("KEEP_ALL") {
                            QosHistory::KeepAll
                        } else if s.contains("SYSTEM_DEFAULT") {
                            QosHistory::SystemDefault
                        } else {
                            QosHistory::KeepLast
                        }
                    })
                    .unwrap_or(QosHistory::KeepLast);

                return QosPreset::Custom(CustomQos {
                    depth,
                    reliability,
                    durability,
                    history,
                });
            }
        }
    }

    default_qos
}

fn eval_py_number(node: Node<'_>, src: &[u8]) -> Option<f64> {
    let text = node_text(node, src).trim();
    match node.kind() {
        "integer" | "float" => text.replace('_', "").parse::<f64>().ok(),
        "unary_operator" => {
            let op = node
                .child_by_field_name("operator")
                .map(|n| node_text(n, src).trim())
                .unwrap_or("");
            let arg = node.child_by_field_name("argument")?;
            let val = eval_py_number(arg, src)?;
            match op {
                "-" => Some(-val),
                "+" => Some(val),
                _ => None,
            }
        }
        "binary_operator" => {
            let left = eval_py_number(node.child_by_field_name("left")?, src)?;
            let right = eval_py_number(node.child_by_field_name("right")?, src)?;
            let op = node
                .child_by_field_name("operator")
                .map(|n| node_text(n, src).trim())
                .unwrap_or("");
            match op {
                "+" => Some(left + right),
                "-" => Some(left - right),
                "*" => Some(left * right),
                "/" if right != 0.0 => Some(left / right),
                _ => None,
            }
        }
        "parenthesized_expression" => {
            let mut c = node.walk();
            let children: Vec<_> = node.named_children(&mut c).collect();
            if children.len() == 1 {
                eval_py_number(children[0], src)
            } else {
                None
            }
        }
        _ => text.parse::<f64>().ok(),
    }
}

fn parse_py_param_value(node: Option<Node<'_>>, src: &[u8]) -> (ParamType, ParamValue) {
    let Some(val_node) = node else {
        return (ParamType::String, ParamValue::String(String::new()));
    };

    match val_node.kind() {
        "true" => (ParamType::Bool, ParamValue::Bool(true)),
        "false" => (ParamType::Bool, ParamValue::Bool(false)),
        "integer" => {
            let v = node_text(val_node, src)
                .trim()
                .replace('_', "")
                .parse::<i64>()
                .unwrap_or(0)
                .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            (ParamType::Int, ParamValue::Int(v))
        }
        "float" => {
            let v = node_text(val_node, src)
                .trim()
                .replace('_', "")
                .parse::<f64>()
                .unwrap_or(0.0);
            (ParamType::Double, ParamValue::Double(v))
        }
        "unary_operator" => {
            let text = node_text(val_node, src).trim().replace('_', "");
            if text.contains('.') || text.contains('e') || text.contains('E') {
                let v = eval_py_number(val_node, src).unwrap_or(0.0);
                (ParamType::Double, ParamValue::Double(v))
            } else if let Ok(i) = text.parse::<i64>() {
                let clamped = i.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
                (ParamType::Int, ParamValue::Int(clamped))
            } else if let Some(v) = eval_py_number(val_node, src) {
                (ParamType::Double, ParamValue::Double(v))
            } else {
                (ParamType::String, ParamValue::String(text))
            }
        }
        "string" | "concatenated_string" => match eval_py_string(val_node, src) {
            PyStrEval::Literal(s) | PyStrEval::NonLiteral(s) => {
                (ParamType::String, ParamValue::String(s))
            }
        },
        "list" | "tuple" => {
            let mut cursor = val_node.walk();
            let elems: Vec<_> = val_node
                .named_children(&mut cursor)
                .filter(|n| n.kind() != "comment")
                .collect();
            if elems.is_empty() {
                return (ParamType::StringArray, ParamValue::StringArray(Vec::new()));
            }
            let parsed_elems: Vec<(ParamType, ParamValue)> = elems
                .into_iter()
                .map(|e| parse_py_param_value(Some(e), src))
                .collect();
            if parsed_elems.iter().all(|(t, _)| *t == ParamType::Bool) {
                let vals = parsed_elems
                    .into_iter()
                    .map(|(_, v)| matches!(v, ParamValue::Bool(true)))
                    .collect();
                (ParamType::BoolArray, ParamValue::BoolArray(vals))
            } else if parsed_elems.iter().all(|(t, _)| *t == ParamType::Int) {
                let vals = parsed_elems
                    .into_iter()
                    .map(|(_, v)| match v {
                        ParamValue::Int(i) => i,
                        _ => 0,
                    })
                    .collect();
                (ParamType::IntArray, ParamValue::IntArray(vals))
            } else if parsed_elems
                .iter()
                .all(|(t, _)| matches!(t, ParamType::Int | ParamType::Double))
            {
                let vals = parsed_elems
                    .into_iter()
                    .map(|(_, v)| match v {
                        ParamValue::Double(d) => d,
                        ParamValue::Int(i) => i as f64,
                        _ => 0.0,
                    })
                    .collect();
                (ParamType::DoubleArray, ParamValue::DoubleArray(vals))
            } else {
                let vals = parsed_elems
                    .into_iter()
                    .map(|(_, v)| match v {
                        ParamValue::String(s) => s,
                        ParamValue::Int(i) => i.to_string(),
                        ParamValue::Double(d) => d.to_string(),
                        ParamValue::Bool(b) => b.to_string(),
                        _ => String::new(),
                    })
                    .collect();
                (ParamType::StringArray, ParamValue::StringArray(vals))
            }
        }
        _ => (
            ParamType::String,
            ParamValue::String(node_text(val_node, src).trim().to_string()),
        ),
    }
}

fn derive_py_timer_name(call_node: Node<'_>, cb_node: Option<Node<'_>>, src: &[u8], line: u32) -> String {
    if let Some(parent) = call_node.parent() {
        if parent.kind() == "assignment" {
            if let Some(lhs) = parent.child_by_field_name("left") {
                let lhs_text = node_text(lhs, src).trim();
                let attr = lhs_text.strip_prefix("self.").unwrap_or(lhs_text);
                let clean = attr
                    .strip_prefix("timer_")
                    .filter(|rest| !rest.is_empty())
                    .unwrap_or(attr)
                    .trim_matches('_');
                if !clean.is_empty() && clean.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    return clean.to_string();
                }
            }
        }
    }

    if let Some(cb) = cb_node {
        let cb_text = node_text(cb, src).trim();
        let method = cb_text.strip_prefix("self.").unwrap_or(cb_text);
        let stripped = method
            .strip_prefix("on_timer_")
            .or_else(|| method.strip_suffix("_callback"))
            .unwrap_or(method)
            .trim_matches('_');
        if !stripped.is_empty() && stripped.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return stripped.to_string();
        }
    }

    format!("timer_{line}")
}

fn inspect_python_call(
    call_node: Node<'_>,
    src: &[u8],
    file: &str,
    imports: &PythonImportMap,
    region_map: &RegionSpanMap,
    parsed_node: &mut ParsedNode,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(func_node) = call_node.child_by_field_name("function") else {
        return;
    };
    let func_text = node_text(func_node, src).trim();
    let line = (call_node.start_position().row + 1) as u32;
    let loc = CodeLocation {
        file: file.to_string(),
        line,
    };
    let enclosing_region = region_map.region_at_line(line);
    let args = PyArgs::extract(call_node, src);

    // 1. `super().__init__('node_name', namespace=...)` or `Node.__init__(self, 'node_name')`
    if (func_text.starts_with("super(") && func_text.ends_with(".__init__"))
        || func_text == "Node.__init__"
        || func_text == "rclpy.node.Node.__init__"
    {
        let name_pos = if func_text.starts_with("super(") { 0 } else { 1 };
        if let Some(name_arg) = args.get(name_pos, &["node_name"]) {
            match eval_py_string(name_arg, src) {
                PyStrEval::Literal(s) => parsed_node.node_name = Some(s),
                PyStrEval::NonLiteral(expr) => {
                    parsed_node.node_name = Some("?".to_string());
                    diagnostics.push(non_literal_warning("node", &expr, &loc));
                }
            }
        }
        if let Some(ns_arg) = args.get(name_pos + 1, &["namespace"]) {
            if let PyStrEval::Literal(ns) = eval_py_string(ns_arg, src) {
                parsed_node.namespace = Some(normalize_literal_namespace(&ns));
            }
        }
        return;
    }

    // 2. Publishers, Subscriptions, Services, Clients
    if func_text == "self.create_publisher" {
        record_py_port(
            PortKind::Pub,
            args.get(0, &["msg_type"]),
            args.get(1, &["topic"]),
            args.get(2, &["qos_profile"]),
            QosPreset::Default,
            src,
            imports,
            loc,
            enclosing_region,
            parsed_node,
            diagnostics,
        );
    } else if func_text == "self.create_subscription" {
        record_py_port(
            PortKind::Sub,
            args.get(0, &["msg_type"]),
            args.get(1, &["topic"]),
            args.get(3, &["qos_profile"]),
            QosPreset::Default,
            src,
            imports,
            loc,
            enclosing_region,
            parsed_node,
            diagnostics,
        );
    } else if func_text == "self.create_service" {
        record_py_port(
            PortKind::SrvServer,
            args.get(0, &["srv_type"]),
            args.get(1, &["srv_name"]),
            args.get(3, &["qos_profile"]),
            QosPreset::ServicesDefault,
            src,
            imports,
            loc,
            enclosing_region,
            parsed_node,
            diagnostics,
        );
    } else if func_text == "self.create_client" {
        record_py_port(
            PortKind::SrvClient,
            args.get(0, &["srv_type"]),
            args.get(1, &["srv_name"]),
            args.get(2, &["qos_profile"]),
            QosPreset::ServicesDefault,
            src,
            imports,
            loc,
            enclosing_region,
            parsed_node,
            diagnostics,
        );
    } else if func_text == "ActionServer" || func_text.ends_with(".ActionServer") {
        record_py_port(
            PortKind::ActionServer,
            args.get(1, &["action_type"]),
            args.get(2, &["action_name"]),
            None,
            QosPreset::Default,
            src,
            imports,
            loc,
            enclosing_region,
            parsed_node,
            diagnostics,
        );
    } else if func_text == "ActionClient" || func_text.ends_with(".ActionClient") {
        record_py_port(
            PortKind::ActionClient,
            args.get(1, &["action_type"]),
            args.get(2, &["action_name"]),
            None,
            QosPreset::Default,
            src,
            imports,
            loc,
            enclosing_region,
            parsed_node,
            diagnostics,
        );
    } else if func_text == "self.declare_parameter" {
        let Some(name_node) = args.get(0, &["name"]) else {
            return;
        };
        let (name, is_non_literal_name) = match eval_py_string(name_node, src) {
            PyStrEval::Literal(s) => (s, false),
            PyStrEval::NonLiteral(expr) => {
                diagnostics.push(non_literal_warning("parameter", &expr, &loc));
                ("?".to_string(), true)
            }
        };
        let val_node = args.get(1, &["value"]);
        let (param_type, default) = parse_py_param_value(val_node, src);
        parsed_node.params.push(ParsedParam {
            name,
            is_non_literal_name,
            param_type,
            default,
            code_location: loc,
            enclosing_user_region: enclosing_region,
        });
    } else if func_text == "self.create_timer" {
        let period_ms = args
            .get(0, &["timer_period_sec"])
            .and_then(|n| eval_py_number(n, src))
            .map(|sec| (sec * 1000.0).round().max(1.0) as u32)
            .unwrap_or(1000);
        let cb_node = args.get(1, &["callback"]);
        let name = derive_py_timer_name(call_node, cb_node, src, line);
        parsed_node.timers.push(ParsedTimer {
            name,
            period_ms,
            code_location: loc,
            enclosing_user_region: enclosing_region,
        });
    }
}

/// `self.get_parameter('x').value` (or `.get_parameter_value().string_value`) where `x` was declared
/// earlier in the node with a non-empty string literal default -> `("x", default)`.
fn param_string_default(expr: &str, parsed_node: &ParsedNode) -> Option<(String, String)> {
    let compact: String = expr.chars().filter(|c| !c.is_whitespace()).collect();
    let rest = compact.strip_prefix("self.get_parameter(")?;
    let quote = rest.chars().next().filter(|q| *q == '\'' || *q == '"')?;
    let (name, tail) = rest[1..].split_once(quote)?;
    if tail != ").value" && tail != ").get_parameter_value().string_value" {
        return None;
    }
    parsed_node.params.iter().find(|p| p.name == name).and_then(|p| match &p.default {
        ParamValue::String(s) if !s.trim().is_empty() => Some((name.to_string(), s.clone())),
        _ => None,
    })
}

#[allow(clippy::too_many_arguments)]
fn record_py_port(
    kind: PortKind,
    type_node: Option<Node<'_>>,
    name_node: Option<Node<'_>>,
    qos_node: Option<Node<'_>>,
    default_qos: QosPreset,
    src: &[u8],
    imports: &PythonImportMap,
    loc: CodeLocation,
    enclosing_user_region: Option<String>,
    parsed_node: &mut ParsedNode,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let raw_type = type_node.map(|n| node_text(n, src)).unwrap_or("Unknown");
    let (interface_type, resolved_ok) = imports.resolve(raw_type, kind);
    if !resolved_ok {
        diagnostics.push(Diagnostic {
            severity: DiagnosticSeverity::Warning,
            message: format!(
                "Could not resolve import for interface `{}` at {}:{} (using `{}`)",
                raw_type.trim(),
                loc.file,
                loc.line,
                interface_type
            ),
            target_id: None,
            file: Some(loc.file.clone()),
            line: Some(loc.line),
        });
    }

    let (channel_name, is_non_literal_name) = match name_node {
        Some(nn) => match eval_py_string(nn, src) {
            PyStrEval::Literal(s) => (normalize_literal_channel_name(&s), false),
            PyStrEval::NonLiteral(expr) => {
                let label = match kind {
                    PortKind::Pub | PortKind::Sub => "topic",
                    PortKind::SrvServer | PortKind::SrvClient => "service",
                    PortKind::ActionServer | PortKind::ActionClient => "action",
                };
                match param_string_default(&expr, parsed_node) {
                    Some((param, default)) => {
                        diagnostics.push(Diagnostic {
                            severity: DiagnosticSeverity::Info,
                            message: format!(
                                "{label} name at {}:{} taken from parameter '{param}' default '{default}' (a launch file may override it)",
                                loc.file, loc.line
                            ),
                            target_id: None,
                            file: Some(loc.file.clone()),
                            line: Some(loc.line),
                        });
                        (normalize_literal_channel_name(&default), false)
                    }
                    None => {
                        diagnostics.push(non_literal_warning(label, &expr, &loc));
                        ("?".to_string(), true)
                    }
                }
            }
        },
        None => {
            diagnostics.push(non_literal_warning("channel", "<missing>", &loc));
            ("?".to_string(), true)
        }
    };

    let qos = parse_py_qos(qos_node, src, default_qos);
    parsed_node.ports.push(ParsedPort {
        kind,
        channel_name,
        is_non_literal_name,
        interface_type,
        qos,
        code_location: loc,
        enclosing_user_region,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topic_from_declared_string_parameter_uses_its_default() {
        let src = r#"
from rclpy.node import Node
from geometry_msgs.msg import Twist
from std_msgs.msg import Float64

class P(Node):
    def __init__(self):
        super().__init__('kutra_policy')
        self.declare_parameter('cmd_topic', '/cmd_vel')
        self.create_subscription(Twist, self.get_parameter('cmd_topic').value, self.on_cmd, 1)
        self.create_subscription(Twist, self.get_parameter('undeclared').value, self.on_cmd, 1)
        self.pubs = [self.create_publisher(Float64, f'/kutra/{j}/cmd', 1) for j in range(3)]
"#;
        let parsed = parse_python_source(src, "policy_node.py");
        let names: Vec<_> = parsed.nodes[0].ports.iter().map(|p| p.channel_name.as_str()).collect();
        assert_eq!(names, ["/cmd_vel", "?", "?"]);
        assert!(parsed.diagnostics.iter().any(|d| d.severity == DiagnosticSeverity::Info && d.message.contains("'cmd_topic' default '/cmd_vel'")));
    }
}
