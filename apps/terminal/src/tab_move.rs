//! The commands of a tab's move to a new window. `windows.rs` has the four
//! steps and their rules; this file checks who asks and sends the events.
//!
//! Each command acts for the window whose page called it: the hold, the
//! cancel and the carry for the window that holds the tab, the claim and
//! the end for the new window. A page names only the tab, and whether it
//! was dragged out. No program starts a move: the callers are the page's
//! "Move to new window" and a drag of the tab out of the strip
//! (`ui/tear.js`). For a drag the new window opens where the pointer is,
//! and Rust reads that place itself.

use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

use crate::approval::{Approvals, BarView};
use crate::pty::Sessions;
use crate::windows::{self, Carry, Windows};

/// What the person reads for a tab whose shell is gone.
pub const ENDED: &str = "This tab's shell has ended. It stays here.";

/// The page is told that the hold stands.
#[derive(Clone, Serialize)]
struct Held {
    id: u32,
}

/// What the new page gets for its tab, once.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Claimed {
    tab: u32,
    host: crate::host::Host,
    carry: Carry,
    /// The bar of the request that the tab was opened for, as it stands.
    bar: Option<BarView>,
}

/// Ends a hold with no move. What was kept goes back to the tab's window.
fn release(app: &AppHandle, tab: u32, from: Option<&str>, turn: Option<u64>) -> bool {
    app.state::<Windows>()
        .release(tab, from, turn, |label, event, value| {
            let _ = app.emit_to(label, event, value);
        })
}

/// Step 1. Refused, with a sentence, for a tab of another window, a tab
/// whose shell ended, a tab with a request that waits or whose command
/// still owes its result, and when no more windows can open.
#[tauri::command]
pub fn tab_move_hold(
    app: AppHandle,
    window: WebviewWindow,
    sessions: State<'_, Sessions>,
    approvals: State<'_, Approvals>,
    held: State<'_, Windows>,
    id: u32,
    dropped: Option<bool>,
) -> Result<(), String> {
    if !sessions.is_open(id) {
        return Err(ENDED.to_owned());
    }
    let why = approvals.0.lock().ok().and_then(|m| m.holds_tab(id));
    if let Some(why) = why {
        return Err(why.to_owned());
    }
    let label = window.label().to_owned();
    let open = windows::open(&app);
    // A tab that was dragged out: the new window opens where the pointer
    // is now. The page gives no place.
    let at = (dropped == Some(true))
        .then(|| app.cursor_position().ok())
        .flatten();
    let turn = held.hold(id, &label, &open, || {
        let _ = app.emit_to(label.as_str(), "tab-held", Held { id });
    })?;
    if let Some(at) = at {
        held.dropped(id, &label, (at.x, at.y));
    }
    // A hold with no carry ends by itself: the tab must not stay silent.
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(windows::HOLD_MS));
        release(&app, id, None, Some(turn));
    });
    Ok(())
}

/// The page could not make the carry: the tab stays where it is.
#[tauri::command]
pub fn tab_move_cancel(app: AppHandle, window: WebviewWindow, id: u32) {
    release(&app, id, Some(window.label()), None);
}

/// Step 2. The carry is kept for the new window before that window is
/// made, so its page cannot ask too early. Not on the main thread: making
/// a window there hangs on Windows.
#[tauri::command(async)]
pub fn tab_move_out(
    app: AppHandle,
    window: WebviewWindow,
    id: u32,
    carry: Carry,
) -> Result<(), String> {
    let from = window.label().to_owned();
    let held = app.state::<Windows>();
    if !held.held_by(id, &from) {
        return Err(windows::NOT_HELD.to_owned());
    }
    if !carry.fits() {
        release(&app, id, Some(&from), None);
        return Err(windows::BAD_CARRY.to_owned());
    }
    let config = match crate::front::plan_side(&app) {
        Ok(config) => config,
        Err(why) => {
            release(&app, id, Some(&from), None);
            return Err(why);
        }
    };
    let to = config.label.clone();
    let at = held.drop_point(id, &from);
    held.carry(id, &from, &to, carry)?;
    if let Err(why) = crate::front::build_at(&app, config, at) {
        // No window: the tab is back where it was, with what was kept.
        held.back(id, &from, &to);
        release(&app, id, Some(&from), None);
        return Err(why);
    }
    Ok(())
}

/// Step 3. The new page asks at its start; a window that no tab moved to
/// gets nothing.
#[tauri::command]
pub fn tab_claim(
    window: WebviewWindow,
    held: State<'_, Windows>,
    approvals: State<'_, Approvals>,
) -> Option<Claimed> {
    let (tab, carry) = held.claim(window.label())?;
    let bar = approvals.0.lock().ok().and_then(|m| m.bar_of(tab));
    Some(Claimed {
        tab,
        host: crate::host::seen(),
        carry,
        bar,
    })
}

/// Step 4. The tab stands in the new page: what was kept goes there.
#[tauri::command]
pub fn tab_move_done(app: AppHandle, window: WebviewWindow, id: u32) {
    let label = window.label().to_owned();
    app.state::<Windows>().arrived(id, &label, |event, value| {
        let _ = app.emit_to(label.as_str(), event, value);
    });
}
