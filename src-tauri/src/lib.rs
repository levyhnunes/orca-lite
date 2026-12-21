mod agent_hooks;
mod git;
mod git_watcher;
mod messaging;
mod pty;
mod store;

use git_watcher::GitWatcher;
use messaging::MessagingHub;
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
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .manage(PtyManager::default())
        .manage(MessagingHub::default())
        .setup(|app| {
            // Agent status is optional: a failed hook server must never block the app.
            let hook_server = agent_hooks::AgentHookServer::start(app.handle())
                .unwrap_or_else(|e| {
                    eprintln!("Agent status hooks disabled: {e}");
                    agent_hooks::AgentHookServer::disabled(app.handle())
                });
            app.manage(hook_server);
            app.manage(GitWatcher::start(app.handle()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            pty::pty_spawn,
            pty::pty_write,
            pty::pty_resize,
            pty::pty_kill,
            git::git_inspect_repo,
            git::git_list_branches,
            git::git_fetch,
            git::git_pull,
            git::git_create_worktree,
            git::git_remove_worktree,
            git::git_pending_changes,
            git::git_commit_history,
            git::git_commit_files,
            git::git_working_diff,
            git::git_commit_diff,
            git_watcher::git_sync_watchers,
            git_watcher::git_probe_non_git_projects,
            store::load_state,
            store::save_state,
            store::canonicalize_directory,
            agent_hooks::get_agent_integrations,
            agent_hooks::install_agent_hook,
            agent_hooks::uninstall_agent_hook,
            messaging::messaging_set_tab_title,
            messaging::messaging_remove_tabs,
            open_emoji_picker,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                let manager = app_handle.state::<PtyManager>();
                manager.kill_all();
                let watcher = app_handle.state::<GitWatcher>();
                watcher.shutdown();
            }
        });
}
