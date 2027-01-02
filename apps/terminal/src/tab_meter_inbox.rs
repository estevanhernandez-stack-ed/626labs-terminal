//! The reader of the tab numbers: the drops of `tab_meter.rs` become
//! `tab-meter` events for the window of each drop's tab.
//!
//! It reads on air and off air: a drop holds numbers and a checked model
//! name, and no text of the session. On air the event holds no cost: a sum
//! of money is not for a stream. Each file is deleted before its bytes are
//! parsed. Nothing in it is trusted: the ranges are checked again, and the
//! token must be its tab's. The event holds no token.

use crate::broadcast::stage_dir;
use crate::broadcast::Broadcast;
use crate::pty::Sessions;
use crate::tab_meter::{Drop, Meter, INBOX};
use serde::Serialize;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};
use tauri::Manager;

/// How often the folder is looked at.
const EVERY: Duration = Duration::from_millis(250);
/// The event that the window of a tab gets.
pub const EVENT: &str = "tab-meter";

/// The numbers of one tab's session, for its window. It has no token. With
/// no value the session ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Shown {
    pub tab: u32,
    pub percent: Option<u8>,
    pub cents: Option<u32>,
    pub model: Option<String>,
}

impl Shown {
    fn of(tab: u32, meter: Meter) -> Self {
        Self {
            tab,
            percent: meter.percent,
            cents: meter.cents,
            model: meter.model,
        }
    }

    /// What goes to the window: on air, without the cost.
    pub fn for_mode(mut self, on_air: bool) -> Self {
        if on_air {
            self.cents = None;
        }
        self
    }
}

/// What one pass gives: the numbers in the order of their times, and
/// whether a file or the folder could not be handled.
#[derive(Debug, Default)]
pub struct Pass {
    pub shown: Vec<Shown>,
    pub failed: bool,
}

/// The numbers of one drop file's bytes, or none: not a drop, another
/// version, a value out of its range, or a token that is not its tab's.
fn shown_of(bytes: &[u8], check: &impl Fn(u32, &str) -> bool) -> Option<Shown> {
    let drop: Drop = serde_json::from_slice(bytes).ok()?;
    let meter = drop.meter()?;
    check(drop.tab, &drop.token).then(|| Shown::of(drop.tab, meter))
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
        if let Some(shown) = bytes.as_deref().and_then(|b| shown_of(b, &check)) {
            done.shown.push(shown);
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
        eprintln!("tab meter: a part of the folder could not be handled");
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
        // Each tab's numbers go to the window of that tab, and to no other.
        let on_air = app.state::<Broadcast>().is_on();
        for shown in done.shown {
            let tab = shown.tab;
            crate::windows::emit_tab(&app, tab, EVENT, shown.for_mode(on_air));
        }
    });
}

#[cfg(test)]
mod tests;
