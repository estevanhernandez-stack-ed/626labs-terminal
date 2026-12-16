//! The Terminal's link to the local Agent over the user-only pipe.
//!
//! One background thread connects, forwards every message to the window as
//! the `agent-message` event, and reconnects with backoff (1 s doubling to
//! 30 s) when the pipe drops or the Agent is not running. It is never fatal
//! and never touches the Lab or any network address.

use pipe::Backoff;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter};

/// Whether the pipe is up now. The window asks once at load and then follows
/// the `agent-link` event.
#[derive(Clone, Default)]
pub struct LinkState(pub Arc<AtomicBool>);

#[derive(Clone, Serialize)]
struct LinkEvent {
    connected: bool,
}

fn set(app: &AppHandle, state: &LinkState, connected: bool) {
    state.0.store(connected, Ordering::SeqCst);
    let _ = app.emit("agent-link", LinkEvent { connected });
}

#[cfg(windows)]
pub fn start(app: AppHandle, state: LinkState) {
    std::thread::spawn(move || run(app, state));
}

#[cfg(not(windows))]
pub fn start(_app: AppHandle, _state: LinkState) {}

#[cfg(windows)]
fn run(app: AppHandle, state: LinkState) {
    use pipe::win::{connect_client, pipe_name, sibling_exe};
    use pipe::{read_frame, FrameError};

    let mut backoff = Backoff::new();
    loop {
        if let (Ok(name), Ok(agent)) = (pipe_name(), sibling_exe("agent.exe")) {
            if let Ok(stream) = connect_client(&name, &agent) {
                backoff.reset();
                set(&app, &state, true);
                loop {
                    match read_frame(&mut &*stream) {
                        Ok(msg) => {
                            let _ = app.emit("agent-message", msg);
                        }
                        Err(FrameError::BadJson) => {}
                        Err(_) => break,
                    }
                }
                set(&app, &state, false);
            }
        }
        std::thread::sleep(backoff.next_delay());
    }
}
