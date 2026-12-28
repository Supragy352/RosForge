use crate::catalog::{self, InterfaceCatalog, InterfaceDefinition};
use crate::codegen::{self, ApplyGenerateResult, FileResolution, GeneratePreview};
use crate::model::{Diagnostic, Project};
use crate::project;
use crate::ros_env::{self, RosEnvConfig, RosHealthStatus};
use crate::runner::{
    self, BuildRequest, BuildStartResponse, CleanRequest, CleanResult, RunRequest,
    RunStartResponse, RunnerStatus,
};
use crate::settings::Settings;
use crate::sync::{
    self, AddHandwrittenNodeRequest, ConvertHandwrittenRequest, PackageSourceCandidates,
    SyncWorkspaceResult, SYNC_DEBOUNCE_MS,
};
use crate::validate;
use crate::AppState;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

fn ensure_workspace_watcher(app: &AppHandle, state: &AppState, workspace_path: &str) {
    if workspace_path.trim().is_empty() {
        return;
    }
    let ws = project::expand_tilde(workspace_path);
    let app_handle = app.clone();
    let _ = state.sync.watch_workspace_with_debounce(
        &ws,
        Duration::from_millis(SYNC_DEBOUNCE_MS),
        move |changed_paths| {
            let st = app_handle.state::<AppState>();
            let maybe_event = {
                let Ok(mut active_guard) = st.active_project.lock() else {
                    return;
                };
                active_guard
                    .as_mut()
                    .and_then(|proj| st.sync.process_changed_paths(proj, &changed_paths))
            };
            if let Some(ev) = maybe_event {
                let _ = app_handle.emit("rosforge:project-synced", &ev);
            }
        },
    );
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PingResponse {
    pub ok: bool,
    pub reply: String,
    pub app_version: String,
    pub platform: String,
}

#[tauri::command]
#[specta::specta]
pub fn ping(message: Option<String>) -> PingResponse {
    let reply = match message {
        Some(msg) if !msg.trim().is_empty() => format!("pong: {}", msg.trim()),
        _ => "pong".to_string(),
    };

    PingResponse {
        ok: true,
        reply,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        platform: std::env::consts::OS.to_string(),
    }
}

#[tauri::command]
#[specta::specta]
pub fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> {
    let guard = state
        .settings
        .lock()
        .map_err(|_| "settings lock poisoned".to_string())?;
    Ok(guard.clone())
}

#[tauri::command]
#[specta::specta]
pub fn save_settings(state: State<'_, AppState>, settings: Settings) -> Result<Settings, String> {
    state
        .settings_store
        .save(&settings)
        .map_err(|e| e.to_string())?;

    let mut guard = state
        .settings
        .lock()
        .map_err(|_| "settings lock poisoned".to_string())?;
    *guard = settings.clone();
    Ok(settings)
}

#[tauri::command]
#[specta::specta]
pub async fn check_ros_health(state: State<'_, AppState>) -> Result<RosHealthStatus, String> {
    let settings = {
        let guard = state
            .settings
            .lock()
            .map_err(|_| "settings lock poisoned".to_string())?;
        guard.clone()
    };

    let config = RosEnvConfig::from_settings(&settings, None);
    Ok(ros_env::check_ros_health(&config).await)
}

/// F6.1: one poll of the running ROS graph. The frontend drives the interval.
#[tauri::command]
#[specta::specta]
pub async fn poll_live_graph(state: State<'_, AppState>) -> Result<crate::live::LiveGraph, String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "settings lock poisoned".to_string())?
        .clone();
    let config = RosEnvConfig::from_settings(&settings, None);
    Ok(crate::live::poll_live_graph(&config).await)
}

#[tauri::command]
#[specta::specta]
pub fn open_workspace(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_path: String,
    project_name: Option<String>,
) -> Result<Project, String> {
    let ws = project::expand_tilde(&workspace_path);
    let loaded = project::open_or_init_workspace(&ws, project_name.as_deref())
        .map_err(|e| e.to_string())?;
    let proj = sync::sync_project_from_disk(&loaded)
        .map(|r| r.project)
        .unwrap_or(loaded);

    {
        let mut settings = state
            .settings
            .lock()
            .map_err(|_| "settings lock poisoned".to_string())?;
        project::record_recent_workspace(&mut settings.recent_workspaces, &proj.workspace_path);
        let _ = state.settings_store.save(&settings);
    }

    if let Ok(mut active) = state.active_project.lock() {
        *active = Some(proj.clone());
    }
    ensure_workspace_watcher(&app, &state, &proj.workspace_path);

    Ok(proj)
}

#[tauri::command]
#[specta::specta]
pub fn save_project(
    app: AppHandle,
    state: State<'_, AppState>,
    project: Project,
) -> Result<Project, String> {
    project::save_project(&project).map_err(|e| e.to_string())?;

    if let Ok(mut active) = state.active_project.lock() {
        *active = Some(project.clone());
    }
    ensure_workspace_watcher(&app, &state, &project.workspace_path);

    Ok(project)
}

#[tauri::command]
#[specta::specta]
pub fn create_example_project(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_path: String,
) -> Result<Project, String> {
    let ws_trimmed = workspace_path.trim();
    if ws_trimmed.is_empty() {
        return Err("Workspace path cannot be empty".to_string());
    }
    let ws_path = project::expand_tilde(ws_trimmed);
    let ws_expanded = ws_path.display().to_string();

    // Never clobber an existing project: reopen it instead (and still record recent + active state).
    let proj = if project::project_file_path(&ws_path).exists() {
        let mut loaded = project::load_project(&ws_path).map_err(|e| e.to_string())?;
        loaded.workspace_path = ws_expanded;
        loaded
    } else {
        let (maint_name, maint_email) = {
            let settings = state
                .settings
                .lock()
                .map_err(|_| "settings lock poisoned".to_string())?;
            (
                settings.default_maintainer_name.clone(),
                settings.default_maintainer_email.clone(),
            )
        };

        let example =
            project::build_talker_listener_example(&ws_expanded, &maint_name, &maint_email);
        project::save_project(&example).map_err(|e| e.to_string())?;
        example
    };

    {
        let mut settings = state
            .settings
            .lock()
            .map_err(|_| "settings lock poisoned".to_string())?;
        project::record_recent_workspace(&mut settings.recent_workspaces, &proj.workspace_path);
        let _ = state.settings_store.save(&settings);
    }

    if let Ok(mut active) = state.active_project.lock() {
        *active = Some(proj.clone());
    }
    ensure_workspace_watcher(&app, &state, &proj.workspace_path);

    Ok(proj)
}

#[tauri::command]
#[specta::specta]
pub fn validate_project(project: Project) -> Vec<Diagnostic> {
    validate::validate_project(&project)
}

#[tauri::command]
#[specta::specta]
pub async fn get_interface_catalog(
    state: State<'_, AppState>,
    refresh: bool,
) -> Result<InterfaceCatalog, String> {
    let (settings, active_ws) = {
        let settings = state
            .settings
            .lock()
            .map_err(|_| "settings lock poisoned".to_string())?
            .clone();
        let active_ws = state
            .active_project
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|p| PathBuf::from(&p.workspace_path)));
        (settings, active_ws)
    };

    let config = RosEnvConfig::from_settings(&settings, active_ws);
    Ok(catalog::load_catalog(&config, refresh).await)
}

#[tauri::command]
#[specta::specta]
pub async fn show_interface(
    state: State<'_, AppState>,
    interface_type: String,
) -> Result<InterfaceDefinition, String> {
    let (settings, active_ws) = {
        let settings = state
            .settings
            .lock()
            .map_err(|_| "settings lock poisoned".to_string())?
            .clone();
        let active_ws = state
            .active_project
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|p| PathBuf::from(&p.workspace_path)));
        (settings, active_ws)
    };

    let config = RosEnvConfig::from_settings(&settings, active_ws);
    catalog::show_interface(&config, &interface_type).await
}

#[tauri::command]
#[specta::specta]
pub fn preview_generate(project: Project) -> GeneratePreview {
    codegen::preview_generate(&project)
}

#[tauri::command]
#[specta::specta]
pub fn apply_generate(
    app: AppHandle,
    state: State<'_, AppState>,
    project: Project,
    resolutions: BTreeMap<String, FileResolution>,
) -> Result<ApplyGenerateResult, String> {
    ensure_workspace_watcher(&app, &state, &project.workspace_path);
    let mut result = codegen::apply_generate_with_sync(&project, &resolutions, Some(&state.sync))?;
    if let Ok(synced) = sync::sync_project_from_disk(&result.project) {
        result.project = synced.project;
    }
    if let Ok(mut active) = state.active_project.lock() {
        *active = Some(result.project.clone());
    }
    Ok(result)
}

#[tauri::command]
#[specta::specta]
pub fn sync_workspace(
    app: AppHandle,
    state: State<'_, AppState>,
    project: Project,
) -> Result<SyncWorkspaceResult, String> {
    ensure_workspace_watcher(&app, &state, &project.workspace_path);
    let res = sync::sync_project_from_disk(&project)?;
    if let Ok(mut active) = state.active_project.lock() {
        *active = Some(res.project.clone());
    }
    Ok(res)
}

/// M5 (F5.1–F5.4): import existing ROS 2 packages found under `scan_folder` (default: workspace root).
#[tauri::command]
#[specta::specta]
pub fn import_packages(
    app: AppHandle,
    state: State<'_, AppState>,
    project: Project,
    scan_folder: Option<String>,
) -> Result<crate::import::ImportPackagesResult, String> {
    let res = crate::import::import_packages_from_folder(&project, scan_folder.as_deref(), true)?;
    ensure_workspace_watcher(&app, &state, &res.project.workspace_path);
    if let Ok(mut active) = state.active_project.lock() {
        *active = Some(res.project.clone());
    }
    Ok(res)
}

#[tauri::command]
#[specta::specta]
pub fn convert_node_to_handwritten(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ConvertHandwrittenRequest,
) -> Result<Project, String> {
    ensure_workspace_watcher(&app, &state, &request.project.workspace_path);
    let updated = sync::convert_node_to_handwritten(request, Some(&state.sync))?;
    if let Ok(mut active) = state.active_project.lock() {
        *active = Some(updated.clone());
    }
    Ok(updated)
}

#[tauri::command]
#[specta::specta]
pub fn add_handwritten_node(
    app: AppHandle,
    state: State<'_, AppState>,
    request: AddHandwrittenNodeRequest,
) -> Result<Project, String> {
    ensure_workspace_watcher(&app, &state, &request.project.workspace_path);
    let updated = sync::add_handwritten_node(request, Some(&state.sync))?;
    if let Ok(mut active) = state.active_project.lock() {
        *active = Some(updated.clone());
    }
    Ok(updated)
}

#[tauri::command]
#[specta::specta]
pub fn list_package_source_candidates(
    project: Project,
    package_id: String,
) -> Result<PackageSourceCandidates, String> {
    sync::list_package_source_candidates(&project, &package_id)
}

#[tauri::command]
#[specta::specta]
pub fn open_devtools(app: AppHandle, toggle: Option<bool>) -> Result<bool, String> {
    let win = app
        .get_webview_window("main")
        .ok_or_else(|| "main webview window not found".to_string())?;
    if toggle.unwrap_or(false) && win.is_devtools_open() {
        win.close_devtools();
        return Ok(false);
    }
    win.open_devtools();
    Ok(true)
}

#[tauri::command]
#[specta::specta]
pub fn start_build(
    app: AppHandle,
    state: State<'_, AppState>,
    mut request: BuildRequest,
) -> Result<BuildStartResponse, String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "settings lock poisoned".to_string())?
        .clone();
    let ws = project::expand_tilde(&request.workspace_path);
    request.workspace_path = ws.display().to_string();
    let config = RosEnvConfig::from_settings(&settings, Some(ws));
    state.runner.start_build(app, config, request)
}

#[tauri::command]
#[specta::specta]
pub fn cancel_build(state: State<'_, AppState>) -> Result<bool, String> {
    state.runner.cancel_build()
}

#[tauri::command]
#[specta::specta]
pub fn clean_workspace(
    state: State<'_, AppState>,
    mut request: CleanRequest,
) -> Result<CleanResult, String> {
    request.workspace_path = project::expand_tilde(&request.workspace_path)
        .display()
        .to_string();
    state.runner.clean_workspace(request)
}

#[tauri::command]
#[specta::specta]
pub fn start_run(
    app: AppHandle,
    state: State<'_, AppState>,
    mut request: RunRequest,
) -> Result<RunStartResponse, String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "settings lock poisoned".to_string())?
        .clone();
    let ws = project::expand_tilde(&request.workspace_path);
    request.workspace_path = ws.display().to_string();
    let config = RosEnvConfig::from_settings(&settings, Some(ws));
    state.runner.start_run(app, config, request)
}

#[tauri::command]
#[specta::specta]
pub fn stop_run(state: State<'_, AppState>, run_id: String) -> Result<bool, String> {
    state.runner.stop_run(&run_id)
}

#[tauri::command]
#[specta::specta]
pub fn get_runner_status(state: State<'_, AppState>) -> RunnerStatus {
    state.runner.status()
}

#[tauri::command]
#[specta::specta]
pub fn open_in_editor(
    state: State<'_, AppState>,
    file: String,
    line: Option<u32>,
) -> Result<(), String> {
    let editor_cmd = state
        .settings
        .lock()
        .map_err(|_| "settings lock poisoned".to_string())?
        .external_editor_command
        .clone();
    let expanded = project::expand_tilde(&file).display().to_string();
    runner::open_in_external_editor(&editor_cmd, &expanded, line)
}



