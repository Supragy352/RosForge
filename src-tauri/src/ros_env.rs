use crate::settings::{Settings, DEFAULT_WSL_DISTRO};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use thiserror::Error;
use tokio::process::{Child, Command};

const HEALTH_CHECK_TIMEOUT: Duration = Duration::from_secs(15);
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Error)]
pub enum RosEnvError {
    #[error("failed to spawn ROS shell command via '{shell}': {source}")]
    SpawnFailed {
        shell: String,
        #[source]
        source: std::io::Error,
    },
    #[error("ROS command timed out after {0}s")]
    TimedOut(u64),
    #[error("failed waiting for ROS command: {0}")]
    WaitFailed(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosEnvConfig {
    pub ros_setup_path: PathBuf,
    pub workspace_path: Option<PathBuf>,
    pub ros_domain_id: u32,
    pub wsl_distro: Option<String>,
}

impl RosEnvConfig {
    pub fn from_settings(settings: &Settings, workspace_path: Option<PathBuf>) -> Self {
        let wsl_distro = if cfg!(target_os = "windows") {
            Some(settings.effective_wsl_distro())
        } else {
            settings
                .wsl_distro
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        Self {
            ros_setup_path: crate::project::expand_tilde(&settings.ros_setup_path),
            workspace_path: workspace_path
                .map(|p| crate::project::expand_tilde(&p.to_string_lossy()))
                .or_else(|| {
                    settings
                        .default_workspace
                        .as_ref()
                        .filter(|s| !s.trim().is_empty())
                        .map(|s| crate::project::expand_tilde(s))
                }),
            ros_domain_id: settings.ros_domain_id,
            wsl_distro,
        }
    }

    pub fn effective_wsl_distro(&self) -> &str {
        self.wsl_distro
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_WSL_DISTRO)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RosHealthStatus {
    pub available: bool,
    pub ros_setup_path: String,
    pub ros_domain_id: u32,
    pub ros_distro: Option<String>,
    pub message: String,
    pub detail: Option<String>,
}

/// Safely quote a path or string for POSIX/bash `source` invocations.
pub fn shell_quote(input: &str) -> String {
    let escaped = input.replace('\'', "'\"'\"'");
    format!("'{escaped}'")
}

/// Translates a Windows host path into a WSL POSIX path:
/// - `E:\Dev\Robotics\ws` or `E:/Dev/Robotics/ws` -> `/mnt/e/Dev/Robotics/ws`
/// - `\\wsl$\Distro\home\user\ws` or `\\wsl.localhost\Distro\home\user\ws` -> `/home/user/ws`
/// - Existing POSIX paths (`/opt/ros/jazzy/setup.bash`, `/home/user/ws`) -> unchanged
pub fn windows_to_wsl_path(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    // Handle UNC WSL paths: \\wsl$\<distro>\... or \\wsl.localhost\<distro>\...
    let lower = trimmed.to_ascii_lowercase();
    let unc_rest = if lower.starts_with(r"\\wsl$\") || lower.starts_with("//wsl$/") {
        Some(&trimmed[7..])
    } else if lower.starts_with(r"\\wsl.localhost\") || lower.starts_with("//wsl.localhost/") {
        Some(&trimmed[16..])
    } else {
        None
    };

    if let Some(after_prefix) = unc_rest {
        let normalized = after_prefix.replace('\\', "/");
        if let Some((_, posix_tail)) = normalized.split_once('/') {
            let tail = posix_tail.trim_end_matches('/');
            if tail.is_empty() {
                return "/".to_string();
            }
            return format!("/{tail}");
        }
        return "/".to_string();
    }

    // Handle Windows drive paths: C:\foo\bar or C:/foo/bar or C:
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let rest = trimmed[2..].replace('\\', "/");
        let rest = rest.trim_start_matches('/').trim_end_matches('/');
        if rest.is_empty() {
            return format!("/mnt/{drive}");
        }
        return format!("/mnt/{drive}/{rest}");
    }

    // Already POSIX or relative path
    trimmed.replace('\\', "/")
}

/// Translates a WSL POSIX path back into a Windows host path:
/// - `/mnt/e/Dev/ws` -> `E:\Dev\ws`
/// - `/home/user/ws` -> `\\wsl.localhost\<distro>\home\user\ws`
/// - Existing Windows paths (`C:\...`, `\\...`) -> unchanged
pub fn wsl_to_windows_path(input: &str, distro: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let bytes = trimmed.as_bytes();
    if (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || trimmed.starts_with(r"\\")
    {
        return trimmed.to_string();
    }

    if let Some(after_mnt) = trimmed.strip_prefix("/mnt/") {
        let mut chars = after_mnt.chars();
        if let Some(drive) = chars.next() {
            if drive.is_ascii_alphabetic() {
                let rem = chars.as_str();
                if rem.is_empty() || rem.starts_with('/') {
                    let drive_upper = drive.to_ascii_uppercase();
                    let win_rest = rem.trim_start_matches('/').replace('/', "\\");
                    if win_rest.is_empty() {
                        return format!("{drive_upper}:\\");
                    }
                    return format!("{drive_upper}:\\{win_rest}");
                }
            }
        }
    }

    if let Some(posix_rel) = trimmed.strip_prefix('/') {
        let win_rel = posix_rel.replace('/', "\\");
        return format!(r"\\wsl.localhost\{distro}\{win_rel}");
    }

    trimmed.replace('/', "\\")
}

/// Build the `bash -lc` command script that sources ROS 2, optionally sources
/// `<workspace>/install/setup.bash` if present, and runs `cmd`.
pub fn build_ros_shell_script(config: &RosEnvConfig, cmd: &str) -> String {
    let ros_setup = shell_quote(&config.ros_setup_path.to_string_lossy());
    match &config.workspace_path {
        Some(ws) => {
            let ws_setup = ws.join("install").join("setup.bash");
            let ws_setup_quoted = shell_quote(&ws_setup.to_string_lossy());
            format!(
                "source {ros_setup} && if [ -f {ws_setup_quoted} ]; then source {ws_setup_quoted}; fi && {cmd}"
            )
        }
        None => format!("source {ros_setup} && {cmd}"),
    }
}

/// Build a `bash -lc` command script for execution inside WSL from a Windows host:
/// translates Windows/UNC paths to WSL POSIX paths, exports ROS/color environment
/// variables inside bash (since Windows env does not propagate to WSL by default),
/// changes directory to `cwd` when supplied, and sources ROS + workspace setup scripts.
pub fn build_wsl_ros_shell_script(
    config: &RosEnvConfig,
    cmd: &str,
    cwd: Option<&Path>,
    streaming_env: bool,
) -> String {
    let mut prefix = format!("export ROS_DOMAIN_ID={}; ", config.ros_domain_id);
    if streaming_env {
        prefix.push_str(
            "export PYTHONUNBUFFERED=1 RCUTILS_COLORIZED_OUTPUT=1 CLICOLOR_FORCE=1 FORCE_COLOR=1; ",
        );
    }

    let ros_setup_wsl = windows_to_wsl_path(&config.ros_setup_path.to_string_lossy());
    let ros_setup_quoted = shell_quote(&ros_setup_wsl);

    let mut chain = format!("source {ros_setup_quoted}");
    if let Some(ws) = &config.workspace_path {
        let ws_wsl = windows_to_wsl_path(&ws.to_string_lossy());
        let ws_setup_wsl = format!("{}/install/setup.bash", ws_wsl.trim_end_matches('/'));
        let ws_setup_quoted = shell_quote(&ws_setup_wsl);
        chain.push_str(&format!(
            " && if [ -f {ws_setup_quoted} ]; then source {ws_setup_quoted}; fi"
        ));
    }
    if let Some(dir) = cwd {
        let cwd_wsl = windows_to_wsl_path(&dir.to_string_lossy());
        if !cwd_wsl.is_empty() {
            chain.push_str(&format!(" && cd {}", shell_quote(&cwd_wsl)));
        }
    }
    chain.push_str(&format!(" && {cmd}"));

    format!("{prefix}{chain}")
}

/// Trait boundary for executing ROS 2 commands either natively in Linux (`LocalBashRosEnv`)
/// or from a Windows host into WSL (`WslBashRosEnv`).
pub trait RosEnvRunner: Send + Sync {
    fn spawn_in_ros(
        &self,
        config: &RosEnvConfig,
        cmd: &str,
        cwd: Option<&Path>,
    ) -> Result<Child, RosEnvError>;
}

/// Default Linux/WSLg runner that executes commands via `bash -lc`.
#[derive(Debug, Default, Clone, Copy)]
pub struct LocalBashRosEnv;

impl RosEnvRunner for LocalBashRosEnv {
    fn spawn_in_ros(
        &self,
        config: &RosEnvConfig,
        cmd: &str,
        cwd: Option<&Path>,
    ) -> Result<Child, RosEnvError> {
        let script = build_ros_shell_script(config, cmd);

        let mut command = Command::new("bash");
        command
            .arg("-lc")
            .arg(&script)
            .env("ROS_DOMAIN_ID", config.ros_domain_id.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        if let Some(dir) = cwd {
            command.current_dir(dir);
        }

        command.spawn().map_err(|source| RosEnvError::SpawnFailed {
            shell: "bash".to_string(),
            source,
        })
    }
}

/// Windows-host runner that executes ROS 2 commands inside WSL via `wsl -d <distro> -- bash -lc`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WslBashRosEnv;

impl WslBashRosEnv {
    fn spawn_with_options(
        &self,
        config: &RosEnvConfig,
        cmd: &str,
        cwd: Option<&Path>,
        streaming_env: bool,
    ) -> Result<Child, RosEnvError> {
        let distro = config.effective_wsl_distro();
        let script = build_wsl_ros_shell_script(config, cmd, cwd, streaming_env);

        let mut command = Command::new("wsl");
        command
            .arg("-d")
            .arg(distro)
            .arg("--exec")
            .arg("bash")
            .arg("-lc")
            .arg(&script)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        #[cfg(target_os = "windows")]
        {
            command.creation_flags(CREATE_NO_WINDOW);
        }

        command.spawn().map_err(|source| RosEnvError::SpawnFailed {
            shell: format!("wsl -d {distro}"),
            source,
        })
    }
}

impl RosEnvRunner for WslBashRosEnv {
    fn spawn_in_ros(
        &self,
        config: &RosEnvConfig,
        cmd: &str,
        cwd: Option<&Path>,
    ) -> Result<Child, RosEnvError> {
        self.spawn_with_options(config, cmd, cwd, false)
    }
}

/// Convenience entry point matching SPEC F0.4 (`run_in_ros(cmd, cwd) -> Child`).
/// Uses native `bash -lc` on Unix/Linux and `wsl -d <distro> -- bash -lc` on Windows.
pub fn run_in_ros(
    config: &RosEnvConfig,
    cmd: &str,
    cwd: Option<&Path>,
) -> Result<Child, RosEnvError> {
    #[cfg(target_os = "windows")]
    {
        WslBashRosEnv.spawn_in_ros(config, cmd, cwd)
    }
    #[cfg(not(target_os = "windows"))]
    {
        LocalBashRosEnv.spawn_in_ros(config, cmd, cwd)
    }
}

/// Spawn a long-running ROS 2 command (such as `colcon build`, `ros2 run`, or `ros2 launch`)
/// inside its own process group so stopping/canceling can cleanly send SIGINT to the whole tree.
pub fn spawn_in_ros_process_group(
    config: &RosEnvConfig,
    cmd: &str,
    cwd: Option<&Path>,
) -> Result<Child, RosEnvError> {
    #[cfg(target_os = "windows")]
    {
        WslBashRosEnv.spawn_with_options(config, cmd, cwd, true)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let script = build_ros_shell_script(config, cmd);

        let mut command = Command::new("bash");
        command
            .arg("-lc")
            .arg(&script)
            .env("ROS_DOMAIN_ID", config.ros_domain_id.to_string())
            .env("PYTHONUNBUFFERED", "1")
            .env("RCUTILS_COLORIZED_OUTPUT", "1")
            .env("CLICOLOR_FORCE", "1")
            .env("FORCE_COLOR", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        #[cfg(unix)]
        {
            command.process_group(0);
        }

        if let Some(dir) = cwd {
            command.current_dir(dir);
        }

        command.spawn().map_err(|source| RosEnvError::SpawnFailed {
            shell: "bash".to_string(),
            source,
        })
    }
}

/// Send a termination signal (`INT`, `TERM`, or `KILL`) to a process group led by `pid`.
pub fn signal_process_group(pid: u32, signal: &str) {
    #[cfg(unix)]
    {
        let pgid_arg = format!("-{pid}");
        let _ = std::process::Command::new("kill")
            .arg(format!("-{signal}"))
            .arg("--")
            .arg(&pgid_arg)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("taskkill");
        cmd.arg("/PID").arg(pid.to_string()).arg("/T");
        if signal.eq_ignore_ascii_case("KILL") || signal.eq_ignore_ascii_case("TERM") {
            cmd.arg("/F");
        }
        cmd.creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = cmd.status();
    }
}

/// Startup health check: verifies the configured ROS setup script and runs `ros2 --help`.
pub async fn check_ros_health(config: &RosEnvConfig) -> RosHealthStatus {
    let setup_display = config.ros_setup_path.display().to_string();

    if cfg!(unix) && !config.ros_setup_path.exists() {
        return RosHealthStatus {
            available: false,
            ros_setup_path: setup_display.clone(),
            ros_domain_id: config.ros_domain_id,
            ros_distro: None,
            message: format!("ROS 2 setup file not found at '{setup_display}'."),
            detail: Some(
                "Check your ROS setup path in Settings (default: /opt/ros/jazzy/setup.bash)."
                    .to_string(),
            ),
        };
    }

    let child = match run_in_ros(
        config,
        "printf 'ROS_DISTRO=%s\\n' \"${ROS_DISTRO:-}\" && ros2 --help",
        None,
    ) {
        Ok(child) => child,
        Err(err) => {
            return RosHealthStatus {
                available: false,
                ros_setup_path: setup_display,
                ros_domain_id: config.ros_domain_id,
                ros_distro: None,
                message: "Unable to run ROS 2 shell environment.".to_string(),
                detail: Some(err.to_string()),
            };
        }
    };

    let output = match tokio::time::timeout(HEALTH_CHECK_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(err)) => {
            return RosHealthStatus {
                available: false,
                ros_setup_path: setup_display,
                ros_domain_id: config.ros_domain_id,
                ros_distro: None,
                message: "Failed while running `ros2 --help`.".to_string(),
                detail: Some(err.to_string()),
            };
        }
        Err(_) => {
            return RosHealthStatus {
                available: false,
                ros_setup_path: setup_display,
                ros_domain_id: config.ros_domain_id,
                ros_distro: None,
                message: format!(
                    "ROS 2 health check timed out after {}s.",
                    HEALTH_CHECK_TIMEOUT.as_secs()
                ),
                detail: None,
            };
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let ros_distro = stdout
        .lines()
        .find_map(|line| line.strip_prefix("ROS_DISTRO="))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if output.status.success() {
        let message = format!(
            "ROS 2 ({}) is ready.",
            ros_distro.as_deref().unwrap_or("unknown")
        );
        RosHealthStatus {
            available: true,
            ros_setup_path: setup_display,
            ros_domain_id: config.ros_domain_id,
            ros_distro,
            message,
            detail: None,
        }
    } else {
        let detail = if !stderr.trim().is_empty() {
            Some(stderr.trim().to_string())
        } else if !stdout.trim().is_empty() {
            Some(stdout.trim().to_string())
        } else {
            Some(format!("Process exited with status {}", output.status))
        };

        RosHealthStatus {
            available: false,
            ros_setup_path: setup_display,
            ros_domain_id: config.ros_domain_id,
            ros_distro,
            message: "ROS 2 environment check failed (`ros2 --help` did not succeed).".to_string(),
            detail,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_script_without_workspace() {
        let cfg = RosEnvConfig {
            ros_setup_path: PathBuf::from("/opt/ros/jazzy/setup.bash"),
            workspace_path: None,
            ros_domain_id: 0,
            wsl_distro: None,
        };
        let script = build_ros_shell_script(&cfg, "ros2 --help");
        assert_eq!(
            script,
            "source '/opt/ros/jazzy/setup.bash' && ros2 --help"
        );
    }

    #[test]
    fn builds_script_with_workspace_and_escaping() {
        let cfg = RosEnvConfig {
            ros_setup_path: PathBuf::from("/opt/ros/jazzy/setup.bash"),
            workspace_path: Some(PathBuf::from("/home/user/my 'ros' ws")),
            ros_domain_id: 5,
            wsl_distro: None,
        };
        let script = build_ros_shell_script(&cfg, "colcon build");
        assert!(script.starts_with("source '/opt/ros/jazzy/setup.bash' && if [ -f "));
        assert!(script.contains("my '\"'\"'ros'\"'\"' ws"));
        assert!(script.ends_with("&& colcon build"));
    }

    #[test]
    fn translates_windows_and_wsl_paths_roundtrip() {
        assert_eq!(
            windows_to_wsl_path(r"E:\Dev\Robotics\RosForge"),
            "/mnt/e/Dev/Robotics/RosForge"
        );
        assert_eq!(
            windows_to_wsl_path("C:/Users/Dev/ros2_ws/"),
            "/mnt/c/Users/Dev/ros2_ws"
        );
        assert_eq!(windows_to_wsl_path(r"C:\"), "/mnt/c");
        assert_eq!(
            windows_to_wsl_path(r"\\wsl$\RosForge-Ubuntu-24.04\home\supragy\ws"),
            "/home/supragy/ws"
        );
        assert_eq!(
            windows_to_wsl_path(r"\\wsl.localhost\Ubuntu-24.04\opt\ros\jazzy\setup.bash"),
            "/opt/ros/jazzy/setup.bash"
        );
        assert_eq!(
            windows_to_wsl_path("/opt/ros/jazzy/setup.bash"),
            "/opt/ros/jazzy/setup.bash"
        );

        assert_eq!(
            wsl_to_windows_path("/mnt/e/Dev/Robotics/RosForge", "RosForge-Ubuntu-24.04"),
            r"E:\Dev\Robotics\RosForge"
        );
        assert_eq!(
            wsl_to_windows_path("/mnt/c", "RosForge-Ubuntu-24.04"),
            r"C:\"
        );
        assert_eq!(
            wsl_to_windows_path("/home/supragy/ws", "RosForge-Ubuntu-24.04"),
            r"\\wsl.localhost\RosForge-Ubuntu-24.04\home\supragy\ws"
        );
    }

    #[test]
    fn builds_wsl_script_with_windows_paths_and_env() {
        let cfg = RosEnvConfig {
            ros_setup_path: PathBuf::from("/opt/ros/jazzy/setup.bash"),
            workspace_path: Some(PathBuf::from(r"E:\Dev\Robotics\demo_ws")),
            ros_domain_id: 7,
            wsl_distro: Some("RosForge-Ubuntu-24.04".into()),
        };
        let script = build_wsl_ros_shell_script(
            &cfg,
            "colcon build --symlink-install",
            Some(Path::new(r"E:\Dev\Robotics\demo_ws")),
            true,
        );
        assert!(script.contains("export ROS_DOMAIN_ID=7;"));
        assert!(script.contains("PYTHONUNBUFFERED=1"));
        assert!(script.contains("source '/opt/ros/jazzy/setup.bash'"));
        assert!(script.contains("'/mnt/e/Dev/Robotics/demo_ws/install/setup.bash'"));
        assert!(script.contains("cd '/mnt/e/Dev/Robotics/demo_ws'"));
        assert!(script.ends_with("&& colcon build --symlink-install"));
    }

    #[tokio::test]
    async fn health_check_reports_unavailable_for_missing_setup_path() {
        let cfg = RosEnvConfig {
            ros_setup_path: PathBuf::from("/nonexistent/rosforge/test/setup.bash"),
            workspace_path: None,
            ros_domain_id: 0,
            wsl_distro: Some(DEFAULT_WSL_DISTRO.into()),
        };
        let status = check_ros_health(&cfg).await;
        assert!(!status.available);
        assert_eq!(status.ros_setup_path, "/nonexistent/rosforge/test/setup.bash");
    }

    #[tokio::test]
    async fn health_check_succeeds_when_jazzy_is_installed() {
        let setup_path = PathBuf::from("/opt/ros/jazzy/setup.bash");
        #[cfg(unix)]
        if !setup_path.exists() {
            return;
        }
        let cfg = RosEnvConfig {
            ros_setup_path: setup_path,
            workspace_path: None,
            ros_domain_id: 0,
            wsl_distro: Some(DEFAULT_WSL_DISTRO.into()),
        };
        let status = check_ros_health(&cfg).await;
        #[cfg(target_os = "windows")]
        if !status.available {
            // Skip gracefully on Windows CI runners without the local WSL Jazzy distro.
            return;
        }
        assert!(status.available, "expected ROS 2 Jazzy to be ready: {status:?}");
        assert_eq!(status.ros_distro.as_deref(), Some("jazzy"));
    }

    #[test]
    fn from_settings_expands_tilde_and_resolves_workspace_fallback() {
        let mut settings = Settings::default();
        settings.ros_domain_id = 19;
        settings.default_workspace = Some("/tmp/default_ws".to_string());
        settings.wsl_distro = Some("  My-Distro  ".to_string());

        let cfg_fallback = RosEnvConfig::from_settings(&settings, None);
        assert_eq!(cfg_fallback.ros_domain_id, 19);
        assert_eq!(
            cfg_fallback.workspace_path.as_deref(),
            Some(Path::new("/tmp/default_ws"))
        );
        assert_eq!(cfg_fallback.effective_wsl_distro(), "My-Distro");

        let cfg_override =
            RosEnvConfig::from_settings(&settings, Some(PathBuf::from("/tmp/explicit_ws")));
        assert_eq!(
            cfg_override.workspace_path.as_deref(),
            Some(Path::new("/tmp/explicit_ws"))
        );
    }

    #[test]
    fn handles_windows_wsl_path_edge_cases_and_non_streaming_script() {
        assert_eq!(windows_to_wsl_path("   "), "");
        assert_eq!(windows_to_wsl_path("D:"), "/mnt/d");
        assert_eq!(windows_to_wsl_path("//wsl$/Ubuntu/"), "/");
        assert_eq!(
            windows_to_wsl_path("//wsl.localhost/Ubuntu/home/dev/ws/"),
            "/home/dev/ws"
        );
        assert_eq!(windows_to_wsl_path(r"src\pkg\node.py"), "src/pkg/node.py");

        assert_eq!(wsl_to_windows_path("", "Ubuntu"), "");
        assert_eq!(wsl_to_windows_path(r"E:\already\win", "Ubuntu"), r"E:\already\win");
        assert_eq!(
            wsl_to_windows_path(r"\\wsl.localhost\Ubuntu\home\u", "Ubuntu"),
            r"\\wsl.localhost\Ubuntu\home\u"
        );
        assert_eq!(wsl_to_windows_path("src/pkg/node.py", "Ubuntu"), r"src\pkg\node.py");

        let cfg = RosEnvConfig {
            ros_setup_path: PathBuf::from("/opt/ros/jazzy/setup.bash"),
            workspace_path: None,
            ros_domain_id: 3,
            wsl_distro: None,
        };
        assert_eq!(cfg.effective_wsl_distro(), DEFAULT_WSL_DISTRO);
        let script = build_wsl_ros_shell_script(&cfg, "ros2 topic list", None, false);
        assert_eq!(
            script,
            "export ROS_DOMAIN_ID=3; source '/opt/ros/jazzy/setup.bash' && ros2 topic list"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn spawns_process_group_propagates_env_and_signals_cleanly() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mock_ros = tmp.path().join("mock_ros_setup.bash");
        let ws_dir = tmp.path().join("ws");
        std::fs::create_dir_all(ws_dir.join("install")).expect("create ws/install");
        std::fs::write(&mock_ros, "export MOCK_ROS_OK=yes\n").expect("write mock ros");
        std::fs::write(
            ws_dir.join("install").join("setup.bash"),
            "export MOCK_WS_OK=yes\n",
        )
        .expect("write mock ws setup");

        let cfg = RosEnvConfig {
            ros_setup_path: mock_ros,
            workspace_path: Some(ws_dir.clone()),
            ros_domain_id: 77,
            wsl_distro: None,
        };

        // 1. Verify sourcing + ROS_DOMAIN_ID + streaming env propagation
        let child = spawn_in_ros_process_group(
            &cfg,
            "printf '%s:%s:%s:%s' \"$MOCK_ROS_OK\" \"$MOCK_WS_OK\" \"$ROS_DOMAIN_ID\" \"$PYTHONUNBUFFERED\"",
            Some(&ws_dir),
        )
        .expect("spawn env check");
        let out = child.wait_with_output().await.expect("wait output");
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout), "yes:yes:77:1");

        // 2. Verify process-group signaling terminates long-running child tree
        let mut sleeper =
            spawn_in_ros_process_group(&cfg, "sleep 30", Some(&ws_dir)).expect("spawn sleeper");
        let pid = sleeper.id().expect("child pid");
        signal_process_group(pid, "TERM");
        let wait_res = tokio::time::timeout(Duration::from_secs(3), sleeper.wait())
            .await
            .expect("sleeper terminated within timeout")
            .expect("wait ok");
        assert!(!wait_res.success());
    }
}
