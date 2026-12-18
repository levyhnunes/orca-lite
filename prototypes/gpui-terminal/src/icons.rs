//! The Lucide icons the Tauri app uses, embedded (ISC, see `assets/icons/LICENSE`).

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
    "check" "chevron-down" "chevron-right" "circle-check" "file-code-2" "files" "fold-vertical"
    "folder-git-2" "folder-open" "folder-plus" "git-branch" "git-branch-plus"
    "git-commit-horizontal" "git-fork" "history" "loader-circle" "palette" "plus" "refresh-cw"
    "rows-2" "rows-3" "terminal" "trash-2" "triangle-alert" "unfold-vertical" "x"
}

pub fn icon(name: &'static str, size: f32, color: impl Into<Hsla>) -> Svg {
    svg()
        .data(bytes(name))
        .size(px(size))
        .flex_none()
        .text_color(color.into())
}
