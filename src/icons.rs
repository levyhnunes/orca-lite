//! The Lucide icons the app uses, embedded (ISC, see `assets/icons/LICENSE`), and the agents'
//! marks (see `assets/icons/LICENSE-agents`).

use gpui::{prelude::*, px, svg, Hsla, Svg};

macro_rules! icons {
    ($($name:literal)*) => {
        fn bytes(name: &str) -> &'static [u8] {
            match name {
                $($name => include_bytes!(concat!("../assets/icons/", $name, ".svg")),)*
                _ => unreachable!("unknown icon {name}"),
            }
        }
    };
}

icons! {
    "agent-antigravity" "agent-claude" "agent-codex" "agent-grok"
    "arrow-down-to-line" "ban" "bell" "bell-off" "bot" "check" "chevron-down" "chevron-left" "chevron-right"
    "circle-check" "cloud" "columns-2" "copy" "ellipsis" "file-code-2" "file-warning" "files" "fold-vertical"
    "folder" "folder-git-2" "folder-open" "folder-plus" "git-branch" "git-branch-plus"
    "git-commit-horizontal" "git-fork" "history" "info" "keyboard" "list-filter" "loader-circle" "maximize-2" "message-square"
    "palette" "panel-left" "panel-right" "plug" "plus" "refresh-cw" "rotate-ccw" "rotate-cw"
    "rows-2" "rows-3" "search" "send" "smile" "smile-plus" "terminal" "trash-2" "triangle-alert"
    "unfold-vertical" "x"
}

/// Colored by the caller, e.g. under the pointer.
pub fn icon(name: &'static str, size: f32, color: impl Into<Hsla>) -> Svg {
    svg()
        .data(bytes(name))
        .size(px(size))
        .flex_none()
        .text_color(color.into())
}
