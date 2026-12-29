//! Orca Lite on GPUI. See README.md.

pub mod agent;
pub mod boxes;
pub mod chrome;
pub mod commands;
pub mod comments;
pub mod diff;
pub mod element;
pub mod git_panel;
pub mod host;
pub mod icons;
pub mod keys;
pub mod links;
pub mod minimal;
pub mod modals;
pub mod notifications;
pub mod osc;
pub mod persist;
pub mod session;
pub mod shortcuts;
pub mod sidebar;
pub mod text_field;
pub mod theme;
pub mod ui;
pub mod view;
pub mod wheel;
pub mod workspace;

/// Modules of `src-tauri/src`, unchanged apart from the Tauri glue (see `build.rs`).
macro_rules! shared {
    ($($name:ident)*) => {$(
        #[allow(dead_code, unused_imports, clippy::all)]
        pub mod $name {
            include!(concat!(env!("OUT_DIR"), "/", stringify!($name), ".rs"));
        }
    )*};
}
shared! { agent_hooks git git_watcher messaging store }
