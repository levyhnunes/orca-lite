mod git;
mod pty;
mod store;

use pty::PtyManager;
use tauri::Manager;

#[tauri::command]
fn open_emoji_picker(app: tauri::AppHandle) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        app.run_on_main_thread(|| {
            if let Some(mtm) = objc2::MainThreadMarker::new() {
                let ns_app = objc2_app_kit::NSApplication::sharedApplication(mtm);
                ns_app.orderFrontCharacterPalette(None);
            }
        })
        .map_err(|e| format!("Failed to open emoji picker: {e}"))?;
        return Ok(true);
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Ok(false)
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(PtyManager::default())
        .invoke_handler(tauri::generate_handler![
            pty::pty_spawn,
            pty::pty_write,
            pty::pty_resize,
            pty::pty_kill,
            git::git_inspect_repo,
            git::git_list_branches,
            git::git_create_worktree,
            git::git_remove_worktree,
            store::load_state,
            store::save_state,
            store::canonicalize_directory,
            open_emoji_picker,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                let manager = app_handle.state::<PtyManager>();
                manager.kill_all();
            }
        });
}
