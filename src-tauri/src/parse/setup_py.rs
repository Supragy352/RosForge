use streaming_iterator::StreamingIterator;
use tree_sitter::{Node, Parser, Query, QueryCursor};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonEntryPoint {
    pub executable: String,
    /// Package-relative `.py` source path, e.g. `my_pkg/talker.py` or `my_pkg/sub/talker.py`.
    pub rel_source: String,
    pub function: String,
}

/// Parses `setup.py` (and optional `setup.cfg`) for `console_scripts` entry points (`F5.1`),
/// mapping `'exec_name = pkg.module:main'` to `PythonEntryPoint`.
pub fn parse_setup_py_entry_points(setup_py_source: &str, setup_cfg_source: Option<&str>) -> Vec<PythonEntryPoint> {
    let mut results = Vec::new();

    let mut parser = Parser::new();
    let lang: tree_sitter::Language = tree_sitter_python::LANGUAGE.into();
    if parser.set_language(&lang).is_ok() {
        if let Some(tree) = parser.parse(setup_py_source, None) {
            let src = setup_py_source.as_bytes();
            let str_query = Query::new(&lang, "(string) @s").expect("valid string query");
            let mut cursor = QueryCursor::new();
            let mut matches = cursor.matches(&str_query, tree.root_node(), src);
            while let Some(m) = matches.next() {
                for cap in m.captures {
                    if let Some(lit) = unquote_simple_py_str(cap.node, src) {
                        if let Some(ep) = parse_console_script_spec(&lit) {
                            if !results.iter().any(|r: &PythonEntryPoint| r.executable == ep.executable) {
                                results.push(ep);
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some(cfg) = setup_cfg_source {
        let mut in_console_scripts = false;
        for raw_line in cfg.lines() {
            let trimmed = raw_line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                in_console_scripts = trimmed == "[options.entry_points]";
                continue;
            }
            if in_console_scripts && trimmed.contains('=') && trimmed.contains(':') {
                if let Some(ep) = parse_console_script_spec(trimmed) {
                    if !results.iter().any(|r| r.executable == ep.executable) {
                        results.push(ep);
                    }
                }
            }
        }
    }

    results
}

fn unquote_simple_py_str(node: Node<'_>, src: &[u8]) -> Option<String> {
    let raw = node.utf8_text(src).ok()?.trim();
    let stripped = raw.trim_start_matches(['r', 'R', 'u', 'U']);
    let inner = stripped
        .strip_prefix("'''")
        .and_then(|s| s.strip_suffix("'''"))
        .or_else(|| stripped.strip_prefix("\"\"\"").and_then(|s| s.strip_suffix("\"\"\"")))
        .or_else(|| stripped.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        .or_else(|| stripped.strip_prefix('"').and_then(|s| s.strip_suffix('"')))?;
    Some(inner.to_string())
}

pub fn parse_console_script_spec(spec: &str) -> Option<PythonEntryPoint> {
    let (lhs, rhs) = spec.split_once('=')?;
    let exec = lhs.trim();
    if exec.is_empty()
        || !exec
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return None;
    }

    let (mod_path, func) = rhs.trim().split_once(':')?;
    let mod_trimmed = mod_path.trim();
    let func_trimmed = func.trim();
    if mod_trimmed.is_empty()
        || func_trimmed.is_empty()
        || !mod_trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        || !func_trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }

    let rel_source = format!("{}.py", mod_trimmed.replace('.', "/"));
    Some(PythonEntryPoint {
        executable: exec.to_string(),
        rel_source,
        function: func_trimmed.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_console_scripts() {
        let eps = parse_setup_py_entry_points(
            "setup(entry_points={'console_scripts': ['talker = demo.talker:main', \"sub=demo.nodes.sub:run\"]})",
            None,
        );
        assert_eq!(eps.len(), 2);
        assert_eq!((eps[0].executable.as_str(), eps[0].rel_source.as_str()), ("talker", "demo/talker.py"));
        assert_eq!((eps[1].rel_source.as_str(), eps[1].function.as_str()), ("demo/nodes/sub.py", "run"));
        assert!(parse_console_script_spec("bad name = x:y").is_none());
        assert!(parse_console_script_spec("x = mod").is_none());
    }
}
