//! The local pipe between the 626 Labs Agent and Terminal 626.
//!
//! `protocol` is pure and cross-platform: length-prefixed JSON frames and the
//! message set. `win` is the Windows transport: a named pipe for the current
//! user only, with a check of the peer's program on both ends. `unix` is the
//! same over a Unix domain socket. `xpc` is the transport of a signed macOS
//! build: each end holds the other to a code-signing requirement. `transport`
//! is the one of this platform, and the two programs call that name. `tail` is the scrubber and the caps
//! for a recipe's result, shared by both programs.

pub mod protocol;
pub mod tail;
pub mod text;
#[cfg(unix)]
pub mod unix;
#[cfg(windows)]
pub mod win;
#[cfg(target_os = "macos")]
pub mod xpc;

#[cfg(unix)]
pub use unix as transport;
#[cfg(windows)]
pub use win as transport;

pub use protocol::{
    is_valid_choice, read_frame, write_frame, Backoff, FrameError, Message, RecipeRef,
    MAX_FRAME_BYTES, PROTOCOL_VERSION,
};
pub use tail::{clean_tail, exit_code_ok};

/// How long each side waits for the other's hello or welcome.
pub const HELLO_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// The most clients at once.
pub const MAX_CLIENTS: usize = 4;

/// Why a pipe call failed. No message carries a path or a payload.
#[derive(Debug)]
pub enum PipeError {
    Io(std::io::Error),
    Frame(FrameError),
    /// The peer was refused, with a fixed word: `peer`, `handshake` or `version`.
    Refused(&'static str),
}

impl From<std::io::Error> for PipeError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<FrameError> for PipeError {
    fn from(e: FrameError) -> Self {
        Self::Frame(e)
    }
}

impl std::fmt::Display for PipeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "pipe io: {e}"),
            Self::Frame(e) => write!(f, "pipe frame: {e}"),
            Self::Refused(w) => write!(f, "pipe peer refused: {w}"),
        }
    }
}

impl std::error::Error for PipeError {}

#[cfg(test)]
mod pin_tests {
    use super::*;

    /// `win.rs` keeps its own copy of the two numbers. It must be the same.
    #[test]
    fn the_windows_transport_has_the_same_wait_and_client_limit() {
        let win = include_str!("win.rs");
        let wait = HELLO_WAIT.as_secs();
        assert!(win.contains(&format!(
            "const HELLO_WAIT: Duration = Duration::from_secs({wait});"
        )));
        assert!(win.contains(&format!("const MAX_INSTANCES: u32 = {MAX_CLIENTS};")));
    }
}
