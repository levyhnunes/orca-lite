use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::State;

const FRAME_DATA: u8 = 0;
const FRAME_EXIT: u8 = 1;

struct PtySession {
    generation: u64,
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
}

impl PtySession {
    fn kill(&self) {
        let mut killer = self.killer.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = killer.kill();
    }
}

#[derive(Default)]
pub struct PtyManager {
    sessions: Arc<Mutex<HashMap<String, Arc<PtySession>>>>,
    next_generation: AtomicU64,
}

impl PtyManager {
    fn lock_sessions(&self) -> MutexGuard<'_, HashMap<String, Arc<PtySession>>> {
        self.sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn get_session(&self, id: &str) -> Option<Arc<PtySession>> {
        self.lock_sessions().get(id).cloned()
    }

    pub fn kill_all(&self) {
        let drained: Vec<Arc<PtySession>> = self
            .lock_sessions()
            .drain()
            .map(|(_, session)| session)
            .collect();
        for session in drained {
            session.kill();
        }
    }
}

fn make_pty_size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows: rows.max(2),
        cols: cols.max(2),
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn default_shell() -> String {
    #[cfg(unix)]
    {
        std::env::var("SHELL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "/bin/zsh".to_string())
    }
    #[cfg(windows)]
    {
        std::env::var("COMSPEC").unwrap_or_else(|_| "powershell.exe".to_string())
    }
}

#[tauri::command]
pub async fn pty_spawn(
    id: String,
    cwd: String,
    cols: u16,
    rows: u16,
    on_event: Channel<InvokeResponseBody>,
    manager: State<'_, PtyManager>,
) -> Result<(), String> {
    let sessions_map = Arc::clone(&manager.sessions);
    let generation = manager.next_generation.fetch_add(1, Ordering::Relaxed);

    tauri::async_runtime::spawn_blocking(move || {
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(make_pty_size(cols, rows))
            .map_err(|e| format!("Failed to open PTY: {e}"))?;

        let shell = default_shell();
        let mut cmd = CommandBuilder::new(&shell);

        #[cfg(unix)]
        {
            cmd.arg("-l");
        }

        if !cwd.is_empty() && std::path::Path::new(&cwd).is_dir() {
            cmd.cwd(&cwd);
        }

        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "orca-lite");
        if std::env::var("LANG").is_err() {
            cmd.env("LANG", "en_US.UTF-8");
        }

        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("Failed to spawn shell '{shell}': {e}"))?;

        // Drop slave handle in parent so EOF propagates when child exits.
        drop(pair.slave);

        let killer = child.clone_killer();
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("Failed to clone PTY reader: {e}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("Failed to take PTY writer: {e}"))?;

        let session = Arc::new(PtySession {
            generation,
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            killer: Mutex::new(killer),
        });

        let previous = sessions_map
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.clone(), session);
        if let Some(old) = previous {
            old.kill();
        }

        thread::spawn(move || {
            let mut buf = [0u8; 16384];
            buf[0] = FRAME_DATA;

            loop {
                match reader.read(&mut buf[1..]) {
                    Ok(0) => break,
                    Ok(n) => {
                        if on_event
                            .send(InvokeResponseBody::Raw(buf[..1 + n].to_vec()))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }

            let exit_code = child.wait().ok().map(|status| status.exit_code());
            let mut exit_frame = Vec::with_capacity(5);
            exit_frame.push(FRAME_EXIT);
            if let Some(code) = exit_code {
                exit_frame.extend_from_slice(&code.to_le_bytes());
            }
            let _ = on_event.send(InvokeResponseBody::Raw(exit_frame));

            let mut sessions = sessions_map
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if sessions
                .get(&id)
                .is_some_and(|current| current.generation == generation)
            {
                sessions.remove(&id);
            }
        });

        Ok(())
    })
    .await
    .map_err(|e| format!("PTY spawn task failed: {e}"))?
}

#[tauri::command]
pub async fn pty_write(
    id: String,
    data: String,
    manager: State<'_, PtyManager>,
) -> Result<(), String> {
    let Some(session) = manager.get_session(&id) else {
        return Ok(());
    };

    tauri::async_runtime::spawn_blocking(move || {
        let mut writer = session
            .writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        writer
            .write_all(data.as_bytes())
            .map_err(|e| format!("Failed to write to PTY: {e}"))?;
        writer
            .flush()
            .map_err(|e| format!("Failed to flush PTY: {e}"))
    })
    .await
    .map_err(|e| format!("PTY write task failed: {e}"))?
}

#[tauri::command]
pub async fn pty_resize(
    id: String,
    cols: u16,
    rows: u16,
    manager: State<'_, PtyManager>,
) -> Result<(), String> {
    let Some(session) = manager.get_session(&id) else {
        return Ok(());
    };

    tauri::async_runtime::spawn_blocking(move || {
        let master = session
            .master
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        master
            .resize(make_pty_size(cols, rows))
            .map_err(|e| format!("Failed to resize PTY: {e}"))
    })
    .await
    .map_err(|e| format!("PTY resize task failed: {e}"))?
}

#[tauri::command]
pub async fn pty_kill(id: String, manager: State<'_, PtyManager>) -> Result<(), String> {
    let removed = manager.lock_sessions().remove(&id);
    if let Some(session) = removed {
        tauri::async_runtime::spawn_blocking(move || {
            session.kill();
        })
        .await
        .map_err(|e| format!("PTY kill task failed: {e}"))?;
    }
    Ok(())
}
