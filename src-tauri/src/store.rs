use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedState {
    pub projects: Vec<Project>,
    pub last_workspace_path: Option<String>,
}

fn state_file_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|dir| dir.join("state.json"))
        .map_err(|e| format!("Failed to resolve app data dir: {e}"))
}

#[tauri::command]
pub async fn load_state(app: AppHandle) -> Result<PersistedState, String> {
    let path = state_file_path(&app)?;
    tauri::async_runtime::spawn_blocking(move || match fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str(&raw).map_err(|e| format!("Failed to parse state: {e}")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(PersistedState::default()),
        Err(e) => Err(format!("Failed to read state: {e}")),
    })
    .await
    .map_err(|e| format!("Load state task failed: {e}"))?
}

#[tauri::command]
pub async fn save_state(app: AppHandle, state: PersistedState) -> Result<(), String> {
    let path = state_file_path(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create app data dir: {e}"))?;
        }
        let serialized = serde_json::to_string_pretty(&state)
            .map_err(|e| format!("Failed to serialize state: {e}"))?;
        fs::write(&path, serialized).map_err(|e| format!("Failed to write state: {e}"))
    })
    .await
    .map_err(|e| format!("Save state task failed: {e}"))?
}

#[tauri::command]
pub async fn canonicalize_directory(path: String) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = Path::new(&path);
        if !p.is_dir() {
            return None;
        }
        fs::canonicalize(p)
            .ok()
            .map(|canon| canon.to_string_lossy().to_string())
    })
    .await
    .ok()
    .flatten()
}
