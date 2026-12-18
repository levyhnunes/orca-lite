//! Go/no-go spike for moving Orca Lite to GPUI. See README.md.

pub mod agent;
pub mod boxes;
pub mod commands;
pub mod diff;
pub mod element;
pub mod git_panel;
pub mod icons;
pub mod keys;
pub mod links;
pub mod osc;
pub mod session;
pub mod sidebar;
pub mod store;
pub mod text_field;
pub mod theme;
pub mod view;
pub mod workspace;

/// `src-tauri/src/git.rs`, unchanged apart from the Tauri glue (see `build.rs`).
#[allow(dead_code, clippy::all)]
pub mod git {
    include!(concat!(env!("OUT_DIR"), "/git.rs"));
}
