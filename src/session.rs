//! One PTY + terminal grid. The reader thread parses straight into the grid, so there
//! is no output batching and no work on the UI thread for background tabs.
//!
//! The PTY belongs to the detached host (`pty_host`), so it outlives the app, or to this
//! process: on Windows, or when the host cannot run.

#[cfg(unix)]
use crate::pty_host::{
    client::{HostClient, HostError, HostStream},
    protocol as wire,
};
use crate::{
    foreground::{self, Foreground},
    osc::{Osc, OscScanner},
    pty_host::PtyHost,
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
use portable_pty::{native_pty_system, Child, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
};
#[cfg(unix)]
use std::{net::Shutdown, os::unix::net::UnixStream, sync::OnceLock};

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
    /// There is no shell: it could not start, or could not be reached again.
    Failed(String),
}

enum PtyMsg {
    Input(Vec<u8>),
    Resize(PtySize),
    /// For a hosted shell.
    #[cfg(unix)]
    Kill,
}

/// The shell of a new terminal.
pub struct Launch {
    pub pty: String,
    pub tab: String,
    pub cwd: PathBuf,
    pub env: Vec<(&'static str, String)>,
}

impl Launch {
    fn command(&self) -> CommandBuilder {
        let (variable, fallback) = if cfg!(windows) {
            ("COMSPEC", "powershell.exe")
        } else {
            ("SHELL", "/bin/zsh")
        };
        let shell = std::env::var(variable).unwrap_or_else(|_| fallback.into());
        let mut cmd = CommandBuilder::new(shell);
        if cfg!(unix) {
            cmd.arg("-l");
        }
        if self.cwd.is_dir() {
            cmd.cwd(&self.cwd);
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
        for (key, value) in &self.env {
            cmd.env(key, value);
        }
        cmd
    }

    #[cfg(unix)]
    fn request(&self, size: GridSize) -> wire::SpawnRequest {
        let cmd = self.command();
        let text = |value: &std::ffi::OsStr| value.to_string_lossy().into_owned();
        let size = PtySize::from(size);
        wire::SpawnRequest {
            id: self.pty.clone(),
            tab_id: self.tab.clone(),
            workspace_path: self.cwd.to_string_lossy().into_owned(),
            argv: cmd.get_argv().iter().map(|arg| text(arg)).collect(),
            env: cmd
                .iter_full_env_as_str()
                .map(|(key, value)| (key.into(), value.into()))
                .collect(),
            cwd: cmd.get_cwd().map(|cwd| text(cwd)),
            cols: size.cols,
            rows: size.rows,
            pixel_width: size.pixel_width,
            pixel_height: size.pixel_height,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

#[cfg(unix)]
impl GridSize {
    /// Stands for the size a restored terminal was left at, until its tab is first shown.
    const AS_LEFT: Self = Self {
        cols: 80,
        rows: 24,
        cell_width: 0,
        cell_height: 0,
    };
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
    size: Shared<GridSize>,
    replay: Arc<Replay>,
}

/// Set while old output is parsed again: its questions were answered, and its bells rung.
#[derive(Default)]
struct Replay {
    on: AtomicBool,
    title: Mutex<Option<String>>,
}

impl Listener {
    fn reply(&self, text: String) {
        let _ = self.pty.send(PtyMsg::Input(text.into_bytes()));
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        if self.replay.on.load(Ordering::Acquire) {
            match event {
                Event::Title(title) => *lock(&self.replay.title) = Some(title),
                Event::ResetTitle => *lock(&self.replay.title) = None,
                _ => {}
            }
            return;
        }
        let forward = match event {
            Event::PtyWrite(text) => return self.reply(text),
            Event::ColorRequest(index, format) => {
                return self.reply(format(theme::indexed_rgb(index)))
            }
            Event::TextAreaSizeRequest(format) => {
                let size = *lock(&self.size);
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
    size: Shared<GridSize>,
    link: Shared<Link>,
}

/// What is on the other end of a session. Changes hands between the UI and its threads.
enum Link {
    Connecting,
    Local(LocalLink),
    #[cfg(unix)]
    Hosted {
        client: Arc<HostClient>,
        pty: String,
        stream: Arc<Mutex<UnixStream>>,
        /// Asked of the host the first time it is needed.
        shell_pid: Arc<OnceLock<u32>>,
    },
    /// The tab closed (`kill`), or only the window did.
    Closed {
        kill: bool,
    },
}

struct LocalLink {
    killer: Box<dyn ChildKiller + Send + Sync>,
    // Who is in the foreground can only be asked on Unix.
    #[cfg_attr(not(unix), allow(dead_code))]
    master: Shared<Box<dyn MasterPty + Send>>,
    #[cfg_attr(not(unix), allow(dead_code))]
    shell_pid: Option<u32>,
}

type Opened = (Session, UnboundedReceiver<SessionEvent>);

impl Session {
    /// Starts a shell. With a host this never blocks, and a failure comes as an event.
    pub fn spawn(launch: Launch, size: GridSize, host: &PtyHost) -> Result<Opened, String> {
        let (opened, output, inputs) = Self::open(size);
        #[cfg(unix)]
        if let Some(client) = host.client.clone() {
            thread::spawn(move || match client.spawn(launch.request(size)) {
                Ok(stream) => run_hosted(client, launch.pty, stream, output, inputs),
                Err(HostError::Rejected(error)) => output.fail(error),
                // A terminal that ends with the app beats no terminal at all.
                Err(HostError::Unavailable(error)) => {
                    eprintln!("Running a terminal inside the app: {error}");
                    match LocalPty::open(&launch, size) {
                        Ok(pty) => pty.run(output, inputs),
                        Err(error) => output.fail(error),
                    }
                }
            });
            return Ok(opened);
        }
        let _ = host;
        let pty = LocalPty::open(&launch, size)?;
        thread::spawn(move || pty.run(output, inputs));
        Ok(opened)
    }

    /// Reconnects to a terminal that kept running in the host.
    #[cfg_attr(not(unix), allow(unused_variables))]
    pub fn attach(pty: String, host: &PtyHost) -> Result<Opened, String> {
        #[cfg(unix)]
        if let Some(client) = host.client.clone() {
            let (opened, output, inputs) = Self::open(GridSize::AS_LEFT);
            thread::spawn(move || match client.attach(&pty) {
                Ok(stream) => run_hosted(client, pty, stream, output, inputs),
                Err(error) => output.fail(error.to_string()),
            });
            return Ok(opened);
        }
        Err("Terminal is no longer running".into())
    }

    fn open(size: GridSize) -> (Opened, Output, mpsc::Receiver<PtyMsg>) {
        let (pty, inputs) = mpsc::channel();
        let (events, events_rx) = unbounded();
        let replay = Arc::<Replay>::default();
        let shared_size = Arc::new(Mutex::new(size));
        let listener = Listener {
            pty: pty.clone(),
            events: events.clone(),
            size: Arc::clone(&shared_size),
            replay: Arc::clone(&replay),
        };
        let config = Config {
            scrolling_history: SCROLLBACK,
            default_cursor_style: CursorStyle {
                shape: CursorShape::Beam,
                blinking: true,
            },
            ..Config::default()
        };
        let session = Self {
            term: Arc::new(FairMutex::new(Term::new(config, &size, listener))),
            dirty: Arc::default(),
            pty,
            size: shared_size,
            link: Arc::new(Mutex::new(Link::Connecting)),
        };
        let output = Output {
            term: Arc::clone(&session.term),
            dirty: Arc::clone(&session.dirty),
            size: Arc::clone(&session.size),
            link: Arc::clone(&session.link),
            events,
            replay,
            parser: Processor::new(),
            scanner: OscScanner::default(),
        };
        ((session, events_rx), output, inputs)
    }

    /// Ends the shell. Only dropping the session leaves a hosted one running.
    pub fn close(&self) {
        self.release(true);
    }

    fn release(&self, kill: bool) {
        let mut link = lock(&self.link);
        match &mut *link {
            Link::Closed { .. } => return,
            Link::Connecting => {}
            Link::Local(local) => {
                let _ = local.killer.kill();
            }
            #[cfg(unix)]
            Link::Hosted { .. } if kill => {
                let _ = self.pty.send(PtyMsg::Kill);
            }
            #[cfg(unix)]
            Link::Hosted { stream, .. } => {
                let _ = lock(stream).shutdown(Shutdown::Both);
            }
        }
        *link = Link::Closed { kill };
    }

    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        let _ = self.pty.send(PtyMsg::Input(bytes.into()));
    }

    /// What agent messaging needs to write into this terminal from another thread.
    pub fn agent_port(&self) -> AgentPort {
        AgentPort {
            pty: self.pty.clone(),
            link: Arc::clone(&self.link),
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
        *lock(&self.size)
    }

    pub fn resize(&self, size: GridSize) {
        let previous = std::mem::replace(&mut *lock(&self.size), size);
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

/// The reader thread's side of a session.
// Only the host, on Unix, replays history.
#[cfg_attr(not(unix), allow(dead_code))]
struct Output {
    term: Arc<FairMutex<Term<Listener>>>,
    dirty: Arc<AtomicBool>,
    size: Shared<GridSize>,
    link: Shared<Link>,
    events: UnboundedSender<SessionEvent>,
    replay: Arc<Replay>,
    parser: Processor,
    scanner: OscScanner,
}

impl Output {
    fn wake(&self) {
        if !self.dirty.swap(true, Ordering::AcqRel) {
            let _ = self.events.unbounded_send(SessionEvent::Wake);
        }
    }

    fn data(&mut self, bytes: &[u8]) {
        self.scanner.scan(bytes, |osc| {
            let _ = self.events.unbounded_send(SessionEvent::Osc(osc));
        });
        self.parser.advance(&mut *self.term.lock(), bytes);
        self.wake();
    }

    /// Rebuilds the grid from the host's history, laid out at the size it was made for.
    /// Returns the size the terminal should have now, if its tab was ever shown.
    #[cfg(unix)]
    fn replay(&mut self, left_at: PtySize, history: &[u8]) -> Option<PtySize> {
        self.scanner = OscScanner::default();
        self.parser = Processor::new();
        let mut term = self.term.lock();
        self.replay.on.store(true, Ordering::Release);
        self.parser.advance(&mut *term, b"\x1bc");
        let recorded = GridSize {
            cols: left_at.cols.max(2),
            rows: left_at.rows.max(2),
            ..GridSize::AS_LEFT
        };
        term.resize(recorded);
        self.parser.advance(&mut *term, history);
        self.replay.on.store(false, Ordering::Release);
        let wanted = {
            let mut size = lock(&self.size);
            if size.cell_width == 0 {
                *size = recorded;
            }
            *size
        };
        term.resize(wanted);
        drop(term);
        if let Some(title) = lock(&self.replay.title).take() {
            let _ = self.events.unbounded_send(SessionEvent::Title(title));
        }
        self.wake();
        (wanted.cell_width > 0).then(|| wanted.into())
    }

    fn exit(mut self, code: Option<u32>) {
        let suffix = code.map_or(String::new(), |code| format!(" with code {code}"));
        self.end(&format!("Process exited{suffix}"), code);
    }

    fn end(&mut self, notice: &str, code: Option<u32>) {
        {
            let mut term = self.term.lock();
            self.parser.stop_sync(&mut *term);
            let notice = format!("\r\n\x1b[90m[{notice}]\x1b[0m\r\n");
            self.parser.advance(&mut *term, notice.as_bytes());
        }
        self.wake();
        let _ = self.events.unbounded_send(SessionEvent::Exit(code));
    }

    #[cfg(unix)]
    fn fail(self, error: String) {
        let _ = self.events.unbounded_send(SessionEvent::Failed(error));
    }

    /// Hands over the other end, unless the tab or the window closed while it was opening:
    /// then returns whether the shell should end.
    fn connect(&self, to: Link) -> Result<(), bool> {
        let mut link = lock(&self.link);
        if let Link::Closed { kill } = *link {
            return Err(kill);
        }
        *link = to;
        Ok(())
    }
}

/// A PTY owned by this process, before its threads start.
struct LocalPty {
    child: Box<dyn Child + Send + Sync>,
    master: Box<dyn MasterPty + Send>,
    reader: Box<dyn Read + Send>,
    writer: Box<dyn Write + Send>,
}

impl LocalPty {
    fn open(launch: &Launch, size: GridSize) -> Result<Self, String> {
        let pair = native_pty_system()
            .openpty(size.into())
            .map_err(|e| format!("Failed to open PTY: {e}"))?;
        let cmd = launch.command();
        let shell = cmd.get_argv()[0].to_string_lossy().into_owned();
        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("Failed to spawn shell '{shell}': {e}"))?;
        drop(pair.slave);
        let master = pair.master;
        let reader = master
            .try_clone_reader()
            .map_err(|e| format!("Failed to clone PTY reader: {e}"))?;
        let writer = master
            .take_writer()
            .map_err(|e| format!("Failed to take PTY writer: {e}"))?;
        Ok(Self {
            child,
            master,
            reader,
            writer,
        })
    }

    /// Reads until the shell ends.
    fn run(self, mut output: Output, inputs: mpsc::Receiver<PtyMsg>) {
        let Self {
            mut child,
            master,
            mut reader,
            mut writer,
        } = self;
        // Shared with the agent messaging, which asks who is in the foreground.
        let master: Shared<Box<dyn MasterPty + Send>> = Arc::new(Mutex::new(master));
        let connected = output.connect(Link::Local(LocalLink {
            killer: child.clone_killer(),
            master: Arc::clone(&master),
            shell_pid: child.process_id(),
        }));
        if connected.is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }

        // PTY writes and resizes may block, so they never run on the UI thread.
        thread::spawn(move || {
            while let Ok(msg) = inputs.recv() {
                let result = match msg {
                    PtyMsg::Input(bytes) => writer.write_all(&bytes).and_then(|()| writer.flush()),
                    PtyMsg::Resize(size) => {
                        let _ = lock(&master).resize(size);
                        Ok(())
                    }
                    // `release` kills it without waiting for writes that may be stuck.
                    #[cfg(unix)]
                    PtyMsg::Kill => return,
                };
                if result.is_err() {
                    break;
                }
            }
        });

        let mut buf = vec![0u8; READ_CHUNK];
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            output.data(&buf[..n]);
        }
        output.exit(child.wait().ok().map(|status| status.exit_code()));
    }
}

/// Reconnects in a row, without any output in between, before a terminal is given up on.
#[cfg(unix)]
const MAX_RECONNECTS: u32 = 3;

/// Reads from the host until the shell ends or the session is released.
#[cfg(unix)]
fn run_hosted(
    client: Arc<HostClient>,
    pty: String,
    stream: HostStream,
    mut output: Output,
    inputs: mpsc::Receiver<PtyMsg>,
) {
    let HostStream { mut reader, writer } = stream;
    let writer = Arc::new(Mutex::new(writer));
    let connected = output.connect(Link::Hosted {
        client: Arc::clone(&client),
        pty: pty.clone(),
        stream: Arc::clone(&writer),
        shell_pid: Arc::default(),
    });
    if let Err(kill) = connected {
        if kill {
            let _ = client.kill(&pty);
        }
        return;
    }

    {
        let (client, pty, writer) = (Arc::clone(&client), pty.clone(), Arc::clone(&writer));
        thread::spawn(move || {
            while let Ok(msg) = inputs.recv() {
                let send =
                    |kind, payload: &[u8]| wire::write_frame(&mut *lock(&writer), kind, &[payload]);
                // A lost connection is the reader's to repair: later input may get through.
                let _ = match msg {
                    PtyMsg::Input(bytes) => send(wire::WRITE, &bytes),
                    PtyMsg::Resize(size) => send(wire::RESIZE, &wire::encode_size(size)),
                    PtyMsg::Kill => {
                        if send(wire::KILL, &[]).is_err() {
                            let _ = client.kill(&pty);
                        }
                        return;
                    }
                };
            }
        });
    }

    let mut buf = Vec::new();
    let mut reconnects = 0;
    loop {
        match wire::read_frame(&mut reader, &mut buf) {
            Ok(Some(wire::DATA)) => {
                reconnects = 0;
                output.data(&buf);
            }
            Ok(Some(wire::REPLAY)) => {
                let Some(left_at) = wire::decode_size(&buf) else {
                    continue;
                };
                // Reported even when unchanged: it asks for a redraw if history was cut.
                if let Some(size) = output.replay(left_at, &buf[wire::SIZE_LEN..]) {
                    let size = wire::encode_size(size);
                    let _ = wire::write_frame(&mut *lock(&writer), wire::RESIZE, &[&size]);
                }
            }
            Ok(Some(wire::EXIT)) => {
                let code = buf.as_slice().try_into().ok().map(u32::from_be_bytes);
                return output.exit(code);
            }
            Ok(Some(wire::DETACHED)) => {
                return output.end("Terminal moved to another Orca Lite window", None);
            }
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => {
                if matches!(*lock(&output.link), Link::Closed { .. }) {
                    return;
                }
                reconnects += 1;
                match client.attach(&pty) {
                    Ok(stream) if reconnects <= MAX_RECONNECTS => {
                        reader = stream.reader;
                        // Under the link's lock, so a release sees the old or the new one.
                        let link = lock(&output.link);
                        if matches!(*link, Link::Closed { .. }) {
                            return;
                        }
                        *lock(&writer) = stream.writer;
                    }
                    _ => return output.exit(None),
                }
            }
        }
    }
}

/// A terminal that agent messages can be written into.
// Who is in the foreground can only be asked on Unix.
#[cfg_attr(not(unix), allow(dead_code))]
pub struct AgentPort {
    pty: mpsc::Sender<PtyMsg>,
    link: Shared<Link>,
}

impl AgentPort {
    /// What runs in the terminal; `None` when that cannot be told. May block.
    pub fn foreground(&self) -> Option<Foreground> {
        // The lock is let go before asking the host or the system.
        let link = lock(&self.link);
        let shell = match &*link {
            Link::Local(local) => local.shell_pid,
            #[cfg(unix)]
            Link::Hosted {
                client,
                pty,
                shell_pid,
                ..
            } => {
                let (client, pty) = (Arc::clone(client), pty.clone());
                let known = Arc::clone(shell_pid);
                drop(link);
                let shell = known.get().copied().or_else(|| {
                    let sessions = client.list().ok()?;
                    let pid = sessions.into_iter().find(|s| s.id == pty)?.pid?;
                    Some(*known.get_or_init(|| pid))
                });
                return foreground::read(shell?);
            }
            Link::Connecting | Link::Closed { .. } => None,
        };
        drop(link);
        foreground::read(shell?)
    }

    /// Writes only when a program other than the shell is in the foreground: pasted into
    /// the shell, a message would run as commands. May block.
    pub fn write_to_agent(&self, data: &[u8]) -> Result<(), String> {
        #[cfg(unix)]
        {
            // The lock is let go before asking who is in the foreground.
            let link = lock(&self.link);
            let (master, shell_pid) = match &*link {
                Link::Local(local) => (Arc::clone(&local.master), local.shell_pid),
                Link::Hosted { client, pty, .. } => {
                    let (client, pty) = (Arc::clone(client), pty.clone());
                    drop(link);
                    return client
                        .write_to_agent(&pty, data)
                        .map_err(|error| error.to_string());
                }
                Link::Connecting => return Err("terminal is still starting".into()),
                Link::Closed { .. } => return Err("terminal is closed".into()),
            };
            drop(link);
            let foreground = lock(&master).process_group_leader();
            match (foreground, shell_pid) {
                (Some(fg), Some(shell)) if i64::from(fg) != i64::from(shell) => {}
                (Some(_), Some(_)) => {
                    return Err("the shell, not an agent, is in the foreground".into())
                }
                _ => return Err("cannot tell which program is in the foreground".into()),
            }
        }
        self.pty
            .send(PtyMsg::Input(data.to_vec()))
            .map_err(|_| "terminal is closed".to_string())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.release(false);
    }
}
