//! One PTY + terminal grid. The reader thread parses straight into the grid, so there
//! is no IPC, no output batching and no work on the UI thread for background tabs.

use crate::{
    osc::{Osc, OscScanner},
    theme,
};
use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    grid::Dimensions,
    sync::FairMutex,
    term::{cell::Flags, Config, Term},
    vte::ansi::{CursorShape, CursorStyle, Processor},
};
use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::{
    io::{Read, Write},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
};

pub const SCROLLBACK: usize = 10_000;
const READ_CHUNK: usize = 65_536;

pub enum SessionEvent {
    /// New grid content; sent at most once until the view clears `dirty`.
    Wake,
    Title(String),
    Bell,
    Osc(Osc),
    Copy(String),
    /// The shell ended, with its exit code when known.
    Exit(Option<u32>),
}

enum PtyMsg {
    Input(Vec<u8>),
    Resize(PtySize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.rows.into()
    }
    fn screen_lines(&self) -> usize {
        self.rows.into()
    }
    fn columns(&self) -> usize {
        self.cols.into()
    }
}

impl From<GridSize> for PtySize {
    fn from(size: GridSize) -> Self {
        PtySize {
            rows: size.rows,
            cols: size.cols,
            pixel_width: size.cols.saturating_mul(size.cell_width),
            pixel_height: size.rows.saturating_mul(size.cell_height),
        }
    }
}

#[derive(Clone)]
pub struct Listener {
    pty: mpsc::Sender<PtyMsg>,
    events: UnboundedSender<SessionEvent>,
    size: Arc<Mutex<GridSize>>,
}

impl Listener {
    fn reply(&self, text: String) {
        let _ = self.pty.send(PtyMsg::Input(text.into_bytes()));
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let forward = match event {
            Event::PtyWrite(text) => return self.reply(text),
            Event::ColorRequest(index, format) => {
                return self.reply(format(theme::indexed_rgb(index)))
            }
            Event::TextAreaSizeRequest(format) => {
                let size = *self.size.lock().unwrap();
                return self.reply(format(WindowSize {
                    num_lines: size.rows,
                    num_cols: size.cols,
                    cell_width: size.cell_width,
                    cell_height: size.cell_height,
                }));
            }
            Event::Title(title) => SessionEvent::Title(title),
            Event::ResetTitle => SessionEvent::Title(String::new()),
            Event::Bell => SessionEvent::Bell,
            Event::ClipboardStore(_, text) => SessionEvent::Copy(text),
            // Clipboard reads (OSC 52 paste) stay disabled: any program could spy on it.
            _ => return,
        };
        let _ = self.events.unbounded_send(forward);
    }
}

pub struct Session {
    pub term: Arc<FairMutex<Term<Listener>>>,
    pub dirty: Arc<AtomicBool>,
    pty: mpsc::Sender<PtyMsg>,
    size: Arc<Mutex<GridSize>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    master: Shared<Box<dyn MasterPty + Send>>,
    shell_pid: Option<u32>,
}

impl Session {
    pub fn spawn(
        cwd: &Path,
        size: GridSize,
        env: Vec<(&'static str, String)>,
    ) -> Result<(Self, UnboundedReceiver<SessionEvent>), String> {
        let pair = native_pty_system()
            .openpty(size.into())
            .map_err(|e| format!("Failed to open PTY: {e}"))?;

        // Same shell, flags and environment as `src-tauri/src/pty.rs`.
        let (variable, fallback) = if cfg!(windows) {
            ("COMSPEC", "powershell.exe")
        } else {
            ("SHELL", "/bin/zsh")
        };
        let shell = std::env::var(variable).unwrap_or_else(|_| fallback.into());
        let mut cmd = CommandBuilder::new(&shell);
        if cfg!(unix) {
            cmd.arg("-l");
        }
        if cwd.is_dir() {
            cmd.cwd(cwd);
        }
        // Started from inside Orca Lite, its agent hooks would report to that app's tab.
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("ORCA_LITE_") {
                cmd.env_remove(key);
            }
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "orca-lite");
        if std::env::var("LANG").is_err() {
            cmd.env("LANG", "en_US.UTF-8");
        }
        for (key, value) in env {
            cmd.env(key, value);
        }

        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("Failed to spawn shell '{shell}': {e}"))?;
        drop(pair.slave);

        let killer = child.clone_killer();
        let shell_pid = child.process_id();
        let master = pair.master;
        let mut reader = master
            .try_clone_reader()
            .map_err(|e| format!("Failed to clone PTY reader: {e}"))?;
        let mut writer = master
            .take_writer()
            .map_err(|e| format!("Failed to take PTY writer: {e}"))?;

        // Shared with the agent messaging, which asks who is in the foreground.
        let master: Shared<Box<dyn MasterPty + Send>> = Arc::new(Mutex::new(master));
        let (pty, pty_rx) = mpsc::channel();
        let (events, events_rx) = unbounded();
        let size = Arc::new(Mutex::new(size));
        let listener = Listener {
            pty: pty.clone(),
            events: events.clone(),
            size: Arc::clone(&size),
        };
        let config = Config {
            scrolling_history: SCROLLBACK,
            default_cursor_style: CursorStyle {
                shape: CursorShape::Beam,
                blinking: true,
            },
            ..Config::default()
        };
        let initial_size = *size.lock().unwrap();
        let term = Arc::new(FairMutex::new(Term::new(config, &initial_size, listener)));
        let dirty = Arc::new(AtomicBool::new(false));

        // PTY writes and resizes may block, so they never run on the UI thread.
        let resizer = Arc::clone(&master);
        thread::spawn(move || {
            while let Ok(msg) = pty_rx.recv() {
                let result = match msg {
                    PtyMsg::Input(bytes) => writer.write_all(&bytes).and_then(|()| writer.flush()),
                    PtyMsg::Resize(size) => {
                        let _ = lock(&resizer).resize(size);
                        Ok(())
                    }
                };
                if result.is_err() {
                    break;
                }
            }
        });

        {
            let term = Arc::clone(&term);
            let dirty = Arc::clone(&dirty);
            thread::spawn(move || {
                let mut parser: Processor = Processor::new();
                let mut scanner = OscScanner::default();
                let mut buf = vec![0u8; READ_CHUNK];
                let wake = || {
                    if !dirty.swap(true, Ordering::AcqRel) {
                        let _ = events.unbounded_send(SessionEvent::Wake);
                    }
                };
                while let Ok(n @ 1..) = reader.read(&mut buf) {
                    scanner.scan(&buf[..n], |osc| {
                        let _ = events.unbounded_send(SessionEvent::Osc(osc));
                    });
                    parser.advance(&mut *term.lock(), &buf[..n]);
                    wake();
                }
                let code = child.wait().ok().map(|status| status.exit_code());
                let suffix = code.map_or(String::new(), |code| format!(" with code {code}"));
                let notice = format!("\r\n\x1b[90m[Process exited{suffix}]\x1b[0m\r\n");
                {
                    let mut term = term.lock();
                    parser.stop_sync(&mut *term);
                    parser.advance(&mut *term, notice.as_bytes());
                }
                wake();
                let _ = events.unbounded_send(SessionEvent::Exit(code));
            });
        }

        Ok((
            Self {
                term,
                dirty,
                pty,
                size,
                killer,
                master,
                shell_pid,
            },
            events_rx,
        ))
    }

    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        let _ = self.pty.send(PtyMsg::Input(bytes.into()));
    }

    /// What agent messaging needs to write into this terminal from another thread.
    pub fn agent_port(&self) -> AgentPort {
        AgentPort {
            pty: self.pty.clone(),
            master: Arc::clone(&self.master),
            shell_pid: self.shell_pid,
        }
    }

    /// Visible rows as plain text.
    pub fn screen_text(&self) -> String {
        let term = self.term.lock();
        let mut text = String::new();
        for cell in term.grid().display_iter() {
            if cell.point.column.0 == 0 && !text.is_empty() {
                text.truncate(text.trim_end_matches(' ').len());
                text.push('\n');
            }
            if !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                text.push(cell.c);
                text.extend(cell.zerowidth().into_iter().flatten());
            }
        }
        text
    }

    pub fn size(&self) -> GridSize {
        *self.size.lock().unwrap()
    }

    pub fn resize(&self, size: GridSize) {
        let previous = std::mem::replace(&mut *self.size.lock().unwrap(), size);
        if previous != size {
            self.term.lock().resize(size);
            let _ = self.pty.send(PtyMsg::Resize(size.into()));
        }
    }
}

type Shared<T> = Arc<Mutex<T>>;

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A terminal that agent messages can be written into.
pub struct AgentPort {
    pty: mpsc::Sender<PtyMsg>,
    master: Shared<Box<dyn MasterPty + Send>>,
    shell_pid: Option<u32>,
}

impl AgentPort {
    /// Writes only when a program other than the shell is in the foreground: pasted into
    /// the shell, a message would run as commands. Same rule as the Tauri app.
    pub fn write_to_agent(&self, data: &[u8]) -> Result<(), String> {
        #[cfg(unix)]
        match (lock(&self.master).process_group_leader(), self.shell_pid) {
            (Some(fg), Some(shell)) if i64::from(fg) != i64::from(shell) => {}
            (Some(_), Some(_)) => {
                return Err("the shell, not an agent, is in the foreground".into())
            }
            _ => return Err("cannot tell which program is in the foreground".into()),
        }
        self.pty
            .send(PtyMsg::Input(data.to_vec()))
            .map_err(|_| "terminal is closed".to_string())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.killer.kill();
    }
}
