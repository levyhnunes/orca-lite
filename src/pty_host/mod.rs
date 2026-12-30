//! Detached PTY host: owns terminals in a separate process so shells and agents keep
//! running while the app is closed, restarted or updated. Unix only.
//!
//! The app binary re-executes a private copy of itself with `--pty-host <dir>`. The app
//! talks to it over one Unix socket connection per terminal; closing a connection only
//! detaches. See `server.rs` (host process) and `client.rs` (app side).

#[cfg(unix)]
pub mod client;
#[cfg(unix)]
pub mod protocol;
#[cfg(unix)]
mod replay;
#[cfg(unix)]
pub mod server;

use std::path::Path;
#[cfg(unix)]
use std::sync::Arc;

/// CLI flag that turns the app binary into the PTY host.
pub const HOST_FLAG: &str = "--pty-host";

/// A terminal alive in the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningTerminal {
    pub pty: String,
    pub tab: String,
    pub workspace: String,
    /// Another window is showing it.
    pub attached: bool,
}

/// Where new terminals run: in the host or, by default, inside the app and ending with it.
#[derive(Clone, Default)]
pub struct PtyHost {
    #[cfg(unix)]
    pub(crate) client: Option<Arc<client::HostClient>>,
}

impl PtyHost {
    /// The host of the app whose folder is `data`, started with its first terminal.
    #[cfg_attr(not(unix), allow(unused_variables))]
    pub fn detached(data: &Path) -> Self {
        // Development builds get their own, so they never adopt the installed app's terminals.
        #[cfg(unix)]
        if let Ok(executable) = std::env::current_exe() {
            let name = if cfg!(debug_assertions) {
                "pty-host-dev"
            } else {
                "pty-host"
            };
            return Self::with_client(client::HostClient::new(data.join(name), executable));
        }
        Self::default()
    }

    #[cfg(unix)]
    pub fn with_client(client: client::HostClient) -> Self {
        Self {
            client: Some(Arc::new(client)),
        }
    }

    /// Whether terminals outlive the app.
    pub fn is_detached(&self) -> bool {
        #[cfg(unix)]
        return self.client.is_some();
        #[cfg(not(unix))]
        false
    }

    /// The terminals still running, or `None` when the host does not answer.
    pub fn running(&self) -> Option<Vec<RunningTerminal>> {
        #[cfg(unix)]
        if let Some(client) = &self.client {
            let sessions = client
                .list()
                .map_err(|error| eprintln!("Cannot list running terminals: {error}"))
                .ok()?;
            let running = sessions.into_iter().map(|session| RunningTerminal {
                pty: session.id,
                tab: session.tab_id,
                workspace: session.workspace_path,
                attached: session.attached,
            });
            return Some(running.collect());
        }
        Some(Vec::new())
    }
}
