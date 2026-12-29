//! Port of `src/lib/shortcuts.ts`: the configurable shortcuts, their names and their rules.
//! A chord is saved in the same notation as in the Tauri app, e.g. `Meta+Shift+G`.

use crate::commands::*;
use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, Keystroke};
use std::{collections::BTreeMap, rc::Rc};

/// Overrides by shortcut id; `None` disables one.
pub type Keybindings = BTreeMap<String, Option<String>>;

pub struct Shortcut {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    mac: &'static str,
    other: &'static str,
    action: fn() -> Box<dyn Action>,
}

pub const CATEGORIES: [&str; 4] = ["Navigation", "Tabs", "Workspace", "View"];

macro_rules! shortcuts {
    ($($category:literal { $($action:ident $id:literal $label:literal $mac:literal $other:literal;)* })*) => {
        pub const SHORTCUTS: &[Shortcut] = &[$($(Shortcut {
            id: $id,
            label: $label,
            category: $category,
            mac: $mac,
            other: $other,
            action: || Box::new($action),
        },)*)*];
    };
}

shortcuts! {
    "Navigation" {
        PrevWorktree "prevWorktree" "Previous Worktree" "Meta+Alt+ArrowUp" "Ctrl+Alt+ArrowUp";
        NextWorktree "nextWorktree" "Next Worktree" "Meta+Alt+ArrowDown" "Ctrl+Alt+ArrowDown";
        PrevProject "prevProject" "Previous Project" "Meta+Shift+ArrowUp" "Ctrl+Shift+ArrowUp";
        NextProject "nextProject" "Next Project" "Meta+Shift+ArrowDown" "Ctrl+Shift+ArrowDown";
    }
    "Tabs" {
        NewTab "newTab" "New Terminal Tab" "Meta+T" "Ctrl+Shift+T";
        CloseTab "closeTab" "Close Active Tab" "Meta+W" "Ctrl+Shift+W";
        PrevTab "prevTab" "Previous Terminal Tab" "Meta+Shift+BracketLeft" "Ctrl+Shift+BracketLeft";
        NextTab "nextTab" "Next Terminal Tab" "Meta+Shift+BracketRight" "Ctrl+Shift+BracketRight";
    }
    "Workspace" {
        AddProject "addProject" "Open Project Folder" "Meta+O" "Ctrl+Shift+O";
        FilterProjects "openProjectFilter" "Filter Explorer Projects" "Meta+P" "Ctrl+Shift+P";
        ToggleGit "toggleGitPanel" "Toggle Source Control" "Meta+Shift+G" "Ctrl+Shift+G";
    }
    "View" {
        ToggleSidebar "toggleSidebar" "Toggle Primary Side Bar" "Meta+B" "Ctrl+Shift+B";
        ZoomIn "zoomIn" "Zoom Terminal In" "Meta+Equal" "Ctrl+Equal";
        ZoomOut "zoomOut" "Zoom Terminal Out" "Meta+Minus" "Ctrl+Minus";
        ZoomReset "zoomReset" "Reset Terminal Zoom" "Meta+Digit0" "Ctrl+Digit0";
        ShowShortcuts "openShortcuts" "Keyboard Shortcuts" "Meta+Slash" "Ctrl+Shift+Slash";
    }
}

impl Shortcut {
    fn default_chord(&self) -> &'static str {
        if MAC {
            self.mac
        } else {
            self.other
        }
    }

    /// The chord in use, `None` when disabled.
    pub fn chord(&self, overrides: &Keybindings) -> Option<Chord> {
        Chord::parse(match overrides.get(self.id) {
            Some(custom) => custom.as_deref()?,
            None => self.default_chord(),
        })
    }

    fn is_default(&self, chord: &Chord) -> bool {
        Chord::parse(self.default_chord()).as_ref() == Some(chord)
    }
}

pub fn find(id: &str) -> Option<&'static Shortcut> {
    SHORTCUTS.iter().find(|shortcut| shortcut.id == id)
}

/// Token, the key GPUI reports, what Shift turns it into, and its label on macOS and elsewhere.
const KEYS: &[(&str, &str, &str, &str, &str)] = &[
    ("ArrowUp", "up", "", "↑", "↑"),
    ("ArrowDown", "down", "", "↓", "↓"),
    ("ArrowLeft", "left", "", "←", "←"),
    ("ArrowRight", "right", "", "→", "→"),
    ("Equal", "=", "+", "+", "+"),
    ("Minus", "-", "_", "−", "-"),
    ("BracketLeft", "[", "{", "[", "["),
    ("BracketRight", "]", "}", "]", "]"),
    ("Slash", "/", "?", "/", "/"),
    ("Backslash", "\\", "|", "\\", "\\"),
    ("Backquote", "`", "~", "`", "`"),
    ("Comma", ",", "<", ",", ","),
    ("Period", ".", ">", ".", "."),
    ("Semicolon", ";", ":", ";", ";"),
    ("Quote", "'", "\"", "'", "'"),
    ("Digit0", "0", ")", "0", "0"),
    ("Digit1", "1", "!", "1", "1"),
    ("Digit2", "2", "@", "2", "2"),
    ("Digit3", "3", "#", "3", "3"),
    ("Digit4", "4", "$", "4", "4"),
    ("Digit5", "5", "%", "5", "5"),
    ("Digit6", "6", "^", "6", "6"),
    ("Digit7", "7", "&", "7", "7"),
    ("Digit8", "8", "*", "8", "8"),
    ("Digit9", "9", "(", "9", "9"),
    ("Space", "space", "", "Space", "Space"),
    ("Tab", "tab", "", "⇥", "Tab"),
    ("Enter", "enter", "", "↩", "Enter"),
    ("Backspace", "backspace", "", "⌫", "Backspace"),
    ("Delete", "delete", "", "⌦", "Del"),
    ("PageUp", "pageup", "", "PgUp", "PgUp"),
    ("PageDown", "pagedown", "", "PgDn", "PgDn"),
    ("Home", "home", "", "Home", "Home"),
    ("End", "end", "", "End", "End"),
    ("F1", "f1", "", "F1", "F1"),
    ("F2", "f2", "", "F2", "F2"),
    ("F3", "f3", "", "F3", "F3"),
    ("F4", "f4", "", "F4", "F4"),
    ("F5", "f5", "", "F5", "F5"),
    ("F6", "f6", "", "F6", "F6"),
    ("F7", "f7", "", "F7", "F7"),
    ("F8", "f8", "", "F8", "F8"),
    ("F9", "f9", "", "F9", "F9"),
    ("F10", "f10", "", "F10", "F10"),
    ("F11", "f11", "", "F11", "F11"),
    ("F12", "f12", "", "F12", "F12"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    ctrl: bool,
    alt: bool,
    shift: bool,
    meta: bool,
    /// A letter in upper case, or a token of `KEYS`.
    key: String,
}

fn is_letter(key: &str) -> bool {
    matches!(key.as_bytes(), [b'A'..=b'Z'])
}

impl Chord {
    pub fn parse(raw: &str) -> Option<Self> {
        let mut chord = Self {
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
            key: String::new(),
        };
        for part in raw.split('+').filter(|part| !part.is_empty()) {
            match part {
                "Ctrl" => chord.ctrl = true,
                "Alt" => chord.alt = true,
                "Shift" => chord.shift = true,
                "Meta" => chord.meta = true,
                key if chord.key.is_empty()
                    && (is_letter(key) || KEYS.iter().any(|k| k.0 == key)) =>
                {
                    chord.key = key.into();
                }
                _ => return None,
            }
        }
        (!chord.key.is_empty()).then_some(chord)
    }

    /// The chord just pressed; `None` for Escape, bare modifiers and unknown keys.
    pub fn from_keystroke(stroke: &Keystroke) -> Option<Self> {
        let key = stroke.key.as_str();
        let letter = key.to_uppercase();
        let (token, shifted) = if is_letter(&letter) {
            (letter, false)
        } else {
            // With Shift, macOS reports the shifted character and no Shift.
            match KEYS.iter().find(|k| k.1 == key) {
                Some(found) => (found.0.to_string(), false),
                None => (KEYS.iter().find(|k| k.2 == key)?.0.to_string(), true),
            }
        };
        let modifiers = stroke.modifiers;
        Some(Self {
            ctrl: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift || shifted,
            meta: modifiers.platform,
            key: token,
        })
    }

    /// Without one, the shortcut would swallow normal typing.
    pub fn has_modifier(&self) -> bool {
        self.ctrl || self.alt || self.meta
    }

    fn only(&self, ctrl: bool, alt: bool, shift: bool, meta: bool) -> bool {
        (self.ctrl, self.alt, self.shift, self.meta) == (ctrl, alt, shift, meta)
    }

    /// Every spelling under which GPUI may report this chord.
    fn keystrokes(&self, any_shift: bool) -> Vec<String> {
        let mut prefix = String::new();
        for (on, name) in [
            (self.ctrl, "ctrl-"),
            (self.alt, "alt-"),
            (self.meta, "cmd-"),
        ] {
            if on {
                prefix.push_str(name);
            }
        }
        let shift = if self.shift { "shift-" } else { "" };
        let Some(key) = KEYS.iter().find(|k| k.0 == self.key) else {
            return vec![format!("{prefix}{shift}{}", self.key.to_lowercase())];
        };
        let mut all = vec![format!("{prefix}{shift}{}", key.1)];
        if (self.shift || any_shift) && !key.2.is_empty() {
            all.push(format!("{prefix}{}", key.2));
            all.push(format!("{prefix}shift-{}", key.2));
            if !self.shift {
                all.push(format!("{prefix}shift-{}", key.1));
            }
        }
        all
    }

    fn modifiers(&self) -> Vec<&'static str> {
        let names = if MAC {
            ["⌃", "⌥", "⇧", "⌘"]
        } else {
            ["Ctrl", "Alt", "Shift", "Super"]
        };
        let on = [self.ctrl, self.alt, self.shift, self.meta];
        let pairs = names.into_iter().zip(on);
        pairs.filter_map(|(name, on)| on.then_some(name)).collect()
    }

    fn key_label(&self) -> &str {
        match KEYS.iter().find(|k| k.0 == self.key) {
            Some(key) if MAC => key.3,
            Some(key) => key.4,
            None => &self.key,
        }
    }

    /// One label per key, to draw each in its own cap.
    pub fn labels(&self) -> Vec<String> {
        let modifiers = self.modifiers().into_iter().map(str::to_string);
        modifiers.chain([self.key_label().to_string()]).collect()
    }

    /// Why this chord is a bad idea in a terminal.
    pub fn warning(&self) -> Option<String> {
        let key = self.key.as_str();
        let digit = key.strip_prefix("Digit").filter(|digit| *digit != "0");
        if self.only(true, false, false, false) {
            return match key {
                "C" => Some("Ctrl+C sends SIGINT in terminals and will interrupt running commands if intercepted.".into()),
                "D" => Some("Ctrl+D sends EOF in terminals and exits interactive shells.".into()),
                "Z" => Some("Ctrl+Z suspends foreground terminal processes.".into()),
                "W" | "T" | "B" | "P" | "O" | "R" | "L" if !MAC => Some(format!(
                    "Ctrl+{key} is commonly used by shells, tmux, or Vim inside the terminal."
                )),
                _ => None,
            };
        }
        if MAC && self.only(false, false, false, true) {
            return match (key, digit) {
                ("Q", _) => Some("⌘Q is reserved by macOS to quit applications.".into()),
                ("C" | "V" | "X", _) => {
                    Some(format!("⌘{key} is a standard macOS clipboard shortcut."))
                }
                ("K", _) => Some("⌘K clears the active terminal buffer.".into()),
                (_, Some(n)) => Some(format!(
                    "⌘{n} is already used to switch directly to tab {n}."
                )),
                _ => None,
            };
        }
        if !MAC && self.only(true, false, true, false) && matches!(key, "C" | "V") {
            return Some(format!(
                "Ctrl+Shift+{key} is a standard terminal clipboard shortcut."
            ));
        }
        if !MAC && self.only(false, true, false, false) {
            return match (key, digit) {
                ("F4", _) => Some("Alt+F4 is reserved by the OS to close the window.".into()),
                (_, Some(n)) => Some(format!(
                    "Alt+{n} is already used to switch directly to tab {n}."
                )),
                _ => None,
            };
        }
        None
    }
}

/// The saved notation.
impl std::fmt::Display for Chord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
            (self.meta, "Meta+"),
        ] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(&self.key)
    }
}

/// Drops unknown ids, malformed chords and overrides equal to the default.
pub fn sanitize(raw: &Keybindings) -> Keybindings {
    raw.iter()
        .filter_map(|(id, custom)| {
            let shortcut = find(id)?;
            let custom = match custom {
                None => None,
                Some(raw) => {
                    let chord = Chord::parse(raw).filter(Chord::has_modifier)?;
                    if shortcut.is_default(&chord) {
                        return None;
                    }
                    Some(chord.to_string())
                }
            };
            Some((id.clone(), custom))
        })
        .collect()
}

/// Assigns `chord` to a shortcut, taking it from whichever one has it.
pub fn assign(overrides: &mut Keybindings, id: &str, chord: &Chord) {
    if let Some(other) = conflict(overrides, id, chord) {
        overrides.insert(other.id.into(), None);
    }
    if find(id).is_some_and(|shortcut| shortcut.is_default(chord)) {
        overrides.remove(id);
    } else {
        overrides.insert(id.into(), Some(chord.to_string()));
    }
}

/// Another shortcut already using `chord`.
pub fn conflict(overrides: &Keybindings, id: &str, chord: &Chord) -> Option<&'static Shortcut> {
    SHORTCUTS
        .iter()
        .find(|other| other.id != id && other.chord(overrides).as_ref() == Some(chord))
}

pub fn labels(overrides: &Keybindings, id: &str) -> Vec<String> {
    find(id)
        .and_then(|shortcut| shortcut.chord(overrides))
        .map_or(Vec::new(), |chord| chord.labels())
}

const JOIN: &str = if MAC { "" } else { "+" };

/// `⇧⌘G` or `Ctrl+Shift+G`; `None` when disabled.
pub fn format(overrides: &Keybindings, id: &str) -> Option<String> {
    let labels = labels(overrides, id);
    (!labels.is_empty()).then(|| labels.join(JOIN))
}

/// `label (⌘T)`.
pub fn tooltip(overrides: &Keybindings, label: &str, id: &str) -> String {
    match format(overrides, id) {
        Some(keys) => format!("{label} ({keys})"),
        None => label.into(),
    }
}

/// `⌥⌘↑ / ↓` for two shortcuts with the same modifiers.
pub fn format_pair(overrides: &Keybindings, first: &str, second: &str) -> Option<String> {
    let chord = |id: &str| find(id)?.chord(overrides);
    if let (Some(a), Some(b)) = (chord(first), chord(second)) {
        if a.modifiers() == b.modifiers() {
            let mut first = a.labels();
            let key = first.pop().unwrap_or_default();
            let modifiers = first.iter().map(|m| format!("{m}{JOIN}"));
            return Some(format!(
                "{}{key} / {}",
                modifiers.collect::<String>(),
                b.key_label()
            ));
        }
    }
    let both = [format(overrides, first), format(overrides, second)];
    let both: Vec<_> = both.into_iter().flatten().collect();
    (!both.is_empty()).then(|| both.join(" / "))
}

pub const TAB_KEYS: [&str; 2] = [if MAC { "⌘" } else { "Alt" }, "1–9"];

/// What the status bar shows for a moment after a click: label and keys.
pub fn hint(overrides: &Keybindings, target: &str) -> Option<(&'static str, String)> {
    match target {
        "worktreeNav" => Some((
            "Switch Worktree",
            format_pair(overrides, "prevWorktree", "nextWorktree")?,
        )),
        "projectNav" => Some((
            "Switch Project",
            format_pair(overrides, "prevProject", "nextProject")?,
        )),
        id => Some((find(id)?.label, format(overrides, id)?)),
    }
}

/// GPUI bindings for every enabled shortcut. Later ones win, so the list is reversed:
/// the first shortcut with a chord keeps it.
pub fn bindings(overrides: &Keybindings, cx: &App) -> Vec<KeyBinding> {
    let context = KeyBindingContextPredicate::parse(WORKSPACE).expect("context");
    let context = Rc::new(context);
    let mut all = Vec::new();
    for shortcut in SHORTCUTS.iter().rev() {
        let Some(chord) = shortcut.chord(overrides) else {
            continue;
        };
        // Cmd and "+" zooms in whether or not the layout needs Shift for it.
        let any_shift = shortcut.id == "zoomIn" && chord.key == "Equal";
        // The menu bar shows the last one.
        for keys in chord.keystrokes(any_shift).iter().rev() {
            let context = Some(Rc::clone(&context));
            all.extend(KeyBinding::load(keys, (shortcut.action)(), context, false, None, cx).ok());
        }
    }
    all
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn custom(pairs: &[(&str, Option<&str>)]) -> Keybindings {
        let own = |(id, chord): &(&str, Option<&str>)| (id.to_string(), chord.map(str::to_string));
        pairs.iter().map(own).collect()
    }

    #[test]
    fn shares_the_ids_and_defaults_of_the_app() {
        let source = include_str!("../../../src/lib/shortcuts.ts");
        assert_eq!(source.matches("defaultMac: \"").count(), SHORTCUTS.len());
        for shortcut in SHORTCUTS {
            let entry = format!(
                "    id: \"{}\",\n    label: \"{}\",\n    category: \"{}\",\n    defaultMac: \"{}\",\n    defaultOther: \"{}\",",
                shortcut.id, shortcut.label, shortcut.category, shortcut.mac, shortcut.other
            );
            assert!(source.contains(&entry), "{entry}");
        }
    }

    #[test]
    fn chords_round_trip_and_reject_nonsense() {
        for raw in ["Meta+Shift+G", "Ctrl+Alt+ArrowUp", "Meta+Digit0", "F5"] {
            let chord = Chord::parse(raw).unwrap();
            assert_eq!(Chord::parse(&chord.to_string()), Some(chord));
        }
        assert_eq!(Chord::parse("Shift+Meta+G"), Chord::parse("Meta+Shift+G"));
        for raw in ["", "Meta", "Meta+g", "Meta+A+B", "Meta+Nope"] {
            assert_eq!(Chord::parse(raw), None, "{raw}");
        }
    }

    #[test]
    fn records_what_macos_reports() {
        let pressed = |keys| {
            let stroke = Keystroke::parse(keys).unwrap();
            Chord::from_keystroke(&stroke).map(|chord| chord.to_string())
        };
        assert_eq!(pressed("cmd-shift-g").as_deref(), Some("Shift+Meta+G"));
        assert_eq!(
            pressed("cmd-{").as_deref(),
            Some("Shift+Meta+BracketLeft"),
            "shift is folded into the character"
        );
        assert_eq!(pressed("ctrl-alt-up").as_deref(), Some("Ctrl+Alt+ArrowUp"));
        assert_eq!(pressed("escape"), None);
    }

    #[test]
    fn formats_like_the_app() {
        let keys = custom(&[("newTab", None), ("nextProject", Some("Ctrl+Meta+J"))]);
        assert_eq!(format(&keys, "toggleGitPanel").as_deref(), Some("⇧⌘G"));
        assert_eq!(
            tooltip(&keys, "New terminal tab", "newTab"),
            "New terminal tab"
        );
        let pair = |a, b| format_pair(&keys, a, b).unwrap();
        assert_eq!(pair("prevWorktree", "nextWorktree"), "⌥⌘↑ / ↓");
        assert_eq!(pair("prevProject", "nextProject"), "⇧⌘↑ / ⌃⌘J");
        assert_eq!(hint(&keys, "newTab"), None);
    }

    #[test]
    fn assigning_takes_the_chord_from_its_owner() {
        let mut keys = Keybindings::new();
        let chord = Chord::parse("Meta+W").unwrap();
        assign(&mut keys, "newTab", &chord);
        assert_eq!(
            keys,
            custom(&[("closeTab", None), ("newTab", Some("Meta+W"))])
        );
        assign(&mut keys, "closeTab", &chord);
        assert_eq!(keys, custom(&[("newTab", None)]));
        assert!(chord.warning().is_none());
        assert!(Chord::parse("Ctrl+C").unwrap().warning().is_some());
        assert!(Chord::parse("Meta+Digit3").unwrap().warning().is_some());
    }

    #[test]
    fn sanitizes_saved_overrides() {
        let raw = custom(&[
            ("newTab", Some("Meta+T")),
            ("closeTab", Some("Shift+Meta+X")),
            ("toggleSidebar", Some("B")),
            ("zoomIn", None),
            ("nope", None),
        ]);
        let expected = custom(&[("closeTab", Some("Shift+Meta+X")), ("zoomIn", None)]);
        assert_eq!(sanitize(&raw), expected);
    }
}
