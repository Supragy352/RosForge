use crate::codegen::behaviors::{
    invalid_field_keys, is_valid_field_path, normalize_input_field, normalize_output_field,
    parse_field_math_expr,
};
use crate::model::{
    Behavior, ChannelKind, Diagnostic, DiagnosticSeverity, NodeOwnership, ParamType, ParamValue,
    PortKind, Project, QosDurability, QosPreset, QosReliability, RosChannel, RosNode,
};
use std::collections::{HashMap, HashSet};

const CPP_KEYWORDS: &[&str] = &[
    "alignas", "alignof", "and", "and_eq", "asm", "auto", "bitand", "bitor", "bool", "break",
    "case", "catch", "char", "char8_t", "char16_t", "char32_t", "class", "compl", "concept",
    "const", "consteval", "constexpr", "constinit", "const_cast", "continue", "co_await",
    "co_return", "co_yield", "decltype", "default", "delete", "do", "double", "dynamic_cast",
    "else", "enum", "explicit", "export", "extern", "false", "float", "for", "friend", "goto",
    "if", "inline", "int", "long", "mutable", "namespace", "new", "noexcept", "not", "not_eq",
    "nullptr", "operator", "or", "or_eq", "private", "protected", "public", "register",
    "reinterpret_cast", "requires", "return", "short", "signed", "sizeof", "static",
    "static_assert", "static_cast", "struct", "switch", "template", "this", "thread_local",
    "throw", "true", "try", "typedef", "typeid", "typename", "union", "unsigned", "using",
    "virtual", "void", "volatile", "wchar_t", "while", "xor", "xor_eq",
];

const PYTHON_KEYWORDS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class",
    "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global",
    "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return",
    "try", "while", "with", "yield",
];

/// ROS 2 package name rule: `[a-z][a-z0-9_]*` (REP-144).
pub fn is_valid_package_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !name.contains("__")
        && !name.ends_with('_')
}

/// ROS 2 node name rule: non-empty `[a-zA-Z_][a-zA-Z0-9_]*`, not starting with `__`.
pub fn is_valid_node_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') || name.starts_with("__") {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Valid executable name (no whitespace, ASCII identifier-like).
pub fn is_valid_executable_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Valid C++ / Python class identifier (excluding language keywords).
pub fn is_valid_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return false;
    }
    !CPP_KEYWORDS.contains(&name) && !PYTHON_KEYWORDS.contains(&name)
}

/// Valid ROS 2 topic / service / action name (must start with `/`, slash-separated valid tokens).
pub fn is_valid_ros_channel_name(name: &str) -> bool {
    if !name.starts_with('/') || name == "/" || name.ends_with('/') || name.contains("//") {
        return false;
    }
    name[1..].split('/').all(|seg| {
        let mut chars = seg.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        if !(first.is_ascii_alphabetic() || first == '_') || seg.starts_with("__") {
            return false;
        }
        chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Valid optional ROS 2 namespace (empty or `/` followed by valid segments).
pub fn is_valid_namespace(ns: &str) -> bool {
    if ns.is_empty() || ns == "/" {
        return true;
    }
    is_valid_ros_channel_name(ns)
}

/// Valid ROS 2 interface type string matching `kind`:
/// - Topic -> `<pkg>/msg/<TypeName>`
/// - Service -> `<pkg>/srv/<TypeName>`
/// - Action -> `<pkg>/action/<TypeName>`
pub fn is_valid_interface_type(interface_type: &str, kind: ChannelKind) -> bool {
    let parts: Vec<&str> = interface_type.split('/').collect();
    if parts.len() != 3 {
        return false;
    }
    let expected_mid = match kind {
        ChannelKind::Topic => "msg",
        ChannelKind::Service => "srv",
        ChannelKind::Action => "action",
    };
    if parts[1] != expected_mid {
        return false;
    }
    if !is_valid_package_name(parts[0]) {
        return false;
    }
    let mut chars = parts[2].chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_uppercase() && chars.all(|c| c.is_ascii_alphanumeric())
}

/// Valid ROS 2 parameter name (dot-separated identifier segments).
pub fn is_valid_param_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    name.split('.').all(|seg| {
        let mut chars = seg.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        (first.is_ascii_alphabetic() || first == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

pub fn param_default_matches_type(param_type: ParamType, default: &ParamValue) -> bool {
    matches!(
        (param_type, default),
        (ParamType::Bool, ParamValue::Bool(_))
            | (ParamType::Int, ParamValue::Int(_))
            | (ParamType::Double, ParamValue::Double(_))
            | (ParamType::String, ParamValue::String(_))
            | (ParamType::BoolArray, ParamValue::BoolArray(_))
            | (ParamType::IntArray, ParamValue::IntArray(_))
            | (ParamType::DoubleArray, ParamValue::DoubleArray(_))
            | (ParamType::StringArray, ParamValue::StringArray(_))
    )
}

fn port_matches_channel(port_kind: PortKind, channel_kind: ChannelKind) -> bool {
    matches!(
        (port_kind, channel_kind),
        (PortKind::Pub | PortKind::Sub, ChannelKind::Topic)
            | (PortKind::SrvServer | PortKind::SrvClient, ChannelKind::Service)
            | (
                PortKind::ActionServer | PortKind::ActionClient,
                ChannelKind::Action
            )
    )
}

fn resolve_qos(qos: &QosPreset) -> (QosReliability, QosDurability) {
    match qos {
        QosPreset::Default | QosPreset::ServicesDefault | QosPreset::SystemDefault => {
            (QosReliability::Reliable, QosDurability::Volatile)
        }
        QosPreset::SensorData => (QosReliability::BestEffort, QosDurability::Volatile),
        QosPreset::Custom(c) => (c.reliability, c.durability),
    }
}

fn diag(
    severity: DiagnosticSeverity,
    message: impl Into<String>,
    target_id: Option<String>,
) -> Diagnostic {
    Diagnostic {
        severity,
        message: message.into(),
        target_id,
        file: None,
        line: None,
    }
}

pub fn has_errors(diagnostics: &[Diagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|d| d.severity == DiagnosticSeverity::Error)
}

#[derive(Clone, Copy)]
enum BehaviorHost {
    Port(PortKind),
    Timer,
}

fn validate_behavior(
    behavior: &Behavior,
    host: BehaviorHost,
    target_id: &str,
    node: &RosNode,
    host_channel: Option<&RosChannel>,
    channels_by_id: &HashMap<&str, &RosChannel>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    // Verify template is allowed on this host kind
    let compatible = matches!(
        (host, behavior),
        (
            BehaviorHost::Port(PortKind::Sub),
            Behavior::LogMessage { .. }
                | Behavior::Republish { .. }
                | Behavior::FieldMath { .. }
                | Behavior::Threshold { .. }
        ) | (
            BehaviorHost::Timer,
            Behavior::PublishConstant { .. } | Behavior::Waveform { .. }
        ) | (
            BehaviorHost::Port(PortKind::SrvServer),
            Behavior::EchoService { .. }
        ) | (
            BehaviorHost::Port(PortKind::ActionServer),
            Behavior::FakeAction { .. }
        )
    );

    if !compatible {
        diagnostics.push(diag(
            DiagnosticSeverity::Error,
            format!(
                "Behavior template on node '{}' is not compatible with this port/timer kind.",
                node.name
            ),
            Some(target_id.to_string()),
        ));
        return;
    }

    let find_pub_channel = |pub_port_id: &str| -> Option<&RosChannel> {
        let pub_port = node
            .ports
            .iter()
            .find(|p| p.id == pub_port_id && p.kind == PortKind::Pub)?;
        channels_by_id.get(pub_port.channel_id.as_str()).copied()
    };

    match behavior {
        Behavior::LogMessage { fields, .. } => {
            for f in fields {
                if !is_valid_field_path(normalize_input_field(f)) {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Error,
                        format!(
                            "Log message behavior on node '{}' has invalid field path '{}'.",
                            node.name, f
                        ),
                        Some(target_id.to_string()),
                    ));
                }
            }
        }
        Behavior::Republish {
            target_port_id,
            throttle_hz,
        } => {
            match find_pub_channel(target_port_id) {
                None => diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Republish behavior on node '{}' must target a publisher port on the same node.",
                        node.name
                    ),
                    Some(target_id.to_string()),
                )),
                Some(pub_ch) => {
                    if let Some(sub_ch) = host_channel {
                        if pub_ch.interface_type != sub_ch.interface_type {
                            diagnostics.push(diag(
                                DiagnosticSeverity::Error,
                                format!(
                                    "Republish behavior on node '{}' requires matching message types (sub '{}' vs pub '{}').",
                                    node.name, sub_ch.interface_type, pub_ch.interface_type
                                ),
                                Some(target_id.to_string()),
                            ));
                        }
                    }
                }
            }
            if let Some(hz) = throttle_hz {
                if !hz.is_finite() || *hz <= 0.0 {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Error,
                        format!(
                            "Republish throttle_hz on node '{}' must be a finite number > 0.",
                            node.name
                        ),
                        Some(target_id.to_string()),
                    ));
                }
            }
        }
        Behavior::PublishConstant {
            target_port_id,
            fields,
        } => {
            if find_pub_channel(target_port_id).is_none() {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Publish constant behavior on node '{}' must target a publisher port on the same node.",
                        node.name
                    ),
                    Some(target_id.to_string()),
                ));
            }
            for bad in invalid_field_keys(fields) {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Publish constant behavior on node '{}' has invalid field path '{}'.",
                        node.name, bad
                    ),
                    Some(target_id.to_string()),
                ));
            }
        }
        Behavior::Waveform {
            target_port_id,
            field,
            amplitude,
            frequency_hz,
            step,
            ..
        } => {
            if find_pub_channel(target_port_id).is_none() {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Waveform behavior on node '{}' must target a publisher port on the same node.",
                        node.name
                    ),
                    Some(target_id.to_string()),
                ));
            }
            if !is_valid_field_path(normalize_output_field(field)) {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Waveform behavior on node '{}' has invalid target field '{}'.",
                        node.name, field
                    ),
                    Some(target_id.to_string()),
                ));
            }
            if !amplitude.is_finite() || !frequency_hz.is_finite() || !step.is_finite() {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Waveform behavior on node '{}' has non-finite numeric parameters.",
                        node.name
                    ),
                    Some(target_id.to_string()),
                ));
            }
        }
        Behavior::FieldMath {
            target_port_id,
            output_field,
            expression,
        } => {
            if find_pub_channel(target_port_id).is_none() {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Field math behavior on node '{}' must target a publisher port on the same node.",
                        node.name
                    ),
                    Some(target_id.to_string()),
                ));
            }
            if !is_valid_field_path(normalize_output_field(output_field)) {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Field math behavior on node '{}' has invalid output field '{}'.",
                        node.name, output_field
                    ),
                    Some(target_id.to_string()),
                ));
            }
            if let Err(err) = parse_field_math_expr(expression) {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Field math expression on node '{}' is invalid: {err}",
                        node.name
                    ),
                    Some(target_id.to_string()),
                ));
            }
        }
        Behavior::Threshold {
            target_port_id,
            input_field,
            value,
            ..
        } => {
            match find_pub_channel(target_port_id) {
                None => diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Threshold behavior on node '{}' must target a publisher port on the same node.",
                        node.name
                    ),
                    Some(target_id.to_string()),
                )),
                Some(pub_ch) => {
                    if pub_ch.interface_type != "std_msgs/msg/Bool" {
                        diagnostics.push(diag(
                            DiagnosticSeverity::Warning,
                            format!(
                                "Threshold behavior on node '{}' targets '{}' (expected 'std_msgs/msg/Bool').",
                                node.name, pub_ch.interface_type
                            ),
                            Some(target_id.to_string()),
                        ));
                    }
                }
            }
            if !is_valid_field_path(normalize_input_field(input_field)) {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Threshold behavior on node '{}' has invalid input field '{}'.",
                        node.name, input_field
                    ),
                    Some(target_id.to_string()),
                ));
            }
            if !value.is_finite() {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Threshold value on node '{}' must be finite.",
                        node.name
                    ),
                    Some(target_id.to_string()),
                ));
            }
        }
        Behavior::EchoService { fields } => {
            for bad in invalid_field_keys(fields) {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Echo service behavior on node '{}' has invalid response field path '{}'.",
                        node.name, bad
                    ),
                    Some(target_id.to_string()),
                ));
            }
        }
        Behavior::FakeAction { steps, .. } => {
            if *steps == 0 {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Fake action behavior on node '{}' must have steps >= 1.",
                        node.name
                    ),
                    Some(target_id.to_string()),
                ));
            }
        }
    }
}

/// Validates the entire project model, returning all errors (F1.19) and warnings (F1.20).
pub fn validate_project(project: &Project) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    // 1. Channels validation
    let mut channels_by_id: HashMap<&str, &RosChannel> = HashMap::new();
    let mut seen_channels: HashSet<(u8, &str)> = HashSet::new();

    for ch in &project.channels {
        channels_by_id.insert(ch.id.as_str(), ch);

        if ch.name == "?" {
            // Non-literal channel name surfaced by M4 parser (F4.4): warn per attached port below, do not block codegen.
        } else if !is_valid_ros_channel_name(&ch.name) {
            diagnostics.push(diag(
                DiagnosticSeverity::Error,
                format!(
                    "Invalid ROS channel name '{}': must start with '/' and contain valid identifier segments.",
                    ch.name
                ),
                Some(ch.id.clone()),
            ));
        }

        let kind_tag = match ch.kind {
            ChannelKind::Topic => 0,
            ChannelKind::Service => 1,
            ChannelKind::Action => 2,
        };
        if ch.name != "?" && !seen_channels.insert((kind_tag, ch.name.as_str())) {
            diagnostics.push(diag(
                DiagnosticSeverity::Error,
                format!("Duplicate channel '{}' of the same kind.", ch.name),
                Some(ch.id.clone()),
            ));
        }

        if ch.interface_type.trim().is_empty() {
            diagnostics.push(diag(
                DiagnosticSeverity::Error,
                format!("Channel '{}' is missing an interface type.", ch.name),
                Some(ch.id.clone()),
            ));
        } else if !is_valid_interface_type(&ch.interface_type, ch.kind) {
            let expected = match ch.kind {
                ChannelKind::Topic => "<pkg>/msg/<Type>",
                ChannelKind::Service => "<pkg>/srv/<Type>",
                ChannelKind::Action => "<pkg>/action/<Type>",
            };
            diagnostics.push(diag(
                DiagnosticSeverity::Error,
                format!(
                    "Channel '{}' has invalid interface type '{}' (expected {}).",
                    ch.name, ch.interface_type, expected
                ),
                Some(ch.id.clone()),
            ));
        } else if ch.interface_type.starts_with("unknown_interfaces/") {
            diagnostics.push(diag(
                DiagnosticSeverity::Warning,
                format!(
                    "Channel '{}' uses unresolved interface type '{}'; pick the ROS 2 package type in the Inspector.",
                    ch.name, ch.interface_type
                ),
                Some(ch.id.clone()),
            ));
        }
    }

    // Track per-channel port attachments for F1.20 warnings & QoS checks
    struct AttachedPort<'a> {
        node_name: &'a str,
        port_id: &'a str,
        kind: PortKind,
        qos: &'a QosPreset,
    }
    let mut channel_ports: HashMap<&str, Vec<AttachedPort<'_>>> = HashMap::new();

    // 2. Packages & nodes validation
    let mut seen_pkg_names: HashSet<&str> = HashSet::new();

    for pkg in &project.packages {
        if !is_valid_package_name(&pkg.name) {
            diagnostics.push(diag(
                DiagnosticSeverity::Error,
                format!(
                    "Invalid package name '{}': must match [a-z][a-z0-9_]* without double or trailing underscores.",
                    pkg.name
                ),
                Some(pkg.id.clone()),
            ));
        }

        if !seen_pkg_names.insert(pkg.name.as_str()) {
            diagnostics.push(diag(
                DiagnosticSeverity::Error,
                format!("Duplicate package name '{}'.", pkg.name),
                Some(pkg.id.clone()),
            ));
        }

        let mut seen_node_names: HashSet<&str> = HashSet::new();
        let mut seen_executables: HashSet<&str> = HashSet::new();

        for node in &pkg.nodes {
            if !is_valid_node_name(&node.name) {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Invalid node name '{}' in package '{}'.",
                        node.name, pkg.name
                    ),
                    Some(node.id.clone()),
                ));
            }
            if !seen_node_names.insert(node.name.as_str()) {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Duplicate node name '{}' in package '{}'.",
                        node.name, pkg.name
                    ),
                    Some(node.id.clone()),
                ));
            }

            if !is_valid_executable_name(&node.executable) {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Invalid executable name '{}' on node '{}' in package '{}'.",
                        node.executable, node.name, pkg.name
                    ),
                    Some(node.id.clone()),
                ));
            }
            if !seen_executables.insert(node.executable.as_str()) {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Duplicate executable name '{}' in package '{}'.",
                        node.executable, pkg.name
                    ),
                    Some(node.id.clone()),
                ));
            }

            if !is_valid_identifier(&node.class_name) {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Invalid class name '{}' on node '{}': must be a valid C++/Python identifier and not a keyword.",
                        node.class_name, node.name
                    ),
                    Some(node.id.clone()),
                ));
            }

            if !is_valid_namespace(&node.namespace) {
                diagnostics.push(diag(
                    DiagnosticSeverity::Error,
                    format!(
                        "Invalid namespace '{}' on node '{}'.",
                        node.namespace, node.name
                    ),
                    Some(node.id.clone()),
                ));
            }

            // Ports
            for port in &node.ports {
                match channels_by_id.get(port.channel_id.as_str()).copied() {
                    None => {
                        diagnostics.push(diag(
                            DiagnosticSeverity::Error,
                            format!(
                                "Port on node '{}' references missing channel '{}'.",
                                node.name, port.channel_id
                            ),
                            Some(port.id.clone()),
                        ));
                    }
                    Some(ch) => {
                        if !port_matches_channel(port.kind, ch.kind) {
                            diagnostics.push(diag(
                                DiagnosticSeverity::Error,
                                format!(
                                    "Port on node '{}' has incompatible kind for channel '{}'.",
                                    node.name, ch.name
                                ),
                                Some(port.id.clone()),
                            ));
                        } else {
                            channel_ports
                                .entry(port.channel_id.as_str())
                                .or_default()
                                .push(AttachedPort {
                                    node_name: node.name.as_str(),
                                    port_id: port.id.as_str(),
                                    kind: port.kind,
                                    qos: &port.qos,
                                });
                        }
                        if ch.name == "?" {
                            diagnostics.push(Diagnostic {
                                severity: DiagnosticSeverity::Warning,
                                message: format!(
                                    "Port on node '{}' uses a non-literal channel name ('?') in source code.",
                                    node.name
                                ),
                                target_id: Some(port.id.clone()),
                                file: port.code_location.as_ref().map(|c| c.file.clone()),
                                line: port.code_location.as_ref().map(|c| c.line),
                            });
                        }
                        if let Some(ref behavior) = port.behavior {
                            validate_behavior(
                                behavior,
                                BehaviorHost::Port(port.kind),
                                &port.id,
                                node,
                                Some(ch),
                                &channels_by_id,
                                &mut diagnostics,
                            );
                        }
                    }
                }
            }

            // Params
            let mut seen_params: HashSet<&str> = HashSet::new();
            for param in &node.params {
                if param.name == "?" && param.origin == crate::model::ItemOrigin::Code {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Warning,
                        format!(
                            "Parameter on node '{}' uses a non-literal name ('?') in source code.",
                            node.name
                        ),
                        Some(param.id.clone()),
                    ));
                    continue;
                }
                if !is_valid_param_name(&param.name) {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Error,
                        format!(
                            "Invalid parameter name '{}' on node '{}'.",
                            param.name, node.name
                        ),
                        Some(param.id.clone()),
                    ));
                }
                if !seen_params.insert(param.name.as_str()) {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Error,
                        format!(
                            "Duplicate parameter '{}' on node '{}'.",
                            param.name, node.name
                        ),
                        Some(param.id.clone()),
                    ));
                }
                if !param_default_matches_type(param.param_type, &param.default) {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Error,
                        format!(
                            "Parameter '{}' on node '{}' has a default value that does not match its declared type.",
                            param.name, node.name
                        ),
                        Some(param.id.clone()),
                    ));
                }
            }

            // Timers
            let mut seen_timers: HashSet<&str> = HashSet::new();
            for timer in &node.timers {
                if !is_valid_identifier(&timer.name) {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Error,
                        format!(
                            "Invalid timer name '{}' on node '{}': must be a valid identifier.",
                            timer.name, node.name
                        ),
                        Some(timer.id.clone()),
                    ));
                }
                if !seen_timers.insert(timer.name.as_str()) {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Error,
                        format!(
                            "Duplicate timer '{}' on node '{}'.",
                            timer.name, node.name
                        ),
                        Some(timer.id.clone()),
                    ));
                }
                if timer.period_ms == 0 {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Error,
                        format!(
                            "Timer '{}' on node '{}' must have period > 0 ms.",
                            timer.name, node.name
                        ),
                        Some(timer.id.clone()),
                    ));
                }
                if let Some(ref behavior) = timer.behavior {
                    validate_behavior(
                        behavior,
                        BehaviorHost::Timer,
                        &timer.id,
                        node,
                        None,
                        &channels_by_id,
                        &mut diagnostics,
                    );
                } else if node.ownership == NodeOwnership::Generated {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Warning,
                        format!(
                            "Timer '{}' on generated node '{}' has no behavior configured (will emit TODO stub).",
                            timer.name, node.name
                        ),
                        Some(timer.id.clone()),
                    ));
                }
            }
        }
    }

    // 3. Channel connectivity & QoS compatibility warnings (F1.20)
    for ch in &project.channels {
        let attached = channel_ports
            .get(ch.id.as_str())
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        match ch.kind {
            ChannelKind::Topic => {
                let pubs: Vec<&AttachedPort<'_>> = attached
                    .iter()
                    .filter(|p| p.kind == PortKind::Pub)
                    .collect();
                let subs: Vec<&AttachedPort<'_>> = attached
                    .iter()
                    .filter(|p| p.kind == PortKind::Sub)
                    .collect();

                if !subs.is_empty() && pubs.is_empty() {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Warning,
                        format!("Topic '{}' has subscriber(s) but no publisher.", ch.name),
                        Some(ch.id.clone()),
                    ));
                } else if !pubs.is_empty() && subs.is_empty() {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Warning,
                        format!("Topic '{}' has publisher(s) but no subscriber.", ch.name),
                        Some(ch.id.clone()),
                    ));
                }

                for pub_port in &pubs {
                    let (pub_rel, pub_dur) = resolve_qos(pub_port.qos);
                    for sub_port in &subs {
                        let (sub_rel, sub_dur) = resolve_qos(sub_port.qos);
                        if pub_rel == QosReliability::BestEffort
                            && sub_rel == QosReliability::Reliable
                        {
                            diagnostics.push(diag(
                                DiagnosticSeverity::Warning,
                                format!(
                                    "QoS mismatch on '{}': publisher '{}' uses best_effort while subscriber '{}' requires reliable.",
                                    ch.name, pub_port.node_name, sub_port.node_name
                                ),
                                Some(sub_port.port_id.to_string()),
                            ));
                        }
                        if pub_dur == QosDurability::Volatile
                            && sub_dur == QosDurability::TransientLocal
                        {
                            diagnostics.push(diag(
                                DiagnosticSeverity::Warning,
                                format!(
                                    "QoS durability mismatch on '{}': publisher '{}' is volatile while subscriber '{}' requires transient_local.",
                                    ch.name, pub_port.node_name, sub_port.node_name
                                ),
                                Some(sub_port.port_id.to_string()),
                            ));
                        }
                    }
                }
            }
            ChannelKind::Service => {
                let servers = attached
                    .iter()
                    .filter(|p| p.kind == PortKind::SrvServer)
                    .count();
                let clients = attached
                    .iter()
                    .filter(|p| p.kind == PortKind::SrvClient)
                    .count();

                if clients > 0 && servers == 0 {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Warning,
                        format!("Service '{}' has client(s) but no server.", ch.name),
                        Some(ch.id.clone()),
                    ));
                }
                if servers > 1 {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Warning,
                        format!(
                            "Service '{}' has {} servers (expected at most 1).",
                            ch.name, servers
                        ),
                        Some(ch.id.clone()),
                    ));
                }
            }
            ChannelKind::Action => {
                let servers = attached
                    .iter()
                    .filter(|p| p.kind == PortKind::ActionServer)
                    .count();
                let clients = attached
                    .iter()
                    .filter(|p| p.kind == PortKind::ActionClient)
                    .count();

                if clients > 0 && servers == 0 {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Warning,
                        format!("Action '{}' has client(s) but no server.", ch.name),
                        Some(ch.id.clone()),
                    ));
                }
                if servers > 1 {
                    diagnostics.push(diag(
                        DiagnosticSeverity::Warning,
                        format!(
                            "Action '{}' has {} servers (expected at most 1).",
                            ch.name, servers
                        ),
                        Some(ch.id.clone()),
                    ));
                }
            }
        }
    }

    diagnostics
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        CustomQos, ItemOrigin, Maintainer, Package, PackageLang, Param, Port, QosHistory,
        RosChannel, RosNode,
    };
    use crate::project::build_talker_listener_example;

    #[test]
    fn name_validation_rules() {
        assert!(is_valid_package_name("my_pkg_1"));
        assert!(!is_valid_package_name("MyPkg"));
        assert!(!is_valid_package_name("1pkg"));
        assert!(!is_valid_package_name("pkg__a"));
        assert!(!is_valid_package_name("pkg_"));

        assert!(is_valid_node_name("talker_1"));
        assert!(!is_valid_node_name("1talker"));
        assert!(!is_valid_node_name("__hidden"));

        assert!(is_valid_ros_channel_name("/chatter"));
        assert!(is_valid_ros_channel_name("/robot_1/cmd_vel"));
        assert!(!is_valid_ros_channel_name("chatter"));
        assert!(!is_valid_ros_channel_name("/"));
        assert!(!is_valid_ros_channel_name("/chatter/"));
        assert!(!is_valid_ros_channel_name("/a//b"));

        assert!(is_valid_identifier("TalkerNode"));
        assert!(!is_valid_identifier("class"));
        assert!(!is_valid_identifier("123Node"));

        assert!(is_valid_interface_type(
            "std_msgs/msg/String",
            ChannelKind::Topic
        ));
        assert!(!is_valid_interface_type(
            "std_msgs/srv/String",
            ChannelKind::Topic
        ));
        assert!(is_valid_interface_type(
            "example_interfaces/srv/AddTwoInts",
            ChannelKind::Service
        ));
        assert!(is_valid_interface_type(
            "action_tutorials_interfaces/action/Fibonacci",
            ChannelKind::Action
        ));
    }

    #[test]
    fn example_project_has_zero_errors() {
        let project = build_talker_listener_example("/tmp/demo", "Dev", "dev@example.com");
        let diags = validate_project(&project);
        assert!(
            !has_errors(&diags),
            "expected no errors in example project, got: {diags:?}"
        );
    }

    #[test]
    fn detects_qos_incompatibility_and_param_type_mismatch() {
        let mut project = Project::new("test", "/tmp/test");
        project.channels.push(RosChannel {
            id: "ch1".into(),
            kind: ChannelKind::Topic,
            name: "/scan".into(),
            interface_type: "sensor_msgs/msg/LaserScan".into(),
        });
        project.packages.push(Package {
            id: "p1".into(),
            name: "sensor_pkg".into(),
            lang: PackageLang::Cpp,
            version: "0.1.0".into(),
            description: String::new(),
            maintainer: Maintainer {
                name: "A".into(),
                email: "a@b.com".into(),
            },
            license: "Apache-2.0".into(),
            nodes: vec![
                RosNode {
                    id: "n1".into(),
                    name: "pub_node".into(),
                    executable: "pub_node".into(),
                    class_name: "PubNode".into(),
                    namespace: String::new(),
                    ownership: NodeOwnership::Generated,
                    ports: vec![Port {
                        id: "pt1".into(),
                        kind: PortKind::Pub,
                        channel_id: "ch1".into(),
                        qos: QosPreset::SensorData,
                        behavior: None,
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    }],
                    params: vec![Param {
                        id: "pr1".into(),
                        name: "rate".into(),
                        param_type: ParamType::Int,
                        default: ParamValue::String("not_an_int".into()),
                        description: String::new(),
                        origin: ItemOrigin::Ui,
                    }],
                    timers: Vec::new(),
                    source_file: None,
                },
                RosNode {
                    id: "n2".into(),
                    name: "sub_node".into(),
                    executable: "sub_node".into(),
                    class_name: "SubNode".into(),
                    namespace: String::new(),
                    ownership: NodeOwnership::Generated,
                    ports: vec![Port {
                        id: "pt2".into(),
                        kind: PortKind::Sub,
                        channel_id: "ch1".into(),
                        qos: QosPreset::Custom(CustomQos {
                            depth: 10,
                            reliability: QosReliability::Reliable,
                            durability: QosDurability::Volatile,
                            history: QosHistory::KeepLast,
                        }),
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
        });

        let diags = validate_project(&project);
        assert!(has_errors(&diags));
        assert!(diags
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error && d.message.contains("Parameter 'rate'")));
        assert!(diags
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Warning && d.message.contains("QoS mismatch")));
    }

    #[test]
    fn validates_m3_behaviors_on_ports_and_timers() {
        use crate::model::{Timer, WaveformMode};

        let mut project = Project::new("beh_test", "/tmp/beh_test");
        project.channels.push(RosChannel {
            id: "ch-in".into(),
            kind: ChannelKind::Topic,
            name: "/in".into(),
            interface_type: "std_msgs/msg/Float64".into(),
        });
        project.channels.push(RosChannel {
            id: "ch-out".into(),
            kind: ChannelKind::Topic,
            name: "/out".into(),
            interface_type: "std_msgs/msg/String".into(),
        });
        project.packages.push(Package {
            id: "p1".into(),
            name: "beh_pkg".into(),
            lang: PackageLang::Python,
            version: "0.1.0".into(),
            description: String::new(),
            maintainer: Maintainer {
                name: "A".into(),
                email: "a@b.com".into(),
            },
            license: "Apache-2.0".into(),
            nodes: vec![RosNode {
                id: "n1".into(),
                name: "proc".into(),
                executable: "proc".into(),
                class_name: "ProcNode".into(),
                namespace: String::new(),
                ownership: NodeOwnership::Generated,
                ports: vec![
                    Port {
                        id: "pt-pub".into(),
                        kind: PortKind::Pub,
                        channel_id: "ch-out".into(),
                        qos: QosPreset::Default,
                        behavior: None,
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    },
                    Port {
                        id: "pt-sub-bad-expr".into(),
                        kind: PortKind::Sub,
                        channel_id: "ch-in".into(),
                        qos: QosPreset::Default,
                        behavior: Some(Behavior::FieldMath {
                            target_port_id: "pt-pub".into(),
                            output_field: "data".into(),
                            expression: "evil(data)".into(),
                        }),
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    },
                    Port {
                        id: "pt-sub-repub-mismatch".into(),
                        kind: PortKind::Sub,
                        channel_id: "ch-in".into(),
                        qos: QosPreset::Default,
                        behavior: Some(Behavior::Republish {
                            target_port_id: "pt-pub".into(),
                            throttle_hz: Some(-1.0),
                        }),
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    },
                ],
                params: Vec::new(),
                timers: vec![Timer {
                    id: "t1".into(),
                    name: "tick".into(),
                    period_ms: 100,
                    behavior: Some(Behavior::Waveform {
                        target_port_id: "pt-pub".into(),
                        field: "data".into(),
                        mode: WaveformMode::Counter,
                        amplitude: 1.0,
                        frequency_hz: 1.0,
                        step: 1.0,
                    }),
                    origin: ItemOrigin::Ui,
                }],
                source_file: None,
            }],
            launch_files: Vec::new(),
            extra_deps: Vec::new(),
        });

        let diags = validate_project(&project);
        assert!(diags.iter().any(|d| d.severity == DiagnosticSeverity::Error
            && d.message.contains("Unsupported function 'evil'")));
        assert!(diags.iter().any(|d| d.severity == DiagnosticSeverity::Error
            && d.message.contains("requires matching message types")));
        assert!(diags.iter().any(|d| d.severity == DiagnosticSeverity::Error
            && d.message.contains("throttle_hz")));
        // Timer with behavior should NOT emit the "no behavior configured" warning
        assert!(!diags
            .iter()
            .any(|d| d.message.contains("has no behavior configured")));
    }

    #[test]
    fn detects_duplicate_names_keywords_bad_ports_params_and_timers() {
        use crate::model::Timer;

        let mut project = Project::new("dup_test", "/tmp/dup_test");
        project.channels = vec![
            RosChannel {
                id: "c1".into(),
                kind: ChannelKind::Topic,
                name: "/dup".into(),
                interface_type: "std_msgs/msg/String".into(),
            },
            RosChannel {
                id: "c2".into(),
                kind: ChannelKind::Topic,
                name: "/dup".into(),
                interface_type: String::new(),
            },
            // Same name on different kind (Service vs Topic) is allowed
            RosChannel {
                id: "c3".into(),
                kind: ChannelKind::Service,
                name: "/dup".into(),
                interface_type: "std_srvs/srv/Trigger".into(),
            },
        ];

        let node_a = RosNode {
            id: "n1".into(),
            name: "worker".into(),
            executable: "worker_bin".into(),
            class_name: "namespace".into(), // C++ keyword -> invalid
            namespace: "missing_leading_slash".into(),
            ownership: NodeOwnership::Generated,
            ports: vec![
                Port {
                    id: "pt-missing".into(),
                    kind: PortKind::Pub,
                    channel_id: "nonexistent".into(),
                    qos: QosPreset::Default,
                    behavior: None,
                    origin: ItemOrigin::Ui,
                    code_location: None,
                },
                Port {
                    id: "pt-wrong-kind".into(),
                    kind: PortKind::Pub,
                    channel_id: "c3".into(), // Service channel with Pub port
                    qos: QosPreset::Default,
                    behavior: None,
                    origin: ItemOrigin::Ui,
                    code_location: None,
                },
            ],
            params: vec![
                Param {
                    id: "pr1".into(),
                    name: "pid.kp".into(),
                    param_type: ParamType::DoubleArray,
                    default: ParamValue::DoubleArray(vec![1.0, 2.0]),
                    description: String::new(),
                    origin: ItemOrigin::Ui,
                },
                Param {
                    id: "pr2".into(),
                    name: "pid.kp".into(), // duplicate param
                    param_type: ParamType::BoolArray,
                    default: ParamValue::BoolArray(vec![true]),
                    description: String::new(),
                    origin: ItemOrigin::Ui,
                },
                Param {
                    id: "pr3".into(),
                    name: "123bad".into(), // invalid param name
                    param_type: ParamType::StringArray,
                    default: ParamValue::StringArray(vec!["a".into()]),
                    description: String::new(),
                    origin: ItemOrigin::Ui,
                },
            ],
            timers: vec![
                Timer {
                    id: "tm1".into(),
                    name: "loop_tick".into(),
                    period_ms: 0, // zero period -> error, no behavior on Generated -> warning
                    behavior: None,
                    origin: ItemOrigin::Ui,
                },
                Timer {
                    id: "tm2".into(),
                    name: "loop_tick".into(), // duplicate timer
                    period_ms: 100,
                    behavior: None,
                    origin: ItemOrigin::Ui,
                },
            ],
            source_file: None,
        };

        let node_b = RosNode {
            id: "n2".into(),
            name: "worker".into(), // duplicate node name
            executable: "worker_bin".into(), // duplicate executable
            class_name: "ValidClass".into(),
            namespace: "/robot_1".into(),
            ownership: NodeOwnership::Handwritten,
            ports: Vec::new(),
            params: Vec::new(),
            timers: vec![Timer {
                id: "tm-hw".into(),
                name: "hw_timer".into(),
                period_ms: 50,
                behavior: None,
                origin: ItemOrigin::Code,
            }],
            source_file: Some("src/worker.py".into()),
        };

        let make_pkg = |id: &str, nodes: Vec<RosNode>| Package {
            id: id.into(),
            name: "dup_pkg".into(),
            lang: PackageLang::Python,
            version: "0.1.0".into(),
            description: String::new(),
            maintainer: Maintainer {
                name: "A".into(),
                email: "a@b.com".into(),
            },
            license: "Apache-2.0".into(),
            nodes,
            launch_files: Vec::new(),
            extra_deps: Vec::new(),
        };

        project.packages = vec![make_pkg("p1", vec![node_a, node_b]), make_pkg("p2", Vec::new())];

        let diags = validate_project(&project);
        let has_msg = |sev: DiagnosticSeverity, needle: &str| {
            diags
                .iter()
                .any(|d| d.severity == sev && d.message.contains(needle))
        };

        assert!(has_msg(DiagnosticSeverity::Error, "Duplicate channel '/dup'"));
        assert!(has_msg(DiagnosticSeverity::Error, "missing an interface type"));
        assert!(has_msg(DiagnosticSeverity::Error, "Duplicate package name 'dup_pkg'"));
        assert!(has_msg(DiagnosticSeverity::Error, "Duplicate node name 'worker'"));
        assert!(has_msg(DiagnosticSeverity::Error, "Duplicate executable name 'worker_bin'"));
        assert!(has_msg(DiagnosticSeverity::Error, "Invalid class name 'namespace'"));
        assert!(has_msg(DiagnosticSeverity::Error, "Invalid namespace 'missing_leading_slash'"));
        assert!(has_msg(DiagnosticSeverity::Error, "references missing channel 'nonexistent'"));
        assert!(has_msg(DiagnosticSeverity::Error, "incompatible kind for channel '/dup'"));
        assert!(has_msg(DiagnosticSeverity::Error, "Duplicate parameter 'pid.kp'"));
        assert!(has_msg(DiagnosticSeverity::Error, "Invalid parameter name '123bad'"));
        assert!(has_msg(DiagnosticSeverity::Error, "must have period > 0 ms"));
        assert!(has_msg(DiagnosticSeverity::Error, "Duplicate timer 'loop_tick'"));
        // Generated node timer without behavior warns, Handwritten node timer does not
        assert!(has_msg(
            DiagnosticSeverity::Warning,
            "Timer 'loop_tick' on generated node 'worker' has no behavior"
        ));
        assert!(!diags.iter().any(|d| d.message.contains("hw_timer")));
    }

    #[test]
    fn emits_channel_connectivity_and_qos_durability_warnings() {
        let mut project = Project::new("warn_test", "/tmp/warn_test");
        project.channels = vec![
            RosChannel {
                id: "ch-pub-only".into(),
                kind: ChannelKind::Topic,
                name: "/pub_only".into(),
                interface_type: "std_msgs/msg/String".into(),
            },
            RosChannel {
                id: "ch-sub-only".into(),
                kind: ChannelKind::Topic,
                name: "/sub_only".into(),
                interface_type: "std_msgs/msg/String".into(),
            },
            RosChannel {
                id: "ch-dur".into(),
                kind: ChannelKind::Topic,
                name: "/latched".into(),
                interface_type: "std_msgs/msg/String".into(),
            },
            RosChannel {
                id: "ch-srv-orphan".into(),
                kind: ChannelKind::Service,
                name: "/orphan_srv".into(),
                interface_type: "std_srvs/srv/Trigger".into(),
            },
            RosChannel {
                id: "ch-srv-multi".into(),
                kind: ChannelKind::Service,
                name: "/multi_srv".into(),
                interface_type: "std_srvs/srv/Trigger".into(),
            },
            RosChannel {
                id: "ch-act-orphan".into(),
                kind: ChannelKind::Action,
                name: "/orphan_act".into(),
                interface_type: "action_tutorials_interfaces/action/Fibonacci".into(),
            },
            RosChannel {
                id: "ch-act-multi".into(),
                kind: ChannelKind::Action,
                name: "/multi_act".into(),
                interface_type: "action_tutorials_interfaces/action/Fibonacci".into(),
            },
        ];

        let transient_sub_qos = QosPreset::Custom(CustomQos {
            depth: 1,
            reliability: QosReliability::Reliable,
            durability: QosDurability::TransientLocal,
            history: QosHistory::KeepLast,
        });

        project.packages.push(Package {
            id: "p1".into(),
            name: "net_pkg".into(),
            lang: PackageLang::Cpp,
            version: "0.1.0".into(),
            description: String::new(),
            maintainer: Maintainer {
                name: "A".into(),
                email: "a@b.com".into(),
            },
            license: "Apache-2.0".into(),
            nodes: vec![
                RosNode {
                    id: "n1".into(),
                    name: "node_one".into(),
                    executable: "node_one".into(),
                    class_name: "NodeOne".into(),
                    namespace: "/".into(),
                    ownership: NodeOwnership::Generated,
                    ports: vec![
                        Port {
                            id: "p1".into(),
                            kind: PortKind::Pub,
                            channel_id: "ch-pub-only".into(),
                            qos: QosPreset::Default,
                            behavior: None,
                            origin: ItemOrigin::Ui,
                            code_location: None,
                        },
                        Port {
                            id: "p2".into(),
                            kind: PortKind::Pub,
                            channel_id: "ch-dur".into(),
                            qos: QosPreset::Default, // Volatile
                            behavior: None,
                            origin: ItemOrigin::Ui,
                            code_location: None,
                        },
                        Port {
                            id: "p3".into(),
                            kind: PortKind::SrvClient,
                            channel_id: "ch-srv-orphan".into(),
                            qos: QosPreset::ServicesDefault,
                            behavior: None,
                            origin: ItemOrigin::Ui,
                            code_location: None,
                        },
                        Port {
                            id: "p4".into(),
                            kind: PortKind::SrvServer,
                            channel_id: "ch-srv-multi".into(),
                            qos: QosPreset::ServicesDefault,
                            behavior: None,
                            origin: ItemOrigin::Ui,
                            code_location: None,
                        },
                        Port {
                            id: "p5".into(),
                            kind: PortKind::ActionClient,
                            channel_id: "ch-act-orphan".into(),
                            qos: QosPreset::Default,
                            behavior: None,
                            origin: ItemOrigin::Ui,
                            code_location: None,
                        },
                        Port {
                            id: "p6".into(),
                            kind: PortKind::ActionServer,
                            channel_id: "ch-act-multi".into(),
                            qos: QosPreset::Default,
                            behavior: None,
                            origin: ItemOrigin::Ui,
                            code_location: None,
                        },
                    ],
                    params: Vec::new(),
                    timers: Vec::new(),
                    source_file: None,
                },
                RosNode {
                    id: "n2".into(),
                    name: "node_two".into(),
                    executable: "node_two".into(),
                    class_name: "NodeTwo".into(),
                    namespace: String::new(),
                    ownership: NodeOwnership::Generated,
                    ports: vec![
                        Port {
                            id: "p7".into(),
                            kind: PortKind::Sub,
                            channel_id: "ch-sub-only".into(),
                            qos: QosPreset::Default,
                            behavior: None,
                            origin: ItemOrigin::Ui,
                            code_location: None,
                        },
                        Port {
                            id: "p8".into(),
                            kind: PortKind::Sub,
                            channel_id: "ch-dur".into(),
                            qos: transient_sub_qos,
                            behavior: None,
                            origin: ItemOrigin::Ui,
                            code_location: None,
                        },
                        Port {
                            id: "p9".into(),
                            kind: PortKind::SrvServer,
                            channel_id: "ch-srv-multi".into(),
                            qos: QosPreset::ServicesDefault,
                            behavior: None,
                            origin: ItemOrigin::Ui,
                            code_location: None,
                        },
                        Port {
                            id: "p10".into(),
                            kind: PortKind::ActionServer,
                            channel_id: "ch-act-multi".into(),
                            qos: QosPreset::Default,
                            behavior: None,
                            origin: ItemOrigin::Ui,
                            code_location: None,
                        },
                    ],
                    params: Vec::new(),
                    timers: Vec::new(),
                    source_file: None,
                },
            ],
            launch_files: Vec::new(),
            extra_deps: Vec::new(),
        });

        let diags = validate_project(&project);
        assert!(!has_errors(&diags), "expected warnings only, got {diags:?}");
        let warn = |needle: &str| {
            diags
                .iter()
                .any(|d| d.severity == DiagnosticSeverity::Warning && d.message.contains(needle))
        };
        assert!(warn("Topic '/pub_only' has publisher(s) but no subscriber"));
        assert!(warn("Topic '/sub_only' has subscriber(s) but no publisher"));
        assert!(warn("QoS durability mismatch on '/latched'"));
        assert!(warn("Service '/orphan_srv' has client(s) but no server"));
        assert!(warn("Service '/multi_srv' has 2 servers"));
        assert!(warn("Action '/orphan_act' has client(s) but no server"));
        assert!(warn("Action '/multi_act' has 2 servers"));
    }

    #[test]
    fn validates_remaining_m3_behavior_edge_cases() {
        use crate::model::{LogLevel, ThresholdOp, Timer, WaveformMode};
        use std::collections::BTreeMap;

        let mut project = Project::new("beh_edges", "/tmp/beh_edges");
        project.channels = vec![
            RosChannel {
                id: "ch-num".into(),
                kind: ChannelKind::Topic,
                name: "/num".into(),
                interface_type: "std_msgs/msg/Float64".into(),
            },
            RosChannel {
                id: "ch-srv".into(),
                kind: ChannelKind::Service,
                name: "/srv".into(),
                interface_type: "std_srvs/srv/Trigger".into(),
            },
            RosChannel {
                id: "ch-act".into(),
                kind: ChannelKind::Action,
                name: "/act".into(),
                interface_type: "action_tutorials_interfaces/action/Fibonacci".into(),
            },
        ];

        let mut bad_fields = BTreeMap::new();
        bad_fields.insert("bad..field".to_string(), "1".to_string());

        project.packages.push(Package {
            id: "p1".into(),
            name: "beh_edge_pkg".into(),
            lang: PackageLang::Python,
            version: "0.1.0".into(),
            description: String::new(),
            maintainer: Maintainer {
                name: "A".into(),
                email: "a@b.com".into(),
            },
            license: "Apache-2.0".into(),
            nodes: vec![RosNode {
                id: "n1".into(),
                name: "edge_node".into(),
                executable: "edge_node".into(),
                class_name: "EdgeNode".into(),
                namespace: String::new(),
                ownership: NodeOwnership::Generated,
                ports: vec![
                    Port {
                        id: "pt-pub-num".into(),
                        kind: PortKind::Pub,
                        channel_id: "ch-num".into(),
                        qos: QosPreset::Default,
                        behavior: None,
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    },
                    // Incompatible template on Sub port
                    Port {
                        id: "pt-sub-incompat".into(),
                        kind: PortKind::Sub,
                        channel_id: "ch-num".into(),
                        qos: QosPreset::Default,
                        behavior: Some(Behavior::FakeAction {
                            steps: 3,
                            step_delay_ms: 10,
                        }),
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    },
                    // LogMessage invalid field path
                    Port {
                        id: "pt-sub-log-bad".into(),
                        kind: PortKind::Sub,
                        channel_id: "ch-num".into(),
                        qos: QosPreset::Default,
                        behavior: Some(Behavior::LogMessage {
                            level: LogLevel::Info,
                            fields: vec!["123-invalid".into()],
                        }),
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    },
                    // Threshold targeting non-Bool topic (Warning) + non-finite value (Error)
                    Port {
                        id: "pt-sub-thresh".into(),
                        kind: PortKind::Sub,
                        channel_id: "ch-num".into(),
                        qos: QosPreset::Default,
                        behavior: Some(Behavior::Threshold {
                            target_port_id: "pt-pub-num".into(),
                            input_field: "bad field".into(),
                            operator: ThresholdOp::Gt,
                            value: f64::INFINITY,
                        }),
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    },
                    // EchoService invalid field path
                    Port {
                        id: "pt-srv".into(),
                        kind: PortKind::SrvServer,
                        channel_id: "ch-srv".into(),
                        qos: QosPreset::ServicesDefault,
                        behavior: Some(Behavior::EchoService {
                            fields: bad_fields.clone(),
                        }),
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    },
                    // FakeAction zero steps
                    Port {
                        id: "pt-act".into(),
                        kind: PortKind::ActionServer,
                        channel_id: "ch-act".into(),
                        qos: QosPreset::Default,
                        behavior: Some(Behavior::FakeAction {
                            steps: 0,
                            step_delay_ms: 10,
                        }),
                        origin: ItemOrigin::Ui,
                        code_location: None,
                    },
                ],
                params: Vec::new(),
                timers: vec![
                    Timer {
                        id: "t-const-bad".into(),
                        name: "const_t".into(),
                        period_ms: 100,
                        behavior: Some(Behavior::PublishConstant {
                            target_port_id: "missing-pub".into(),
                            fields: bad_fields,
                        }),
                        origin: ItemOrigin::Ui,
                    },
                    Timer {
                        id: "t-wave-nan".into(),
                        name: "wave_t".into(),
                        period_ms: 100,
                        behavior: Some(Behavior::Waveform {
                            target_port_id: "pt-pub-num".into(),
                            field: "bad..path".into(),
                            mode: WaveformMode::Sine,
                            amplitude: f64::NAN,
                            frequency_hz: 1.0,
                            step: 1.0,
                        }),
                        origin: ItemOrigin::Ui,
                    },
                ],
                source_file: None,
            }],
            launch_files: Vec::new(),
            extra_deps: Vec::new(),
        });

        let diags = validate_project(&project);
        let has_diag = |sev: DiagnosticSeverity, needle: &str| {
            diags
                .iter()
                .any(|d| d.severity == sev && d.message.contains(needle))
        };

        assert!(has_diag(DiagnosticSeverity::Error, "not compatible with this port/timer kind"));
        assert!(has_diag(DiagnosticSeverity::Error, "Log message behavior"));
        assert!(has_diag(DiagnosticSeverity::Warning, "expected 'std_msgs/msg/Bool'"));
        assert!(has_diag(DiagnosticSeverity::Error, "Threshold behavior on node 'edge_node' has invalid input field"));
        assert!(has_diag(DiagnosticSeverity::Error, "Threshold value on node 'edge_node' must be finite"));
        assert!(has_diag(DiagnosticSeverity::Error, "Echo service behavior"));
        assert!(has_diag(DiagnosticSeverity::Error, "Fake action behavior on node 'edge_node' must have steps >= 1"));
        assert!(has_diag(DiagnosticSeverity::Error, "Publish constant behavior on node 'edge_node' must target a publisher"));
        assert!(has_diag(DiagnosticSeverity::Error, "Publish constant behavior on node 'edge_node' has invalid field path"));
        assert!(has_diag(DiagnosticSeverity::Error, "Waveform behavior on node 'edge_node' has invalid target field"));
        assert!(has_diag(DiagnosticSeverity::Error, "non-finite numeric parameters"));
    }
}
