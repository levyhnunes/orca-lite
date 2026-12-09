use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub added_at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedState {
    pub projects: Vec<Project>,
    pub last_workspace_path: Option<String>,
}

fn state_file_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve app data dir: {e}"))?;
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create app data dir: {e}"))?;
    Ok(dir.join("state.json"))
}

#[tauri::command]
pub fn load_state(app: AppHandle) -> Result<PersistedState, String> {
    let path = state_file_path(&app)?;
    if !path.exists() {
        return Ok(PersistedState::default());
    }

    let raw = fs::read_to_string(&path).map_err(|e| format!("Failed to read state: {e}"))?;
    serde_json::from_str(&raw).map_err(|e| format!("Failed to parse state: {e}"))
}

#[tauri::command]
pub fn save_state(app: AppHandle, state: PersistedState) -> Result<(), String> {
    let path = state_file_path(&app)?;
    let serialized =
        serde_json::to_string_pretty(&state).map_err(|e| format!("Failed to serialize state: {e}"))?;
    fs::write(&path, serialized).map_err(|e| format!("Failed to write state: {e}"))
}

#[tauri::command]
pub fn validate_directory(path: String) -> bool {
    Path::new(&path).is_dir()
}
