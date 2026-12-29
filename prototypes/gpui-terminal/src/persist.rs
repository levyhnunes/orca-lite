//! Where the window's state lives on disk, and how it starts from the Tauri app's.

use crate::store::{normalize_path_clean, PersistedState};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// Beside the Tauri app's `state.json`, which is only ever read: that app may be running,
/// and each one saves its whole state.
pub const STATE_FILE: &str = "state.gpui.json";
const TAURI_STATE_FILE: &str = "state.json";

fn var(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_default())
}

pub fn home_dir() -> PathBuf {
    var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
}

/// Where Tauri's `app_data_dir()` points on each system.
pub fn data_dir() -> PathBuf {
    let base = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        home_dir().join("Library/Application Support")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map_or_else(|| home_dir().join(".local/share"), PathBuf::from)
    };
    base.join("dev.arcadesunlabs.orca-lite")
}

/// The path Git would report for an existing folder.
pub fn canonical(path: &Path) -> Option<String> {
    let path = path.is_dir().then(|| normalize_path_clean(path))?;
    Some(path.to_string_lossy().into_owned())
}

/// The saved state; the first run starts from the Tauri app's, or from nothing.
pub fn load(data: &Path) -> Result<PersistedState, String> {
    for file in [STATE_FILE, TAURI_STATE_FILE] {
        match fs::read(data.join(file)) {
            Ok(raw) => {
                let mut state: PersistedState = serde_json::from_slice(&raw)
                    .map_err(|e| format!("Failed to parse {file}: {e}"))?;
                for project in &mut state.projects {
                    if let Some(path) = canonical(Path::new(&project.path)) {
                        project.path = path;
                    }
                }
                let last = state.last_workspace_path;
                state.last_workspace_path = last.and_then(|path| canonical(Path::new(&path)));
                return Ok(state);
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Failed to read {file}: {e}")),
        }
    }
    Ok(PersistedState::default())
}

/// The only writer of the state file. Always writes the latest state it was given.
pub struct Saver {
    data: PathBuf,
    pending: Mutex<Option<String>>,
    writing: Mutex<()>,
}

impl Saver {
    pub fn new(data: &Path) -> Self {
        Self {
            data: data.to_path_buf(),
            pending: Mutex::default(),
            writing: Mutex::default(),
        }
    }

    pub fn queue(&self, json: String) {
        *self.pending.lock().unwrap_or_else(PoisonError::into_inner) = Some(json);
    }

    /// Blocks on the disk: for a background thread, or on the way out.
    pub fn write(&self) {
        let _turn = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let pending = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(json) = pending else { return };
        // Renamed into place: a crash halfway leaves the previous state.
        let (file, draft) = (
            self.data.join(STATE_FILE),
            self.data.join(format!("{STATE_FILE}.tmp")),
        );
        let written = fs::create_dir_all(&self.data)
            .and_then(|()| fs::write(&draft, json))
            .and_then(|()| fs::rename(&draft, &file));
        if let Err(error) = written {
            eprintln!("Failed to save {}: {error}", file.display());
        }
    }
}

pub fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_folders() {
        assert_eq!(base_name(r"C:\Users\João\repo"), "repo");
        assert_eq!(base_name("/a/repo/"), "repo");
        assert_eq!(base_name("/"), "/");
    }

    #[test]
    fn starts_from_the_tauri_state_then_keeps_its_own() {
        let dir = std::env::temp_dir().join(crate::host::new_id("orca-persist"));
        fs::create_dir_all(&dir).unwrap();
        assert!(load(&dir).unwrap().projects.is_empty());
        let state = |name: &str| {
            format!(
                r#"{{"projects":[{{"id":"1","name":"{name}","path":"/x"}}],"lastWorkspacePath":null}}"#
            )
        };
        fs::write(dir.join(TAURI_STATE_FILE), state("tauri")).unwrap();
        assert_eq!(load(&dir).unwrap().projects[0].name, "tauri");
        let saver = Saver::new(&dir);
        saver.queue(state("older"));
        saver.queue(state("gpui"));
        saver.write();
        assert_eq!(load(&dir).unwrap().projects[0].name, "gpui");
        fs::write(dir.join(STATE_FILE), "{").unwrap();
        assert!(load(&dir).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
