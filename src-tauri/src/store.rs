use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedState {
    pub projects: Vec<Project>,
    pub last_workspace_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal_default_theme: bool,
    /// Project ids selected in the sidebar filter; empty = show every project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub project_filter_ids: Vec<String>,
    /// Terminal font size in px chosen via Cmd +/-; absent = default size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_font_size: Option<u8>,
    /// Sidebar width in px chosen by dragging its edge; absent = default width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<u16>,
    /// Whether the left sidebar is collapsed (toggled via Cmd+B).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sidebar_collapsed: bool,
    /// Explorer sidebar row density ("compact" | "comfortable"); absent = "compact".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_density: Option<String>,
    /// Whether desktop notifications for agent events are enabled; absent = true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_notifications: Option<bool>,
    /// Custom global keybinding overrides (Some(chord) = custom, None = disabled).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keybindings: BTreeMap<String, Option<String>>,
    /// Whether click-triggered Status Bar shortcut hints are enabled; absent = true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut_hints: Option<bool>,
    /// Window layout of the GPUI app ("classic" | "minimal"); absent = "classic".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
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

/// Strips Windows extended-length verbatim prefixes (`\\?\C:\...` -> `C:\...`,
/// `\\?\UNC\server\share` -> `\\server\share`) when the simplified path fits
/// within Win32's legacy `MAX_PATH`. `std::fs::canonicalize` on Windows always
/// emits `\\?\...`, which `cmd.exe` rejects as an unsupported UNC directory
/// (falling back to `C:\Windows`) and which breaks equality with Git paths.
#[cfg(any(windows, test))]
pub(crate) fn strip_windows_verbatim_prefix(raw: &str) -> String {
    const MAX_LEGACY_WIN_PATH: usize = 259;

    if let Some(rest) = raw
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| raw.strip_prefix(r"\\?\unc\"))
    {
        let simplified = format!(r"\\{rest}");
        if simplified.encode_utf16().count() <= MAX_LEGACY_WIN_PATH {
            return simplified;
        }
        return raw.to_string();
    }

    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        let is_drive_path = bytes.len() >= 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes.len() == 2 || bytes[2] == b'\\' || bytes[2] == b'/');
        if is_drive_path && rest.encode_utf16().count() <= MAX_LEGACY_WIN_PATH {
            return rest.to_string();
        }
    }

    raw.to_string()
}

/// Normalizes a Windows path string: strips any `\\?\` verbatim prefix,
/// converts forward slashes (such as from Git on Windows) to backslashes,
/// and trims trailing separators except on drive roots (`C:\`).
#[cfg(any(windows, test))]
pub(crate) fn normalize_windows_path_string(raw: &str) -> String {
    let stripped = strip_windows_verbatim_prefix(raw);
    let mut normalized = stripped.replace('/', r"\");
    while normalized.ends_with('\\') && normalized.len() > 3 {
        if normalized == r"\\" {
            break;
        }
        normalized.pop();
    }
    normalized
}

/// Canonicalizes an existing path on disk and returns a clean, shell-safe
/// representation. On Windows, strips the `\\?\` verbatim prefix emitted by
/// `std::fs::canonicalize` and enforces backslash separators so workspace keys,
/// Git worktrees, and shell `cwd` all match.
pub(crate) fn canonicalize_path_clean(path: &Path) -> Option<PathBuf> {
    let canon = fs::canonicalize(path).ok()?;
    #[cfg(windows)]
    {
        Some(PathBuf::from(normalize_windows_path_string(
            &canon.to_string_lossy(),
        )))
    }
    #[cfg(not(windows))]
    {
        Some(canon)
    }
}

/// Best-effort clean path normalization for paths that may or may not exist yet
/// on disk (e.g. a newly created worktree target or a `cwd` passed to PTY/Git).
pub(crate) fn normalize_path_clean(path: &Path) -> PathBuf {
    if let Some(canon) = canonicalize_path_clean(path) {
        return canon;
    }
    #[cfg(windows)]
    {
        PathBuf::from(normalize_windows_path_string(&path.to_string_lossy()))
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

#[tauri::command]
pub async fn canonicalize_directory(path: String) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = Path::new(&path);
        if !p.is_dir() {
            return None;
        }
        canonicalize_path_clean(p).map(|canon| canon.to_string_lossy().to_string())
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_legacy_state_without_emoji() {
        let raw = r#"{
            "projects": [
                { "id": "proj_1", "name": "orca-lite", "path": "/tmp/orca-lite" }
            ],
            "lastWorkspacePath": "/tmp/orca-lite"
        }"#;

        let state: PersistedState = serde_json::from_str(raw).expect("should parse legacy JSON");
        assert_eq!(state.projects.len(), 1);
        assert_eq!(state.projects[0].emoji, None);
        assert_eq!(state.theme, None);
        assert!(!state.terminal_default_theme);
        assert!(state.project_filter_ids.is_empty());
        assert_eq!(state.terminal_font_size, None);
        assert_eq!(state.sidebar_width, None);
        assert!(!state.sidebar_collapsed);
        assert_eq!(state.sidebar_density, None);
        assert_eq!(state.agent_notifications, None);
        assert!(state.keybindings.is_empty());
        assert_eq!(state.shortcut_hints, None);
        assert_eq!(state.layout, None);
    }

    #[test]
    fn serializes_and_deserializes_project_emoji() {
        let state = PersistedState {
            projects: vec![
                Project {
                    id: "proj_1".into(),
                    name: "orca-lite".into(),
                    path: "/tmp/orca-lite".into(),
                    emoji: Some("🐋".into()),
                },
                Project {
                    id: "proj_2".into(),
                    name: "plain".into(),
                    path: "/tmp/plain".into(),
                    emoji: None,
                },
            ],
            last_workspace_path: Some("/tmp/orca-lite".into()),
            theme: Some("nordic".into()),
            terminal_default_theme: true,
            project_filter_ids: vec!["proj_1".into()],
            terminal_font_size: Some(15),
            sidebar_width: Some(320),
            sidebar_collapsed: true,
            sidebar_density: Some("comfortable".into()),
            agent_notifications: Some(false),
            keybindings: BTreeMap::from([
                ("newTab".into(), Some("Meta+Shift+T".into())),
                ("toggleGitPanel".into(), None),
            ]),
            shortcut_hints: Some(false),
            layout: None,
        };

        let json = serde_json::to_string(&state).expect("should serialize");
        assert!(json.contains("\"emoji\":\"🐋\""));
        assert!(!json.contains("\"emoji\":null"));
        assert!(json.contains("\"theme\":\"nordic\""));
        assert!(json.contains("\"terminalDefaultTheme\":true"));
        assert!(json.contains("\"projectFilterIds\":[\"proj_1\"]"));
        assert!(json.contains("\"terminalFontSize\":15"));
        assert!(json.contains("\"sidebarWidth\":320"));
        assert!(json.contains("\"sidebarCollapsed\":true"));
        assert!(json.contains("\"sidebarDensity\":\"comfortable\""));
        assert!(json.contains("\"agentNotifications\":false"));
        assert!(json.contains("\"keybindings\":{\"newTab\":\"Meta+Shift+T\",\"toggleGitPanel\":null}"));
        assert!(json.contains("\"shortcutHints\":false"));

        let parsed: PersistedState = serde_json::from_str(&json).expect("should deserialize");
        assert_eq!(parsed.projects, state.projects);
        assert_eq!(parsed.theme.as_deref(), Some("nordic"));
        assert!(parsed.terminal_default_theme);
        assert_eq!(parsed.project_filter_ids, vec!["proj_1".to_string()]);
        assert_eq!(parsed.terminal_font_size, Some(15));
        assert_eq!(parsed.sidebar_width, Some(320));
        assert!(parsed.sidebar_collapsed);
        assert_eq!(parsed.sidebar_density.as_deref(), Some("comfortable"));
        assert_eq!(parsed.agent_notifications, Some(false));
        assert_eq!(parsed.keybindings.get("newTab"), Some(&Some("Meta+Shift+T".to_string())));
        assert_eq!(parsed.keybindings.get("toggleGitPanel"), Some(&None));
        assert_eq!(parsed.shortcut_hints, Some(false));
    }

    #[test]
    fn strips_windows_verbatim_prefixes_and_normalizes_separators() {
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\C:\Users\dev\repo"),
            r"C:\Users\dev\repo"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\D:\"),
            r"D:\"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\UNC\fileserver\share\repo"),
            r"\\fileserver\share\repo"
        );
        assert_eq!(
            strip_windows_verbatim_prefix("/Users/dev/repo"),
            "/Users/dev/repo"
        );

        assert_eq!(
            normalize_windows_path_string(r"\\?\C:\Users\João\repo.worktrees\feat-1\"),
            r"C:\Users\João\repo.worktrees\feat-1"
        );
        assert_eq!(
            normalize_windows_path_string("C:/Users/dev/repo.worktrees/feat-1/"),
            r"C:\Users\dev\repo.worktrees\feat-1"
        );
        assert_eq!(
            normalize_windows_path_string(r"C:/Users/dev/repo.worktrees\feat-1"),
            r"C:\Users\dev\repo.worktrees\feat-1"
        );
        assert_eq!(normalize_windows_path_string(r"\\?\C:\"), r"C:\");

        // Paths exceeding legacy MAX_PATH must keep the \\?\ verbatim prefix.
        let long_path = format!(r"\\?\C:\{}", "a".repeat(260));
        assert_eq!(strip_windows_verbatim_prefix(&long_path), long_path);
    }
}
