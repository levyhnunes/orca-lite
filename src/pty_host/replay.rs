//! Bounded raw output history used to repaint a terminal when a client attaches.
//!
//! Replaying raw bytes from the start is exact. Once old bytes are dropped, the modes they
//! set (alternate screen, bracketed paste, mouse tracking...) would be lost, so the dropped
//! prefix is scanned and its resulting modes are emitted ahead of what remains.

use std::collections::{BTreeMap, VecDeque};

pub const CAPACITY: usize = 1024 * 1024;

pub struct ReplayBuffer {
    bytes: VecDeque<u8>,
    capacity: usize,
    dropped: ModeScanner,
    truncated: bool,
}

impl ReplayBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            bytes: VecDeque::new(),
            capacity,
            dropped: ModeScanner::default(),
            truncated: false,
        }
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }

    pub fn push(&mut self, data: &[u8]) {
        // Evict before extending so the allocation never grows past `capacity`.
        let overflow = (self.bytes.len() + data.len()).saturating_sub(self.capacity);
        let from_buffer = overflow.min(self.bytes.len());
        if overflow > 0 {
            self.truncated = true;
            self.evict(from_buffer);
        }
        let (skipped, kept) = data.split_at(overflow - from_buffer);
        self.dropped.scan(skipped);
        self.bytes.extend(kept);
    }

    fn evict(&mut self, count: usize) {
        let (a, b) = self.bytes.as_slices();
        let in_a = count.min(a.len());
        self.dropped.scan(&a[..in_a]);
        self.dropped.scan(&b[..count - in_a]);
        self.bytes.drain(..count);
    }

    pub fn snapshot(&mut self) -> Vec<u8> {
        if self.truncated {
            // Never start inside an escape sequence or a UTF-8 character.
            if let Some(at) = self.bytes.iter().position(|b| matches!(b, b'\n' | 0x1b)) {
                self.evict(at);
            }
        }
        let mut out = Vec::with_capacity(self.bytes.len() + 64);
        self.dropped.write_modes(&mut out);
        let (a, b) = self.bytes.as_slices();
        out.extend_from_slice(a);
        out.extend_from_slice(b);
        out
    }
}

#[derive(Default)]
enum ScanState {
    #[default]
    Ground,
    Escape,
    Csi,
    /// OSC/DCS/APC/PM/SOS text, ended by BEL or the ESC of ST.
    Text,
}

/// Synchronized output: replaying a stray "begin" would freeze rendering.
const SYNCHRONIZED_OUTPUT: u16 = 2026;
const MAX_CSI_PARAMS: usize = 64;

#[derive(Default)]
struct ModeScanner {
    state: ScanState,
    params: Vec<u8>,
    private_modes: BTreeMap<u16, bool>,
    keypad_application: bool,
}

impl ModeScanner {
    fn scan(&mut self, data: &[u8]) {
        for &byte in data {
            match self.state {
                ScanState::Ground => {
                    if byte == 0x1b {
                        self.state = ScanState::Escape;
                    }
                }
                ScanState::Escape => self.escape(byte),
                ScanState::Csi => match byte {
                    0x40..=0x7e => {
                        self.csi(byte);
                        self.state = ScanState::Ground;
                    }
                    0x1b => self.state = ScanState::Escape,
                    _ if self.params.len() < MAX_CSI_PARAMS => self.params.push(byte),
                    _ => {}
                },
                ScanState::Text => match byte {
                    0x07 => self.state = ScanState::Ground,
                    0x1b => self.state = ScanState::Escape,
                    _ => {}
                },
            }
        }
    }

    fn escape(&mut self, byte: u8) {
        self.state = match byte {
            b'[' => {
                self.params.clear();
                ScanState::Csi
            }
            b']' | b'P' | b'_' | b'^' | b'X' => ScanState::Text,
            0x1b => ScanState::Escape,
            _ => {
                match byte {
                    b'c' => {
                        self.private_modes.clear();
                        self.keypad_application = false;
                    }
                    b'=' => self.keypad_application = true,
                    b'>' => self.keypad_application = false,
                    _ => {}
                }
                ScanState::Ground
            }
        };
    }

    fn csi(&mut self, last: u8) {
        if !matches!(last, b'h' | b'l') {
            return;
        }
        let Some(params) = self.params.strip_prefix(b"?") else {
            return;
        };
        for param in params.split(|b| *b == b';') {
            let mode = std::str::from_utf8(param).ok().and_then(|s| s.parse().ok());
            if let Some(mode) = mode.filter(|m| *m != SYNCHRONIZED_OUTPUT) {
                self.private_modes.insert(mode, last == b'h');
            }
        }
    }

    fn write_modes(&self, out: &mut Vec<u8>) {
        for (mode, on) in &self.private_modes {
            let last = if *on { 'h' } else { 'l' };
            out.extend_from_slice(format!("\x1b[?{mode}{last}").as_bytes());
        }
        if self.keypad_application {
            out.extend_from_slice(b"\x1b=");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_history_replays_verbatim() {
        let mut ring = ReplayBuffer::new(64);
        ring.push(b"\x1b[?1049hhello");
        assert!(!ring.truncated());
        assert_eq!(ring.snapshot(), b"\x1b[?1049hhello");
    }

    #[test]
    fn dropped_prefix_keeps_its_final_modes() {
        let mut ring = ReplayBuffer::new(16);
        ring.push(b"\x1b[?1049;2004h\x1b[?25l\x1b[?2026h\x1b=");
        ring.push(b"\x1b[?25h");
        ring.push(&[b'x'; 16]);
        ring.push(b"y\nlast line");
        assert!(ring.truncated());
        assert_eq!(
            ring.snapshot(),
            b"\x1b[?25h\x1b[?1049h\x1b[?2004h\x1b=\nlast line"
        );
    }

    #[test]
    fn eviction_inside_a_sequence_never_leaks_its_tail() {
        let mut ring = ReplayBuffer::new(8);
        ring.push(b"aa\x1b[?2004h\nok");
        let snapshot = ring.snapshot();
        assert_eq!(snapshot, b"\x1b[?2004h\nok");
    }

    #[test]
    fn chunk_larger_than_capacity_keeps_only_the_tail() {
        let mut ring = ReplayBuffer::new(4);
        ring.push(b"old");
        ring.push(b"\x1b[?1h123456\nz");
        assert_eq!(ring.snapshot(), b"\x1b[?1h\nz");
        assert!(ring.bytes.len() <= 4);
    }

    #[test]
    fn text_sequences_and_reset_do_not_set_modes() {
        let mut scanner = ModeScanner::default();
        scanner.scan(b"\x1b]0;[?1000h\x07\x1b[?1000h\x1bc\x1b[4h");
        let mut out = Vec::new();
        scanner.write_modes(&mut out);
        assert!(out.is_empty());
    }
}
