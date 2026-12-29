//! The color themes of `assets/themes.json`: the window's colors and the terminal's palette.

use alacritty_terminal::{
    term::color::Colors,
    vte::ansi::{Color, NamedColor, Rgb},
};
use gpui::{rgb, rgba, Hsla, Rgba};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        LazyLock,
    },
};

const SOURCE: &str = include_str!("../assets/themes.json");

pub const AMBER: u32 = 0xf59e0b;
pub const EMERALD: u32 = 0x10b981;
pub const RED: u32 = 0xef4444;
pub const SKY: u32 = 0x0ea5e9;
pub const ORANGE: u32 = 0xf97316;

macro_rules! ui {
    ($($field:ident)*) => {
        pub struct Ui { $(pub $field: Rgba,)* }
        impl Ui {
            fn parse(colors: &HashMap<&str, &str>) -> Self {
                Self { $($field: colors
                    .get(stringify!($field))
                    .map_or_else(|| panic!("missing {}", stringify!($field)), |color| parse_color(color)),)* }
            }
        }
    };
}

ui! {
    app titlebar activitybar statusbar statusbar_fg sidebar header tab_inactive tab_hover
    surface surface_hover list_active list_active_fg badge input line_subtle line fg
    fg_secondary fg_muted accent accent_hover accent_fg accent_soft accent_text accent_icon
    worktree_icon danger_soft danger_text diff_add_bg diff_add_gutter diff_add_text
    diff_del_bg diff_del_gutter diff_del_text diff_hunk_bg diff_hunk_text line_strong
    accent_ring badge_bg badge_hover badge_fg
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

/// xterm.js's own palette, for the "terminal default colors" setting.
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

#[derive(Deserialize)]
struct Source {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    #[serde(borrow)]
    ui: HashMap<&'static str, &'static str>,
    terminal: TerminalSource,
}

#[derive(Deserialize)]
struct TerminalSource {
    background: &'static str,
    foreground: &'static str,
    cursor: &'static str,
    selection: &'static str,
    /// The eight normal colors, then the eight bright ones.
    ansi: [&'static str; 16],
}

pub static THEMES: LazyLock<Vec<Theme>> = LazyLock::new(|| {
    let sources: Vec<Source> = serde_json::from_str(SOURCE).expect("assets/themes.json");
    let theme = |source: Source| {
        let terminal = source.terminal;
        let background = parse_color(terminal.background);
        let color = |value| opaque(parse_color(value), background);
        Theme {
            id: source.id,
            name: source.name,
            description: source.description,
            ui: Ui::parse(&source.ui),
            terminal: Terminal {
                background: color(terminal.background),
                foreground: color(terminal.foreground),
                cursor: color(terminal.cursor),
                selection: color(terminal.selection),
                ansi: terminal.ansi.map(color),
            },
        }
    };
    sources.into_iter().map(theme).collect()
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

/// `#rrggbb` or `rgba(r, g, b, a)`, the only notations in `themes.json`.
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
    fn reads_every_theme() {
        let ids: Vec<_> = THEMES.iter().map(|theme| theme.id).collect();
        assert_eq!(
            ids,
            [
                "vscode-dark",
                "vscode-light",
                "graphite",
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
        let graphite = theme("graphite");
        assert_eq!(
            (graphite.terminal.background, graphite.ui.list_active),
            (0x1a1a1a, rgb(0x393939))
        );
    }
}
