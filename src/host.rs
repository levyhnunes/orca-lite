//! Everything that runs behind the window: folders, events, background tasks, and the PTYs
//! that agent messages are written into.

use crate::{
    agent_hooks::{AgentHookServer, AgentStatusEvent, LastStatus},
    git_watcher::{GitRepoUpdatedPayload, GitWatcher},
    messaging::{LaunchRequest, MessagingHub},
    pty_host::{PtyHost, RunningTerminal},
    session::AgentPort,
};
use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError},
};

/// Something a background module wants the window to know.
pub enum HostEvent {
    Agent(AgentStatusEvent),
    Repo(GitRepoUpdatedPayload),
    /// An agent asked for another agent in a new tab.
    Launch(LaunchRequest),
}

impl From<&LaunchRequest> for HostEvent {
    fn from(launch: &LaunchRequest) -> Self {
        Self::Launch(launch.clone())
    }
}

impl From<&AgentStatusEvent> for HostEvent {
    fn from(event: &AgentStatusEvent) -> Self {
        Self::Agent(event.clone())
    }
}

impl From<GitRepoUpdatedPayload> for HostEvent {
    fn from(payload: GitRepoUpdatedPayload) -> Self {
        Self::Repo(payload)
    }
}

/// What background modules share: the app's folders, the way to tell the window something,
/// and the services that agents reach through the hook server.
#[derive(Clone)]
pub struct AppHandle(Arc<Shared>);

struct Shared {
    data: PathBuf,
    home: PathBuf,
    events: UnboundedSender<HostEvent>,
    hooks: OnceLock<Arc<AgentHookServer>>,
    hub: Arc<MessagingHub>,
    ptys: Arc<PtyManager>,
}

impl AppHandle {
    /// The app's own folder.
    pub fn data_dir(&self) -> &Path {
        &self.0.data
    }

    /// Where the agents keep their settings.
    pub fn home_dir(&self) -> &Path {
        &self.0.home
    }

    /// Nobody listens once the window is gone, so a failed send is not an error.
    pub fn emit(&self, event: impl Into<HostEvent>) {
        let _ = self.0.events.unbounded_send(event.into());
    }

    pub fn hooks(&self) -> &Arc<AgentHookServer> {
        self.0.hooks.get().expect("hook server started")
    }

    pub fn hub(&self) -> &Arc<MessagingHub> {
        &self.0.hub
    }

    pub fn ptys(&self) -> &Arc<PtyManager> {
        &self.0.ptys
    }
}

/// The terminals that agent messages can be written into, by PTY id.
#[derive(Default)]
pub struct PtyManager {
    ports: Mutex<HashMap<String, Arc<AgentPort>>>,
}

impl PtyManager {
    fn ports(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<AgentPort>>> {
        self.ports.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn register(&self, pty_id: &str, port: AgentPort) {
        self.ports().insert(pty_id.to_string(), Arc::new(port));
    }

    pub fn unregister(&self, pty_id: &str) {
        self.ports().remove(pty_id);
    }

    pub fn write_to_agent(&self, pty_id: &str, data: &[u8]) -> Result<(), String> {
        // The map lock is let go before asking who is in the foreground.
        let port = self.ports().get(pty_id).cloned();
        port.ok_or_else(|| "terminal is closed".to_string())?
            .write_to_agent(data)
    }
}

/// Background work, away from the UI thread.
pub mod async_runtime {
    use super::LazyLock;
    use std::future::Future;
    use tokio::{
        runtime::{Builder, Runtime},
        task::JoinHandle,
    };

    static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
        Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("orca-background")
            .enable_all()
            .build()
            .expect("background runtime")
    });

    pub fn spawn<F>(task: F) -> JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        RUNTIME.spawn(task)
    }

    pub fn spawn_blocking<T: Send + 'static>(
        work: impl FnOnce() -> T + Send + 'static,
    ) -> JoinHandle<T> {
        RUNTIME.spawn_blocking(work)
    }
}

/// Everything that runs behind the window, started once.
pub struct Services {
    pub app: AppHandle,
    pub hooks: Arc<AgentHookServer>,
    pub watcher: GitWatcher,
    /// Which agent runs in which tab, for agents that message each other.
    pub hub: Arc<MessagingHub>,
    pub ptys: Arc<PtyManager>,
    /// Where new terminals run.
    pub pty_host: PtyHost,
    /// What agents do, not yet written for the next launch.
    news: Mutex<HashMap<String, Option<LastStatus>>>,
    writing_news: Mutex<()>,
}

impl Services {
    /// `data` is the app's own folder, `home` where the agents keep their settings.
    pub fn start(
        data: &Path,
        home: &Path,
        pty_host: PtyHost,
    ) -> (Arc<Self>, UnboundedReceiver<HostEvent>) {
        let (events, received) = unbounded();
        let app = AppHandle(Arc::new(Shared {
            data: data.to_path_buf(),
            home: home.to_path_buf(),
            events,
            hooks: OnceLock::new(),
            hub: Arc::default(),
            ptys: Arc::default(),
        }));
        // Agent status is optional: terminals work without it.
        let hooks = AgentHookServer::start(&app).unwrap_or_else(|error| {
            eprintln!("Agent status hooks disabled: {error}");
            AgentHookServer::disabled(&app)
        });
        let hooks = Arc::clone(app.0.hooks.get_or_init(|| Arc::new(hooks)));
        // `notify` and the coordinator need the runtime's context.
        let watcher = GitWatcher::start(&app);
        let services = Self {
            hub: Arc::clone(app.hub()),
            ptys: Arc::clone(app.ptys()),
            app,
            hooks,
            watcher,
            pty_host,
            news: Mutex::default(),
            writing_news: Mutex::default(),
        };
        (Arc::new(services), received)
    }

    /// Lets the agent hooks of a shell in this tab report back.
    pub fn shell_env(&self, tab: &str, pty: &str, cwd: &Path) -> Vec<(&'static str, String)> {
        let mut env = vec![
            ("ORCA_LITE_PTY_ID", pty.to_string()),
            ("ORCA_LITE_TAB_ID", tab.to_string()),
            ("ORCA_LITE_WORKSPACE", cwd.to_string_lossy().into_owned()),
        ];
        if self.hooks.is_enabled() {
            let script = self.hooks.script_path().to_string_lossy();
            env.extend([
                ("ORCA_LITE_HOOK_URL", self.hooks.url().to_string()),
                ("ORCA_LITE_HOOK_TOKEN", self.hooks.token().to_string()),
                ("ORCA_LITE_HOOK_SCRIPT", script.into_owned()),
            ]);
            if self.pty_host.is_detached() {
                let endpoint = self.hooks.endpoint_path(pty);
                let endpoint = endpoint.to_string_lossy().into_owned();
                env.push(("ORCA_LITE_HOOK_ENDPOINT", endpoint));
            }
            // `orca-lite-msg` lives next to the hook script (Unix only, like the script).
            #[cfg(unix)]
            if let Some(dir) = self.hooks.script_path().parent() {
                let current = std::env::var("PATH").unwrap_or_default();
                let path = match current.is_empty() {
                    true => dir.to_string_lossy().into_owned(),
                    false => format!("{}:{current}", dir.to_string_lossy()),
                };
                let msg = dir.join(crate::agent_hooks::MSG_SCRIPT_FILENAME);
                env.extend([
                    ("PATH", path),
                    ("ORCA_LITE_MSG", msg.to_string_lossy().into_owned()),
                ]);
            }
        }
        env
    }

    /// The agent hooks of this terminal report here from now on, even if it was started by
    /// an earlier launch.
    pub fn publish(self: &Arc<Self>, pty: &str) {
        if self.pty_host.is_detached() {
            let (services, pty) = (Arc::clone(self), pty.to_string());
            async_runtime::spawn_blocking(move || services.hooks.publish(&pty));
        }
    }

    pub fn withdraw(self: &Arc<Self>, pty: &str) {
        if self.pty_host.is_detached() && !pty.is_empty() {
            let (services, pty) = (Arc::clone(self), pty.to_string());
            async_runtime::spawn_blocking(move || services.hooks.withdraw(&pty));
        }
    }

    fn news(&self) -> std::sync::MutexGuard<'_, HashMap<String, Option<LastStatus>>> {
        self.news.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps what a terminal's agent does, for when the app opens again.
    pub fn remember(self: &Arc<Self>, pty: &str, last: Option<LastStatus>) {
        if !self.pty_host.is_detached() || pty.is_empty() {
            return;
        }
        self.news().insert(pty.to_string(), last);
        let services = Arc::clone(self);
        async_runtime::spawn_blocking(move || {
            // One writer at a time, each with what is new by then: the latest is written last.
            let _writing = services.writing_news.lock();
            for (pty, last) in std::mem::take(&mut *services.news()) {
                services.hooks.write_last(&pty, last.as_ref());
            }
        });
    }

    /// Terminals that an earlier window left running.
    pub fn left_running(&self) -> Vec<RunningTerminal> {
        let Some(mut running) = self.pty_host.running() else {
            return Vec::new();
        };
        if self.pty_host.is_detached() {
            self.hooks
                .keep_endpoints(|pty| running.iter().any(|terminal| terminal.pty == pty));
        }
        running.retain(|terminal| !terminal.attached);
        running
    }
}

impl Drop for Services {
    fn drop(&mut self) {
        self.watcher.shutdown();
    }
}

/// `prefix` plus 128 random bits.
pub fn new_id(prefix: &str) -> String {
    use std::hash::{BuildHasher, RandomState};
    let half = || RandomState::new().hash_one(std::time::Instant::now());
    format!("{prefix}_{:016x}{:016x}", half(), half())
}
