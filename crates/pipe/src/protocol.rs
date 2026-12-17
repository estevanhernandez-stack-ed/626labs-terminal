//! Frames and messages. A frame is a 4-byte little-endian length, then that
//! many bytes of UTF-8 JSON. The limit is 1 MiB.

use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::time::Duration;

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_FRAME_BYTES: usize = 1_048_576;

/// The recipe a proposal came from, by name and title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeRef {
    pub name: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Message {
    Hello {
        version: u32,
    },
    Welcome {
        version: u32,
    },
    /// Agent to Terminal.
    OpenTab {
        folder: String,
    },
    /// Agent to Terminal.
    Propose {
        id: String,
        sender_name: String,
        sender_kind: String,
        folder: String,
        command: String,
        #[serde(default)]
        recipe: Option<RecipeRef>,
        choices: Vec<String>,
        expires_at_ms: u64,
        /// The exit code and the last lines go back to the Lab after the
        /// run. Only for a recipe that opts in.
        #[serde(default)]
        return_result: bool,
    },
    /// Agent to Terminal.
    RunApproved {
        id: String,
        folder: String,
        command: String,
        label: String,
        /// As on the Propose. For a timed run this is the only word on it.
        #[serde(default)]
        return_result: bool,
    },
    /// Agent to Terminal: a paired phone answered this proposal, and the
    /// Agent checked the answer. `choice` is `once` or `deny`. A Terminal
    /// from before this message drops it and runs nothing.
    PhoneDecision {
        id: String,
        choice: String,
    },
    /// Agent to Terminal.
    Withdraw {
        id: String,
    },
    /// Terminal to Agent.
    Decision {
        id: String,
        choice: String,
    },
    /// Terminal to Agent: the approved command ended. Only for a recipe that
    /// opts in, at most once. `tail` went through [`crate::tail::clean_tail`].
    RunFinished {
        id: String,
        exit_code: i64,
        tail: String,
    },
}

/// The five choices a Decision may carry.
pub const CHOICES: [&str; 5] = ["once", "1d", "7d", "30d", "deny"];

pub fn is_valid_choice(choice: &str) -> bool {
    CHOICES.contains(&choice)
}

#[derive(Debug)]
pub enum FrameError {
    /// The length is above the limit (or the message would be).
    Oversize(usize),
    /// The stream ended inside a frame.
    Truncated,
    /// The stream ended between frames.
    Closed,
    /// The bytes were not a known message. No text from the bytes is kept.
    BadJson,
    Io(std::io::Error),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Oversize(n) => write!(f, "frame of {n} bytes is over the limit"),
            Self::Truncated => write!(f, "frame cut short"),
            Self::Closed => write!(f, "stream closed"),
            Self::BadJson => write!(f, "frame is not a known message"),
            Self::Io(e) => write!(f, "io: {e}"),
        }
    }
}

impl std::error::Error for FrameError {}

/// Encodes one message as a whole frame (length and body in one buffer, so a
/// single `write_all` never interleaves with another writer's frame).
pub fn encode(msg: &Message) -> Result<Vec<u8>, FrameError> {
    let body = serde_json::to_vec(msg).map_err(|_| FrameError::BadJson)?;
    if body.len() > MAX_FRAME_BYTES {
        return Err(FrameError::Oversize(body.len()));
    }
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

pub fn write_frame<W: Write>(w: &mut W, msg: &Message) -> Result<(), FrameError> {
    let frame = encode(msg)?;
    w.write_all(&frame).map_err(FrameError::Io)?;
    w.flush().map_err(FrameError::Io)
}

/// Reads until `buf` is full. Returns how many bytes arrived.
fn fill<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<usize, FrameError> {
    let mut got = 0;
    while got < buf.len() {
        match r.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(FrameError::Io(e)),
        }
    }
    Ok(got)
}

pub fn read_frame<R: Read>(r: &mut R) -> Result<Message, FrameError> {
    let mut head = [0u8; 4];
    match fill(r, &mut head)? {
        0 => return Err(FrameError::Closed),
        4 => {}
        _ => return Err(FrameError::Truncated),
    }
    let len = u32::from_le_bytes(head) as usize;
    // The limit is checked before any allocation.
    if len > MAX_FRAME_BYTES {
        return Err(FrameError::Oversize(len));
    }
    let mut body = vec![0u8; len];
    if fill(r, &mut body)? < len {
        return Err(FrameError::Truncated);
    }
    serde_json::from_slice(&body).map_err(|_| FrameError::BadJson)
}

/// Reconnect delays: 1 s, doubling to 30 s. `reset` after a good connection.
#[derive(Debug, Clone)]
pub struct Backoff {
    next: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

impl Backoff {
    const START: Duration = Duration::from_secs(1);
    const CAP: Duration = Duration::from_secs(30);

    pub fn new() -> Self {
        Self { next: Self::START }
    }

    pub fn next_delay(&mut self) -> Duration {
        let now = self.next;
        self.next = (self.next * 2).min(Self::CAP);
        now
    }

    pub fn reset(&mut self) {
        self.next = Self::START;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;

    fn all() -> Vec<Message> {
        vec![
            Message::Hello { version: 1 },
            Message::Welcome { version: 1 },
            Message::OpenTab {
                folder: r"C:\Users\x\repo".into(),
            },
            Message::Propose {
                id: "p1".into(),
                sender_name: "Lab".into(),
                sender_kind: "oauth".into(),
                folder: r"C:\repo".into(),
                command: "npm test".into(),
                recipe: Some(RecipeRef {
                    name: "test".into(),
                    title: "Run tests".into(),
                }),
                choices: vec!["once".into(), "deny".into()],
                expires_at_ms: 1_700_000_000_000,
                return_result: true,
            },
            Message::Propose {
                id: "p2".into(),
                sender_name: "a".into(),
                sender_kind: "agent".into(),
                folder: "f".into(),
                command: "c".into(),
                recipe: None,
                choices: vec![],
                expires_at_ms: 0,
                return_result: false,
            },
            Message::RunApproved {
                id: "p1".into(),
                folder: "f".into(),
                command: "c".into(),
                label: "Run tests".into(),
                return_result: true,
            },
            Message::Withdraw { id: "p1".into() },
            Message::Decision {
                id: "p1".into(),
                choice: "7d".into(),
            },
            Message::RunFinished {
                id: "p1".into(),
                exit_code: -1,
                tail: "line 1\nline 2".into(),
            },
        ]
    }

    #[test]
    fn every_variant_round_trips() {
        for m in all() {
            let bytes = encode(&m).unwrap();
            let back = read_frame(&mut Cursor::new(bytes)).unwrap();
            assert_eq!(back, m);
        }
    }

    #[test]
    fn frame_is_little_endian_length_then_json() {
        let bytes = encode(&Message::Hello { version: 1 }).unwrap();
        let body = br#"{"type":"hello","version":1}"#;
        assert_eq!(&bytes[..4], &(body.len() as u32).to_le_bytes());
        assert_eq!(&bytes[4..], body);
    }

    #[test]
    fn propose_json_shape_is_exact() {
        let m = &all()[3];
        let v: serde_json::Value = serde_json::to_value(m).unwrap();
        assert_eq!(
            v,
            json!({
                "type": "propose",
                "id": "p1",
                "senderName": "Lab",
                "senderKind": "oauth",
                "folder": "C:\\repo",
                "command": "npm test",
                "recipe": {"name": "test", "title": "Run tests"},
                "choices": ["once", "deny"],
                "expiresAtMs": 1_700_000_000_000u64,
                "returnResult": true
            })
        );
        let none: serde_json::Value = serde_json::to_value(&all()[4]).unwrap();
        assert_eq!(none["recipe"], serde_json::Value::Null);
    }

    #[test]
    fn decision_json_shape_is_exact() {
        let v = serde_json::to_value(&Message::Decision {
            id: "p1".into(),
            choice: "once".into(),
        })
        .unwrap();
        assert_eq!(v, json!({"type": "decision", "id": "p1", "choice": "once"}));
        let m = Message::RunApproved {
            id: "i".into(),
            folder: "f".into(),
            command: "c".into(),
            label: "l".into(),
            return_result: false,
        };
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            json!({"type":"runApproved","id":"i","folder":"f","command":"c","label":"l","returnResult":false})
        );
        assert_eq!(
            serde_json::to_value(Message::OpenTab { folder: "f".into() }).unwrap(),
            json!({"type":"openTab","folder":"f"})
        );
        assert_eq!(
            serde_json::to_value(Message::RunFinished {
                id: "i".into(),
                exit_code: 3,
                tail: "a\nb".into()
            })
            .unwrap(),
            json!({"type":"runFinished","id":"i","exitCode":3,"tail":"a\nb"})
        );
    }

    #[test]
    fn return_result_is_off_when_absent() {
        // What a version without the field sends.
        for body in [
            br#"{"type":"propose","id":"i","senderName":"n","senderKind":"k","folder":"f","command":"c","recipe":null,"choices":[],"expiresAtMs":5}"#.as_slice(),
            br#"{"type":"runApproved","id":"i","folder":"f","command":"c","label":"l"}"#,
        ] {
            match read_frame(&mut Cursor::new(raw(body))).unwrap() {
                Message::Propose { return_result, .. }
                | Message::RunApproved { return_result, .. } => assert!(!return_result),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn propose_without_recipe_field_reads_as_none() {
        let body = br#"{"type":"propose","id":"i","senderName":"n","senderKind":"k","folder":"f","command":"c","choices":[],"expiresAtMs":5}"#;
        let mut buf = (body.len() as u32).to_le_bytes().to_vec();
        buf.extend_from_slice(body);
        match read_frame(&mut Cursor::new(buf)).unwrap() {
            Message::Propose { recipe, .. } => assert!(recipe.is_none()),
            other => panic!("{other:?}"),
        }
    }

    fn raw(body: &[u8]) -> Vec<u8> {
        let mut buf = (body.len() as u32).to_le_bytes().to_vec();
        buf.extend_from_slice(body);
        buf
    }

    #[test]
    fn oversize_is_refused_both_ways() {
        let huge = Message::Withdraw {
            id: "x".repeat(MAX_FRAME_BYTES),
        };
        assert!(matches!(encode(&huge), Err(FrameError::Oversize(_))));
        let mut head = ((MAX_FRAME_BYTES + 1) as u32).to_le_bytes().to_vec();
        head.extend_from_slice(b"{}");
        assert!(matches!(
            read_frame(&mut Cursor::new(head)),
            Err(FrameError::Oversize(n)) if n == MAX_FRAME_BYTES + 1
        ));
        // A length of u32::MAX must not allocate.
        let big = u32::MAX.to_le_bytes().to_vec();
        assert!(matches!(
            read_frame(&mut Cursor::new(big)),
            Err(FrameError::Oversize(_))
        ));
    }

    #[test]
    fn a_frame_at_the_limit_is_read() {
        // A Withdraw whose id fills the frame to exactly the limit.
        let overhead = serde_json::to_vec(&Message::Withdraw { id: String::new() })
            .unwrap()
            .len();
        let m = Message::Withdraw {
            id: "x".repeat(MAX_FRAME_BYTES - overhead),
        };
        let bytes = encode(&m).unwrap();
        assert_eq!(bytes.len(), 4 + MAX_FRAME_BYTES);
        assert_eq!(read_frame(&mut Cursor::new(bytes)).unwrap(), m);
    }

    #[test]
    fn truncated_and_closed() {
        assert!(matches!(
            read_frame(&mut Cursor::new(Vec::new())),
            Err(FrameError::Closed)
        ));
        assert!(matches!(
            read_frame(&mut Cursor::new(vec![5u8, 0])),
            Err(FrameError::Truncated)
        ));
        let mut cut = raw(br#"{"type":"hello","version":1}"#);
        cut.truncate(cut.len() - 3);
        assert!(matches!(
            read_frame(&mut Cursor::new(cut)),
            Err(FrameError::Truncated)
        ));
    }

    #[test]
    fn bad_json_and_unknown_type_are_refused() {
        for body in [
            &b"not json"[..],
            b"",
            b"{}",
            br#"{"type":"explode"}"#,
            br#"{"type":"hello"}"#,
            br#"{"type":"hello","version":"1"}"#,
            &[0xff, 0xfe, 0x00],
        ] {
            assert!(
                matches!(
                    read_frame(&mut Cursor::new(raw(body))),
                    Err(FrameError::BadJson)
                ),
                "{body:?}"
            );
        }
    }

    #[test]
    fn two_frames_read_in_order() {
        let mut buf = encode(&Message::Hello { version: 1 }).unwrap();
        buf.extend(encode(&Message::Withdraw { id: "a".into() }).unwrap());
        let mut c = Cursor::new(buf);
        assert_eq!(read_frame(&mut c).unwrap(), Message::Hello { version: 1 });
        assert_eq!(
            read_frame(&mut c).unwrap(),
            Message::Withdraw { id: "a".into() }
        );
        assert!(matches!(read_frame(&mut c), Err(FrameError::Closed)));
    }

    #[test]
    fn choices_are_checked() {
        for c in ["once", "1d", "7d", "30d", "deny"] {
            assert!(is_valid_choice(c));
        }
        for c in ["", "Once", "forever", "1 d", "deny "] {
            assert!(!is_valid_choice(c));
        }
    }

    #[test]
    fn backoff_doubles_to_30_and_resets() {
        let mut b = Backoff::new();
        let secs: Vec<u64> = (0..8).map(|_| b.next_delay().as_secs()).collect();
        assert_eq!(secs, [1, 2, 4, 8, 16, 30, 30, 30]);
        b.reset();
        assert_eq!(b.next_delay().as_secs(), 1);
    }
}
