//! Side-channel scanner for the OSC sequences Orca Lite uses as agent signals.
//!
//! `vte` drops OSC 9 and OSC 777 as "unhandled", so they are picked out of the raw
//! PTY stream before it reaches the terminal parser.

const MAX_PAYLOAD: usize = 4096;

#[derive(Debug, PartialEq, Eq)]
pub enum Osc {
    Osc9(String),
    Osc777(String),
}

#[derive(Default)]
enum State {
    #[default]
    Ground,
    Escape,
    Payload,
    PayloadEscape,
}

#[derive(Default)]
pub struct OscScanner {
    state: State,
    payload: Vec<u8>,
}

impl OscScanner {
    pub fn scan(&mut self, bytes: &[u8], mut emit: impl FnMut(Osc)) {
        let mut i = 0;
        while i < bytes.len() {
            let byte = bytes[i];
            match self.state {
                State::Ground => {
                    // Fast path: plain output has no ESC, so skip straight to the next one.
                    match bytes[i..].iter().position(|b| *b == 0x1b) {
                        Some(offset) => {
                            i += offset;
                            self.state = State::Escape;
                        }
                        None => return,
                    }
                }
                State::Escape => match byte {
                    b']' => {
                        self.payload.clear();
                        self.state = State::Payload;
                    }
                    0x1b => {}
                    _ => self.state = State::Ground,
                },
                State::Payload => match byte {
                    0x07 => self.finish(&mut emit),
                    0x1b => self.state = State::PayloadEscape,
                    0x18 | 0x1a => self.state = State::Ground,
                    _ if self.payload.len() < MAX_PAYLOAD => self.payload.push(byte),
                    _ => {}
                },
                State::PayloadEscape => {
                    self.finish(&mut emit);
                    // `ESC \` terminates; any other byte already belongs to a new escape.
                    if byte != b'\\' {
                        self.state = State::Escape;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }

    fn finish(&mut self, emit: &mut impl FnMut(Osc)) {
        self.state = State::Ground;
        let text = |raw: &[u8]| String::from_utf8_lossy(raw).into_owned();
        if let Some(rest) = self.payload.strip_prefix(b"9;") {
            emit(Osc::Osc9(text(rest)));
        } else if let Some(rest) = self.payload.strip_prefix(b"777;") {
            emit(Osc::Osc777(text(rest)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(chunks: &[&[u8]]) -> Vec<Osc> {
        let mut scanner = OscScanner::default();
        let mut out = Vec::new();
        for chunk in chunks {
            scanner.scan(chunk, |osc| out.push(osc));
        }
        out
    }

    #[test]
    fn reads_both_terminators_and_ignores_other_oscs() {
        assert_eq!(
            scan(&[b"a\x1b]0;title\x07b\x1b]9;4;3\x07c\x1b]777;notify;T;B\x1b\\d"]),
            vec![Osc::Osc9("4;3".into()), Osc::Osc777("notify;T;B".into())]
        );
    }

    #[test]
    fn survives_chunk_boundaries_anywhere() {
        let raw = b"x\x1b]9;done\x1b\\y";
        for split in 0..raw.len() {
            assert_eq!(
                scan(&[&raw[..split], &raw[split..]]),
                vec![Osc::Osc9("done".into())],
                "split at {split}"
            );
        }
    }

    #[test]
    fn csi_is_not_mistaken_for_osc() {
        assert!(scan(&[b"\x1b[31mred\x1b[0m ]9;nope\x07"]).is_empty());
    }
}
