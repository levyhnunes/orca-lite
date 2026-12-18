//! Keystroke -> PTY bytes for keys that do not arrive through the text-input handler.

use alacritty_terminal::term::TermMode;
use gpui::{Keystroke, Modifiers};

/// xterm modifier parameter (1 + shift|alt|ctrl bits).
fn modifier_param(m: &Modifiers) -> u8 {
    1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.control)
}

/// Returns `None` when the key is plain text (or a dead key) and must go through the IME.
pub fn to_bytes(key: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let m = &key.modifiers;
    // Line editing as in every Mac text field, sent as what shells and TUIs understand.
    let only = |other: bool| !m.control && !m.shift && !other;
    let editing: Option<&[u8]> = match key.key.as_str() {
        _ if !cfg!(target_os = "macos") => match key.key.as_str() {
            // Elsewhere Alt+arrow moves by word the way Ctrl+arrow does, as in xterm.js.
            "left" if m.alt && only(m.platform) => Some(b"\x1b[1;5D"),
            "right" if m.alt && only(m.platform) => Some(b"\x1b[1;5C"),
            _ => None,
        },
        "left" if m.alt && only(m.platform) => Some(b"\x1bb"),
        "right" if m.alt && only(m.platform) => Some(b"\x1bf"),
        "delete" if m.alt && only(m.platform) => Some(b"\x1bd"),
        "left" if m.platform && only(m.alt) => Some(b"\x01"),
        "right" if m.platform && only(m.alt) => Some(b"\x05"),
        "backspace" if m.platform && only(m.alt) => Some(b"\x15"),
        "delete" if m.platform && only(m.alt) => Some(b"\x0b"),
        _ => None,
    };
    if let Some(bytes) = editing {
        return Some(bytes.to_vec());
    }
    if m.platform || m.function && key.key.chars().count() == 1 {
        return None;
    }
    let param = modifier_param(m);
    let plain = param == 1;

    let letter = |c: char| {
        if !plain {
            format!("\x1b[1;{param}{c}")
        } else if mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{c}")
        } else {
            format!("\x1b[{c}")
        }
    };
    let tilde = |n: u8| {
        if plain {
            format!("\x1b[{n}~")
        } else {
            format!("\x1b[{n};{param}~")
        }
    };
    let ss3 = |c: char| {
        if plain {
            format!("\x1bO{c}")
        } else {
            format!("\x1b[1;{param}{c}")
        }
    };
    let meta = |s: &str| {
        if m.alt {
            format!("\x1b{s}")
        } else {
            s.to_string()
        }
    };

    let text = match key.key.as_str() {
        "enter" => meta("\r"),
        "tab" if m.shift => "\x1b[Z".into(),
        "tab" => meta("\t"),
        "escape" => meta("\x1b"),
        "backspace" if m.control => meta("\x08"),
        "backspace" => meta("\x7f"),
        "up" => letter('A'),
        "down" => letter('B'),
        "right" => letter('C'),
        "left" => letter('D'),
        "home" => letter('H'),
        "end" => letter('F'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "f1" => ss3('P'),
        "f2" => ss3('Q'),
        "f3" => ss3('R'),
        "f4" => ss3('S'),
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        "space" if m.control => meta("\0"),
        "space" if m.alt => "\x1b ".into(),
        single if single.chars().count() == 1 => {
            let c = single.chars().next()?;
            if m.control {
                let byte = match c.to_ascii_lowercase() {
                    c @ 'a'..='z' => c as u8 - b'a' + 1,
                    '@' | '2' => 0,
                    '[' | '3' => 0x1b,
                    '\\' | '4' => 0x1c,
                    ']' | '5' => 0x1d,
                    '^' | '6' => 0x1e,
                    '_' | '-' | '/' | '7' => 0x1f,
                    '?' | '8' => 0x7f,
                    _ => return None,
                };
                meta(&char::from(byte).to_string())
            } else if m.alt {
                // Same as xterm's `macOptionIsMeta: true` in the current app.
                let c = if m.shift { c.to_ascii_uppercase() } else { c };
                format!("\x1b{c}")
            } else {
                return None;
            }
        }
        _ => return None,
    };
    Some(text.into_bytes())
}

/// Clipboard text as the PTY should receive it.
pub fn paste_bytes(text: &str, mode: TermMode) -> Vec<u8> {
    let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
    if mode.contains(TermMode::BRACKETED_PASTE) {
        // An embedded ESC could close the bracket early and smuggle in commands.
        format!("\x1b[200~{}\x1b[201~", normalized.replace('\x1b', "")).into_bytes()
    } else {
        normalized.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(spec: &'static str, mode: TermMode) -> Option<String> {
        let key = Keystroke::parse(spec).unwrap();
        to_bytes(&key, mode).map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn arrows_follow_cursor_mode_and_modifiers() {
        assert_eq!(bytes("up", TermMode::NONE).unwrap(), "\x1b[A");
        assert_eq!(bytes("up", TermMode::APP_CURSOR).unwrap(), "\x1bOA");
        assert_eq!(
            bytes("ctrl-right", TermMode::APP_CURSOR).unwrap(),
            "\x1b[1;5C"
        );
    }

    #[test]
    fn control_and_meta() {
        assert_eq!(bytes("ctrl-c", TermMode::NONE).unwrap(), "\x03");
        assert_eq!(bytes("alt-b", TermMode::NONE).unwrap(), "\x1bb");
        assert_eq!(bytes("shift-tab", TermMode::NONE).unwrap(), "\x1b[Z");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn mac_line_editing() {
        for (key, expected) in [
            ("alt-backspace", "\x1b\x7f"),
            ("alt-delete", "\x1bd"),
            ("alt-left", "\x1bb"),
            ("alt-right", "\x1bf"),
            ("alt-up", "\x1b[1;3A"),
            ("alt-enter", "\x1b\r"),
            ("alt-shift-left", "\x1b[1;4D"),
            ("cmd-backspace", "\x15"),
            ("cmd-delete", "\x0b"),
            ("cmd-left", "\x01"),
            ("cmd-right", "\x05"),
        ] {
            assert_eq!(
                bytes(key, TermMode::APP_CURSOR).as_deref(),
                Some(expected),
                "{key}"
            );
        }
        assert_eq!(bytes("cmd-alt-up", TermMode::NONE), None);
        assert_eq!(bytes("cmd-shift-left", TermMode::NONE), None);
    }

    #[test]
    fn plain_text_is_left_to_the_ime() {
        assert_eq!(bytes("a", TermMode::NONE), None);
        assert_eq!(bytes("cmd-t", TermMode::NONE), None);
    }

    #[test]
    fn bracketed_paste_cannot_be_escaped() {
        assert_eq!(
            paste_bytes("a\nb\x1b[201~rm", TermMode::BRACKETED_PASTE),
            b"\x1b[200~a\rb[201~rm\x1b[201~"
        );
        assert_eq!(paste_bytes("a\r\nb", TermMode::NONE), b"a\rb");
    }
}
