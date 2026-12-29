//! Broadcast mode: the window as a surface that is safe to show on a live
//! stream. Text passes a mask before it is drawn, so a path, an address, an
//! id, a secret or an account name does not reach the screen.
//!
//! - `mask` is the pure function over one piece of text.
//! - `stream` is the filter over a tab's output, chunk by chunk.

pub mod mask;
pub mod stream;
