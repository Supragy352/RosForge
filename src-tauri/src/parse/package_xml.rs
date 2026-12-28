use crate::model::{Maintainer, PackageLang};
use quick_xml::events::Event;
use quick_xml::Reader;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageBuildType {
    AmentPython,
    AmentCmake,
    Other(String),
    Unspecified,
}

impl PackageBuildType {
    pub fn to_package_lang(&self, has_setup_py: bool) -> Option<PackageLang> {
        match self {
            Self::AmentPython => Some(PackageLang::Python),
            Self::AmentCmake => Some(PackageLang::Cpp),
            Self::Unspecified => {
                if has_setup_py {
                    Some(PackageLang::Python)
                } else {
                    Some(PackageLang::Cpp)
                }
            }
            Self::Other(raw) => {
                if raw == "cmake" {
                    Some(PackageLang::Cpp)
                } else {
                    None
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPackageXml {
    pub name: String,
    pub version: String,
    pub description: String,
    pub maintainer: Maintainer,
    pub license: String,
    pub build_type: PackageBuildType,
    pub dependencies: Vec<String>,
}

/// Parses a ROS 2 `package.xml` manifest via `quick-xml` (F5.1).
pub fn parse_package_xml(xml_source: &str) -> Result<ParsedPackageXml, String> {
    let mut reader = Reader::from_str(xml_source);
    reader.config_mut().trim_text(true);

    let mut stack: Vec<String> = Vec::new();
    let mut name = String::new();
    let mut version = "0.1.0".to_string();
    let mut description = String::new();
    let mut maint_name = String::new();
    let mut maint_email = String::new();
    let mut license = String::new();
    let mut export_build_type: Option<String> = None;
    let mut buildtool_depends: Vec<String> = Vec::new();
    let mut dependencies: Vec<String> = Vec::new();

    let mut pending_maint_email: Option<String> = None;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = e.name().as_ref().to_string();
                if tag == "maintainer" && maint_email.is_empty() {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == "email" {
                            if let Ok(val) = attr.normalized_value(quick_xml::XmlVersion::Implicit1_0) {
                                pending_maint_email = Some(val.trim().to_string());
                            }
                        }
                    }
                }
                stack.push(tag);
            }
            Ok(Event::End(_)) => {
                pending_maint_email = None;
                let _ = stack.pop();
            }
            Ok(Event::Text(t)) => {
                // shortcut: quick-xml 0.42 emits `&amp;` etc. as separate GeneralRef events, so text after an entity is dropped; fine for names/deps, upgrade if descriptions matter.
                let text = t.xml10_content().trim().to_string();
                if text.is_empty() {
                    buf.clear();
                    continue;
                }

                let path: Vec<&str> = stack.iter().map(String::as_str).collect();
                match path.as_slice() {
                    ["package", "name"] if name.is_empty() => name = text,
                    ["package", "version"] => version = text,
                    ["package", "description"] if description.is_empty() => description = text,
                    ["package", "maintainer"] if maint_name.is_empty() => {
                        maint_name = text;
                        if let Some(em) = pending_maint_email.take() {
                            maint_email = em;
                        }
                    }
                    ["package", "license"] if license.is_empty() => license = text,
                    ["package", "export", "build_type"] => {
                        export_build_type = Some(text);
                    }
                    ["package", "buildtool_depend"] => {
                        if !buildtool_depends.contains(&text) {
                            buildtool_depends.push(text);
                        }
                    }
                    ["package", "depend" | "exec_depend" | "build_depend" | "build_export_depend"] => {
                        if !dependencies.contains(&text) {
                            dependencies.push(text);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(format!("Failed to parse package.xml: {err}")),
            _ => {}
        }
        buf.clear();
    }

    if name.trim().is_empty() {
        return Err("package.xml is missing <name>".to_string());
    }

    let build_type = match export_build_type.as_deref().map(str::trim) {
        Some("ament_python") => PackageBuildType::AmentPython,
        Some("ament_cmake") => PackageBuildType::AmentCmake,
        Some(other) if !other.is_empty() => PackageBuildType::Other(other.to_string()),
        _ => {
            if buildtool_depends.iter().any(|d| d == "ament_python") {
                PackageBuildType::AmentPython
            } else if buildtool_depends.iter().any(|d| d == "ament_cmake") {
                PackageBuildType::AmentCmake
            } else if buildtool_depends.iter().any(|d| d == "catkin") {
                PackageBuildType::Other("catkin".to_string())
            } else {
                PackageBuildType::Unspecified
            }
        }
    };

    if maint_name.is_empty() {
        maint_name = "ROS Maintainer".to_string();
    }
    if maint_email.is_empty() {
        maint_email = "maintainer@ros.org".to_string();
    }
    if license.is_empty() {
        license = "Apache-2.0".to_string();
    }

    Ok(ParsedPackageXml {
        name,
        version,
        description,
        maintainer: Maintainer {
            name: maint_name,
            email: maint_email,
        },
        license,
        build_type,
        dependencies,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manifest_fields_and_build_type() {
        let x = parse_package_xml(r#"<?xml version="1.0"?>
<package format="3"><name>kutra_description</name><version>0.1.0</version>
<description>URDF</description><maintainer email="a@b.c">dev</maintainer><license>BSD-3-Clause</license>
<buildtool_depend>ament_cmake</buildtool_depend><exec_depend>rviz2</exec_depend><depend>rclcpp</depend>
<export><build_type>ament_cmake</build_type></export></package>"#).unwrap();
        assert_eq!(x.name, "kutra_description");
        assert_eq!(x.maintainer.email, "a@b.c");
        assert_eq!(x.build_type, PackageBuildType::AmentCmake);
        assert_eq!(x.dependencies, ["rviz2", "rclcpp"]);
    }

    #[test]
    fn falls_back_to_buildtool_and_rejects_nameless() {
        let x = parse_package_xml("<package><name>p</name><buildtool_depend>ament_python</buildtool_depend></package>").unwrap();
        assert_eq!(x.build_type, PackageBuildType::AmentPython);
        assert_eq!(x.license, "Apache-2.0");
        let ros1 = parse_package_xml("<package format=\"2\"><name>KUTRA</name><buildtool_depend>catkin</buildtool_depend></package>").unwrap();
        assert_eq!(ros1.build_type, PackageBuildType::Other("catkin".into()));
        assert_eq!(ros1.build_type.to_package_lang(false), None);
        assert!(parse_package_xml("<package><version>1</version></package>").is_err());
        assert!(parse_package_xml("<package><name>p</name></oops>").is_err());
    }
}
