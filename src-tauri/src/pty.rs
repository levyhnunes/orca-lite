use crate::agent_hooks::AgentHookServer;
use crate::messaging::MessagingHub;
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::State;

const FRAME_DATA: u8 = 0;
const FRAME_EXIT: u8 = 1;

const IDLE_IMMEDIATE_MS: u64 = 16;
const BURST_COALESCE_MS: u64 = 4;
const MAX_BATCH_BYTES: usize = 65_536;

#[derive(Debug, PartialEq, Eq)]
enum PushAction {
    SendNow(Vec<u8>),
    ScheduleFlush,
    Buffered,
}

struct CoalesceBuffer {
    buf: Vec<u8>,
    last_flush: Option<Instant>,
    flush_scheduled: bool,
    closed: bool,
}

impl CoalesceBuffer {
    fn new() -> Self {
        Self {
            buf: Vec::new(),
            last_flush: None,
            flush_scheduled: false,
            closed: false,
        }
    }

    fn push(&mut self, data: &[u8], now: Instant) -> PushAction {
        if self.closed || data.is_empty() {
            return PushAction::Buffered;
        }

        let is_idle = self
            .last_flush
            .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(IDLE_IMMEDIATE_MS));

        if self.buf.is_empty() && is_idle && data.len() < MAX_BATCH_BYTES {
            let mut frame = Vec::with_capacity(1 + data.len());
            frame.push(FRAME_DATA);
            frame.extend_from_slice(data);
            self.last_flush = Some(now);
            return PushAction::SendNow(frame);
        }

        if self.buf.is_empty() {
            self.buf.push(FRAME_DATA);
        }
        self.buf.extend_from_slice(data);

        if self.buf.len() - 1 >= MAX_BATCH_BYTES {
            let frame = std::mem::take(&mut self.buf);
            self.last_flush = Some(now);
            self.flush_scheduled = false;
            return PushAction::SendNow(frame);
        }

        if !self.flush_scheduled {
            self.flush_scheduled = true;
            PushAction::ScheduleFlush
        } else {
            PushAction::Buffered
        }
    }

    fn take_scheduled(&mut self, now: Instant) -> Option<Vec<u8>> {
        self.flush_scheduled = false;
        if self.closed || self.buf.len() <= 1 {
            return None;
        }
        self.last_flush = Some(now);
        Some(std::mem::take(&mut self.buf))
    }

    fn flush_and_close(&mut self) -> Option<Vec<u8>> {
        self.closed = true;
        self.flush_scheduled = false;
        if self.buf.len() <= 1 {
            self.buf.clear();
            return None;
        }
        Some(std::mem::take(&mut self.buf))
    }
}

struct PtySession {
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    /// The tab's shell. When it is the terminal's foreground process, no agent is running.
    #[cfg_attr(not(unix), allow(dead_code))]
    shell_pid: Option<u32>,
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

    /// Writes a message into a PTY only while a program other than the shell (the agent)
    /// owns the terminal's foreground. Blocking: call it from `spawn_blocking`.
    pub fn write_to_agent(&self, id: &str, data: &[u8]) -> Result<(), String> {
        // `get_session` clones the Arc and releases the map lock before any syscall.
        let session = self
            .get_session(id)
            .ok_or_else(|| "terminal is closed".to_string())?;

        #[cfg(unix)]
        {
            let foreground = session
                .master
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .process_group_leader();
            match (foreground, session.shell_pid) {
                (Some(fg), Some(shell)) if i64::from(fg) != i64::from(shell) => {}
                (Some(_), Some(_)) => return Err("the shell, not an agent, is in the foreground".into()),
                _ => return Err("cannot tell which program is in the foreground".into()),
            }
        }

        let mut writer = session
            .writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        writer
            .write_all(data)
            .and_then(|()| writer.flush())
            .map_err(|e| format!("Failed to write to PTY: {e}"))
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

/// `dir` first, then `current`, without an empty entry (which would mean the cwd).
#[cfg(unix)]
fn prepend_path(dir: &str, current: &str) -> String {
    if current.is_empty() {
        dir.to_string()
    } else {
        format!("{dir}:{current}")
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
            .unwrap_or_else(|| {
                if cfg!(target_os = "macos") {
                    "/bin/zsh".to_string()
                } else {
                    "/bin/sh".to_string()
                }
            })
    }
    #[cfg(windows)]
    {
        std::env::var("COMSPEC").unwrap_or_else(|_| "powershell.exe".to_string())
    }
}

#[tauri::command]
pub async fn pty_spawn(
    id: String,
    tab_id: String,
    cwd: String,
    title: Option<String>,
    initial_input: Option<String>,
    cols: u16,
    rows: u16,
    on_event: Channel<InvokeResponseBody>,
    manager: State<'_, PtyManager>,
    hook_server: State<'_, AgentHookServer>,
    messaging: State<'_, MessagingHub>,
) -> Result<(), String> {
    // A new shell in this tab: any agent that ran there before is gone.
    messaging.register_pty(&tab_id, &id, &cwd, title.as_deref());
    let sessions_map = Arc::clone(&manager.sessions);
    let hook_env = hook_server.is_enabled().then(|| {
        (
            hook_server.url().to_string(),
            hook_server.token().to_string(),
            hook_server.script_path().to_string_lossy().to_string(),
        )
    });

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

        let resolved_cwd = if cwd.is_empty() {
            String::new()
        } else {
            crate::store::normalize_path_clean(std::path::Path::new(&cwd))
                .to_string_lossy()
                .to_string()
        };

        if !resolved_cwd.is_empty() && std::path::Path::new(&resolved_cwd).is_dir() {
            cmd.cwd(&resolved_cwd);
        }

        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "orca-lite");
        cmd.env("ORCA_LITE_PTY_ID", &id);
        cmd.env("ORCA_LITE_TAB_ID", &tab_id);
        cmd.env("ORCA_LITE_WORKSPACE", &resolved_cwd);
        if let Some((hook_url, hook_token, hook_script)) = &hook_env {
            cmd.env("ORCA_LITE_HOOK_URL", hook_url);
            cmd.env("ORCA_LITE_HOOK_TOKEN", hook_token);
            cmd.env("ORCA_LITE_HOOK_SCRIPT", hook_script);
            // `orca-lite-msg` lives next to the hook script (Unix only, like the script).
            #[cfg(unix)]
            if let Some(dir) = std::path::Path::new(hook_script).parent() {
                let current = std::env::var("PATH").unwrap_or_default();
                cmd.env("PATH", prepend_path(&dir.to_string_lossy(), &current));
                cmd.env(
                    "ORCA_LITE_MSG",
                    dir.join(crate::agent_hooks::MSG_SCRIPT_FILENAME),
                );
            }
        }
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
        let shell_pid = child.process_id();
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("Failed to clone PTY reader: {e}"))?;
        let mut writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("Failed to take PTY writer: {e}"))?;
        // e.g. `grok\r` for a tab opened by `orca-lite-msg send`: the TTY buffers it until
        // the login shell reads its first line.
        if let Some(input) = initial_input.as_deref().filter(|s| !s.is_empty()) {
            let _ = writer
                .write_all(input.as_bytes())
                .and_then(|()| writer.flush());
        }

        let session = Arc::new(PtySession {
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            killer: Mutex::new(killer),
            shell_pid,
        });

        let previous = sessions_map
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.clone(), Arc::clone(&session));
        if let Some(old) = previous {
            old.kill();
        }

        thread::spawn(move || {
            let coalescer = Arc::new(Mutex::new(CoalesceBuffer::new()));
            let mut read_buf = vec![0u8; MAX_BATCH_BYTES];

            loop {
                match reader.read(&mut read_buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        // Hold the coalescer lock across Channel::send so immediate,
                        // scheduled, and exit frames are strictly FIFO-ordered.
                        let mut guard = coalescer
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner);
                        match guard.push(&read_buf[..n], Instant::now()) {
                            PushAction::SendNow(frame) => {
                                if on_event.send(InvokeResponseBody::Raw(frame)).is_err() {
                                    guard.closed = true;
                                    break;
                                }
                            }
                            PushAction::ScheduleFlush => {
                                let coalescer_ref = Arc::clone(&coalescer);
                                let channel_ref = on_event.clone();
                                tauri::async_runtime::spawn(async move {
                                    tokio::time::sleep(Duration::from_millis(BURST_COALESCE_MS))
                                        .await;
                                    let mut guard = coalescer_ref
                                        .lock()
                                        .unwrap_or_else(PoisonError::into_inner);
                                    if let Some(frame) = guard.take_scheduled(Instant::now()) {
                                        if channel_ref
                                            .send(InvokeResponseBody::Raw(frame))
                                            .is_err()
                                        {
                                            guard.closed = true;
                                        }
                                    }
                                });
                            }
                            PushAction::Buffered => {}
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

            {
                let mut guard = coalescer
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if let Some(remaining) = guard.flush_and_close() {
                    let _ = on_event.send(InvokeResponseBody::Raw(remaining));
                }
                let _ = on_event.send(InvokeResponseBody::Raw(exit_frame));
            }

            let mut sessions = sessions_map
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if sessions
                .get(&id)
                .is_some_and(|current| Arc::ptr_eq(current, &session))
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

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn prepend_path_never_adds_an_empty_entry() {
        assert_eq!(super::prepend_path("/a b/hooks", "/usr/bin:/bin"), "/a b/hooks:/usr/bin:/bin");
        assert_eq!(super::prepend_path("/a b/hooks", ""), "/a b/hooks");
    }

    use super::*;

    #[test]
    fn interactive_chunks_send_immediately_when_idle() {
        let mut cb = CoalesceBuffer::new();
        let t0 = Instant::now();

        let action = cb.push(b"ls", t0);
        assert_eq!(action, PushAction::SendNow(vec![FRAME_DATA, b'l', b's']));

        let t1 = t0 + Duration::from_millis(IDLE_IMMEDIATE_MS);
        let action2 = cb.push(b"\n", t1);
        assert_eq!(action2, PushAction::SendNow(vec![FRAME_DATA, b'\n']));
    }

    #[test]
    fn burst_chunks_coalesce_into_single_scheduled_frame() {
        let mut cb = CoalesceBuffer::new();
        let t0 = Instant::now();

        // First interactive chunk sends immediately.
        assert!(matches!(cb.push(b"a", t0), PushAction::SendNow(_)));

        // Rapid follow-ups within IDLE_IMMEDIATE_MS coalesce.
        let t1 = t0 + Duration::from_millis(1);
        assert_eq!(cb.push(b"bc", t1), PushAction::ScheduleFlush);
        assert_eq!(cb.push(b"de", t1), PushAction::Buffered);

        let flushed = cb
            .take_scheduled(t1 + Duration::from_millis(BURST_COALESCE_MS))
            .expect("expected coalesced frame");
        assert_eq!(flushed, vec![FRAME_DATA, b'b', b'c', b'd', b'e']);
        assert_eq!(cb.take_scheduled(t1 + Duration::from_millis(8)), None);
    }

    #[test]
    fn reaching_max_batch_bytes_flushes_immediately() {
        let mut cb = CoalesceBuffer::new();
        let t0 = Instant::now();
        assert!(matches!(cb.push(b"init", t0), PushAction::SendNow(_)));

        let t1 = t0 + Duration::from_millis(1);
        let half = vec![b'x'; MAX_BATCH_BYTES / 2];
        assert_eq!(cb.push(&half, t1), PushAction::ScheduleFlush);

        let action = cb.push(&half, t1);
        match action {
            PushAction::SendNow(frame) => {
                assert_eq!(frame[0], FRAME_DATA);
                assert_eq!(frame.len(), 1 + MAX_BATCH_BYTES);
            }
            other => panic!("expected SendNow, got {other:?}"),
        }
        assert!(!cb.flush_scheduled);
    }

    #[test]
    fn flush_and_close_drains_remaining_and_blocks_scheduled_flush() {
        let mut cb = CoalesceBuffer::new();
        let t0 = Instant::now();
        assert!(matches!(cb.push(b"1", t0), PushAction::SendNow(_)));

        let t1 = t0 + Duration::from_millis(1);
        assert_eq!(cb.push(b"tail", t1), PushAction::ScheduleFlush);

        let drained = cb.flush_and_close().expect("expected remaining bytes");
        assert_eq!(drained, vec![FRAME_DATA, b't', b'a', b'i', b'l']);
        assert_eq!(cb.take_scheduled(t1 + Duration::from_millis(4)), None);
        assert_eq!(cb.push(b"after", t1 + Duration::from_millis(5)), PushAction::Buffered);
    }
}
