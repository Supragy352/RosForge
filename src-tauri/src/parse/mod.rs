pub mod cmake;
pub mod cpp;
pub mod launch_py;
pub mod package_xml;
pub mod python;
pub mod setup_py;

use crate::codegen::regions::CommentStyle;
use crate::model::{
    ChannelKind, CodeLocation, Diagnostic, DiagnosticSeverity, PackageLang, ParamType, ParamValue,
    PortKind, QosPreset,
};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedSourceFile {
    /// Workspace-relative (or caller-supplied) path, using forward slashes.
    pub file: String,
    pub nodes: Vec<ParsedNode>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedNode {
    pub class_name: String,
    /// `Some("talker")` for literal node name, `Some("?")` for non-literal expression, `None` if absent.
    pub node_name: Option<String>,
    pub namespace: Option<String>,
    pub ports: Vec<ParsedPort>,
    pub params: Vec<ParsedParam>,
    pub timers: Vec<ParsedTimer>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedPort {
    pub kind: PortKind,
    /// Normalized ROS channel name (starts with `/`) or `"?"` when non-literal (F4.4).
    pub channel_name: String,
    pub is_non_literal_name: bool,
    /// ROS 2 interface type (`<pkg>/<msg|srv|action>/<Type>`).
    pub interface_type: String,
    pub qos: QosPreset,
    pub code_location: CodeLocation,
    /// `Some(region_id)` when this construct appears inside a `rosforge:user <region_id>` block.
    pub enclosing_user_region: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedParam {
    pub name: String,
    pub is_non_literal_name: bool,
    pub param_type: ParamType,
    pub default: ParamValue,
    pub code_location: CodeLocation,
    pub enclosing_user_region: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedTimer {
    pub name: String,
    pub period_ms: u32,
    pub code_location: CodeLocation,
    pub enclosing_user_region: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct RegionSpanMap {
    spans: Vec<(u32, u32, String)>,
    orphan_line: Option<u32>,
}

impl RegionSpanMap {
    pub(crate) fn scan(source: &str, style: CommentStyle) -> Self {
        let prefix = style.prefix();
        let start_prefix = format!("{prefix} >>> rosforge:user ");
        let end_prefix = format!("{prefix} <<< rosforge:user ");
        let orphan_hdr = format!("{prefix} rosforge:orphaned");

        let mut spans = Vec::new();
        let mut orphan_line = None;
        let mut active: Option<(u32, String)> = None;

        for (idx, raw_line) in source.split('\n').enumerate() {
            let line_no = (idx + 1) as u32;
            let trimmed = raw_line.trim();
            if orphan_line.is_none() && trimmed == orphan_hdr {
                orphan_line = Some(line_no);
                break;
            }
            if let Some((start_ln, ref active_id)) = active {
                if let Some(end_id) = trimmed.strip_prefix(&end_prefix).map(str::trim) {
                    if end_id == active_id {
                        spans.push((start_ln, line_no, active_id.clone()));
                        active = None;
                    }
                }
            } else if let Some(start_id) = trimmed.strip_prefix(&start_prefix).map(str::trim) {
                if !start_id.is_empty() {
                    active = Some((line_no, start_id.to_string()));
                }
            }
        }

        Self { spans, orphan_line }
    }

    pub(crate) fn is_in_orphaned(&self, line: u32) -> bool {
        self.orphan_line.is_some_and(|ol| line >= ol)
    }

    pub(crate) fn region_at_line(&self, line: u32) -> Option<String> {
        if self.is_in_orphaned(line) {
            return None;
        }
        self.spans
            .iter()
            .find(|(s, e, _)| line > *s && line < *e)
            .map(|(_, _, id)| id.clone())
    }
}

pub fn parse_source_for_lang(lang: PackageLang, source: &str, file: &str) -> ParsedSourceFile {
    match lang {
        PackageLang::Python => python::parse_python_source(source, file),
        PackageLang::Cpp => cpp::parse_cpp_source(source, file),
    }
}

pub fn parse_source_by_extension(path: &Path, source: &str, rel_file: &str) -> Option<ParsedSourceFile> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "py" => Some(python::parse_python_source(source, rel_file)),
        "cpp" | "cc" | "cxx" | "hpp" | "h" => Some(cpp::parse_cpp_source(source, rel_file)),
        _ => None,
    }
}

pub fn channel_kind_for_port(kind: PortKind) -> ChannelKind {
    match kind {
        PortKind::Pub | PortKind::Sub => ChannelKind::Topic,
        PortKind::SrvServer | PortKind::SrvClient => ChannelKind::Service,
        PortKind::ActionServer | PortKind::ActionClient => ChannelKind::Action,
    }
}

/// Normalizes a string-literal ROS 2 topic/service/action name to RosForge's leading-`/` convention.
pub fn normalize_literal_channel_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "?" {
        return "?".to_string();
    }
    if trimmed == "/" {
        return "/unnamed".to_string();
    }
    let without_tilde = trimmed.strip_prefix("~/").unwrap_or(trimmed);
    let cleaned = without_tilde.trim_end_matches('/');
    if cleaned.is_empty() {
        "/unnamed".to_string()
    } else if cleaned.starts_with('/') {
        cleaned.to_string()
    } else {
        format!("/{cleaned}")
    }
}

pub fn normalize_literal_namespace(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "/" {
        String::new()
    } else if trimmed.starts_with('/') {
        trimmed.trim_end_matches('/').to_string()
    } else {
        format!("/{}", trimmed.trim_end_matches('/'))
    }
}

/// Resolves well-known ROS 2 standard bare type names if file-local imports used wildcards or macros,
/// falling back to `unknown_interfaces/<msg|srv|action>/<Type>` so ports are never silently dropped.
pub(crate) fn resolve_bare_interface_type(raw_type: &str, kind: PortKind) -> (String, bool) {
    let expected_mid = match channel_kind_for_port(kind) {
        ChannelKind::Topic => "msg",
        ChannelKind::Service => "srv",
        ChannelKind::Action => "action",
    };

    let clean = raw_type
        .trim()
        .trim_start_matches("::")
        .replace("::", "/");
    let parts: Vec<&str> = clean.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() == 3 && matches!(parts[1], "msg" | "srv" | "action") {
        return (format!("{}/{}/{}", parts[0], parts[1], parts[2]), true);
    }

    let short = parts
        .last()
        .copied()
        .unwrap_or("Unknown")
        .split('.')
        .next_back()
        .unwrap_or("Unknown");
    let sanitized_short: String = short
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let type_ident = if sanitized_short.is_empty() {
        "Unknown".to_string()
    } else {
        let mut ch = sanitized_short.chars();
        match ch.next() {
            Some(first) => format!("{}{}", first.to_ascii_uppercase(), ch.as_str()),
            None => "Unknown".to_string(),
        }
    };

    let known_pkg = match (expected_mid, type_ident.as_str()) {
        (
            "msg",
            "Bool"
            | "Byte"
            | "Char"
            | "ColorRGBA"
            | "Empty"
            | "Float32"
            | "Float64"
            | "Header"
            | "Int8"
            | "Int16"
            | "Int32"
            | "Int64"
            | "String"
            | "UInt8"
            | "UInt16"
            | "UInt32"
            | "UInt64",
        ) => Some("std_msgs"),
        (
            "msg",
            "Accel"
            | "Point"
            | "PointStamped"
            | "Pose"
            | "Pose2D"
            | "PoseStamped"
            | "PoseWithCovarianceStamped"
            | "Quaternion"
            | "Transform"
            | "TransformStamped"
            | "Twist"
            | "TwistStamped"
            | "Vector3"
            | "Wrench",
        ) => Some("geometry_msgs"),
        (
            "msg",
            "BatteryState"
            | "CameraInfo"
            | "CompressedImage"
            | "Image"
            | "Imu"
            | "JointState"
            | "Joy"
            | "LaserScan"
            | "MagneticField"
            | "NavSatFix"
            | "PointCloud2"
            | "Range"
            | "Temperature",
        ) => Some("sensor_msgs"),
        ("msg", "GridCells" | "MapMetaData" | "OccupancyGrid" | "Odometry" | "Path") => {
            Some("nav_msgs")
        }
        ("srv", "Empty" | "SetBool" | "Trigger") => Some("std_srvs"),
        ("srv", "AddTwoInts") => Some("example_interfaces"),
        ("action", "Fibonacci") => Some("action_tutorials_interfaces"),
        _ => None,
    };

    if let Some(pkg) = known_pkg {
        (format!("{pkg}/{expected_mid}/{type_ident}"), true)
    } else {
        (
            format!("unknown_interfaces/{expected_mid}/{type_ident}"),
            false,
        )
    }
}

pub(crate) fn non_literal_warning(
    construct: &str,
    expr_text: &str,
    loc: &CodeLocation,
) -> Diagnostic {
    Diagnostic {
        severity: DiagnosticSeverity::Warning,
        message: format!(
            "Non-literal {construct} name `{}` at {}:{} surfaced as '?'",
            expr_text.trim(),
            loc.file,
            loc.line
        ),
        target_id: None,
        file: Some(loc.file.clone()),
        line: Some(loc.line),
    }
}
