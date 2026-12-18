//! Reads the Tauri app's `state.json`. Never writes it: that app may be running.

use serde::Deserialize;
use std::{
    future::Future,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub emoji: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    pub projects: Vec<Project>,
    pub last_workspace_path: Option<String>,
    pub theme: Option<String>,
    pub terminal_default_theme: bool,
    pub project_filter_ids: Vec<String>,
    pub terminal_font_size: Option<u8>,
    pub sidebar_width: Option<u16>,
    pub sidebar_collapsed: bool,
    pub sidebar_density: Option<String>,
}

/// `Ok(default)` when the app has never run here.
pub fn load() -> Result<State, String> {
    // Where Tauri's `app_data_dir()` points on each system.
    let var = |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_default());
    let data = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").join("Library/Application Support")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map_or_else(|| var("HOME").join(".local/share"), PathBuf::from)
    };
    let path = data.join("dev.arcadesunlabs.orca-lite/state.json");
    match std::fs::read(&path) {
        Ok(raw) => serde_json::from_slice(&raw).map_err(|e| format!("Failed to parse state: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(format!("Failed to read state: {e}")),
    }
}

pub fn normalize_path_clean(path: &Path) -> PathBuf {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if cfg!(windows) {
        windows_path(&path.to_string_lossy()).into()
    } else {
        path
    }
}

/// Drops the `\\\\?\\` prefix `canonicalize` adds and Git's forward slashes, so the same folder
/// always has the same key. Paths too long for the plain form keep the prefix.
fn windows_path(raw: &str) -> String {
    let plain = match raw.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => raw.strip_prefix(r"\\?\").unwrap_or(raw).to_string(),
    };
    if plain.encode_utf16().count() > 259 {
        return raw.to_string();
    }
    let mut plain = plain.replace('/', r"\");
    while plain.len() > 3 && plain.ends_with('\\') {
        plain.pop();
    }
    plain
}

pub fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

/// Stands in for Tauri's: Git runs on its own thread, never on the UI's.
pub fn spawn_blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> impl Future<Output = Result<T, futures::channel::oneshot::Canceled>> {
    let (done, result) = futures::channel::oneshot::channel();
    std::thread::spawn(move || done.send(f()));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_paths_have_one_spelling() {
        let plain = r"C:\Users\João\repo";
        for raw in [r"\\?\C:\Users\João\repo", "C:/Users/João/repo/", plain] {
            assert_eq!(windows_path(raw), plain);
        }
        assert_eq!(windows_path(r"\\?\UNC\srv\x"), r"\\srv\x");
        assert_eq!(windows_path(r"\\?\C:\"), r"C:\");
        assert_eq!(base_name(plain), "repo");
        assert_eq!(base_name("/a/repo/"), "repo");
    }
}
