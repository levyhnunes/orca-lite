//! Every theme of the Tauri app, read from its own `index.css` and `themes.ts`.

use alacritty_terminal::{
    term::color::Colors,
    vte::ansi::{Color, NamedColor, Rgb},
};
use gpui::{rgb, rgba, Hsla, Rgba};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        LazyLock,
    },
};

const CSS: &str = include_str!("../../../src/index.css");
const TS: &str = include_str!("../../../src/lib/themes.ts");

pub const AMBER: u32 = 0xf59e0b;
pub const EMERALD: u32 = 0x10b981;
pub const RED: u32 = 0xef4444;
pub const SKY: u32 = 0x0ea5e9;
pub const ORANGE: u32 = 0xf97316;

macro_rules! ui {
    ($($field:ident $var:literal)*) => {
        pub struct Ui { $(pub $field: Rgba,)* }
        impl Ui {
            fn parse(vars: &HashMap<&str, &str>) -> Self {
                Self { $($field: css_color(vars, $var),)* }
            }
        }
    };
}

ui! {
    app "--bg-app" titlebar "--bg-titlebar" activitybar "--bg-activitybar"
    statusbar "--bg-statusbar" statusbar_fg "--statusbar-fg" sidebar "--bg-sidebar"
    header "--bg-header" tab_inactive "--bg-tab-inactive" tab_hover "--bg-tab-hover"
    surface "--bg-surface" surface_hover "--bg-surface-hover" list_active "--bg-list-active"
    list_active_fg "--list-active-fg" badge "--bg-badge" input "--bg-input"
    line_subtle "--line-subtle" line "--line-default" fg "--text-primary"
    fg_secondary "--text-secondary" fg_muted "--text-muted" accent "--accent"
    accent_hover "--accent-hover" accent_fg "--accent-fg" accent_soft "--accent-soft"
    accent_text "--accent-text" accent_icon "--accent-icon" worktree_icon "--worktree-icon"
    danger_soft "--danger-soft" danger_text "--danger-text" diff_add_bg "--diff-add-bg"
    diff_add_gutter "--diff-add-gutter" diff_add_text "--diff-add-text"
    diff_del_bg "--diff-del-bg" diff_del_gutter "--diff-del-gutter"
    diff_del_text "--diff-del-text" diff_hunk_bg "--diff-hunk-bg"
    diff_hunk_text "--diff-hunk-text" line_strong "--line-strong"
    accent_ring "--accent-ring" badge_bg "--bg-statusbar-badge"
    badge_hover "--bg-statusbar-badge-hover" badge_fg "--statusbar-badge-fg"
}

pub struct Terminal {
    pub background: u32,
    pub foreground: u32,
    pub cursor: u32,
    pub selection: u32,
    ansi: [u32; 16],
}

pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub ui: Ui,
    terminal: Terminal,
}

/// What xterm.js paints without a theme: the app's "terminal default colors" setting.
static NATIVE: Terminal = Terminal {
    background: 0x000000,
    foreground: 0xffffff,
    cursor: 0xffffff,
    selection: 0x4d4d4d,
    ansi: [
        0x2e3436, 0xcc0000, 0x4e9a06, 0xc4a000, 0x3465a4, 0x75507b, 0x06989a, 0xd3d7cf, 0x555753,
        0xef2929, 0x8ae234, 0xfce94f, 0x729fcf, 0xad7fa8, 0x34e2e2, 0xeeeeec,
    ],
};

pub static THEMES: LazyLock<Vec<Theme>> = LazyLock::new(|| {
    // Each entry runs from its `id: "` to the next one.
    TS.split("\n    id: \"")
        .skip(1)
        .map(|entry| {
            let id = entry.split('"').next().unwrap();
            let css = CSS
                .split_once(&format!("[data-theme=\"{id}\"] {{"))
                .and_then(|(_, rest)| rest.split_once('}'))
                .unwrap_or_else(|| panic!("no CSS for theme {id}"))
                .0;
            let vars = css
                .split(';')
                .filter_map(|decl| decl.split_once(':'))
                .map(|(name, value)| (name.trim(), value.trim()))
                .collect();
            let field = |name: &str| {
                entry
                    .split_once(&format!("{name}: \""))
                    .and_then(|(_, rest)| rest.split_once('"'))
                    .unwrap_or_else(|| panic!("no {name} in theme {id}"))
                    .0
            };
            let color = |name: &str| parse_color(field(name));
            let background = color("background");
            Theme {
                id,
                name: field("name"),
                description: field("description"),
                ui: Ui::parse(&vars),
                terminal: Terminal {
                    background: opaque(background, background),
                    foreground: opaque(color("foreground"), background),
                    cursor: opaque(color("cursor"), background),
                    selection: opaque(color("selectionBackground"), background),
                    ansi: [
                        "black",
                        "red",
                        "green",
                        "yellow",
                        "blue",
                        "magenta",
                        "cyan",
                        "white",
                        "brightBlack",
                        "brightRed",
                        "brightGreen",
                        "brightYellow",
                        "brightBlue",
                        "brightMagenta",
                        "brightCyan",
                        "brightWhite",
                    ]
                    .map(|name| opaque(color(name), background)),
                },
            }
        })
        .collect()
});

static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static NATIVE_TERMINAL: AtomicBool = AtomicBool::new(false);

pub fn set(index: usize) {
    ACTIVE.store(index.min(THEMES.len() - 1), Ordering::Relaxed);
}

/// Keeps the terminal in xterm.js's palette, whatever the theme.
pub fn set_native_terminal(native: bool) {
    NATIVE_TERMINAL.store(native, Ordering::Relaxed);
}

pub fn native_terminal() -> bool {
    NATIVE_TERMINAL.load(Ordering::Relaxed)
}

pub fn set_by_id(id: &str, native_terminal: bool) {
    set(THEMES.iter().position(|theme| theme.id == id).unwrap_or(0));
    set_native_terminal(native_terminal);
}

pub fn active() -> &'static Theme {
    &THEMES[ACTIVE.load(Ordering::Relaxed)]
}

pub fn ui() -> &'static Ui {
    &active().ui
}

impl Theme {
    pub fn terminal(&self) -> &Terminal {
        if native_terminal() {
            &NATIVE
        } else {
            &self.terminal
        }
    }
}

pub fn term() -> &'static Terminal {
    active().terminal()
}

fn css_color(vars: &HashMap<&str, &str>, name: &str) -> Rgba {
    let value = vars.get(name).unwrap_or_else(|| panic!("missing {name}"));
    match value.strip_prefix("var(") {
        Some(other) => css_color(vars, other.trim_end_matches(')')),
        None => parse_color(value),
    }
}

/// `#rrggbb` or `rgba(r, g, b, a)`, the only notations the app uses.
fn parse_color(value: &str) -> Rgba {
    if let Some(hex) = value.strip_prefix('#') {
        return rgb(u32::from_str_radix(hex, 16).expect("hex color"));
    }
    let parts: Vec<f32> = value
        .trim_start_matches("rgba(")
        .trim_end_matches(')')
        .split(',')
        .map(|part| part.trim().parse().expect("rgba() color"))
        .collect();
    Rgba {
        r: parts[0] / 255.,
        g: parts[1] / 255.,
        b: parts[2] / 255.,
        a: parts[3],
    }
}

/// Flattens a translucent color, so cells can be compared and merged by value.
fn opaque(color: Rgba, background: Rgba) -> u32 {
    let mix = |fg: f32, bg: f32| ((fg * color.a + bg * (1. - color.a)) * 255.).round() as u32;
    mix(color.r, background.r) << 16 | mix(color.g, background.g) << 8 | mix(color.b, background.b)
}

fn unpack(hex: u32) -> Rgb {
    Rgb {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
    }
}

pub fn pack(c: Rgb) -> u32 {
    u32::from(c.r) << 16 | u32::from(c.g) << 8 | u32::from(c.b)
}

pub fn hsla(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// `hex` at `alpha` (0-255).
pub fn tint(hex: u32, alpha: u32) -> Rgba {
    rgba(hex << 8 | alpha)
}

pub fn indexed_rgb(index: usize) -> Rgb {
    let term = term();
    match index {
        0..=15 => unpack(term.ansi[index]),
        16..=231 => {
            let i = index - 16;
            let level = |v: usize| if v == 0 { 0 } else { (v * 40 + 55) as u8 };
            Rgb {
                r: level(i / 36),
                g: level(i / 6 % 6),
                b: level(i % 6),
            }
        }
        232..=255 => {
            let v = ((index - 232) * 10 + 8) as u8;
            Rgb { r: v, g: v, b: v }
        }
        i if i == NamedColor::Background as usize => unpack(term.background),
        i if i == NamedColor::Cursor as usize => unpack(term.cursor),
        i if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&i) => {
            unpack(term.ansi[i - NamedColor::DimBlack as usize])
        }
        _ => unpack(term.foreground),
    }
}

/// Resolves a cell color, honoring palette overrides set through OSC 4/10/11.
pub fn resolve(color: Color, overrides: &Colors) -> u32 {
    let index = match color {
        Color::Spec(c) => return pack(c),
        Color::Named(name) => name as usize,
        Color::Indexed(i) => i.into(),
    };
    pack(overrides[index].unwrap_or_else(|| indexed_rgb(index)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_cube_and_greys() {
        assert_eq!(pack(indexed_rgb(1)), 0xcd3131);
        assert_eq!(pack(indexed_rgb(16)), 0x000000);
        assert_eq!(pack(indexed_rgb(196)), 0xff0000);
        assert_eq!(pack(indexed_rgb(255)), 0xeeeeee);
        assert_eq!(
            pack(indexed_rgb(NamedColor::Background as usize)),
            term().background
        );
    }

    #[test]
    fn reads_every_theme_of_the_app() {
        let ids: Vec<_> = THEMES.iter().map(|theme| theme.id).collect();
        assert_eq!(
            ids,
            [
                "vscode-dark",
                "vscode-light",
                "graphite",
                "one-dark",
                "tokyo-night",
                "catppuccin-mocha",
                "ayu-dark",
                "ayu-mirage",
                "ayu-light",
                "midnight",
                "obsidian",
                "nordic",
                "paper"
            ]
        );
        let dark = &THEMES[0];
        assert_eq!(dark.name, "Dark Modern");
        assert_eq!(dark.ui.list_active, rgb(0x04395e));
        assert_eq!(dark.terminal.selection, 0x264f78);
        let theme = |id| THEMES.iter().find(|theme| theme.id == id).unwrap();
        // rgba(56, 189, 248, 0.28) over #0d1015
        assert_eq!(theme("midnight").terminal.selection, 0x194055);
        let mocha = theme("catppuccin-mocha");
        assert_eq!(
            (mocha.terminal.background, mocha.ui.accent),
            (0x1e1e2e, rgb(0xcba6f7))
        );
        let graphite = theme("graphite");
        assert_eq!(
            (graphite.terminal.background, graphite.ui.list_active),
            (0x1a1a1a, rgb(0x393939))
        );
    }
}
