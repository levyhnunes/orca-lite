//! Wire format: `[u32 BE payload_len][u8 kind][payload]`.
//!
//! A host outlives app updates, so a newer app must keep speaking this version to it.
//! Any incompatible change needs a new `PROTOCOL_VERSION` (which names the socket).

use portable_pty::PtySize;
use serde::{Deserialize, Serialize};
use std::io::{self, ErrorKind, Read, Write};

pub const PROTOCOL_VERSION: u32 = 1;

pub const HEADER_LEN: usize = 5;
const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

// App -> host.
pub const REQUEST: u8 = 0x01;
pub const WRITE: u8 = 0x02;
/// A size; see `encode_size`.
pub const RESIZE: u8 = 0x03;
pub const KILL: u8 = 0x04;

// Host -> app.
pub const REPLY: u8 = 0x81;
/// A size, then the raw output so far.
pub const REPLAY: u8 = 0x82;
pub const DATA: u8 = 0x83;
/// Empty, or a `u32 BE` exit code.
pub const EXIT: u8 = 0x84;
/// Another client took the terminal over; the receiver must not reconnect.
pub const DETACHED: u8 = 0x85;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Request {
    Spawn(SpawnRequest),
    Attach {
        id: String,
    },
    List,
    Kill {
        id: String,
    },
    /// Followed by one `WRITE` frame, typed in only if a program other than the shell is in
    /// the foreground: only the host can ask the terminal who is.
    WriteToAgent {
        id: String,
    },
}

/// A fully resolved launch: the host adds nothing, so launch policy stays in the app.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnRequest {
    pub id: String,
    pub tab_id: String,
    pub workspace_path: String,
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<String>,
    pub cols: u16,
    pub rows: u16,
    pub pixel_width: u16,
    pub pixel_height: u16,
}

impl SpawnRequest {
    pub fn size(&self) -> PtySize {
        PtySize {
            cols: self.cols,
            rows: self.rows,
            pixel_width: self.pixel_width,
            pixel_height: self.pixel_height,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<SessionInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: String,
    pub tab_id: String,
    pub workspace_path: String,
    pub pid: Option<u32>,
    /// A window is showing it right now.
    #[serde(default)]
    pub attached: bool,
}

pub fn header(kind: u8, payload_len: usize) -> [u8; HEADER_LEN] {
    let len = (payload_len as u32).to_be_bytes();
    [len[0], len[1], len[2], len[3], kind]
}

pub fn write_frame(w: &mut impl Write, kind: u8, parts: &[&[u8]]) -> io::Result<()> {
    let len = parts.iter().map(|p| p.len()).sum();
    if len > MAX_FRAME_BYTES {
        return Err(io::Error::new(ErrorKind::InvalidInput, "frame too large"));
    }
    let mut frame = Vec::with_capacity(HEADER_LEN + len);
    frame.extend_from_slice(&header(kind, len));
    for part in parts {
        frame.extend_from_slice(part);
    }
    w.write_all(&frame)
}

pub fn write_json<T: Serialize>(w: &mut impl Write, kind: u8, value: &T) -> io::Result<()> {
    write_frame(w, kind, &[&serde_json::to_vec(value)?])
}

/// Reads one frame into `buf` and returns its kind; `None` is a clean end of stream.
pub fn read_frame(r: &mut impl Read, buf: &mut Vec<u8>) -> io::Result<Option<u8>> {
    let mut head = [0u8; HEADER_LEN];
    loop {
        match r.read(&mut head[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    r.read_exact(&mut head[1..])?;
    let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(io::Error::new(ErrorKind::InvalidData, "frame too large"));
    }
    buf.resize(len, 0);
    r.read_exact(buf)?;
    Ok(Some(head[4]))
}

pub const SIZE_LEN: usize = 8;

/// `[u16 BE cols][u16 BE rows][u16 BE pixel width][u16 BE pixel height]`
pub fn encode_size(size: PtySize) -> [u8; SIZE_LEN] {
    let mut out = [0; SIZE_LEN];
    let fields = [size.cols, size.rows, size.pixel_width, size.pixel_height];
    for (bytes, field) in out.as_chunks_mut::<2>().0.iter_mut().zip(fields) {
        *bytes = field.to_be_bytes();
    }
    out
}

pub fn decode_size(payload: &[u8]) -> Option<PtySize> {
    let bytes = payload.get(..SIZE_LEN)?;
    let field = |i: usize| u16::from_be_bytes([bytes[i], bytes[i + 1]]);
    Some(PtySize {
        cols: field(0),
        rows: field(2),
        pixel_width: field(4),
        pixel_height: field(6),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_and_report_clean_eof() {
        let mut wire = Vec::new();
        write_frame(&mut wire, DATA, &[b"ab", b"c"]).unwrap();
        write_frame(&mut wire, KILL, &[]).unwrap();

        let (mut r, mut buf) = (wire.as_slice(), Vec::new());
        assert_eq!(read_frame(&mut r, &mut buf).unwrap(), Some(DATA));
        assert_eq!(buf, b"abc");
        assert_eq!(read_frame(&mut r, &mut buf).unwrap(), Some(KILL));
        assert!(buf.is_empty());
        assert_eq!(read_frame(&mut r, &mut buf).unwrap(), None);
    }

    #[test]
    fn truncated_and_oversized_frames_are_errors() {
        let mut buf = Vec::new();
        assert!(read_frame(&mut [0u8, 0, 0, 9, DATA, 1].as_slice(), &mut buf).is_err());
        assert!(read_frame(&mut [0xffu8, 0, 0, 0, DATA].as_slice(), &mut buf).is_err());
    }
}
