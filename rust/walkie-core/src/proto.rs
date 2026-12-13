// SPDX-License-Identifier: MIT
//! Wire format for the single-port (TCP 7788) walkie-talkie protocol.
//!
//! Every frame is `[type: u8][len: u32 LE][payload: len bytes]`, so one TCP
//! connection carries control and audio without any framing ambiguity.

use std::io::{self, Read, Write};

pub const PORT: u16 = 7788;
/// Hard cap on a single frame payload (audio frames are 164+5 bytes).
pub const MAX_PAYLOAD: usize = 4096;

pub const T_HELLO: u8 = 1;
pub const T_RING: u8 = 2;
pub const T_ACCEPT: u8 = 3;
pub const T_REJECT: u8 = 4;
pub const T_HANGUP: u8 = 5;
pub const T_AUDIO: u8 = 6;
pub const T_PING: u8 = 7;
pub const T_PONG: u8 = 8;

/// Longest name we put on the wire.
pub const MAX_NAME: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    /// `name` is the sender's display name (server: "SERVER", client: its IP).
    Hello { name: String },
    /// Call request (either direction).
    Ring,
    /// The callee picked up.
    Accept,
    /// Call refused, with a short reason the far side can show.
    Reject { reason: String },
    /// Call ended by this side.
    Hangup,
    /// One 20 ms ADPCM block.
    Audio { seq: u32, data: Vec<u8> },
    Ping,
    Pong,
}

impl Frame {
    pub fn kind(&self) -> u8 {
        match self {
            Frame::Hello { .. } => T_HELLO,
            Frame::Ring => T_RING,
            Frame::Accept => T_ACCEPT,
            Frame::Reject { .. } => T_REJECT,
            Frame::Hangup => T_HANGUP,
            Frame::Audio { .. } => T_AUDIO,
            Frame::Ping => T_PING,
            Frame::Pong => T_PONG,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let payload: Vec<u8> = match self {
            Frame::Hello { name } => {
                let mut n: String = name.chars().take(MAX_NAME).collect();
                if n.is_empty() {
                    n.push('?');
                }
                n.into_bytes()
            }
            Frame::Ring | Frame::Accept | Frame::Hangup | Frame::Ping | Frame::Pong => Vec::new(),
            Frame::Reject { reason } => {
                reason.chars().take(MAX_NAME).collect::<String>().into_bytes()
            }
            Frame::Audio { seq, data } => {
                let mut v = Vec::with_capacity(4 + data.len());
                v.extend_from_slice(&seq.to_le_bytes());
                v.extend_from_slice(data);
                v
            }
        };
        let mut out = Vec::with_capacity(5 + payload.len());
        out.push(self.kind());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&payload);
        out
    }

    pub fn decode(kind: u8, payload: &[u8]) -> io::Result<Frame> {
        let text = || String::from_utf8_lossy(payload).to_string();
        Ok(match kind {
            T_HELLO => Frame::Hello { name: text() },
            T_RING => Frame::Ring,
            T_ACCEPT => Frame::Accept,
            T_REJECT => Frame::Reject { reason: text() },
            T_HANGUP => Frame::Hangup,
            T_AUDIO => {
                if payload.len() < 4 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "short audio frame",
                    ));
                }
                let seq = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
                Frame::Audio {
                    seq,
                    data: payload[4..].to_vec(),
                }
            }
            T_PING => Frame::Ping,
            T_PONG => Frame::Pong,
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unknown frame type {other}"),
                ))
            }
        })
    }
}

pub fn write_frame<W: Write>(w: &mut W, frame: &Frame) -> io::Result<()> {
    let bytes = frame.encode();
    w.write_all(&bytes)?;
    w.flush()
}

/// Read one frame.  Returns `UnexpectedEof` when the peer closed the socket.
pub fn read_frame<R: Read>(r: &mut R) -> io::Result<Frame> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head)?;
    let kind = head[0];
    let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX_PAYLOAD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    let mut payload = vec![0u8; len];
    if len > 0 {
        r.read_exact(&mut payload)?;
    }
    Frame::decode(kind, &payload)
}

/// Human label used in status lines.
pub fn kind_name(kind: u8) -> &'static str {
    match kind {
        T_HELLO => "HELLO",
        T_RING => "RING",
        T_ACCEPT => "ACCEPT",
        T_REJECT => "REJECT",
        T_HANGUP => "HANGUP",
        T_AUDIO => "AUDIO",
        T_PING => "PING",
        T_PONG => "PONG",
        _ => "?",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(f: Frame) {
        let bytes = f.encode();
        let mut cursor = std::io::Cursor::new(bytes.clone());
        let back = read_frame(&mut cursor).unwrap();
        assert_eq!(f, back);
        assert_eq!(bytes[0], f.kind());
    }

    #[test]
    fn all_frames_serialize() {
        roundtrip(Frame::Hello {
            name: "SERVER".into(),
        });
        roundtrip(Frame::Ring);
        roundtrip(Frame::Accept);
        roundtrip(Frame::Reject {
            reason: "BUSY".into(),
        });
        roundtrip(Frame::Hangup);
        roundtrip(Frame::Audio {
            seq: 42,
            data: vec![1, 2, 3, 4],
        });
        roundtrip(Frame::Ping);
        roundtrip(Frame::Pong);
    }

    #[test]
    fn audio_frame_is_165_bytes_on_the_wire() {
        let f = Frame::Audio {
            seq: 7,
            data: vec![0u8; 164],
        };
        assert_eq!(f.encode().len(), 5 + 4 + 164);
    }

    #[test]
    fn hello_name_is_capped() {
        let long = "X".repeat(200);
        let bytes = Frame::Hello { name: long }.encode();
        assert_eq!(bytes.len(), 5 + MAX_NAME);
    }

    #[test]
    fn oversized_frame_rejected() {
        let mut bad = vec![T_AUDIO, 0, 0, 0, 0];
        bad[1..5].copy_from_slice(&((MAX_PAYLOAD + 1) as u32).to_le_bytes());
        let err = read_frame(&mut std::io::Cursor::new(bad)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn truncated_frame_errors() {
        let mut bytes = Frame::Audio {
            seq: 1,
            data: vec![9u8; 164],
        }
        .encode();
        bytes.truncate(100);
        let err = read_frame(&mut std::io::Cursor::new(bytes)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn stream_of_frames_stays_in_sync() {
        let mut buf = Vec::new();
        write_frame(&mut buf, &Frame::Ping).unwrap();
        write_frame(&mut buf, &Frame::Accept).unwrap();
        write_frame(
            &mut buf,
            &Frame::Audio {
                seq: 3,
                data: vec![7u8; 164],
            },
        )
        .unwrap();
        let mut cur = std::io::Cursor::new(buf);
        assert_eq!(read_frame(&mut cur).unwrap(), Frame::Ping);
        assert_eq!(read_frame(&mut cur).unwrap(), Frame::Accept);
        match read_frame(&mut cur).unwrap() {
            Frame::Audio { seq, data } => {
                assert_eq!(seq, 3);
                assert_eq!(data.len(), 164);
            }
            other => panic!("{other:?}"),
        }
    }
}
