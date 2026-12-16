//! The local pipe between the 626 Labs Agent and the 626 Labs Terminal.
//!
//! `protocol` is pure and cross-platform: length-prefixed JSON frames and the
//! message set. `win` is the Windows transport: a named pipe for the current
//! user only, with a check of the peer's program on both ends. `tail` is the
//! scrubber and the caps for a recipe's result, shared by both programs.

pub mod protocol;
pub mod tail;
pub mod text;
#[cfg(windows)]
pub mod win;

pub use protocol::{
    is_valid_choice, read_frame, write_frame, Backoff, FrameError, Message, RecipeRef,
    MAX_FRAME_BYTES, PROTOCOL_VERSION,
};
pub use tail::{clean_tail, exit_code_ok};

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
