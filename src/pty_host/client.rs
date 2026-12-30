//! App side of the PTY host: finds or starts the host and opens terminal connections.

use super::protocol::{self as wire, Reply, Request, SessionInfo, SpawnRequest};
use super::server::{create_private_dir, socket_path};
use super::HOST_FLAG;
use std::fs;
use std::io::{self, BufReader, ErrorKind};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

const START_TIMEOUT: Duration = Duration::from_secs(5);
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);
/// The window waits for the list before it opens.
const LIST_TIMEOUT: Duration = Duration::from_secs(2);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const HOST_BINARY_PREFIX: &str = "orca-lite-pty-host";

#[derive(Debug)]
pub enum HostError {
    /// The host cannot be reached or started; terminals may run inside the app instead.
    Unavailable(String),
    /// The host answered and refused the request.
    Rejected(String),
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(e) | Self::Rejected(e) => f.write_str(e),
        }
    }
}

impl From<io::Error> for HostError {
    fn from(e: io::Error) -> Self {
        Self::Unavailable(format!("PTY host: {e}"))
    }
}

/// An open terminal connection: frames arrive on `reader`, input goes out on `writer`.
pub struct HostStream {
    pub reader: BufReader<UnixStream>,
    pub writer: UnixStream,
}

pub struct HostClient {
    dir: PathBuf,
    executable: PathBuf,
    /// Also serializes starting a host.
    started: Mutex<Started>,
}

#[derive(Default)]
struct Started {
    /// The host this app started, kept to collect it.
    child: Option<Child>,
    /// Why the host cannot run here. Not tried again, or every new tab would wait for it.
    failed: Option<String>,
}

impl HostClient {
    pub fn new(dir: PathBuf, executable: PathBuf) -> Self {
        Self {
            dir,
            executable,
            started: Mutex::default(),
        }
    }

    /// Lists live terminals without starting a host just to find it empty.
    pub fn list(&self) -> Result<Vec<SessionInfo>, HostError> {
        match self.connect() {
            Ok(stream) => {
                let reply = request(stream, &Request::List, &[], LIST_TIMEOUT)?.1;
                Ok(reply.sessions)
            }
            Err(e) if is_not_running(&e) => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn kill(&self, id: &str) -> Result<(), HostError> {
        match self.connect() {
            Ok(stream) => {
                request(stream, &Request::Kill { id: id.into() }, &[], REPLY_TIMEOUT).map(|_| ())
            }
            Err(e) if is_not_running(&e) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn attach(&self, id: &str) -> Result<HostStream, HostError> {
        let stream = self.connect()?;
        Ok(request(
            stream,
            &Request::Attach { id: id.into() },
            &[],
            REPLY_TIMEOUT,
        )?
        .0)
    }

    /// Types `data` into the terminal unless its shell is what would read it.
    pub fn write_to_agent(&self, id: &str, data: &[u8]) -> Result<(), HostError> {
        let ask = Request::WriteToAgent { id: id.into() };
        request(self.connect()?, &ask, data, REPLY_TIMEOUT).map(|_| ())
    }

    pub fn spawn(&self, spawn: SpawnRequest) -> Result<HostStream, HostError> {
        let spawn = Request::Spawn(spawn);
        let ask = |stream| request(stream, &spawn, &[], REPLY_TIMEOUT).map(|(stream, _)| stream);
        match ask(self.connect_or_start()?) {
            // An idle host may retire right as we connect; the next one is fresh.
            Err(HostError::Unavailable(_)) => ask(self.connect_or_start()?),
            answer => answer,
        }
    }

    fn connect(&self) -> io::Result<UnixStream> {
        UnixStream::connect(socket_path(&self.dir))
    }

    fn connect_or_start(&self) -> Result<UnixStream, HostError> {
        if let Ok(stream) = self.connect() {
            return Ok(stream);
        }
        let mut started = self.started.lock().unwrap_or_else(PoisonError::into_inner);
        match self.connect() {
            Ok(stream) => return Ok(stream),
            Err(e) if is_not_running(&e) => {}
            // E.g. a socket path over the OS limit: starting a host would not help.
            Err(e) => return Err(e.into()),
        }
        if let Some(error) = &started.failed {
            return Err(HostError::Unavailable(error.clone()));
        }
        if let Some(mut previous) = started.child.take() {
            let _ = previous.try_wait();
        }
        let result = self.start().map_err(HostError::from).and_then(|child| {
            let child = started.child.insert(child);
            self.wait_until_up(child)
        });
        if let Err(error) = &result {
            started.failed = Some(error.to_string());
        }
        result
    }

    fn wait_until_up(&self, child: &mut Child) -> Result<UnixStream, HostError> {
        let deadline = Instant::now() + START_TIMEOUT;
        loop {
            // Asked before connecting: a host that ends well found another one running.
            let ended = child.try_wait()?.filter(|status| !status.success());
            match self.connect() {
                Ok(stream) => return Ok(stream),
                Err(e) => {
                    if let Some(status) = ended {
                        return Err(HostError::Unavailable(format!("PTY host ended: {status}")));
                    }
                    if Instant::now() >= deadline {
                        return Err(e.into());
                    }
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    fn start(&self) -> io::Result<Child> {
        create_private_dir(&self.dir)?;
        let binary = stage_binary(&self.executable, &self.dir.join("bin"))?;
        let log = fs::File::create(self.dir.join("host.log"))?;
        Command::new(binary)
            .arg(HOST_FLAG)
            .arg(&self.dir)
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            // Out of the app's process group, so a terminal's Ctrl+C in dev spares it.
            .process_group(0)
            .spawn()
    }
}

fn is_not_running(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused)
}

/// Runs the host from a private copy, so replacing the app never touches its executable.
/// Copies are APFS clones on macOS and cost no disk space.
fn stage_binary(executable: &Path, bin_dir: &Path) -> io::Result<PathBuf> {
    create_private_dir(bin_dir)?;
    let meta = fs::metadata(executable)?;
    let modified = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = format!("{HOST_BINARY_PREFIX}-{:x}-{modified:x}", meta.len());
    let target = bin_dir.join(&name);
    if !target.exists() {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let staging = bin_dir.join(format!(".staging-{}-{unique}", std::process::id()));
        fs::copy(executable, &staging)?;
        fs::rename(&staging, &target)?;
    }
    // We only get here when no host is running, so older copies are unused.
    for entry in fs::read_dir(bin_dir)?.flatten() {
        let stale = entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(HOST_BINARY_PREFIX) && n != name);
        if stale {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(target)
}

/// Sends `request`, and `input` after it unless empty, and waits for the answer.
fn request(
    mut stream: UnixStream,
    request: &Request,
    input: &[u8],
    timeout: Duration,
) -> Result<(HostStream, Reply), HostError> {
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    stream.set_read_timeout(Some(timeout))?;
    wire::write_json(&mut stream, wire::REQUEST, request)?;
    if !input.is_empty() {
        wire::write_frame(&mut stream, wire::WRITE, &[input])?;
    }

    let mut reader = BufReader::with_capacity(65_536, stream.try_clone()?);
    let mut buf = Vec::new();
    if wire::read_frame(&mut reader, &mut buf)? != Some(wire::REPLY) {
        return Err(HostError::Unavailable(
            "PTY host closed the connection".into(),
        ));
    }
    let reply: Reply = serde_json::from_slice(&buf)
        .map_err(|e| HostError::Unavailable(format!("Invalid PTY host reply: {e}")))?;
    if let Some(error) = reply.error {
        return Err(HostError::Rejected(error));
    }
    // macOS refuses this (EINVAL) once the host closed its end, as it does right after
    // delivering an exit. What it sent is still readable, so that is not an error.
    let _ = stream.set_read_timeout(None);
    Ok((
        HostStream {
            reader,
            writer: stream,
        },
        reply,
    ))
}
