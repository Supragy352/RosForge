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
struct CppAliasMap {
    /// Local type alias -> C++ qualified type, e.g. `"String" -> "std_msgs::msg::String"`.
    aliases: HashMap<String, String>,
}

impl CppAliasMap {
    fn resolve(&self, raw_type: &str, kind: PortKind) -> (String, bool) {
        let mut candidate = raw_type.trim().trim_start_matches("::").to_string();
        for _ in 0..4 {
            if let Some(target) = self.aliases.get(&candidate) {
                candidate = target.trim().trim_start_matches("::").to_string();
                continue;
            }
            if let Some((head, tail)) = candidate.split_once("::") {
                if let Some(target) = self.aliases.get(head) {
                    candidate = format!("{}::{}", target.trim().trim_start_matches("::"), tail);
                    continue;
                }
            }
            break;
        }
        resolve_bare_interface_type(&candidate, kind)
    }
}

pub fn parse_cpp_source(source: &str, file: &str) -> ParsedSourceFile {
    let mut diagnostics = Vec::new();
    let region_map = RegionSpanMap::scan(source, CommentStyle::Slash);

    let mut parser = Parser::new();
    let lang: tree_sitter::Language = tree_sitter_cpp::LANGUAGE.into();
    if let Err(err) = parser.set_language(&lang) {
        diagnostics.push(Diagnostic {
            severity: DiagnosticSeverity::Error,
            message: format!("Failed to initialize C++ tree-sitter grammar: {err}"),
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
    let file_aliases = collect_cpp_aliases(&lang, root, src_bytes, &region_map);

    let class_query = Query::new(
        &lang,
        r#"
        (class_specifier
          name: (type_identifier) @class_name
          (base_class_clause) @bases
          body: (field_declaration_list) @body) @class_def
        (struct_specifier
          name: (type_identifier) @class_name
          (base_class_clause) @bases
          body: (field_declaration_list) @body) @class_def
        "#,
    )
    .expect("valid cpp class query");

    let call_query = Query::new(&lang, "(call_expression) @call").expect("valid cpp call query");
    let init_query =
        Query::new(&lang, "(field_initializer) @init").expect("valid cpp field_initializer query");

    let idx_class_name = class_query.capture_index_for_name("class_name").unwrap();
    let idx_bases = class_query.capture_index_for_name("bases").unwrap();
    let idx_body = class_query.capture_index_for_name("body").unwrap();

    let mut parsed_nodes: Vec<ParsedNode> = Vec::new();
    let mut class_ranges: Vec<(String, usize, usize, CppAliasMap)> = Vec::new();

    let mut class_cursor = QueryCursor::new();
    let mut matches = class_cursor.matches(&class_query, root, src_bytes);

    while let Some(m) = matches.next() {
        let mut cn_node = None;
        let mut bases_node = None;
        let mut body_node = None;
        for cap in m.captures {
            if cap.index == idx_class_name {
                cn_node = Some(cap.node);
            } else if cap.index == idx_bases {
                bases_node = Some(cap.node);
            } else if cap.index == idx_body {
                body_node = Some(cap.node);
            }
        }

        let (Some(cn_node), Some(bases_node), Some(body_node)) = (cn_node, bases_node, body_node)
        else {
            continue;
        };

        let class_line = (cn_node.start_position().row + 1) as u32;
        if region_map.is_in_orphaned(class_line) {
            continue;
        }
        if !cpp_bases_derive_from_ros_node(bases_node, src_bytes) {
            continue;
        }

        let class_name = node_text(cn_node, src_bytes).trim().to_string();
        let mut class_aliases = CppAliasMap {
            aliases: file_aliases.aliases.clone(),
        };
        let local_aliases = collect_cpp_aliases(&lang, body_node, src_bytes, &region_map);
        class_aliases.aliases.extend(local_aliases.aliases);

        let mut parsed_node = ParsedNode {
            class_name: class_name.clone(),
            node_name: None,
            namespace: None,
            ports: Vec::new(),
            params: Vec::new(),
            timers: Vec::new(),
            line: class_line,
        };

        // 1. Constructor base initializer `: Node("name")` inside class body
        extract_node_base_initializers(
            &init_query,
            body_node,
            src_bytes,
            file,
            &region_map,
            &mut parsed_node,
            &mut diagnostics,
        );

        // 2. ROS 2 API calls inside class body
        let mut call_cursor = QueryCursor::new();
        let mut call_matches = call_cursor.matches(&call_query, body_node, src_bytes);
        while let Some(cm) = call_matches.next() {
            for cap in cm.captures {
                let call_node = cap.node;
                let line = (call_node.start_position().row + 1) as u32;
                if region_map.is_in_orphaned(line) {
                    continue;
                }
                inspect_cpp_call(
                    call_node,
                    src_bytes,
                    file,
                    &class_aliases,
                    &region_map,
                    &mut parsed_node,
                    &mut diagnostics,
                );
            }
        }

        class_ranges.push((
            class_name,
            body_node.start_byte(),
            body_node.end_byte(),
            class_aliases,
        ));
        parsed_nodes.push(parsed_node);
    }

    // 3. Out-of-line method definitions (`ClassName::ClassName() : Node("...") { ... }`),
    // including standalone `.cpp` files whose `class ClassName : public rclcpp::Node` lives in a `.hpp` header!
    {
        let fn_query = Query::new(&lang, "(function_definition) @fn_def")
            .expect("valid cpp function_definition query");
        let mut fn_cursor = QueryCursor::new();
        let mut fn_matches = fn_cursor.matches(&fn_query, root, src_bytes);
        while let Some(fm) = fn_matches.next() {
            for cap in fm.captures {
                let fn_node = cap.node;
                let start_b = fn_node.start_byte();
                let fn_line = (fn_node.start_position().row + 1) as u32;
                if region_map.is_in_orphaned(fn_line) {
                    continue;
                }
                // Skip inline methods already scanned inside `class_specifier`
                if class_ranges
                    .iter()
                    .any(|(_, s, e, _)| start_b >= *s && start_b <= *e)
                {
                    continue;
                }
                let Some(decl) = fn_node.child_by_field_name("declarator") else {
                    continue;
                };
                let decl_text = node_text(decl, src_bytes);

                let target_idx = if let Some((idx, _)) = class_ranges
                    .iter()
                    .enumerate()
                    .find(|(_, (cn, _, _, _))| decl_text.contains(&format!("{cn}::")))
                {
                    Some(idx)
                } else if let Some(cn) = detect_standalone_node_ctor_class(&init_query, fn_node, decl_text, src_bytes) {
                    let new_idx = parsed_nodes.len();
                    parsed_nodes.push(ParsedNode {
                        class_name: cn.clone(),
                        node_name: None,
                        namespace: None,
                        ports: Vec::new(),
                        params: Vec::new(),
                        timers: Vec::new(),
                        line: fn_line,
                    });
                    class_ranges.push((
                        cn,
                        0,
                        0,
                        CppAliasMap {
                            aliases: file_aliases.aliases.clone(),
                        },
                    ));
                    Some(new_idx)
                } else {
                    None
                };

                let Some(idx) = target_idx else {
                    continue;
                };
                let aliases = &class_ranges[idx].3;
                let target_node = &mut parsed_nodes[idx];
                extract_node_base_initializers(
                    &init_query,
                    fn_node,
                    src_bytes,
                    file,
                    &region_map,
                    target_node,
                    &mut diagnostics,
                );

                if let Some(fn_body) = fn_node.child_by_field_name("body") {
                    let mut call_cursor = QueryCursor::new();
                    let mut call_matches = call_cursor.matches(&call_query, fn_body, src_bytes);
                    while let Some(cm) = call_matches.next() {
                        for ccap in cm.captures {
                            let call_node = ccap.node;
                            let line = (call_node.start_position().row + 1) as u32;
                            if region_map.is_in_orphaned(line) {
                                continue;
                            }
                            inspect_cpp_call(
                                call_node,
                                src_bytes,
                                file,
                                aliases,
                                &region_map,
                                target_node,
                                &mut diagnostics,
                            );
                        }
                    }
                }
            }
        }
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

fn collect_cpp_aliases(
    lang: &tree_sitter::Language,
    scope: Node<'_>,
    src: &[u8],
    region_map: &RegionSpanMap,
) -> CppAliasMap {
    let mut map = CppAliasMap::default();
    let query = Query::new(
        lang,
        r#"
        (alias_declaration) @alias_decl
        (using_declaration) @using_decl
        "#,
    )
    .expect("valid cpp alias query");

    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&query, scope, src);
    while let Some(m) = matches.next() {
        for cap in m.captures {
            let n = cap.node;
            let line = (n.start_position().row + 1) as u32;
            if region_map.is_in_orphaned(line) {
                continue;
            }
            if n.kind() == "alias_declaration" {
                let name = n
                    .child_by_field_name("name")
                    .map(|c| node_text(c, src).trim().to_string());
                let ty = n
                    .child_by_field_name("type")
                    .map(|c| node_text(c, src).trim().to_string());
                if let (Some(name), Some(ty)) = (name, ty) {
                    if !name.is_empty() && !ty.is_empty() {
                        map.aliases.insert(name, ty);
                    }
                }
            } else if n.kind() == "using_declaration" {
                let text = node_text(n, src)
                    .trim()
                    .trim_start_matches("using ")
                    .trim_end_matches(';')
                    .trim();
                if !text.starts_with("namespace ") {
                    if let Some((_, short)) = text.rsplit_once("::") {
                        map.aliases.insert(short.trim().to_string(), text.to_string());
                    }
                }
            }
        }
    }

    map
}

fn cpp_bases_derive_from_ros_node(bases: Node<'_>, src: &[u8]) -> bool {
    let text = node_text(bases, src);
    text.contains("rclcpp::Node")
        || text
            .split([',', ':', ' ', '\n', '\t'])
            .any(|tok| tok.trim() == "Node")
}

fn detect_standalone_node_ctor_class(
    init_query: &Query,
    fn_node: Node<'_>,
    decl_text: &str,
    src: &[u8],
) -> Option<String> {
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(init_query, fn_node, src);
    let mut calls_ros_node_base = false;
    while let Some(m) = matches.next() {
        for cap in m.captures {
            let mut c = cap.node.walk();
            let children: Vec<_> = cap.node.named_children(&mut c).collect();
            if let Some(first) = children.first() {
                let t = node_text(*first, src).trim();
                if t == "Node" || t.ends_with("::Node") {
                    calls_ros_node_base = true;
                }
            }
        }
    }
    if !calls_ros_node_base {
        return None;
    }
    let before_paren = decl_text.split('(').next()?.trim();
    let (scope_part, method_part) = before_paren.rsplit_once("::")?;
    let class_ident = scope_part.rsplit("::").next().unwrap_or(scope_part).trim();
    if !class_ident.is_empty() && class_ident == method_part.trim() {
        Some(class_ident.to_string())
    } else {
        None
    }
}

fn extract_node_base_initializers(
    init_query: &Query,
    scope: Node<'_>,
    src: &[u8],
    file: &str,
    region_map: &RegionSpanMap,
    parsed_node: &mut ParsedNode,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(init_query, scope, src);
    while let Some(m) = matches.next() {
        for cap in m.captures {
            let init_node = cap.node;
            let line = (init_node.start_position().row + 1) as u32;
            if region_map.is_in_orphaned(line) {
                continue;
            }
            let mut c = init_node.walk();
            let children: Vec<_> = init_node.named_children(&mut c).collect();
            if children.len() < 2 {
                continue;
            }
            let target_text = node_text(children[0], src).trim();
            if target_text != "Node" && !target_text.ends_with("::Node") {
                continue;
            }
            let args = collect_cpp_args(children[1]);
            let loc = CodeLocation {
                file: file.to_string(),
                line,
            };
            if let Some(first) = args.first() {
                match eval_cpp_string(*first, src) {
                    CppStrEval::Literal(s) => parsed_node.node_name = Some(s),
                    CppStrEval::NonLiteral(expr) => {
                        parsed_node.node_name = Some("?".to_string());
                        diagnostics.push(non_literal_warning("node", &expr, &loc));
                    }
                }
            }
            if let Some(second) = args.get(1) {
                if let CppStrEval::Literal(ns) = eval_cpp_string(*second, src) {
                    parsed_node.namespace = Some(normalize_literal_namespace(&ns));
                }
            }
        }
    }
}

fn collect_cpp_args(arg_list: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = arg_list.walk();
    arg_list
        .named_children(&mut cursor)
        .filter(|n| n.kind() != "comment")
        .collect()
}

struct CppCallTarget {
    scope: Option<String>,
    method: String,
    template_arg: Option<String>,
}

fn extract_cpp_call_target(func_node: Node<'_>, src: &[u8]) -> Option<CppCallTarget> {
    let raw = node_text(func_node, src).trim();
    // Strip leading `this->` or `(*this).`
    let stripped = raw
        .strip_prefix("this->")
        .or_else(|| raw.strip_prefix("this."))
        .unwrap_or(raw)
        .trim();

    // Split optional outer `<...>` template argument list at balanced angle brackets
    let (head, template_arg) = split_outer_template(stripped);
    let head = head.trim();

    if let Some((sc, name)) = head.rsplit_once("::") {
        Some(CppCallTarget {
            scope: Some(sc.trim().trim_start_matches("::").to_string()),
            method: name.trim().to_string(),
            template_arg,
        })
    } else if !head.contains('.') && !head.contains("->") {
        Some(CppCallTarget {
            scope: None,
            method: head.to_string(),
            template_arg,
        })
    } else {
        // e.g. `node_->create_publisher<T>`
        let (_, name) = head
            .rsplit_once("->")
            .or_else(|| head.rsplit_once('.'))?;
        Some(CppCallTarget {
            scope: None,
            method: name.trim().to_string(),
            template_arg,
        })
    }
}

fn split_outer_template(s: &str) -> (&str, Option<String>) {
    let Some(open_idx) = s.find('<') else {
        return (s, None);
    };
    if !s.ends_with('>') {
        return (s, None);
    }
    let head = &s[..open_idx];
    let inner = &s[open_idx + 1..s.len() - 1];
    // Extract first top-level template argument (before any top-level `,`)
    let mut depth = 0i32;
    let mut first_end = inner.len();
    for (idx, ch) in inner.char_indices() {
        match ch {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => {
                first_end = idx;
                break;
            }
            _ => {}
        }
    }
    (head, Some(inner[..first_end].trim().to_string()))
}

enum CppStrEval {
    Literal(String),
    NonLiteral(String),
}

fn eval_cpp_string(node: Node<'_>, src: &[u8]) -> CppStrEval {
    match node.kind() {
        "string_literal" | "raw_string_literal" => {
            let raw = node_text(node, src).trim();
            match unquote_cpp_string(raw) {
                Some(s) => CppStrEval::Literal(s),
                None => CppStrEval::NonLiteral(raw.to_string()),
            }
        }
        "concatenated_string" => {
            let mut out = String::new();
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match eval_cpp_string(child, src) {
                    CppStrEval::Literal(piece) => out.push_str(&piece),
                    CppStrEval::NonLiteral(_) => {
                        return CppStrEval::NonLiteral(node_text(node, src).to_string());
                    }
                }
            }
            CppStrEval::Literal(out)
        }
        "call_expression" => {
            // Unwrap `std::string("literal")`
            if let Some(fn_node) = node.child_by_field_name("function") {
                let fn_txt = node_text(fn_node, src).trim();
                if fn_txt == "std::string" || fn_txt == "string" {
                    if let Some(args_node) = node.child_by_field_name("arguments") {
                        let args = collect_cpp_args(args_node);
                        if args.len() == 1 {
                            return eval_cpp_string(args[0], src);
                        }
                    }
                }
            }
            CppStrEval::NonLiteral(node_text(node, src).to_string())
        }
        "parenthesized_expression" => {
            let mut c = node.walk();
            let children: Vec<_> = node.named_children(&mut c).collect();
            if children.len() == 1 {
                eval_cpp_string(children[0], src)
            } else {
                CppStrEval::NonLiteral(node_text(node, src).to_string())
            }
        }
        _ => CppStrEval::NonLiteral(node_text(node, src).to_string()),
    }
}

fn unquote_cpp_string(raw: &str) -> Option<String> {
    if let Some(rest) = raw.strip_prefix("R\"(").and_then(|s| s.strip_suffix(")\"")) {
        return Some(rest.to_string());
    }
    let trimmed_prefix = raw
        .strip_prefix("u8")
        .unwrap_or_else(|| raw.trim_start_matches(['u', 'U', 'L']));
    let body = trimmed_prefix.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('\'') => out.push('\''),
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

fn parse_cpp_qos(qos_node: Option<Node<'_>>, src: &[u8], default_qos: QosPreset) -> QosPreset {
    let Some(node) = qos_node else {
        return default_qos;
    };
    let compact: String = node_text(node, src)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();

    if let Ok(depth) = compact.parse::<u32>() {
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

    if compact.contains("SensorDataQoS(") {
        return QosPreset::SensorData;
    }
    if compact.contains("ServicesQoS(") {
        return QosPreset::ServicesDefault;
    }
    if compact.contains("SystemDefaultsQoS(") {
        return QosPreset::SystemDefault;
    }

    if compact == "rclcpp::QoS(10)" || compact == "QoS(10)" {
        return QosPreset::Default;
    }

    if compact.contains("QoS(") || compact.contains("KeepLast(") || compact.contains("KeepAll(") {
        let history = if compact.contains("KeepAll(") {
            QosHistory::KeepAll
        } else {
            QosHistory::KeepLast
        };

        let depth = extract_uint_inside(&compact, "KeepLast(")
            .or_else(|| extract_uint_inside(&compact, "QoS("))
            .unwrap_or(10);

        let reliability = if compact.contains(".best_effort(") {
            QosReliability::BestEffort
        } else {
            QosReliability::Reliable
        };

        let durability = if compact.contains(".transient_local(") {
            QosDurability::TransientLocal
        } else {
            QosDurability::Volatile
        };

        return QosPreset::Custom(CustomQos {
            depth,
            reliability,
            durability,
            history,
        });
    }

    default_qos
}

fn extract_uint_inside(haystack: &str, marker: &str) -> Option<u32> {
    let idx = haystack.find(marker)?;
    let rest = &haystack[idx + marker.len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u32>().ok()
    }
}

fn parse_cpp_param_value(
    template_type: Option<&str>,
    val_node: Option<Node<'_>>,
    src: &[u8],
) -> (ParamType, ParamValue) {
    let raw_val = val_node.map(|n| node_text(n, src).trim()).unwrap_or("");
    let ty_hint = template_type.unwrap_or("").replace(' ', "");

    // Vector / initializer list parameter
    if ty_hint.contains("vector<") || raw_val.contains("vector<") || raw_val.starts_with('{') {
        let brace_inner = extract_brace_contents(raw_val).unwrap_or("");
        let items = split_top_level_csv(brace_inner);

        if ty_hint.contains("bool") || (!items.is_empty() && items.iter().all(|s| *s == "true" || *s == "false"))
        {
            let vals = items.into_iter().map(|s| s == "true").collect();
            return (ParamType::BoolArray, ParamValue::BoolArray(vals));
        }
        if ty_hint.contains("int")
            || (!items.is_empty()
                && items
                    .iter()
                    .all(|s| s.parse::<i64>().is_ok()))
        {
            let vals = items
                .into_iter()
                .map(|s| {
                    s.parse::<i64>()
                        .unwrap_or(0)
                        .clamp(i32::MIN as i64, i32::MAX as i64) as i32
                })
                .collect();
            return (ParamType::IntArray, ParamValue::IntArray(vals));
        }
        if ty_hint.contains("double")
            || ty_hint.contains("float")
            || (!items.is_empty() && items.iter().all(|s| s.parse::<f64>().is_ok()))
        {
            let vals = items
                .into_iter()
                .map(|s| s.parse::<f64>().unwrap_or(0.0))
                .collect();
            return (ParamType::DoubleArray, ParamValue::DoubleArray(vals));
        }
        let vals = items
            .into_iter()
            .map(|s| unquote_cpp_string(s).unwrap_or_else(|| s.to_string()))
            .collect();
        return (ParamType::StringArray, ParamValue::StringArray(vals));
    }

    // Scalar parameter
    if ty_hint == "bool" || raw_val == "true" || raw_val == "false" {
        return (ParamType::Bool, ParamValue::Bool(raw_val == "true"));
    }

    if ty_hint.contains("string") {
        let s = val_node
            .and_then(|n| match eval_cpp_string(n, src) {
                CppStrEval::Literal(s) => Some(s),
                CppStrEval::NonLiteral(_) => None,
            })
            .unwrap_or_default();
        return (ParamType::String, ParamValue::String(s));
    }

    if let Some(n) = val_node {
        if let CppStrEval::Literal(s) = eval_cpp_string(n, src) {
            return (ParamType::String, ParamValue::String(s));
        }
    }

    // Unwrap `static_cast<...>(expr)`
    let unwrapped_num = unwrap_cpp_numeric_cast(raw_val);

    if ty_hint.contains("int") {
        let v = unwrapped_num
            .parse::<i64>()
            .unwrap_or(0)
            .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        return (ParamType::Int, ParamValue::Int(v));
    }

    if ty_hint == "double" || ty_hint == "float" {
        let v = unwrapped_num
            .trim_end_matches('f')
            .parse::<f64>()
            .unwrap_or(0.0);
        return (ParamType::Double, ParamValue::Double(v));
    }

    if !unwrapped_num.contains('.')
        && !unwrapped_num.contains('e')
        && !unwrapped_num.contains('E')
    {
        if let Ok(i) = unwrapped_num.parse::<i64>() {
            let clamped = i.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            return (ParamType::Int, ParamValue::Int(clamped));
        }
    }
    if let Ok(d) = unwrapped_num.trim_end_matches('f').parse::<f64>() {
        return (ParamType::Double, ParamValue::Double(d));
    }

    (ParamType::String, ParamValue::String(raw_val.to_string()))
}

fn unwrap_cpp_numeric_cast(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.starts_with("static_cast<") && trimmed.ends_with(')') {
        if let Some(open_paren) = trimmed.find('(') {
            return trimmed[open_paren + 1..trimmed.len() - 1].trim();
        }
    }
    trimmed
}

fn extract_brace_contents(raw: &str) -> Option<&str> {
    let open = raw.find('{')?;
    let close = raw.rfind('}')?;
    if close >= open + 1 {
        Some(&raw[open + 1..close])
    } else {
        Some("")
    }
}

fn split_top_level_csv(inner: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut in_quotes = false;
    let mut escape = false;
    let mut start = 0usize;

    for (idx, ch) in inner.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escape = true,
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                let piece = inner[start..idx].trim();
                if !piece.is_empty() {
                    items.push(piece);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        items.push(tail);
    }
    items
}

fn parse_cpp_duration_ms(node: Option<Node<'_>>, src: &[u8]) -> u32 {
    let Some(n) = node else {
        return 1000;
    };
    let compact: String = node_text(n, src)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();

    if let Some(ms) = extract_uint_inside(&compact, "milliseconds(") {
        return ms.max(1);
    }
    if let Some(sec) = extract_uint_inside(&compact, "seconds(") {
        if !compact.contains("milliseconds(")
            && !compact.contains("microseconds(")
            && !compact.contains("nanoseconds(")
        {
            return (sec * 1000).max(1);
        }
    }
    if let Some(us) = extract_uint_inside(&compact, "microseconds(") {
        return ((us as f64 / 1000.0).round() as u32).max(1);
    }

    // Chrono literals: `500ms`, `1s`, `0.5s`, `50000us`, `1min`
    if let Some(num) = compact.strip_suffix("ms") {
        if let Ok(v) = num.parse::<f64>() {
            return v.round().max(1.0) as u32;
        }
    } else if let Some(num) = compact.strip_suffix("us") {
        if let Ok(v) = num.parse::<f64>() {
            return (v / 1000.0).round().max(1.0) as u32;
        }
    } else if let Some(num) = compact.strip_suffix("min") {
        if let Ok(v) = num.parse::<f64>() {
            return (v * 60_000.0).round().max(1.0) as u32;
        }
    } else if let Some(num) = compact.strip_suffix('s') {
        if let Ok(v) = num.parse::<f64>() {
            return (v * 1000.0).round().max(1.0) as u32;
        }
    }

    1000
}

fn derive_cpp_timer_name(call_node: Node<'_>, cb_node: Option<Node<'_>>, src: &[u8], line: u32) -> String {
    if let Some(cb) = cb_node {
        let cb_txt = node_text(cb, src);
        if let Some(idx) = cb_txt.find("on_timer_") {
            let after = &cb_txt[idx + "on_timer_".len()..];
            let ident: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !ident.is_empty() {
                return ident;
            }
        }
    }

    if let Some(parent) = call_node.parent() {
        if parent.kind() == "assignment_expression" {
            if let Some(lhs) = parent.child_by_field_name("left") {
                let raw = node_text(lhs, src).trim();
                let member = raw.strip_prefix("this->").unwrap_or(raw).trim_end_matches('_');
                let clean = member
                    .strip_prefix("timer_")
                    .filter(|rest| !rest.is_empty())
                    .unwrap_or(member);
                if !clean.is_empty() && clean.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    return clean.to_string();
                }
            }
        }
    }

    format!("timer_{line}")
}

fn inspect_cpp_call(
    call_node: Node<'_>,
    src: &[u8],
    file: &str,
    aliases: &CppAliasMap,
    region_map: &RegionSpanMap,
    parsed_node: &mut ParsedNode,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(func_node) = call_node.child_by_field_name("function") else {
        return;
    };
    let Some(args_node) = call_node.child_by_field_name("arguments") else {
        return;
    };
    let Some(target) = extract_cpp_call_target(func_node, src) else {
        return;
    };

    let args = collect_cpp_args(args_node);
    let line = (call_node.start_position().row + 1) as u32;
    let loc = CodeLocation {
        file: file.to_string(),
        line,
    };
    let enclosing_region = region_map.region_at_line(line);
    let is_rclcpp_action = target
        .scope
        .as_deref()
        .is_some_and(|s| s.ends_with("rclcpp_action"));

    match target.method.as_str() {
        "create_publisher" if !is_rclcpp_action => {
            record_cpp_port(
                PortKind::Pub,
                target.template_arg.as_deref(),
                args.first().copied(),
                args.get(1).copied(),
                QosPreset::Default,
                src,
                aliases,
                loc,
                enclosing_region,
                parsed_node,
                diagnostics,
            );
        }
        "create_subscription" if !is_rclcpp_action => {
            record_cpp_port(
                PortKind::Sub,
                target.template_arg.as_deref(),
                args.first().copied(),
                args.get(1).copied(),
                QosPreset::Default,
                src,
                aliases,
                loc,
                enclosing_region,
                parsed_node,
                diagnostics,
            );
        }
        "create_service" if !is_rclcpp_action => {
            record_cpp_port(
                PortKind::SrvServer,
                target.template_arg.as_deref(),
                args.first().copied(),
                args.get(2).copied(),
                QosPreset::ServicesDefault,
                src,
                aliases,
                loc,
                enclosing_region,
                parsed_node,
                diagnostics,
            );
        }
        "create_server" if is_rclcpp_action => {
            record_cpp_port(
                PortKind::ActionServer,
                target.template_arg.as_deref(),
                args.get(1).copied(),
                None,
                QosPreset::Default,
                src,
                aliases,
                loc,
                enclosing_region,
                parsed_node,
                diagnostics,
            );
        }
        "create_client" if is_rclcpp_action => {
            record_cpp_port(
                PortKind::ActionClient,
                target.template_arg.as_deref(),
                args.get(1).copied(),
                None,
                QosPreset::Default,
                src,
                aliases,
                loc,
                enclosing_region,
                parsed_node,
                diagnostics,
            );
        }
        "create_client" => {
            record_cpp_port(
                PortKind::SrvClient,
                target.template_arg.as_deref(),
                args.first().copied(),
                args.get(1).copied(),
                QosPreset::ServicesDefault,
                src,
                aliases,
                loc,
                enclosing_region,
                parsed_node,
                diagnostics,
            );
        }
        "declare_parameter" => {
            let Some(name_node) = args.first().copied() else {
                return;
            };
            let (name, is_non_literal_name) = match eval_cpp_string(name_node, src) {
                CppStrEval::Literal(s) => (s, false),
                CppStrEval::NonLiteral(expr) => {
                    diagnostics.push(non_literal_warning("parameter", &expr, &loc));
                    ("?".to_string(), true)
                }
            };
            let (param_type, default) =
                parse_cpp_param_value(target.template_arg.as_deref(), args.get(1).copied(), src);
            parsed_node.params.push(ParsedParam {
                name,
                is_non_literal_name,
                param_type,
                default,
                code_location: loc,
                enclosing_user_region: enclosing_region,
            });
        }
        "create_wall_timer" => {
            let period_ms = parse_cpp_duration_ms(args.first().copied(), src);
            let name = derive_cpp_timer_name(call_node, args.get(1).copied(), src, line);
            parsed_node.timers.push(ParsedTimer {
                name,
                period_ms,
                code_location: loc,
                enclosing_user_region: enclosing_region,
            });
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn record_cpp_port(
    kind: PortKind,
    raw_type: Option<&str>,
    name_node: Option<Node<'_>>,
    qos_node: Option<Node<'_>>,
    default_qos: QosPreset,
    src: &[u8],
    aliases: &CppAliasMap,
    loc: CodeLocation,
    enclosing_user_region: Option<String>,
    parsed_node: &mut ParsedNode,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let type_str = raw_type.unwrap_or("Unknown");
    let (interface_type, resolved_ok) = aliases.resolve(type_str, kind);
    if !resolved_ok {
        diagnostics.push(Diagnostic {
            severity: DiagnosticSeverity::Warning,
            message: format!(
                "Could not resolve C++ interface type `{}` at {}:{} (using `{}`)",
                type_str.trim(),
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
        Some(nn) => match eval_cpp_string(nn, src) {
            CppStrEval::Literal(s) => (normalize_literal_channel_name(&s), false),
            CppStrEval::NonLiteral(expr) => {
                let label = match kind {
                    PortKind::Pub | PortKind::Sub => "topic",
                    PortKind::SrvServer | PortKind::SrvClient => "service",
                    PortKind::ActionServer | PortKind::ActionClient => "action",
                };
                diagnostics.push(non_literal_warning(label, &expr, &loc));
                ("?".to_string(), true)
            }
        },
        None => {
            diagnostics.push(non_literal_warning("channel", "<missing>", &loc));
            ("?".to_string(), true)
        }
    };

    let qos = parse_cpp_qos(qos_node, src, default_qos);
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
