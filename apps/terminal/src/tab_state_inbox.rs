//! The reader of the tab states: the drops of `tab_state.rs` become
//! `tab-state` events for the window of each drop's tab.
//!
//! It reads on air and off air: a drop holds one fixed word and no text of
//! the session. Each file is deleted before its bytes are parsed. Nothing in
//! it is trusted: the shape is checked again, and the token must be its
//! tab's. The event holds the tab and the word, and no token.

use crate::broadcast::stage_dir;
use crate::pty::Sessions;
use crate::tab_state::{Drop, State, INBOX};
use serde::Serialize;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};
use tauri::Manager;

/// How often the folder is looked at.
const EVERY: Duration = Duration::from_millis(250);
/// The event that the window of a tab gets.
pub const EVENT: &str = "tab-state";

/// What one tab's session says, for its window. It has no token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Told {
    pub tab: u32,
    pub state: State,
}

/// What one pass gives: the words in the order of the hooks' times, and
/// whether a file or the folder could not be handled.
#[derive(Debug, Default)]
pub struct Pass {
    pub told: Vec<Told>,
    pub failed: bool,
}

/// The word of one drop file's bytes, or none: not a drop, another version,
/// or a token that is not its tab's.
fn told_of(bytes: &[u8], check: &impl Fn(u32, &str) -> bool) -> Option<Told> {
    let drop: Drop = serde_json::from_slice(bytes).ok()?;
    (drop.v == 1 && check(drop.tab, &drop.token)).then_some(Told {
        tab: drop.tab,
        state: drop.state,
    })
}

/// One pass over the folder. `check` says whether a token is its tab's. The
/// file rules are the Stage inbox's own (`stage_inbox.rs`).
pub fn pass(inbox: &Path, now: SystemTime, check: impl Fn(u32, &str) -> bool) -> Pass {
    let mut done = Pass::default();
    let Ok(files) = crate::stage_inbox::waiting(inbox, now) else {
        done.failed = true;
        return done;
    };
    for path in files {
        let Ok(bytes) = crate::stage_inbox::take(&path) else {
            done.failed = true;
            continue;
        };
        if let Some(told) = bytes.as_deref().and_then(|b| told_of(b, &check)) {
            done.told.push(told);
        }
    }
    done
}

/// The folder, when it is there. Nothing is made, and no link is followed.
fn folder(profile: Option<&Path>) -> Option<PathBuf> {
    profile.and_then(|p| stage_dir::find(p, &INBOX))
}

/// One log line for the run: no path and nothing of a drop.
fn say() {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::SeqCst) {
        eprintln!("tab state: a part of the folder could not be handled");
    }
}

/// At app start: deletes what is left in the folder and reads none of it,
/// then looks at the folder every [`EVERY`] on a thread that ends with the
/// app.
pub fn start(app: tauri::AppHandle) {
    let profile = crate::profile_folder();
    if let Some(inbox) = folder(profile.as_deref()) {
        crate::stage_inbox::empty(&inbox);
    }
    std::thread::spawn(move || loop {
        std::thread::sleep(EVERY);
        let Some(inbox) = folder(profile.as_deref()) else {
            continue;
        };
        let done = catch_unwind(AssertUnwindSafe(|| {
            pass(&inbox, SystemTime::now(), |tab, token| {
                app.state::<Sessions>().stage.tokens.check(tab, token)
            })
        }))
        .unwrap_or_else(|_| Pass {
            failed: true,
            ..Pass::default()
        });
        if done.failed {
            say();
        }
        // Each word goes to the window of its tab, and to no other.
        for told in &done.told {
            crate::windows::emit_tab(&app, told.tab, EVENT, told);
        }
    });
}

#[cfg(test)]
mod tests;
