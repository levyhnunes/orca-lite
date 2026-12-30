//! The host process: owns PTYs and their recent output, and serves one client per terminal.

use super::protocol::{self as wire, Reply, Request, SessionInfo, SpawnRequest};
use super::replay::{self, ReplayBuffer};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::fs;
use std::io::{self, BufReader, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

const READ_CHUNK: usize = 65_536;
/// A client that stops reading for this long is dropped so it can never stall an agent.
const CLIENT_WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the host lingers with no terminals and no clients.
const IDLE_EXIT: Duration = Duration::from_secs(30);
/// Gap between the two resizes of a repaint nudge, so programs observe both.
const REPAINT_NUDGE: Duration = Duration::from_millis(60);

pub fn socket_path(dir: &Path) -> PathBuf {
    dir.join(format!("v{}.sock", wire::PROTOCOL_VERSION))
}

pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Entry point of `--pty-host <dir>`. Returns the process exit code.
pub fn run(dir: &Path) -> i32 {
    match serve(dir) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("pty host failed: {e}");
            1
        }
    }
}

fn serve(dir: &Path) -> io::Result<()> {
    create_private_dir(dir)?;
    // The lock, not the socket file, decides who is the host: its owner may always replace
    // the socket path, and the kernel releases it however the process ends.
    let lock = fs::File::create(dir.join(format!("v{}.lock", wire::PROTOCOL_VERSION)))?;
    if lock.try_lock().is_err() {
        return Ok(());
    }

    let socket = socket_path(dir);
    match fs::remove_file(&socket) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;

    let host = Arc::new(Host::default());
    host.exit_if_idle();
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let connection = Connection::open(&host);
                thread::spawn(move || {
                    if let Err(e) = connection.serve(stream) {
                        eprintln!("pty host connection: {e}");
                    }
                });
            }
            // Typically out of file descriptors: keep serving existing terminals.
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct HostState {
    sessions: HashMap<String, Arc<Session>>,
    connections: usize,
    /// Bumped on every connection, so a pending idle exit notices it was superseded.
    activity: u64,
}

impl HostState {
    fn is_idle(&self) -> bool {
        self.sessions.is_empty() && self.connections == 0
    }
}

#[derive(Default)]
struct Host {
    state: Mutex<HostState>,
}

impl Host {
    fn exit_if_idle(self: &Arc<Self>) {
        let activity = {
            let state = lock(&self.state);
            if !state.is_idle() {
                return;
            }
            state.activity
        };
        let host = Arc::clone(self);
        thread::spawn(move || {
            thread::sleep(IDLE_EXIT);
            let state = lock(&host.state);
            if state.is_idle() && state.activity == activity {
                std::process::exit(0);
            }
        });
    }

    fn get(&self, id: &str) -> Option<Arc<Session>> {
        lock(&self.state).sessions.get(id).cloned()
    }

    fn remove(self: &Arc<Self>, session: &Arc<Session>) {
        {
            let mut state = lock(&self.state);
            let current = state.sessions.get(&session.info.id);
            if current.is_some_and(|s| Arc::ptr_eq(s, session)) {
                state.sessions.remove(&session.info.id);
            }
        }
        self.exit_if_idle();
    }

    fn kill(self: &Arc<Self>, session: &Arc<Session>) {
        self.remove(session);
        // After the exit was collected the pid may belong to someone else.
        if lock(&session.output).exit.is_none() {
            let _ = lock(&session.killer).kill();
        }
    }

    fn spawn(
        self: &Arc<Self>,
        request: SpawnRequest,
        client: Client,
    ) -> Result<Arc<Session>, (Client, String)> {
        let prepared = match prepare(&request) {
            Ok(prepared) => prepared,
            Err(e) => return Err((client, e)),
        };
        let Prepared {
            master,
            mut child,
            reader,
            writer,
        } = prepared;
        let size = request.size();

        let (input, input_queue) = mpsc::channel();
        let session = Arc::new(Session {
            info: SessionInfo {
                id: request.id,
                tab_id: request.tab_id,
                workspace_path: request.workspace_path,
                pid: child.process_id(),
                attached: false,
            },
            master: Mutex::new(master),
            killer: Mutex::new(child.clone_killer()),
            input: Mutex::new(input),
            output: Mutex::new(Output {
                history: ReplayBuffer::new(replay::CAPACITY),
                client: None,
                exit: None,
                size,
                repaint_on_resize: false,
            }),
        });

        {
            let mut state = lock(&self.state);
            if state.sessions.contains_key(&session.info.id) {
                let _ = child.kill();
                return Err((client, "Terminal id already in use".into()));
            }
            state
                .sessions
                .insert(session.info.id.clone(), Arc::clone(&session));
        }

        {
            let mut output = lock(&session.output);
            output.client = Some(client);
            output.send(|s| wire::write_json(s, wire::REPLY, &Reply::default()));
        }

        // A stopped or XOFF'd program can block PTY writes; a dedicated thread keeps resize
        // and kill responsive meanwhile.
        thread::spawn(move || drain_input(input_queue, writer));

        let host = Arc::clone(self);
        let owned = Arc::clone(&session);
        thread::spawn(move || {
            owned.pump_output(reader);
            let code = child.wait().ok().map(|status| status.exit_code());
            let delivered = {
                let mut output = lock(&owned.output);
                output.exit = Some(code);
                output.send(|s| write_exit(s, code))
            };
            // Undelivered exits stay listed so the app can still show the final output.
            if delivered {
                host.remove(&owned);
            }
        });
        Ok(session)
    }
}

struct Prepared {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    reader: Box<dyn Read + Send>,
    writer: Box<dyn Write + Send>,
}

fn prepare(request: &SpawnRequest) -> Result<Prepared, String> {
    if request.argv.is_empty() {
        return Err("Missing program to launch".into());
    }
    let pair = native_pty_system()
        .openpty(usable(request.size()))
        .map_err(|e| format!("Failed to open PTY: {e}"))?;

    let mut cmd = CommandBuilder::from_argv(request.argv.iter().map(Into::into).collect());
    cmd.env_clear();
    for (key, value) in &request.env {
        cmd.env(key, value);
    }
    if let Some(cwd) = &request.cwd {
        cmd.cwd(cwd);
    }

    let child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("Failed to spawn shell '{}': {e}", request.argv[0]))?;
    // Drop the slave handle so EOF propagates when the child exits.
    drop(pair.slave);

    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("Failed to clone PTY reader: {e}"))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|e| format!("Failed to take PTY writer: {e}"))?;
    Ok(Prepared {
        master: pair.master,
        child,
        reader,
        writer,
    })
}

fn usable(size: PtySize) -> PtySize {
    PtySize {
        rows: size.rows.max(2),
        cols: size.cols.max(2),
        ..size
    }
}

fn write_exit(stream: &mut UnixStream, code: Option<u32>) -> io::Result<()> {
    match code {
        Some(code) => wire::write_frame(stream, wire::EXIT, &[&code.to_be_bytes()]),
        None => wire::write_frame(stream, wire::EXIT, &[]),
    }
}

fn drain_input(queue: mpsc::Receiver<Vec<u8>>, mut writer: Box<dyn Write + Send>) {
    for data in queue {
        if writer
            .write_all(&data)
            .and_then(|()| writer.flush())
            .is_err()
        {
            return;
        }
    }
}

struct Client {
    connection: u64,
    stream: UnixStream,
}

struct Output {
    history: ReplayBuffer,
    client: Option<Client>,
    /// `Some` once the child was collected; the inner value is its exit code if known.
    exit: Option<Option<u32>>,
    size: PtySize,
    /// The last replay was partial: ask the program to redraw once the client is sized.
    repaint_on_resize: bool,
}

impl Output {
    /// Sends to the attached client, dropping it on failure. Returns whether it was sent.
    fn send(&mut self, write: impl FnOnce(&mut UnixStream) -> io::Result<()>) -> bool {
        let Some(client) = self.client.as_mut() else {
            return false;
        };
        if write(&mut client.stream).is_ok() {
            return true;
        }
        let _ = client.stream.shutdown(Shutdown::Both);
        self.client = None;
        false
    }
}

struct Session {
    info: SessionInfo,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    input: Mutex<mpsc::Sender<Vec<u8>>>,
    output: Mutex<Output>,
}

impl Session {
    fn pump_output(&self, mut reader: Box<dyn Read + Send>) {
        // Room for the frame header up front, so output is forwarded without copying.
        let mut frame = vec![0u8; wire::HEADER_LEN + READ_CHUNK];
        loop {
            let read = match reader.read(&mut frame[wire::HEADER_LEN..]) {
                Ok(0) => return,
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return,
            };
            frame[..wire::HEADER_LEN].copy_from_slice(&wire::header(wire::DATA, read));
            let end = wire::HEADER_LEN + read;
            let mut output = lock(&self.output);
            output.history.push(&frame[wire::HEADER_LEN..end]);
            output.send(|s| s.write_all(&frame[..end]));
        }
    }

    /// Hands the terminal to `client`. Returns whether the child had already exited and its
    /// exit was delivered, so the session has nothing left to offer.
    fn attach(&self, client: Client) -> bool {
        let mut output = lock(&self.output);
        output.send(|s| wire::write_frame(s, wire::DETACHED, &[]));
        if let Some(previous) = output.client.take() {
            let _ = previous.stream.shutdown(Shutdown::Both);
        }
        output.client = Some(client);

        let size = wire::encode_size(output.size);
        let history = output.history.snapshot();
        output.repaint_on_resize = output.history.truncated();
        output.send(|s| {
            wire::write_json(s, wire::REPLY, &Reply::default())?;
            wire::write_frame(s, wire::REPLAY, &[&size, &history])
        });
        match output.exit {
            Some(code) => output.send(|s| write_exit(s, code)),
            None => false,
        }
    }

    fn describe(&self) -> SessionInfo {
        SessionInfo {
            attached: lock(&self.output).client.is_some(),
            ..self.info.clone()
        }
    }

    /// Pasted into the shell, a message for an agent would run as commands.
    fn write_to_agent(&self, data: Vec<u8>) -> Result<(), &'static str> {
        let foreground = lock(&self.master).process_group_leader();
        match (foreground, self.info.pid) {
            (Some(fg), Some(shell)) if i64::from(fg) != i64::from(shell) => {}
            (Some(_), Some(_)) => return Err("the shell, not an agent, is in the foreground"),
            _ => return Err("cannot tell which program is in the foreground"),
        }
        lock(&self.input)
            .send(data)
            .map_err(|_| "terminal is closed")
    }

    fn resize(self: &Arc<Self>, size: PtySize) {
        let nudge = {
            let mut output = lock(&self.output);
            let previous = std::mem::replace(&mut output.size, size);
            let unchanged = (previous.cols, previous.rows) == (size.cols, size.rows);
            std::mem::take(&mut output.repaint_on_resize) && unchanged && size.rows > 2
        };
        if !nudge {
            let _ = lock(&self.master).resize(usable(size));
            return;
        }
        // Programs only redraw when the size really changes, so change it and change it back.
        let rows = size.rows - 1;
        let _ = lock(&self.master).resize(usable(PtySize { rows, ..size }));
        let session = Arc::clone(self);
        thread::spawn(move || {
            thread::sleep(REPAINT_NUDGE);
            let size = lock(&session.output).size;
            let _ = lock(&session.master).resize(usable(size));
        });
    }
}

struct Connection {
    host: Arc<Host>,
    id: u64,
}

impl Connection {
    fn open(host: &Arc<Host>) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let mut state = lock(&host.state);
        state.connections += 1;
        state.activity += 1;
        Self {
            host: Arc::clone(host),
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        }
    }

    fn serve(&self, mut stream: UnixStream) -> io::Result<()> {
        stream.set_write_timeout(Some(CLIENT_WRITE_TIMEOUT))?;
        stream.set_read_timeout(Some(REQUEST_TIMEOUT))?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut buf = Vec::new();
        match wire::read_frame(&mut reader, &mut buf)? {
            Some(wire::REQUEST) => {}
            // A bare connect is how clients probe for a running host.
            None => return Ok(()),
            Some(_) => return Err(ErrorKind::InvalidData.into()),
        }
        let request = serde_json::from_slice(&buf)?;
        if !matches!(request, Request::WriteToAgent { .. }) {
            stream.set_read_timeout(None)?;
        }

        let client = |stream| Client {
            connection: self.id,
            stream,
        };
        match request {
            Request::List => {
                let sessions = {
                    let state = lock(&self.host.state);
                    state.sessions.values().cloned().collect::<Vec<_>>()
                };
                let sessions = sessions.iter().map(|s| s.describe()).collect();
                wire::write_json(
                    &mut stream,
                    wire::REPLY,
                    &Reply {
                        error: None,
                        sessions,
                    },
                )
            }
            Request::Kill { id } => {
                if let Some(session) = self.host.get(&id) {
                    self.host.kill(&session);
                }
                wire::write_json(&mut stream, wire::REPLY, &Reply::default())
            }
            Request::WriteToAgent { id } => {
                if wire::read_frame(&mut reader, &mut buf)? != Some(wire::WRITE) {
                    return Err(ErrorKind::InvalidData.into());
                }
                let written = match self.host.get(&id) {
                    Some(session) => session.write_to_agent(buf),
                    None => Err("terminal is closed"),
                };
                match written {
                    Ok(()) => wire::write_json(&mut stream, wire::REPLY, &Reply::default()),
                    Err(error) => reply_error(&mut stream, error.into()),
                }
            }
            Request::Spawn(request) => match self.host.spawn(request, client(stream)) {
                Ok(session) => self.pump_input(&session, reader, buf),
                Err((mut client, error)) => reply_error(&mut client.stream, error),
            },
            Request::Attach { id } => match self.host.get(&id) {
                Some(session) => {
                    if session.attach(client(stream)) {
                        self.host.remove(&session);
                        return Ok(());
                    }
                    self.pump_input(&session, reader, buf)
                }
                None => reply_error(&mut stream, "Terminal is no longer running".into()),
            },
        }
    }

    fn pump_input(
        &self,
        session: &Arc<Session>,
        mut reader: BufReader<UnixStream>,
        mut buf: Vec<u8>,
    ) -> io::Result<()> {
        // Any read failure is just the app going away: detach and keep the terminal.
        while let Ok(Some(kind)) = wire::read_frame(&mut reader, &mut buf) {
            match kind {
                wire::WRITE => {
                    let _ = lock(&session.input).send(std::mem::take(&mut buf));
                }
                wire::RESIZE => {
                    if let Some(size) = wire::decode_size(&buf) {
                        session.resize(size);
                    }
                }
                wire::KILL => {
                    self.host.kill(session);
                    break;
                }
                _ => {}
            }
        }
        let mut output = lock(&session.output);
        if output
            .client
            .as_ref()
            .is_some_and(|c| c.connection == self.id)
        {
            output.client = None;
        }
        Ok(())
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        lock(&self.host.state).connections -= 1;
        self.host.exit_if_idle();
    }
}

fn reply_error(stream: &mut UnixStream, error: String) -> io::Result<()> {
    wire::write_json(
        stream,
        wire::REPLY,
        &Reply {
            error: Some(error),
            sessions: Vec::new(),
        },
    )
}
