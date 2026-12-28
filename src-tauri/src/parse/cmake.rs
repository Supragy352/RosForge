use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CmakeExecutableTarget {
    pub executable: String,
    /// Package-relative C++ source paths (e.g. `["src/talker.cpp"]`).
    pub sources: Vec<String>,
}

/// Parses `CMakeLists.txt` for `project(...)`, `set(...)`, `add_executable(...)`, and
/// `add_library(...)` + `rclcpp_components_register_node(...)` targets (`F5.1`).
pub fn parse_cmakelists_targets(cmake_source: &str) -> Vec<CmakeExecutableTarget> {
    let commands = tokenize_cmake_commands(cmake_source);
    let mut vars: HashMap<String, Vec<String>> = HashMap::new();
    let mut libraries: HashMap<String, Vec<String>> = HashMap::new();
    let mut executables: Vec<CmakeExecutableTarget> = Vec::new();

    for (cmd_name, raw_args) in commands {
        let lower = cmd_name.to_ascii_lowercase();
        let args = expand_cmake_args(&raw_args, &vars);

        match lower.as_str() {
            "project" => {
                if let Some(proj_name) = args.first() {
                    vars.insert("PROJECT_NAME".to_string(), vec![proj_name.clone()]);
                }
            }
            "set" => {
                if args.len() >= 2 {
                    vars.insert(args[0].clone(), args[1..].to_vec());
                }
            }
            "add_executable" => {
                if args.len() >= 2 {
                    let exec = args[0].clone();
                    let sources: Vec<String> = args[1..]
                        .iter()
                        .filter(|a| {
                            !matches!(
                                a.as_str(),
                                "WIN32" | "MACOSX_BUNDLE" | "EXCLUDE_FROM_ALL" | "IMPORTED" | "ALIAS"
                            )
                        })
                        .filter(|a| is_cpp_source_arg(a))
                        .map(|a| a.trim_start_matches("./").to_string())
                        .collect();
                    if !sources.is_empty() && !executables.iter().any(|e| e.executable == exec) {
                        executables.push(CmakeExecutableTarget {
                            executable: exec,
                            sources,
                        });
                    }
                }
            }
            "add_library" => {
                if args.len() >= 2 {
                    let lib = args[0].clone();
                    let sources: Vec<String> = args[1..]
                        .iter()
                        .filter(|a| {
                            !matches!(
                                a.as_str(),
                                "STATIC" | "SHARED" | "MODULE" | "OBJECT" | "INTERFACE" | "IMPORTED" | "ALIAS" | "EXCLUDE_FROM_ALL"
                            )
                        })
                        .filter(|a| is_cpp_source_arg(a))
                        .map(|a| a.trim_start_matches("./").to_string())
                        .collect();
                    if !sources.is_empty() {
                        libraries.insert(lib, sources);
                    }
                }
            }
            "rclcpp_components_register_node" => {
                if let Some(lib_name) = args.first() {
                    let mut exec_name: Option<String> = None;
                    let mut i = 1;
                    while i < args.len() {
                        if args[i] == "EXECUTABLE" && i + 1 < args.len() {
                            exec_name = Some(args[i + 1].clone());
                            break;
                        }
                        i += 1;
                    }
                    if let (Some(exec), Some(srcs)) = (exec_name, libraries.get(lib_name)) {
                        if !executables.iter().any(|e| e.executable == exec) {
                            executables.push(CmakeExecutableTarget {
                                executable: exec,
                                sources: srcs.clone(),
                            });
                        }
                    }
                }
            }
            _ => {}
        }
    }

    executables
}

fn is_cpp_source_arg(arg: &str) -> bool {
    let lower = arg.to_ascii_lowercase();
    lower.ends_with(".cpp")
        || lower.ends_with(".cc")
        || lower.ends_with(".cxx")
        || lower.ends_with(".c++")
}

fn expand_cmake_args(raw_args: &[String], vars: &HashMap<String, Vec<String>>) -> Vec<String> {
    let mut out = Vec::with_capacity(raw_args.len());
    for raw in raw_args {
        if let Some(var_name) = raw.strip_prefix("${").and_then(|s| s.strip_suffix('}')) {
            if let Some(vals) = vars.get(var_name) {
                out.extend(vals.iter().cloned());
                continue;
            }
        }
        let mut expanded = raw.clone();
        for (k, vals) in vars {
            let token = format!("${{{k}}}");
            if expanded.contains(&token) {
                expanded = expanded.replace(&token, &vals.join(" "));
            }
        }
        out.push(expanded);
    }
    out
}

fn tokenize_cmake_commands(source: &str) -> Vec<(String, Vec<String>)> {
    // Strip `#` comments outside double quotes
    let mut cleaned = String::with_capacity(source.len());
    for line in source.lines() {
        let mut in_quotes = false;
        let mut escape = false;
        for ch in line.chars() {
            if escape {
                cleaned.push(ch);
                escape = false;
                continue;
            }
            match ch {
                '\\' if in_quotes => {
                    cleaned.push(ch);
                    escape = true;
                }
                '"' => {
                    in_quotes = !in_quotes;
                    cleaned.push(ch);
                }
                '#' if !in_quotes => break,
                _ => cleaned.push(ch),
            }
        }
        cleaned.push('\n');
    }

    let mut commands = Vec::new();
    let chars: Vec<char> = cleaned.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let name_start = i;
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
            i += 1;
        }
        if i == name_start {
            i += 1;
            continue;
        }
        let cmd_name: String = chars[name_start..i].iter().collect();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() || chars[i] != '(' {
            continue;
        }
        i += 1; // consume '('

        let mut depth = 1i32;
        let mut args = Vec::new();
        let mut cur = String::new();
        let mut in_quotes = false;
        let mut escape = false;

        while i < chars.len() && depth > 0 {
            let ch = chars[i];
            i += 1;
            if escape {
                cur.push(ch);
                escape = false;
                continue;
            }
            if in_quotes {
                match ch {
                    '\\' => escape = true,
                    '"' => {
                        in_quotes = false;
                        args.push(std::mem::take(&mut cur));
                    }
                    _ => cur.push(ch),
                }
            } else {
                match ch {
                    '"' => {
                        if !cur.is_empty() {
                            args.push(std::mem::take(&mut cur));
                        }
                        in_quotes = true;
                    }
                    '(' => {
                        depth += 1;
                        cur.push(ch);
                    }
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            if !cur.is_empty() {
                                args.push(std::mem::take(&mut cur));
                            }
                            break;
                        } else {
                            cur.push(ch);
                        }
                    }
                    c if c.is_whitespace() => {
                        if !cur.is_empty() {
                            args.push(std::mem::take(&mut cur));
                        }
                    }
                    _ => cur.push(ch),
                }
            }
        }

        commands.push((cmd_name, args));
    }

    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_executables_vars_and_components() {
        let t = parse_cmakelists_targets(r#"
project(demo)
set(SRCS src/a.cpp src/b.cpp)
add_executable(talker ${SRCS})  # comment
add_executable(${PROJECT_NAME}_node ./src/node.cc)
add_library(comp SHARED src/comp.cpp)
rclcpp_components_register_node(comp PLUGIN "demo::Comp" EXECUTABLE comp_node)
install(DIRECTORY launch DESTINATION share/${PROJECT_NAME})
"#);
        let names: Vec<_> = t.iter().map(|e| e.executable.as_str()).collect();
        assert_eq!(names, ["talker", "demo_node", "comp_node"]);
        assert_eq!(t[0].sources, ["src/a.cpp", "src/b.cpp"]);
        assert_eq!(t[1].sources, ["src/node.cc"]);
        assert_eq!(t[2].sources, ["src/comp.cpp"]);
        assert!(parse_cmakelists_targets("install(DIRECTORY urdf DESTINATION share)").is_empty());
    }
}
