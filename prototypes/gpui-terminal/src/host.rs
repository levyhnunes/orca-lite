//! What the shared modules of `src-tauri` need from Tauri: folders, events, managed state,
//! background tasks, and the PTYs that agent messages are written into.

use crate::{
    agent_hooks::{AgentHookServer, AgentStatusEvent},
    git_watcher::{GitRepoUpdatedPayload, GitWatcher},
    messaging::{LaunchRequest, MessagingHub},
    session::AgentPort,
};
use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use std::{
    collections::HashMap,
    convert::Infallible,
    ops::Deref,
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

#[derive(Clone)]
pub struct AppHandle {
    folders: Arc<Folders>,
    events: UnboundedSender<HostEvent>,
    managed: Arc<Managed>,
}

/// What Tauri would keep with `manage`.
#[derive(Default)]
struct Managed {
    hooks: OnceLock<Arc<AgentHookServer>>,
    hub: Arc<MessagingHub>,
    ptys: Arc<PtyManager>,
}

/// Something `AppHandle::state` hands out.
pub trait ManagedState {
    fn get(app: &AppHandle) -> Arc<Self>;
}

impl ManagedState for AgentHookServer {
    fn get(app: &AppHandle) -> Arc<Self> {
        Arc::clone(app.managed.hooks.get().expect("hook server started"))
    }
}

impl ManagedState for MessagingHub {
    fn get(app: &AppHandle) -> Arc<Self> {
        Arc::clone(&app.managed.hub)
    }
}

impl ManagedState for PtyManager {
    fn get(app: &AppHandle) -> Arc<Self> {
        Arc::clone(&app.managed.ptys)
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

pub struct Folders {
    data: PathBuf,
    home: PathBuf,
}

impl Folders {
    pub fn app_data_dir(&self) -> Result<PathBuf, Infallible> {
        Ok(self.data.clone())
    }

    pub fn home_dir(&self) -> Result<PathBuf, Infallible> {
        Ok(self.home.clone())
    }
}

impl AppHandle {
    pub fn path(&self) -> &Folders {
        &self.folders
    }

    /// Events are typed here, so their name says nothing new.
    #[allow(clippy::result_unit_err)]
    pub fn emit(&self, _name: &str, event: impl Into<HostEvent>) -> Result<(), ()> {
        self.events.unbounded_send(event.into()).map_err(|_| ())
    }

    pub fn state<T: ManagedState>(&self) -> Arc<T> {
        T::get(self)
    }
}

// Tauri exposes the methods above through these traits.
pub trait Emitter {}
pub trait Manager {}

/// Managed state handed to a command.
pub struct State<'a, T>(pub &'a T);

impl<T> Deref for State<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0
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
}

impl Services {
    /// `data` is the app's own folder, `home` where the agents keep their settings.
    pub fn start(data: &Path, home: &Path) -> (Arc<Self>, UnboundedReceiver<HostEvent>) {
        let (events, received) = unbounded();
        let app = AppHandle {
            folders: Arc::new(Folders {
                data: data.to_path_buf(),
                home: home.to_path_buf(),
            }),
            events,
            managed: Arc::default(),
        };
        // Agent status is optional: terminals work without it.
        let hooks = AgentHookServer::start(&app).unwrap_or_else(|error| {
            eprintln!("Agent status hooks disabled: {error}");
            AgentHookServer::disabled(&app)
        });
        let hooks = Arc::clone(app.managed.hooks.get_or_init(|| Arc::new(hooks)));
        // `notify` and the coordinator need the runtime's context.
        let watcher = GitWatcher::start(&app);
        let services = Self {
            hub: app.state(),
            ptys: app.state(),
            app,
            hooks,
            watcher,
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
            // `orca-lite-msg` lives next to the hook script (Unix only, like the script).
            if let Some(dir) = self.hooks.script_path().parent().filter(|_| cfg!(unix)) {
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
