//! The commands of a tab's move to a new window, or into another window
//! that is open. `windows.rs` has the four steps and their rules; this file
//! checks who asks and sends the events.
//!
//! Each command acts for the window whose page called it: the hold, the
//! cancel and the carry for the window that holds the tab, the claim and
//! the end for the window that gets it. A page names the tab, whether it
//! was dragged out, and for the menu item of an open window that window's
//! label, which Rust gave it and checks again. No program starts a move:
//! the callers are the page's "Move to new window", its "Move to" item for
//! each other window, and a drag of the tab out of the strip
//! (`ui/tear.js`). For a drag Rust reads where the pointer is: on the title
//! bar or tab strip of another window of the Terminal the tab goes into
//! that window, else a new window opens there.

use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

use crate::approval::{Approvals, BarView};
use crate::pty::Sessions;
use crate::windows::{self, Carry, Windows};

/// What the person reads for a tab whose shell is gone.
pub const ENDED: &str = "This tab's shell has ended. It stays here.";

/// The page is told that the hold stands, and whether the tab goes into a
/// window that is open (then a window's only tab may go too).
#[derive(Clone, Serialize)]
struct Held {
    id: u32,
    joins: bool,
}

/// A window that a tab can move into, for the tab's menu.
#[derive(Serialize)]
pub struct Target {
    label: String,
    title: String,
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
    id: u32,
    dropped: Option<bool>,
    to: Option<String>,
) -> Result<(), String> {
    let held = app.state::<Windows>();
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
    // Where the tab goes: into the window whose tab strip it was let go
    // on, or into the window that the menu item named, else a new window.
    let into = match (at, to) {
        (Some(at), _) => crate::front::join_at(&app, (at.x, at.y), &label),
        (None, Some(to)) => {
            if !windows::is_ours(&to) {
                return Err(windows::NO_TARGET.to_owned());
            }
            Some(to)
        }
        (None, None) => None,
    };
    let joins = into.is_some();
    let turn = held.hold_for(id, &label, &open, into.as_deref(), || {
        let _ = app.emit_to(label.as_str(), "tab-held", Held { id, joins });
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
    if let Some(to) = held.target(id, &from) {
        // Into a window that is open: no window is made. Its page is told,
        // and it asks for the tab as a new window's page does at its start.
        if let Err(why) = held.carry(id, &from, &to, carry) {
            release(&app, id, Some(&from), None);
            return Err(why.to_owned());
        }
        if app.emit_to(to.as_str(), "tab-arrives", ()).is_err() {
            held.back(id, &from, &to);
            release(&app, id, Some(&from), None);
            return Err(windows::NO_TARGET.to_owned());
        }
        // The person moved the tab there: that window comes forward (on
        // air it only asks for attention).
        crate::front::bring(&app, Some(id), false);
        return Ok(());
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

/// The other windows that a tab of this window can move into, for the
/// tab's menu. A page gets labels from here and gives one back to
/// `tab_move_hold`, which checks it again.
#[tauri::command]
pub fn tab_move_targets(
    app: AppHandle,
    window: WebviewWindow,
    held: State<'_, Windows>,
) -> Vec<Target> {
    held.targets(window.label(), &windows::open(&app))
        .into_iter()
        .map(|(label, title)| Target { label, title })
        .collect()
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
