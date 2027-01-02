//! Which window a tab is in, and which window gets what belongs to no tab.
//!
//! The Terminal has its first window, `main`, and the side windows that the
//! person opens (`front.rs` makes both). Each window has its own page, and a
//! page holds its own tabs.
//!
//! A tab is in one window: the one whose page asked for its shell, or the
//! one that got a tab that a program opened. What the tab's shell prints,
//! its end and its Stage events go to that window and to no other. A page
//! listens with its own label as the target, so an event that is sent to
//! one window reaches no listener of another.
//!
//! What belongs to no tab yet (a second start, a file to show, a notice, a
//! tab for the Agent's request) goes to the window that the person used
//! last. The order of use is kept, so when that window is closed the one
//! used before it is next. Broadcast mode and the Agent link's state go to
//! every window.
//!
//! A tab can move to a new window. Its shell goes on and keeps its number.
//! The move has four steps, each by the page's own call:
//!
//! 1. The page that holds the tab asks for a hold. From then on, what the
//!    shell makes is kept here, in order, and reaches no page. The page is
//!    told with one event, sent after everything that came before it, so
//!    the page knows that its screen is complete.
//! 2. The page hands over what the new page needs to draw the tab (the
//!    carry: the screen as text, its size, the folder, the title, the role
//!    and the file in the panel). The new window is made, and it owns the
//!    tab from then on.
//! 3. The new page claims the carry, once.
//! 4. The new page says that the tab stands. What was kept is sent to it,
//!    in order, and the move is over.
//!
//! A hold that is not followed by step 2 ends by itself, and the tab stays
//! where it is. A new window that closes before step 4 ends the tab's
//! shell, as any window does for its tabs. No program starts a move.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};

use crate::front::MAIN;

/// The start of a side window's label; its number follows.
const SIDE: &str = "side-";
/// The window class of a side window on Windows. It is not the first
/// window's class, so a capture that is bound to the first window (OBS
/// binds by class and title) never takes a side window for it.
pub const SIDE_CLASS: &str = "Terminal626Side";
/// The most side windows open at once.
pub const MAX_SIDES: usize = 7;
/// What the person reads when no more windows open.
pub const FULL: &str = "No more windows. Close one first.";

/// The most text of a carried screen, in bytes.
pub const MAX_SCREEN: usize = 4_000_000;
/// The most that is kept for a tab on its way, in bytes of text. Past it
/// the oldest pieces go: the tab's program draws its screen again when the
/// new page gives it its size.
pub const MAX_HELD: usize = 8_000_000;
/// How long a hold waits for the carry.
pub const HOLD_MS: u64 = 10_000;
/// What the person reads when a tab cannot move.
pub const NOT_HERE: &str = "This tab is not in this window.";
pub const ON_ITS_WAY: &str = "This tab is on its way to another window.";
pub const NOT_HELD: &str = "The move ran out of time. The tab stays here.";
pub const BAD_CARRY: &str = "The tab could not move. It stays here.";
pub const NO_TARGET: &str = "That window cannot take a tab now. The tab stays here.";
/// How far below a window's top edge a dropped tab still joins that window:
/// its title bar and its tab strip, in logical pixels. Lower down, or on no
/// window of the Terminal, a dropped tab gets a new window.
pub const JOIN_BAND: f64 = 120.0;
/// The first window's name in the list of windows that a tab can move into.
pub const FIRST_TITLE: &str = "Terminal 626";

/// A window's place on the desktop, in physical pixels, with its scale.
#[derive(Clone, Debug)]
pub struct Place {
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub scale: f64,
}

/// True when a tab that is let go at `at` joins the window at this place:
/// the point is in the band of its title bar and tab strip.
pub fn in_band(at: (f64, f64), p: &Place) -> bool {
    let all = [at.0, at.1, p.x, p.y, p.w, p.h];
    if !all.iter().all(|v| v.is_finite()) || p.w <= 0.0 || p.h <= 0.0 {
        return false;
    }
    let scale = if p.scale.is_finite() && p.scale > 0.0 {
        p.scale
    } else {
        1.0
    };
    let band = (JOIN_BAND * scale).min(p.h);
    at.0 >= p.x && at.0 < p.x + p.w && at.1 >= p.y && at.1 < p.y + band
}

/// The name of a window for the person: the first window's title, or a
/// side window's. Nothing for any other label.
pub fn title_of(label: &str) -> Option<String> {
    if label == MAIN {
        return Some(FIRST_TITLE.to_owned());
    }
    side_number(label).map(side_title)
}

/// What a new page needs to draw a tab that moved to it. The old page
/// makes it; it is kept in memory only, and given out once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Carry {
    /// The screen and its scrollback, as the text that draws them again.
    pub screen: String,
    pub cols: u16,
    pub rows: u16,
    pub folder: String,
    /// The title that the tab's program set, as it sent it.
    pub title: Option<String>,
    /// The tab's role on the Stage: an id of the page's fixed list.
    pub role: Option<String>,
    /// The file in the tab's Markdown panel.
    pub doc: Option<String>,
    /// The name that the person gave the tab, in the form of
    /// `title::given`.
    #[serde(default)]
    pub name: Option<String>,
    /// The name of an agent tab (`agent_tab.rs`), which says where its
    /// worktree is.
    #[serde(default)]
    pub agent: Option<String>,
}

impl Carry {
    /// True when every part is inside its limits.
    pub fn fits(&self) -> bool {
        let short = |text: &Option<String>, most: usize| {
            text.as_ref()
                .is_none_or(|t| !t.is_empty() && t.len() <= most)
        };
        let role_ok = self.role.as_ref().is_none_or(|r| {
            r.len() <= 32
                && r.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        });
        self.screen.len() <= MAX_SCREEN
            && (1..=1000).contains(&self.cols)
            && (1..=500).contains(&self.rows)
            && self.folder.len() <= 2048
            && short(&self.title, 1024)
            && short(&self.role, 32)
            && role_ok
            && short(&self.doc, 2048)
            && self.name.as_deref().is_none_or(crate::title::given_ok)
            && self.agent.as_deref().is_none_or(crate::agent_tab::name_ok)
    }
}

/// Where the pointer is on the new window when a tab is dropped: on its
/// title bar, this far from its left and top edge. Logical pixels.
pub const GRIP: (f64, f64) = (80.0, 16.0);

/// The corner of a window that opens where a tab was dropped: its title
/// bar under the pointer, and all of it on the pointer's screen when it
/// fits. `at` is the pointer, `area` the screen's work area as left, top,
/// width and height, `size` the window: all in physical pixels.
pub fn place(
    at: (f64, f64),
    area: (i32, i32, u32, u32),
    size: (u32, u32),
    scale: f64,
) -> (i32, i32) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let fit = |want: f64, low: i32, room: u32, len: u32| {
        let low = i64::from(low);
        let high = low + i64::from(room.saturating_sub(len));
        // A number that is no number is the low edge.
        let want = if want.is_finite() {
            want.round() as i64
        } else {
            low
        };
        i32::try_from(want.clamp(low, high)).unwrap_or(i32::MAX)
    };
    (
        fit(at.0 - GRIP.0 * scale, area.0, area.2, size.0),
        fit(at.1 - GRIP.1 * scale, area.1, area.3, size.1),
    )
}

/// The size that a window has on a screen with another scale: Windows
/// gives a window its new size when it lands there.
pub fn scaled(size: (u32, u32), from: f64, to: f64) -> (u32, u32) {
    let good = |s: f64| s.is_finite() && s > 0.0;
    if !good(from) || !good(to) {
        return size;
    }
    let grow = |len: u32| {
        (f64::from(len) * to / from)
            .round()
            .min(f64::from(u32::MAX)) as u32
    };
    (grow(size.0), grow(size.1))
}

/// A tab on its way to another window.
struct Move {
    /// The window that lets it go.
    from: String,
    /// The window that it goes to, once that window is made.
    to: Option<String>,
    /// The open window that it goes into, when the move makes no window.
    into: Option<String>,
    /// What its shell made on the way: the event and its payload, in order.
    held: VecDeque<(String, Value)>,
    bytes: usize,
    /// This hold, and no later one of the same tab.
    turn: u64,
    /// Where the tab was dropped, when it was dragged out.
    at: Option<(f64, f64)>,
}

/// The size of a payload, near enough for the limit.
fn weight(value: &Value) -> usize {
    match value {
        Value::String(text) => text.len() + 8,
        Value::Array(list) => list.iter().map(weight).sum::<usize>() + 8,
        Value::Object(map) => map.iter().map(|(k, v)| k.len() + weight(v)).sum::<usize>() + 8,
        _ => 8,
    }
}

/// The label of the side window with this number.
pub fn side_label(n: u32) -> String {
    format!("{SIDE}{n}")
}

/// The number of a side window's label, and nothing for any other text.
pub fn side_number(label: &str) -> Option<u32> {
    let digits = label.strip_prefix(SIDE)?;
    if digits.is_empty() || digits.len() > 6 || digits.starts_with('0') {
        return None;
    }
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// How many side windows are open.
pub fn sides(open: &[String]) -> usize {
    open.iter().filter(|l| side_number(l).is_some()).count()
}

/// True when the next window is a side window. A plain new window is the
/// first window again when none is open, so a capture that is bound to it
/// has its window back. The window of a tab that moves (`moved`) is always
/// a side window: the first window is the one on a stream, and a tab that
/// the person takes out of a window must not land there by itself.
pub fn next_is_side(open: &[String], moved: bool) -> bool {
    moved || open.iter().any(|l| l == MAIN)
}

/// True for the label of a window of the Terminal.
pub fn is_ours(label: &str) -> bool {
    label == MAIN || side_number(label).is_some()
}

/// The title of a side window. The first window is "Terminal 626", so the
/// first side window is the second window.
pub fn side_title(n: u32) -> String {
    format!("Terminal 626 ({})", u64::from(n) + 1)
}

#[derive(Default)]
struct Inner {
    /// How many side windows were made. A number is never used twice.
    made: u32,
    /// The first window took the launch (`--dir`, `--md`).
    launched: bool,
    /// The windows that the person used, the last one first. No label is
    /// in it twice, and a closed window leaves it.
    recent: Vec<String>,
    /// The windows whose pages listen.
    ready: HashSet<String>,
    /// The window of each tab.
    owners: HashMap<u32, String>,
    /// The tabs on their way to another window.
    moving: HashMap<u32, Move>,
    /// The carry that waits for each new window.
    carried: HashMap<String, (u32, Carry)>,
    /// How many holds were given.
    turns: u64,
}

/// The windows and their tabs.
#[derive(Default)]
pub struct Windows(Mutex<Inner>);

impl Windows {
    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut inner)
    }

    /// The number for one more side window, with `open` side windows there
    /// now.
    pub fn next_side(&self, open: usize) -> Result<u32, &'static str> {
        if open >= MAX_SIDES {
            return Err(FULL);
        }
        self.with(|i| {
            i.made += 1;
            Ok(i.made)
        })
    }

    /// True once, for the first window: it starts with what the launch
    /// asked for. A side window never does, and neither does a first window
    /// that the person opened again.
    pub fn takes_launch(&self, label: &str) -> bool {
        if label != MAIN {
            return false;
        }
        self.with(|i| !std::mem::replace(&mut i.launched, true))
    }

    /// The tab is in this window from here on.
    pub fn own(&self, tab: u32, label: &str) {
        self.with(|i| i.owners.insert(tab, label.to_owned()));
    }

    /// The tab's shell is gone, and so is a move of it.
    pub fn forget(&self, tab: u32) {
        self.with(|i| {
            i.owners.remove(&tab);
            i.moving.remove(&tab);
            i.carried.retain(|_, (t, _)| *t != tab);
        });
    }

    /// True when one more side window can open, with these windows open.
    /// This is the room for a tab that moves, whose window is always a side
    /// window.
    pub fn room(open: &[String]) -> bool {
        sides(open) < MAX_SIDES
    }

    /// Step 1 of a move to a new window.
    #[cfg(test)]
    pub fn hold(
        &self,
        tab: u32,
        from: &str,
        open: &[String],
        said: impl FnOnce(),
    ) -> Result<u64, &'static str> {
        self.hold_for(tab, from, open, None, said)
    }

    /// Step 1 of a move. `from` is the window whose page asks. `said` tells
    /// that page, and runs before any later output of the tab can be sent,
    /// so the page hears it after everything that came before. Gives the
    /// number of this hold.
    ///
    /// With `into` the tab goes into that window, which must be another
    /// open window whose page listens and that no other tab is on its way
    /// to. No window is made then, so the limit of windows does not count.
    pub fn hold_for(
        &self,
        tab: u32,
        from: &str,
        open: &[String],
        into: Option<&str>,
        said: impl FnOnce(),
    ) -> Result<u64, &'static str> {
        self.with(|i| {
            if i.owners.get(&tab).map(String::as_str) != Some(from)
                || !open.iter().any(|l| l == from)
            {
                return Err(NOT_HERE);
            }
            if i.moving.contains_key(&tab) {
                return Err(ON_ITS_WAY);
            }
            match into {
                Some(to) => {
                    let free = to != from
                        && open.iter().any(|l| l == to)
                        && i.ready.contains(to)
                        && !i
                            .moving
                            .values()
                            .any(|m| m.into.as_deref() == Some(to) || m.to.as_deref() == Some(to));
                    if !free {
                        return Err(NO_TARGET);
                    }
                }
                None => {
                    if !Self::room(open) {
                        return Err(FULL);
                    }
                }
            }
            i.turns += 1;
            let turn = i.turns;
            i.moving.insert(
                tab,
                Move {
                    from: from.to_owned(),
                    to: None,
                    into: into.map(str::to_owned),
                    held: VecDeque::new(),
                    bytes: 0,
                    turn,
                    at: None,
                },
            );
            said();
            Ok(turn)
        })
    }

    /// A hold ends with no move: by the page's word (`turn` is none), or
    /// because the carry did not come in time. What was kept goes back to
    /// the window that holds the tab, in order. True when a hold ended.
    pub fn release(
        &self,
        tab: u32,
        from: Option<&str>,
        turn: Option<u64>,
        mut send: impl FnMut(&str, &str, &Value),
    ) -> bool {
        self.with(|i| {
            let ours = i.moving.get(&tab).is_some_and(|m| {
                m.to.is_none()
                    && from.is_none_or(|f| m.from == f)
                    && turn.is_none_or(|t| m.turn == t)
            });
            if !ours {
                return false;
            }
            if let Some(m) = i.moving.remove(&tab) {
                for (event, value) in &m.held {
                    send(&m.from, event, value);
                }
            }
            true
        })
    }

    /// The held tab was dragged out and let go at this point of the
    /// desktop. Only for the window that holds it.
    pub fn dropped(&self, tab: u32, from: &str, at: (f64, f64)) {
        self.with(|i| {
            if let Some(m) = i.moving.get_mut(&tab) {
                if m.to.is_none() && m.from == from && at.0.is_finite() && at.1.is_finite() {
                    m.at = Some(at);
                }
            }
        });
    }

    /// Where the held tab was dropped, or nothing for a move by the menu.
    pub fn drop_point(&self, tab: u32, from: &str) -> Option<(f64, f64)> {
        self.with(|i| {
            i.moving
                .get(&tab)
                .filter(|m| m.to.is_none() && m.from == from)
                .and_then(|m| m.at)
        })
    }

    /// The open window that the held tab goes into, or nothing for a move
    /// to a new window.
    pub fn target(&self, tab: u32, from: &str) -> Option<String> {
        self.with(|i| {
            i.moving
                .get(&tab)
                .filter(|m| m.to.is_none() && m.from == from)
                .and_then(|m| m.into.clone())
        })
    }

    /// The window that a tab let go at `at` joins, out of `places` (the
    /// other windows that are in view and on top at that point): one whose
    /// page listens and whose band holds the point. Of two, the one used
    /// last.
    pub fn pick(&self, at: (f64, f64), places: &[Place], from: &str) -> Option<String> {
        self.with(|i| {
            let can = |p: &&Place| p.label != from && i.ready.contains(&p.label) && in_band(at, p);
            let found: Vec<&Place> = places.iter().filter(can).collect();
            i.recent
                .iter()
                .find(|l| found.iter().any(|p| &p.label == *l))
                .cloned()
                .or_else(|| found.first().map(|p| p.label.clone()))
        })
    }

    /// The other windows that a tab of `from` can move into, with their
    /// names: the first window, then the side windows by number.
    pub fn targets(&self, from: &str, open: &[String]) -> Vec<(String, String)> {
        self.with(|i| {
            let mut list: Vec<(u32, String, String)> = open
                .iter()
                .filter(|l| l.as_str() != from && i.ready.contains(l.as_str()))
                .filter_map(|l| {
                    let order = if l == MAIN { 0 } else { side_number(l)? };
                    Some((order, l.clone(), title_of(l)?))
                })
                .collect();
            list.sort();
            list.into_iter().map(|(_, l, t)| (l, t)).collect()
        })
    }

    /// True while this window's page may hand over the carry of the tab.
    pub fn held_by(&self, tab: u32, from: &str) -> bool {
        self.with(|i| {
            i.moving
                .get(&tab)
                .is_some_and(|m| m.to.is_none() && m.from == from)
        })
    }

    /// Step 2 of a move: the new window `to` is made, and it owns the tab.
    pub fn carry(&self, tab: u32, from: &str, to: &str, carry: Carry) -> Result<(), &'static str> {
        self.with(|i| {
            let Some(m) = i.moving.get_mut(&tab) else {
                return Err(NOT_HELD);
            };
            if m.to.is_some() || m.from != from || to == from {
                return Err(NOT_HELD);
            }
            // Into an open window: only the one that the hold named, while
            // its page listens. And no window gets two tabs at once.
            let named = m.into.as_deref();
            if named.is_some_and(|want| want != to || !i.ready.contains(to))
                || i.carried.contains_key(to)
            {
                return Err(NO_TARGET);
            }
            m.to = Some(to.to_owned());
            i.owners.insert(tab, to.to_owned());
            i.carried.insert(to.to_owned(), (tab, carry));
            Ok(())
        })
    }

    /// The new window could not be made: the tab is in its old window
    /// again, still held.
    pub fn back(&self, tab: u32, from: &str, to: &str) {
        self.with(|i| {
            let ours = i
                .moving
                .get(&tab)
                .is_some_and(|m| m.from == from && m.to.as_deref() == Some(to));
            if !ours {
                return;
            }
            if let Some(m) = i.moving.get_mut(&tab) {
                m.to = None;
            }
            i.owners.insert(tab, from.to_owned());
            i.carried.remove(to);
        });
    }

    /// Step 3 of a move: the carry for this window, once.
    pub fn claim(&self, label: &str) -> Option<(u32, Carry)> {
        self.with(|i| i.carried.remove(label))
    }

    /// Step 4 of a move: the tab stands in its new window. What was kept
    /// is sent there, in order. True when a move ended.
    pub fn arrived(&self, tab: u32, label: &str, mut send: impl FnMut(&str, &Value)) -> bool {
        self.with(|i| {
            let ours = i
                .moving
                .get(&tab)
                .is_some_and(|m| m.to.as_deref() == Some(label))
                && !i.carried.contains_key(label);
            if !ours {
                return false;
            }
            if let Some(m) = i.moving.remove(&tab) {
                for (event, value) in &m.held {
                    send(event, value);
                }
            }
            true
        })
    }

    /// Where an event of a tab goes. A tab on its way keeps it: `kept`
    /// gives the payload. Any other tab sends it to its window with `send`.
    /// One lock is held from the check to the send, so a hold never comes
    /// between them. False only when a send failed.
    pub fn route(
        &self,
        tab: u32,
        event: &str,
        kept: impl FnOnce() -> Option<Value>,
        send: impl FnOnce(&str) -> bool,
    ) -> bool {
        self.with(|i| {
            if let Some(m) = i.moving.get_mut(&tab) {
                if let Some(value) = kept() {
                    m.bytes += weight(&value);
                    m.held.push_back((event.to_owned(), value));
                    while m.bytes > MAX_HELD && m.held.len() > 1 {
                        if let Some((_, old)) = m.held.pop_front() {
                            m.bytes = m.bytes.saturating_sub(weight(&old));
                        }
                    }
                }
                return true;
            }
            match i.owners.get(&tab) {
                Some(label) => send(label),
                None => true,
            }
        })
    }

    /// The page of this window listens.
    pub fn ready(&self, label: &str) {
        self.with(|i| i.ready.insert(label.to_owned()));
    }

    /// The person is in this window.
    pub fn used(&self, label: &str) {
        self.with(|i| {
            i.recent.retain(|l| l != label);
            i.recent.insert(0, label.to_owned());
            i.recent.truncate(MAX_SIDES + 1);
        });
    }

    /// The window is gone. Gives its tabs, which are in no window now.
    pub fn gone(&self, label: &str) -> Vec<u32> {
        self.with(|i| {
            i.ready.remove(label);
            i.carried.remove(label);
            i.recent.retain(|l| l != label);
            let mut tabs: Vec<u32> = i
                .owners
                .iter()
                .filter(|(_, l)| l.as_str() == label)
                .map(|(tab, _)| *tab)
                .collect();
            tabs.sort_unstable();
            for tab in &tabs {
                i.owners.remove(tab);
            }
            tabs
        })
    }

    /// The window for what belongs to no tab, out of the `open` windows: the
    /// one that the person used last, else the one used before it and so
    /// on, else the first window, else the side window with the lowest
    /// number. Only a window whose page listens.
    pub fn front(&self, open: &[String]) -> Option<String> {
        self.with(|i| {
            let can = |l: &str| open.iter().any(|o| o == l) && i.ready.contains(l);
            if let Some(last) = i.recent.iter().find(|l| can(l)) {
                return Some(last.clone());
            }
            if can(MAIN) {
                return Some(MAIN.to_owned());
            }
            let mut sides: Vec<(u32, &String)> = open
                .iter()
                .filter(|l| can(l))
                .filter_map(|l| side_number(l).map(|n| (n, l)))
                .collect();
            sides.sort_unstable();
            sides.first().map(|(_, l)| (*l).clone())
        })
    }

    /// The `open` windows whose pages listen, the one that the person used
    /// last first, then the others as `open` has them. For the key that
    /// goes to the next tab that needs the person (`needs.rs`).
    pub fn order(&self, open: &[String]) -> Vec<String> {
        self.with(|i| {
            let can = |l: &str| open.iter().any(|o| o == l) && i.ready.contains(l);
            let mut out: Vec<String> = i.recent.iter().filter(|l| can(l)).cloned().collect();
            for label in open {
                if can(label) && !out.contains(label) {
                    out.push(label.clone());
                }
            }
            out
        })
    }

    /// The window that owns a tab. A closed window owns none (`gone`).
    #[cfg(test)]
    pub fn owner(&self, tab: u32) -> Option<String> {
        self.with(|i| i.owners.get(&tab).cloned())
    }

    /// The window of a tab, when that window is open.
    pub fn of(&self, tab: u32, open: &[String]) -> Option<String> {
        self.with(|i| i.owners.get(&tab).filter(|l| open.contains(l)).cloned())
    }

    /// The tabs out of `tabs` that are in this window.
    pub fn held(&self, label: &str, tabs: &[u32]) -> bool {
        self.with(|i| {
            tabs.iter()
                .any(|tab| i.owners.get(tab).is_some_and(|l| l == label))
        })
    }
}

/// The labels of the Terminal's open windows, in a fixed order.
pub fn open(app: &AppHandle) -> Vec<String> {
    let mut labels: Vec<String> = app
        .webview_windows()
        .into_keys()
        .filter(|l| is_ours(l))
        .collect();
    labels.sort();
    labels
}

/// The label of the window for what belongs to no tab.
pub fn front(app: &AppHandle) -> Option<String> {
    app.try_state::<Windows>()?.front(&open(app))
}

/// The label of a tab's window.
pub fn of(app: &AppHandle, tab: u32) -> Option<String> {
    app.try_state::<Windows>()?.of(tab, &open(app))
}

/// Sends an event to the window of a tab, and to no other window. A tab in
/// no window (its window closed a moment ago) sends nothing. False only
/// when a send failed.
///
/// This runs for each piece of a shell's output, so it makes no list of
/// the open windows: a closed window owns no tab, and an event for a label
/// with no window reaches no listener.
pub fn emit_tab<S: Serialize + Clone>(app: &AppHandle, tab: u32, event: &str, payload: S) -> bool {
    let Some(held) = app.try_state::<Windows>() else {
        return true;
    };
    held.route(
        tab,
        event,
        || serde_json::to_value(&payload).ok(),
        |label| app.emit_to(label, event, &payload).is_ok(),
    )
}

/// Sends an event to one window by its label. For the items of one request
/// that must all reach the same window (`deliver` in `main.rs`).
pub fn emit_window<S: Serialize + Clone>(
    app: &AppHandle,
    label: &str,
    event: &str,
    payload: S,
) -> bool {
    app.emit_to(label, event, payload).is_ok()
}

/// Sends an event to the window that the person used last.
pub fn emit_front<S: Serialize + Clone>(app: &AppHandle, event: &str, payload: S) -> bool {
    match front(app) {
        Some(label) => app.emit_to(label, event, payload).is_ok(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(list: &[&str]) -> Vec<String> {
        list.iter().map(|l| (*l).to_owned()).collect()
    }

    #[test]
    fn a_side_label_is_the_word_and_a_plain_number() {
        assert_eq!(side_label(1), "side-1");
        assert_eq!(side_number("side-1"), Some(1));
        assert_eq!(side_number("side-42"), Some(42));
        for no in [
            "main",
            "side-",
            "side-0",
            "side-01",
            "side--1",
            "side-1a",
            "side-1 ",
            " side-1",
            "Side-1",
            "side-1234567",
            "side-*",
            "",
            "side-١",
        ] {
            assert_eq!(side_number(no), None, "{no:?}");
        }
        assert!(is_ours("main"));
        assert!(is_ours("side-3"));
        assert!(!is_ours("other"));
        assert!(!is_ours("main2"));
    }

    /// OBS binds a capture by class and title. A side window shares neither
    /// with the first window.
    #[test]
    fn a_side_window_has_its_own_title_and_class() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        let first = &config["app"]["windows"][0];
        assert_eq!(first["windowClassname"], "Terminal626");
        assert_eq!(first["title"], "Terminal 626");
        assert_ne!(first["windowClassname"], SIDE_CLASS);
        assert_eq!(side_title(1), "Terminal 626 (2)");
        assert_eq!(side_title(7), "Terminal 626 (8)");
        for n in [1, 2, 99, u32::MAX] {
            assert_ne!(first["title"], side_title(n).as_str());
        }
    }

    #[test]
    fn a_number_is_used_once_and_seven_side_windows_are_the_most() {
        let w = Windows::default();
        assert_eq!(w.next_side(0), Ok(1));
        assert_eq!(w.next_side(1), Ok(2));
        // One closed: the next window still gets a new number.
        assert_eq!(w.next_side(1), Ok(3));
        assert_eq!(w.next_side(MAX_SIDES - 1), Ok(4));
        assert_eq!(w.next_side(MAX_SIDES), Err(FULL));
        assert_eq!(w.next_side(MAX_SIDES + 3), Err(FULL));
        assert_eq!(w.next_side(0), Ok(5));
    }

    #[test]
    fn the_launch_goes_to_the_first_window_once() {
        let w = Windows::default();
        assert!(!w.takes_launch("side-1"));
        assert!(w.takes_launch("main"));
        // The first window was closed and opened again: one plain tab.
        assert!(!w.takes_launch("main"));
        assert!(!w.takes_launch("side-1"));
    }

    #[test]
    fn a_tab_is_in_the_window_that_owns_it_while_that_window_is_open() {
        let w = Windows::default();
        let both = labels(&["main", "side-1"]);
        w.own(1, "main");
        w.own(2, "side-1");
        assert_eq!(w.of(1, &both).as_deref(), Some("main"));
        assert_eq!(w.of(2, &both).as_deref(), Some("side-1"));
        // A tab that nobody owns is in no window: its output goes nowhere.
        assert_eq!(w.of(3, &both), None);
        // The window closed: nothing of its tab goes to another window.
        assert_eq!(w.of(2, &labels(&["main"])), None);
        assert_eq!(w.owner(1).as_deref(), Some("main"));
        assert_eq!(w.owner(3), None);
        w.forget(1);
        assert_eq!(w.of(1, &both), None);
        assert_eq!(w.owner(1), None);
        // A move: the tab is in the other window from then on.
        w.own(2, "main");
        assert_eq!(w.of(2, &both).as_deref(), Some("main"));
    }

    fn carry() -> Carry {
        Carry {
            screen: "$ echo hi\r\nhi".into(),
            cols: 120,
            rows: 30,
            folder: "C:\\work".into(),
            title: Some("build".into()),
            role: Some("host".into()),
            doc: None,
            name: None,
            agent: None,
        }
    }

    /// Sends one event of a tab the way `emit_tab` does, and writes down
    /// where it went.
    fn send(w: &Windows, tab: u32, text: &str, log: &std::cell::RefCell<Vec<String>>) {
        w.route(
            tab,
            "pty-output",
            || Some(Value::String(text.to_owned())),
            |label| {
                log.borrow_mut().push(format!("{label}:{text}"));
                true
            },
        );
    }

    #[test]
    fn a_hold_is_for_a_tab_of_the_asking_window_with_room_for_one_more() {
        let w = Windows::default();
        let both = labels(&["main", "side-1"]);
        w.own(1, "main");
        w.own(2, "side-1");
        let said = std::cell::Cell::new(0);
        let say = || said.set(said.get() + 1);
        // Another window's tab, a tab of no window, a window that is gone.
        assert_eq!(w.hold(2, "main", &both, say), Err(NOT_HERE));
        assert_eq!(w.hold(9, "main", &both, say), Err(NOT_HERE));
        assert_eq!(w.hold(2, "side-1", &labels(&["main"]), say), Err(NOT_HERE));
        // No room: the first window and seven more are open.
        let full = labels(&[
            "main", "side-1", "side-2", "side-3", "side-4", "side-5", "side-6", "side-7",
        ]);
        assert_eq!(w.hold(1, "main", &full, say), Err(FULL));
        assert!(!Windows::room(&full));
        assert!(Windows::room(&full[..7]));
        // With no first window there is still no room: a tab that moves
        // goes to a side window, never to the first one.
        assert!(!Windows::room(&full[1..]));
        assert_eq!(w.hold(2, "side-1", &full[1..], say), Err(FULL));
        assert!(Windows::room(&full[2..]));
        assert_eq!(said.get(), 0);
        // The page is told once, inside the hold.
        assert_eq!(w.hold(1, "main", &both, say), Ok(1));
        assert_eq!(said.get(), 1);
        assert!(w.held_by(1, "main"));
        assert!(!w.held_by(1, "side-1"));
        assert!(!w.held_by(2, "side-1"));
        // Not twice.
        assert_eq!(w.hold(1, "main", &both, say), Err(ON_ITS_WAY));
        assert_eq!(said.get(), 1);
        // Each hold has its own number.
        assert_eq!(w.hold(2, "side-1", &both, say), Ok(2));
    }

    /// Which window comes next: the first one or a side window.
    #[test]
    fn a_tab_that_moves_never_lands_in_the_first_window() {
        let none = labels(&[]);
        let first = labels(&["main"]);
        let side = labels(&["side-3"]);
        let both = labels(&["main", "side-1", "side-4"]);
        // A plain new window: the first window when none is open.
        assert!(!next_is_side(&none, false));
        assert!(!next_is_side(&side, false));
        assert!(next_is_side(&first, false));
        assert!(next_is_side(&both, false));
        // A tab that moves: a side window, whatever is open.
        for open in [&none, &first, &side, &both] {
            assert!(next_is_side(open, true));
        }
        assert_eq!(sides(&none), 0);
        assert_eq!(sides(&first), 0);
        assert_eq!(sides(&side), 1);
        assert_eq!(sides(&both), 2);
        // A label of another shape is no side window.
        assert_eq!(sides(&labels(&["side-", "side-01", "sidecar", "main"])), 0);
    }

    /// A window for a dropped tab: its title bar under the pointer, and
    /// all of it on the pointer's screen.
    #[test]
    fn a_window_for_a_dropped_tab_opens_under_the_pointer_and_on_its_screen() {
        let screen = (0, 0, 1920, 1040);
        let size = (960, 600);
        assert_eq!(GRIP, (80.0, 16.0));
        assert_eq!(place((500.0, 300.0), screen, size, 1.0), (420, 284));
        // The grip grows with the screen's scale.
        assert_eq!(
            place((500.0, 300.0), (0, 0, 2880, 1560), (1440, 900), 1.5),
            (380, 276)
        );
        // Near an edge the window stays on the screen.
        assert_eq!(place((1900.0, 1030.0), screen, size, 1.0), (960, 440));
        assert_eq!(place((10.0, 5.0), screen, size, 1.0), (0, 0));
        // A screen to the left of the first one has places below zero.
        assert_eq!(
            place((-1000.0, 200.0), (-1920, 0, 1920, 1040), size, 1.0),
            (-1080, 184)
        );
        // A window that is larger than the screen starts at its corner.
        assert_eq!(
            place((500.0, 300.0), (40, 30, 800, 500), size, 1.0),
            (40, 30)
        );
        // Numbers that are no numbers, and numbers out of range.
        assert_eq!(
            place((f64::NAN, f64::INFINITY), (10, 20, 1920, 1040), size, 1.0),
            (10, 20)
        );
        assert_eq!(place((1e300, -1e300), screen, size, 1.0), (960, 0));
        assert_eq!(place((500.0, 300.0), screen, size, 0.0), (420, 284));
        assert_eq!(place((500.0, 300.0), screen, size, f64::NAN), (420, 284));
        // The size on a screen with another scale.
        assert_eq!(scaled((960, 600), 1.0, 1.5), (1440, 900));
        assert_eq!(scaled((1440, 900), 1.5, 1.0), (960, 600));
        assert_eq!(scaled((961, 601), 1.0, 1.25), (1201, 751));
        assert_eq!(scaled(size, 0.0, 1.5), size);
        assert_eq!(scaled(size, 1.0, f64::NAN), size);
        assert_eq!(scaled((u32::MAX, 1), 1.0, 4.0), (u32::MAX, 4));
    }

    /// The drop point belongs to one hold of one tab, of the window that
    /// holds it, and is gone when the hold ends or the tab has its window.
    #[test]
    fn a_drop_point_is_kept_for_the_held_tab_of_its_window_only() {
        let w = Windows::default();
        let both = labels(&["main", "side-1"]);
        w.own(1, "main");
        w.own(2, "side-1");
        // No hold, no point.
        w.dropped(1, "main", (10.0, 20.0));
        assert_eq!(w.drop_point(1, "main"), None);
        assert_eq!(w.hold(1, "main", &both, || ()), Ok(1));
        // A move by the menu has none.
        assert_eq!(w.drop_point(1, "main"), None);
        // Not from another window, and not a point that is no number.
        w.dropped(1, "side-1", (10.0, 20.0));
        w.dropped(1, "main", (f64::NAN, 20.0));
        w.dropped(1, "main", (10.0, f64::INFINITY));
        assert_eq!(w.drop_point(1, "main"), None);
        w.dropped(1, "main", (-300.5, 20.0));
        assert_eq!(w.drop_point(1, "main"), Some((-300.5, 20.0)));
        assert_eq!(w.drop_point(1, "side-1"), None);
        assert_eq!(w.drop_point(2, "side-1"), None);
        // With the carry the tab has its window, and the point is used up.
        assert_eq!(w.carry(1, "main", "side-2", carry()), Ok(()));
        assert_eq!(w.drop_point(1, "main"), None);
        w.dropped(1, "main", (1.0, 2.0));
        assert_eq!(w.drop_point(1, "main"), None);
        // A hold that ends takes its point with it.
        assert_eq!(w.hold(2, "side-1", &both, || ()), Ok(2));
        w.dropped(2, "side-1", (5.0, 6.0));
        assert!(w.release(2, Some("side-1"), None, |_, _, _| ()));
        assert_eq!(w.hold(2, "side-1", &both, || ()), Ok(3));
        assert_eq!(w.drop_point(2, "side-1"), None);
        // The point is taken only while the tab is held and has no window yet.
        let text = include_str!("windows.rs");
        let code: String = text
            .split("\nmod tests {")
            .next()
            .unwrap_or(text)
            .split_whitespace()
            .collect();
        assert!(code.contains(
            "ifm.to.is_none()&&m.from==from&&at.0.is_finite()&&at.1.is_finite(){m.at=Some(at);}"
        ));
    }

    #[test]
    fn what_a_held_tab_makes_is_kept_in_order_and_goes_back_when_the_hold_ends() {
        let w = Windows::default();
        let open = labels(&["main"]);
        let log = std::cell::RefCell::new(Vec::new());
        w.own(1, "main");
        w.own(2, "main");
        send(&w, 1, "a", &log);
        let turn = w.hold(1, "main", &open, || ()).unwrap();
        send(&w, 1, "b", &log);
        send(&w, 2, "other", &log);
        send(&w, 1, "c", &log);
        // Nothing of the held tab went out; the other tab is not touched.
        assert_eq!(*log.borrow(), ["main:a", "main:other"]);
        // Not by another window's word, and not by an older hold's clock.
        let back = |label: &str, event: &str, value: &Value| {
            log.borrow_mut()
                .push(format!("{label}:{event}:{}", value.as_str().unwrap()));
        };
        assert!(!w.release(1, Some("side-1"), None, back));
        assert!(!w.release(1, None, Some(turn + 1), back));
        assert!(!w.release(2, Some("main"), None, back));
        assert!(w.held_by(1, "main"));
        // The clock of this hold: all of it goes back, in order.
        assert!(w.release(1, None, Some(turn), back));
        assert_eq!(
            log.borrow()[2..],
            ["main:pty-output:b", "main:pty-output:c"]
        );
        assert!(!w.held_by(1, "main"));
        assert!(!w.release(1, None, Some(turn), back));
        // The tab is as it was.
        send(&w, 1, "d", &log);
        assert_eq!(log.borrow().last().unwrap(), "main:d");
        assert_eq!(w.owner(1).as_deref(), Some("main"));
        // By the page's word.
        w.hold(1, "main", &open, || ()).unwrap();
        assert!(w.release(1, Some("main"), None, back));
    }

    #[test]
    fn a_moved_tab_is_in_the_new_window_and_gets_what_was_kept_after_its_screen() {
        let w = Windows::default();
        let open = labels(&["main"]);
        let log = std::cell::RefCell::new(Vec::new());
        w.own(1, "main");
        let turn = w.hold(1, "main", &open, || ()).unwrap();
        send(&w, 1, "a", &log);
        // Only the window that holds the tab hands it over, and not to
        // itself.
        assert_eq!(w.carry(1, "side-1", "side-2", carry()), Err(NOT_HELD));
        assert_eq!(w.carry(1, "main", "main", carry()), Err(NOT_HELD));
        assert_eq!(w.carry(2, "main", "side-1", carry()), Err(NOT_HELD));
        assert_eq!(w.owner(1).as_deref(), Some("main"));
        assert_eq!(w.carry(1, "main", "side-1", carry()), Ok(()));
        assert_eq!(w.owner(1).as_deref(), Some("side-1"));
        // Once.
        assert_eq!(w.carry(1, "main", "side-3", carry()), Err(NOT_HELD));
        assert!(!w.held_by(1, "main"));
        // The hold's clock and the old page's cancel end nothing now.
        let never = |_: &str, _: &str, _: &Value| panic!("nothing goes back");
        assert!(!w.release(1, None, Some(turn), never));
        assert!(!w.release(1, Some("main"), None, never));
        send(&w, 1, "b", &log);
        assert!(log.borrow().is_empty());
        // Not before the new page has the carry, and only for that page.
        let none = |_: &str, _: &Value| panic!("nothing is sent");
        assert!(!w.arrived(1, "side-1", none));
        assert_eq!(w.claim("main"), None);
        assert_eq!(w.claim("side-1"), Some((1, carry())));
        assert_eq!(w.claim("side-1"), None);
        assert!(!w.arrived(1, "main", none));
        assert!(!w.arrived(2, "side-1", none));
        let got = std::cell::RefCell::new(Vec::new());
        assert!(w.arrived(1, "side-1", |event, value| {
            got.borrow_mut()
                .push(format!("{event}:{}", value.as_str().unwrap()));
        }));
        assert_eq!(*got.borrow(), ["pty-output:a", "pty-output:b"]);
        assert!(!w.arrived(1, "side-1", none));
        // From here on the tab's output goes to the new window.
        send(&w, 1, "c", &log);
        assert_eq!(*log.borrow(), ["side-1:c"]);
    }

    #[test]
    fn a_move_that_fails_or_whose_window_closes_leaves_no_tab_in_between() {
        let w = Windows::default();
        let open = labels(&["main"]);
        // The window could not be made: the tab is held in its old window
        // again, and the carry is gone.
        w.own(1, "main");
        w.hold(1, "main", &open, || ()).unwrap();
        w.carry(1, "main", "side-1", carry()).unwrap();
        w.back(1, "side-1", "main");
        assert_eq!(w.owner(1).as_deref(), Some("side-1"));
        w.back(1, "main", "side-2");
        assert_eq!(w.owner(1).as_deref(), Some("side-1"));
        w.back(1, "main", "side-1");
        assert_eq!(w.owner(1).as_deref(), Some("main"));
        assert_eq!(w.claim("side-1"), None);
        assert!(w.held_by(1, "main"));
        assert!(w.release(1, Some("main"), None, |_, _, _| ()));
        // The new window closed before its page drew the tab: the window
        // gives up the tab as any window does, and its shell ends.
        w.hold(1, "main", &open, || ()).unwrap();
        w.carry(1, "main", "side-2", carry()).unwrap();
        assert_eq!(w.gone("main"), Vec::<u32>::new());
        assert_eq!(w.gone("side-2"), vec![1]);
        assert_eq!(w.claim("side-2"), None);
        w.forget(1);
        assert!(!w.arrived(1, "side-2", |_, _| panic!("the tab is gone")));
        // The old window closed while it held the tab: the same.
        w.own(2, "main");
        w.hold(2, "main", &open, || ()).unwrap();
        assert_eq!(w.gone("main"), vec![2]);
        w.forget(2);
        assert!(!w.held_by(2, "main"));
        assert!(!w.release(2, None, None, |_, _, _| panic!("the tab is gone")));
        // A shell that ended takes its move with it, carry and all.
        w.own(3, "main");
        w.hold(3, "main", &open, || ()).unwrap();
        w.carry(3, "main", "side-3", carry()).unwrap();
        w.forget(3);
        assert_eq!(w.claim("side-3"), None);
    }

    #[test]
    fn what_is_kept_has_a_limit_and_the_oldest_goes_first() {
        let w = Windows::default();
        w.own(1, "main");
        w.hold(1, "main", &labels(&["main"]), || ()).unwrap();
        let piece = "x".repeat(1_000_000);
        for n in 0..12 {
            w.route(
                1,
                "pty-output",
                || Some(Value::String(format!("{n}{piece}"))),
                |_| panic!("a held tab sends nothing"),
            );
        }
        // A payload that cannot be made is not kept, and nothing breaks.
        w.route(1, "pty-output", || None, |_| panic!("held"));
        let mut first = Vec::new();
        let mut bytes = 0;
        assert!(w.release(1, None, None, |_, _, value| {
            let text = value.as_str().unwrap();
            first.push(text[..text.len() - piece.len()].to_owned());
            bytes += text.len();
        }));
        assert!(bytes <= MAX_HELD, "{bytes}");
        // The newest are whole and in order.
        assert_eq!(first, ["5", "6", "7", "8", "9", "10", "11"]);
        assert_eq!(MAX_HELD, 8_000_000);
        assert_eq!(
            weight(&serde_json::json!({"id": 1, "data": "abcd"})),
            6 + 8 + 12 + 8
        );
    }

    #[test]
    fn a_carry_has_limits_and_no_part_that_is_not_named() {
        assert!(carry().fits());
        let with = |change: &dyn Fn(&mut Carry)| {
            let mut c = carry();
            change(&mut c);
            c.fits()
        };
        assert!(with(&|c| c.screen = "x".repeat(MAX_SCREEN)));
        assert!(!with(&|c| c.screen = "x".repeat(MAX_SCREEN + 1)));
        assert!(with(&|c| c.screen = String::new()));
        assert!(!with(&|c| c.cols = 0));
        assert!(!with(&|c| c.cols = 1001));
        assert!(!with(&|c| c.rows = 0));
        assert!(!with(&|c| c.rows = 501));
        assert!(with(&|c| c.folder = String::new()));
        assert!(!with(&|c| c.folder = "x".repeat(2049)));
        assert!(with(&|c| c.title = None));
        assert!(!with(&|c| c.title = Some(String::new())));
        assert!(!with(&|c| c.title = Some("x".repeat(1025))));
        assert!(with(&|c| c.role = None));
        for bad in ["", "Host", "host ", "a/b", "<b>", "ho\u{202e}st"] {
            assert!(!with(&|c| c.role = Some(bad.into())), "{bad:?}");
        }
        assert!(!with(&|c| c.role = Some("a".repeat(33))));
        assert!(with(&|c| c.doc = Some("C:\\work\\notes.md".into())));
        assert!(!with(&|c| c.doc = Some("x".repeat(2049))));
        // The person's name for the tab, only in the form that Rust makes.
        assert!(with(&|c| c.name = Some("My build".into())));
        assert!(with(&|c| c.name = Some("n".repeat(40))));
        assert!(!with(&|c| c.name = Some("n".repeat(41))));
        for bad in ["", " Build", "Build ", "a  b", "a\nb", "a\u{202E}b"] {
            assert!(!with(&|c| c.name = Some(bad.into())), "{bad:?}");
        }
        // An agent tab's name, only as `agent_tab.rs` takes one.
        assert!(with(&|c| c.agent = Some("fix-login".into())));
        assert!(with(&|c| c.agent = Some("a".repeat(40))));
        for bad in ["", "-a", "a b", "a/b", "..", "a\rb", "a;b"] {
            assert!(!with(&|c| c.agent = Some(bad.into())), "{bad:?}");
        }
        assert!(!with(&|c| c.agent = Some("a".repeat(41))));
        // The page's names, and nothing more than these parts.
        let json = serde_json::to_value(carry()).unwrap();
        let mut keys: Vec<&str> = json
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["agent", "cols", "doc", "folder", "name", "role", "rows", "screen", "title"]
        );
        assert_eq!(
            serde_json::from_value::<Carry>(json.clone()).unwrap(),
            carry()
        );
        let mut more = json;
        more["label"] = "side-1".into();
        assert!(serde_json::from_value::<Carry>(more).is_err());
        assert_eq!(MAX_SCREEN, 4_000_000);
    }

    #[test]
    fn a_closed_window_gives_up_its_tabs_and_no_others() {
        let w = Windows::default();
        w.own(1, "main");
        w.own(5, "side-1");
        w.own(3, "side-1");
        w.own(4, "side-2");
        w.ready("side-1");
        w.used("side-1");
        assert_eq!(w.gone("side-1"), vec![3, 5]);
        assert_eq!(w.owner(3), None);
        assert_eq!(w.owner(5), None);
        assert_eq!(w.gone("side-1"), Vec::<u32>::new());
        let open = labels(&["main", "side-2"]);
        assert_eq!(w.of(1, &open).as_deref(), Some("main"));
        assert_eq!(w.of(4, &open).as_deref(), Some("side-2"));
        // It is not the window used last any more, and it does not listen.
        w.ready("main");
        assert_eq!(
            w.front(&labels(&["main", "side-1"])).as_deref(),
            Some("main")
        );
    }

    #[test]
    fn what_belongs_to_no_tab_goes_to_the_window_used_last() {
        let w = Windows::default();
        let all = labels(&["main", "side-1", "side-2"]);
        // No page listens yet: nothing is sent, and the start holds it.
        assert_eq!(w.front(&all), None);
        w.ready("main");
        assert_eq!(w.front(&all).as_deref(), Some("main"));
        w.ready("side-2");
        w.used("side-2");
        assert_eq!(w.front(&all).as_deref(), Some("side-2"));
        // Used last, but its page does not listen yet (a new window that
        // loads): the window used before it.
        w.used("side-1");
        assert_eq!(w.front(&all).as_deref(), Some("side-2"));
        w.ready("side-1");
        assert_eq!(w.front(&all).as_deref(), Some("side-1"));
        // Used last, but not open: the window used before it.
        assert_eq!(
            w.front(&labels(&["main", "side-2"])).as_deref(),
            Some("side-2")
        );
        // None that was used is open: the first window, and with no first
        // window the side window with the lowest number.
        assert_eq!(
            w.front(&labels(&["main", "side-10"])).as_deref(),
            Some("main")
        );
        assert_eq!(w.front(&labels(&["side-2"])).as_deref(), Some("side-2"));
        w.ready("side-10");
        assert_eq!(
            w.front(&labels(&["side-10", "side-2"])).as_deref(),
            Some("side-2")
        );
        assert_eq!(w.front(&[]), None);
    }

    /// A tab goes into a window that is open: by the menu item, or let go
    /// on that window's tab strip.
    #[test]
    fn a_tab_goes_into_an_open_window_that_can_take_it() {
        let w = Windows::default();
        let open = labels(&["main", "side-1", "side-2"]);
        let say = || {};
        w.own(1, "main");
        w.own(2, "side-1");
        w.own(3, "side-1");
        w.own(4, "side-2");
        w.ready("main");
        w.ready("side-1");
        w.ready("side-9");
        // Not into its own window, a window that is not open, or one
        // whose page does not listen.
        for no in ["side-1", "side-9", "side-2"] {
            assert_eq!(
                w.hold_for(2, "side-1", &open, Some(no), say),
                Err(NO_TARGET),
                "{no}"
            );
        }
        assert_eq!(w.target(2, "side-1"), None);
        // With every window open no new one can be made, but a tab can
        // still go into one that is there.
        let full = labels(&[
            "main", "side-1", "side-2", "side-3", "side-4", "side-5", "side-6", "side-7",
        ]);
        assert_eq!(w.hold(2, "side-1", &full, say), Err(FULL));
        assert!(w.hold_for(2, "side-1", &full, Some("main"), say).is_ok());
        assert_eq!(w.target(2, "side-1").as_deref(), Some("main"));
        assert_eq!(w.target(2, "main"), None);
        // One tab at a time for a window.
        assert_eq!(
            w.hold_for(3, "side-1", &open, Some("main"), say),
            Err(NO_TARGET)
        );
        // The carry goes to the window that the hold named, and to no
        // other, also when that other window's page listens.
        w.ready("side-2");
        assert_eq!(w.carry(2, "side-1", "side-2", carry()), Err(NO_TARGET));
        assert_eq!(w.owner(2).as_deref(), Some("side-1"));
        assert_eq!(w.carry(2, "side-1", "main", carry()), Ok(()));
        assert_eq!(w.owner(2).as_deref(), Some("main"));
        assert_eq!(w.target(2, "side-1"), None);
        // No window gets a second carry while one waits for its page.
        assert!(w.hold(4, "side-2", &open, say).is_ok());
        assert_eq!(w.carry(4, "side-2", "main", carry()), Err(NO_TARGET));
        assert_eq!(w.owner(4).as_deref(), Some("side-2"));
        assert_eq!(
            w.hold_for(3, "side-1", &open, Some("main"), say),
            Err(NO_TARGET)
        );
        assert!(w.claim("side-1").is_none());
        assert_eq!(w.claim("main").map(|(tab, _)| tab), Some(2));
        assert!(w.claim("main").is_none());
        assert!(w.arrived(2, "main", |_, _| {}));
        // Then the next tab can go there.
        assert!(w.hold_for(3, "side-1", &open, Some("main"), say).is_ok());
        // The window closed before the carry came: the tab stays.
        w.gone("main");
        assert_eq!(w.carry(3, "side-1", "main", carry()), Err(NO_TARGET));
        assert_eq!(w.owner(3).as_deref(), Some("side-1"));
        // A move to a new window names no window, and its carry goes to
        // the new one.
        let w = Windows::default();
        w.own(1, "main");
        w.own(2, "main");
        assert!(w.hold(1, "main", &open, say).is_ok());
        assert_eq!(w.target(1, "main"), None);
        assert_eq!(w.carry(1, "main", "side-3", carry()), Ok(()));
        // The new window takes no second tab before the first is drawn.
        let more = labels(&["main", "side-3"]);
        w.ready("main");
        w.ready("side-3");
        assert_eq!(w.claim("side-3").map(|(tab, _)| tab), Some(1));
        assert_eq!(
            w.hold_for(2, "main", &more, Some("side-3"), say),
            Err(NO_TARGET)
        );
        assert!(w.arrived(1, "side-3", |_, _| {}));
        assert!(w.hold_for(2, "main", &more, Some("side-3"), say).is_ok());
    }

    #[test]
    fn a_dropped_tab_joins_the_window_whose_strip_is_under_it() {
        let place = |label: &str, x: f64, y: f64, scale: f64| Place {
            label: label.to_owned(),
            x,
            y,
            w: 1000.0,
            h: 700.0,
            scale,
        };
        let a = place("side-1", 100.0, 100.0, 1.0);
        // The band: the window's width, and JOIN_BAND down from its top.
        assert!(in_band((100.0, 100.0), &a));
        assert!(in_band((1099.0, 219.0), &a));
        assert!(!in_band((1100.0, 150.0), &a));
        assert!(!in_band((99.0, 150.0), &a));
        assert!(!in_band((500.0, 99.0), &a));
        assert!(!in_band((500.0, 220.0), &a));
        // The band is in the window's own scale.
        let b = place("side-2", 0.0, 0.0, 2.0);
        assert!(in_band((10.0, 239.0), &b));
        assert!(!in_band((10.0, 240.0), &b));
        // It is never higher than the window.
        let low = Place {
            h: 50.0,
            ..a.clone()
        };
        assert!(in_band((500.0, 149.0), &low));
        assert!(!in_band((500.0, 150.0), &low));
        // A number that is no place gives no band; a scale that is none
        // counts as 1.
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!in_band((bad, 150.0), &a));
            assert!(!in_band((500.0, bad), &a));
            let wide = Place {
                w: bad,
                ..a.clone()
            };
            assert!(!in_band((500.0, 150.0), &wide));
            let scaled = Place {
                scale: bad,
                ..a.clone()
            };
            assert!(in_band((500.0, 150.0), &scaled));
            assert!(!in_band((500.0, 230.0), &scaled));
        }
        let none = Place {
            w: 0.0,
            ..a.clone()
        };
        assert!(!in_band((100.0, 150.0), &none));

        let w = Windows::default();
        let over = [
            place("main", 0.0, 100.0, 1.0),
            place("side-1", 100.0, 100.0, 1.0),
            place("side-2", 5000.0, 5000.0, 1.0),
        ];
        let at = (500.0, 150.0);
        // No page listens: the tab gets a new window.
        assert_eq!(w.pick(at, &over, "side-3"), None);
        for l in ["main", "side-1", "side-2"] {
            w.ready(l);
        }
        // Two bands hold the point: the window used last, and with none
        // used the first one given.
        assert_eq!(w.pick(at, &over, "side-3").as_deref(), Some("main"));
        w.used("side-1");
        assert_eq!(w.pick(at, &over, "side-3").as_deref(), Some("side-1"));
        w.used("side-2");
        assert_eq!(w.pick(at, &over, "side-3").as_deref(), Some("side-1"));
        w.used("main");
        assert_eq!(w.pick(at, &over, "side-3").as_deref(), Some("main"));
        // Never the window that lets the tab go.
        assert_eq!(w.pick(at, &over, "main").as_deref(), Some("side-1"));
        // Below every band, or on no window: a new window.
        assert_eq!(w.pick((500.0, 400.0), &over, "side-3"), None);
        assert_eq!(w.pick((3000.0, 150.0), &over, "side-3"), None);
    }

    #[test]
    fn the_menu_lists_the_other_windows_that_listen() {
        let w = Windows::default();
        let open = labels(&["side-10", "side-2", "main", "side-3", "other"]);
        for l in ["side-10", "side-2", "main", "other"] {
            w.ready(l);
        }
        let pair = |l: &str, t: &str| (l.to_owned(), t.to_owned());
        assert_eq!(
            w.targets("side-2", &open),
            vec![
                pair("main", "Terminal 626"),
                pair("side-10", "Terminal 626 (11)")
            ]
        );
        assert_eq!(
            w.targets("main", &open),
            vec![
                pair("side-2", "Terminal 626 (3)"),
                pair("side-10", "Terminal 626 (11)")
            ]
        );
        assert!(w.targets("main", &labels(&["main"])).is_empty());
        assert_eq!(title_of("main").as_deref(), Some(FIRST_TITLE));
        assert_eq!(title_of("side-1"), Some(side_title(1)));
        assert_eq!(title_of("other"), None);
        // The first window's name is its title in the config.
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        assert_eq!(
            config["app"]["windows"][0]["title"].as_str(),
            Some(FIRST_TITLE)
        );
    }

    /// A second start, an Explorer open and the Agent's request open their
    /// tab in the window used last. When that window closes, the one used
    /// before it is next, not always the first window.
    #[test]
    fn the_window_used_before_is_next_when_the_last_one_closes() {
        let w = Windows::default();
        for l in ["main", "side-1", "side-2"] {
            w.ready(l);
        }
        w.used("main");
        w.used("side-1");
        w.used("side-2");
        w.used("side-1");
        let all = labels(&["main", "side-1", "side-2"]);
        assert_eq!(w.front(&all).as_deref(), Some("side-1"));
        w.gone("side-1");
        assert_eq!(
            w.front(&labels(&["main", "side-2"])).as_deref(),
            Some("side-2")
        );
        // A closed window leaves the order. The first window can open
        // again with its old label: it is then a new window that nobody
        // used yet, and not the one used last.
        w.ready("side-1");
        assert_eq!(w.front(&all).as_deref(), Some("side-2"));
        w.gone("side-1");
        w.gone("side-2");
        assert_eq!(w.front(&labels(&["main"])).as_deref(), Some("main"));
        // A window that comes back to the front is in the order once: many
        // uses of one window do not push the others out.
        let w = Windows::default();
        for l in ["main", "side-1", "side-2"] {
            w.ready(l);
        }
        w.used("side-2");
        for _ in 0..40 {
            w.used("side-1");
        }
        w.gone("side-1");
        assert_eq!(
            w.front(&labels(&["main", "side-2"])).as_deref(),
            Some("side-2")
        );
        // The order has a limit: one label for each window that can be
        // open. The oldest one leaves.
        let w = Windows::default();
        w.ready("old");
        w.used("old");
        for n in 0..=MAX_SIDES {
            w.used(&format!("new-{n}"));
        }
        assert_eq!(w.front(&labels(&["old"])), None);
        let w = Windows::default();
        w.ready("old");
        w.used("old");
        for n in 0..MAX_SIDES {
            w.used(&format!("new-{n}"));
        }
        assert_eq!(w.front(&labels(&["old"])).as_deref(), Some("old"));
    }

    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    /// The code of a file, with no tests.
    fn code(text: &str) -> String {
        packed(text.split("\nmod tests {").next().unwrap_or(text))
    }

    /// Another window's unsaved text does not hold this window's close.
    #[test]
    fn each_window_has_its_own_close_state() {
        let all = crate::edit::Closings::default();
        all.of("main").set_unsaved(true);
        assert!(all.of("main").hold());
        assert!(!all.of("side-1").hold());
        all.of("side-1").set_unsaved(true);
        all.of("main").decided(true);
        assert!(!all.of("main").hold());
        assert!(all.of("side-1").hold());
        // A closed window leaves nothing for the next one with its label.
        all.gone("side-1");
        assert!(!all.of("side-1").hold());
    }

    /// A listener with no target hears every window's events. The page has
    /// one way to listen, and it names the page's own window.
    #[test]
    fn a_page_hears_its_own_window_only() {
        let page = packed(include_str!("../ui/main.js"));
        assert!(page.contains(
            "varHERE=tauri.webviewWindow.getCurrentWebviewWindow().label;functionlisten(name,fn){returntauri.event.listen(name,fn,{target:HERE});}"
        ));
        let call = ["event.", "listen("].concat();
        assert_eq!(page.matches(&call).count(), 1);
        for (name, src) in [
            ("clip.js", include_str!("../ui/clip.js")),
            ("code.js", include_str!("../ui/code.js")),
            ("diagram.js", include_str!("../ui/diagram.js")),
            ("doc.js", include_str!("../ui/doc.js")),
            ("edit.js", include_str!("../ui/edit.js")),
            ("gpu.js", include_str!("../ui/gpu.js")),
            ("keys.js", include_str!("../ui/keys.js")),
            ("link.js", include_str!("../ui/link.js")),
            ("paths.js", include_str!("../ui/paths.js")),
            ("quote.js", include_str!("../ui/quote.js")),
            ("stage.js", include_str!("../ui/stage.js")),
            ("tabmenu.js", include_str!("../ui/tabmenu.js")),
        ] {
            assert!(!src.contains(&call), "{name}");
            assert!(!src.contains("TAURI__.event"), "{name}");
        }
        // The events that the page hears. Two of them are for files over
        // the window and files dropped on it (`file_drop.rs`), two for the
        // tabs that need the person (`needs.rs`), one for what a tab's
        // session says it does (`tab_state.rs`), and one for that session's
        // numbers (`tab_meter.rs`). Two are for the desk (`desk.rs`).
        assert_eq!(page.matches("on(\"").count(), 18);
        assert_eq!(page.matches("listen(\"").count(), 4);
    }

    /// The order for the key that goes to the next tab that needs the
    /// person: the window used last first, and only windows that listen.
    #[test]
    fn the_windows_in_the_order_of_their_use() {
        let held = Windows::default();
        let open: Vec<String> = ["main", "side-1", "side-2", "side-3"]
            .iter()
            .map(|l| (*l).to_owned())
            .collect();
        // No page listens yet.
        assert!(held.order(&open).is_empty());
        for label in ["main", "side-1", "side-2"] {
            held.ready(label);
        }
        // None was used: as the list has them.
        assert_eq!(held.order(&open), ["main", "side-1", "side-2"]);
        held.used("side-2");
        assert_eq!(held.order(&open), ["side-2", "main", "side-1"]);
        held.used("main");
        held.used("side-3");
        // side-3 was used but its page does not listen.
        assert_eq!(held.order(&open), ["main", "side-2", "side-1"]);
        held.ready("side-3");
        assert_eq!(held.order(&open), ["side-3", "main", "side-2", "side-1"]);
        // A window that is not open, and one that went.
        assert_eq!(held.order(&open[..2]), ["main", "side-1"]);
        held.gone("main");
        assert_eq!(held.order(&open), ["side-3", "side-2", "side-1"]);
        assert!(held.order(&[]).is_empty());
    }

    /// The person's key for one more window, and what the smoke run walks.
    #[test]
    fn one_key_opens_a_window_and_no_shell_gets_it() {
        let keys = packed(include_str!("../ui/keys.js"));
        assert!(keys.contains("window:\"Ctrl+Shift+N\","));
        assert!(keys.contains("window:\"Cmd+N\","));
        assert!(keys.contains("if(e.shiftKey&&k===\"n\"&&!e.metaKey)return\"window\";"));
        assert!(keys.contains("if(k===\"t\")return\"new\";if(k===\"n\")return\"window\";"));
        assert_eq!(keys.matches("return\"window\";").count(), 2);
        let smoke = packed(include_str!("../ui/smoke.js"));
        for row in [
            "\"keydowncsNwindow\"",
            "\"keydowncsnwindow\"",
            "\"keydowncn-\"",
            "\"keydowncsaN-\"",
            "\"keydowncsmN-\"",
            "\"keydownmnwindow\"",
            "\"keydownmsN-\"",
            "\"keydowncsN-\"",
            "\"keydownmcn-\"",
            "\"keydownman-\"",
        ] {
            assert_eq!(smoke.matches(row).count(), 1, "{row}");
        }
        // A window action: the key stops in the page.
        let page = packed(include_str!("../ui/main.js"));
        assert!(page.contains("elseif(which===\"window\")newWindow();"));
    }

    #[test]
    fn a_tab_is_owned_before_its_shell_starts() {
        let pty = code(include_str!("pty.rs"));
        let at = |needle: &str| pty.find(needle).unwrap_or_else(|| panic!("{needle}"));
        assert_eq!(pty.matches("held.own(id,&label);").count(), 1);
        assert!(at("held.own(id,&label);") < at("spawn_command(cmd)"));
        assert!(at("held.own(id,&label);") < at("emit_tab(&app,id,\"pty-output\""));
        assert!(pty
            .contains("letlabel=owner.map(str::to_owned).or_else(||crate::windows::front(&app));"));
        // A tab that a page asks for is in that page's window.
        let main = code(include_str!("main.rs"));
        assert_eq!(
            main.matches("sessions.spawn(app.clone(),Some(window.label()),")
                .count(),
            3
        );
        assert_eq!(main.matches("sessions.spawn(").count(), 3);
        // A tab for the Agent's request is in the window used last. That
        // window is read once, before anything starts: with no window
        // whose page listens nothing opens, so no shell runs in a tab that
        // nobody can see.
        let link = code(include_str!("agent_link.rs"));
        let open = &link[link.find("fnopen_tab(").expect("open")..];
        let open = &open[..open.find("fnrun_in_tab(").expect("run")];
        let at = |needle: &str| open.find(needle).unwrap_or_else(|| panic!("{needle}"));
        let read = "letwindow=crate::windows::front(app).ok_or_else(||NO_WINDOW.to_owned())?;";
        assert!(at(read) < at("crate::pty::approval_shell_here()"));
        assert!(at(read) < at("sessions.spawn"));
        assert_eq!(link.matches("crate::windows::front(app)").count(), 1);
        assert_eq!(
            link.matches("sessions.spawn(app.clone(),Some(window.as_str()),")
                .count(),
            1
        );
        assert_eq!(
            link.matches("sessions.spawn_with(app.clone(),Some(window.as_str()),")
                .count(),
            1
        );
        assert_eq!(link.matches("sessions.spawn").count(), 2);
        assert!(!open.contains("None,"));
    }

    /// The three senders of this file name one window each.
    #[test]
    fn a_send_from_here_names_its_window() {
        let here = code(include_str!("windows.rs"));
        let to = ["Some(label)=>app.emit", "_to(label,event,payload).is_ok(),"].concat();
        assert_eq!(here.matches(&to).count(), 1);
        assert_eq!(here.matches(&["emit", "_to("].concat()).count(), 3);
        // The items of one request, to the window that `deliver` read.
        let one = ["->bool{app.emit", "_to(label,event,payload).is_ok()}"].concat();
        assert_eq!(here.matches(&one).count(), 1);
        assert!(!here.contains(&["app.em", "it("].concat()));
        // A tab's event: kept while the tab is on its way, else to the
        // tab's window, with one lock from the check to the send.
        assert!(here.contains(
            &[
                "held.route(tab,event,||serde_json::to_value(&payload).ok(),|label|app.emit",
                "_to(label,event,&payload).is_ok(),)"
            ]
            .concat()
        ));
        assert!(here.contains(
            "self.with(|i|{ifletSome(m)=i.moving.get_mut(&tab){ifletSome(value)=kept(){"
        ));
        assert!(here.contains("matchi.owners.get(&tab){Some(label)=>send(label),None=>true,}"));
        // Not once for each piece of output.
        let body = &here[here.find("pubfnemit_tab<").expect("emit_tab")..];
        let body = &body[..body.find("pubfnemit_front<").expect("emit_front")];
        assert!(!body.contains("open(app)") && !body.contains("webview_windows"));
        assert!(here.contains(&["matchfront(app){", &to].concat()));
    }

    #[test]
    fn only_the_mode_and_the_link_go_to_every_window() {
        let send = ["app.em", "it("].concat();
        let main = code(include_str!("main.rs"));
        assert_eq!(main.matches(&send).count(), 2);
        assert_eq!(
            main.matches(&format!("{send}\"broadcast\",&view)")).count(),
            2
        );
        let link = code(include_str!("agent_link.rs"));
        assert_eq!(link.matches(&send).count(), 3);
        for name in ["agent-link", "approval-state", "agent-message"] {
            assert_eq!(link.matches(&format!("{send}\"{name}\",")).count(), 1);
        }
        for (name, src) in [
            ("pty.rs", include_str!("pty.rs")),
            ("stage_inbox.rs", include_str!("stage_inbox.rs")),
            ("stage.rs", include_str!("stage.rs")),
            ("edit.rs", include_str!("edit.rs")),
            ("doc.rs", include_str!("doc.rs")),
        ] {
            assert!(!code(src).contains(".emit("), "{name}");
        }
        // To the tab's window: its output, its end, its Stage events and
        // the bar of the request that it was opened for.
        assert!(link.contains("crate::windows::emit_tab(app,spawned.id,\"approval-open\","));
        // To the window used last: what belongs to no tab.
        assert!(link.contains("crate::windows::emit_front(app,\"terminal-notice\","));
        // The items of one request (a tab, the file beside it, a notice)
        // all go to one window, which `deliver` reads once.
        for name in ["open-tab", "open-doc", "terminal-notice"] {
            assert_eq!(
                main.matches(&format!("windows::emit_window(app,to,\"{name}\","))
                    .count(),
                1,
                "{name}"
            );
        }
        assert_eq!(main.matches("emit_front(").count(), 0);
        // Each window's count of the tabs that need the person in the other
        // windows, and the key that goes on to one of them (`needs.rs`):
        // each to one window by its label.
        assert_eq!(
            main.matches("windows::emit_window(app,label,needs::ELSEWHERE,n);")
                .count(),
            1
        );
        assert_eq!(
            main.matches("windows::emit_window(&app,&to,needs::GO,())")
                .count(),
            1
        );
        // The desk: that some window's tabs changed goes to each window by
        // its label, and a chosen card goes to the window of its tab.
        assert_eq!(
            main.matches("windows::emit_window(app,&label,desk::CHANGED,());")
                .count(),
            1
        );
        assert_eq!(
            main.matches("windows::emit_window(&app,&to,desk::GO,tab)")
                .count(),
            1
        );
        assert_eq!(main.matches("emit_window(").count(), 7);
        // The ask about unsaved text: to the window that is closing.
        assert_eq!(
            main.matches("app.emit_to(window.label(),\"close-asked\",());")
                .count(),
            1
        );
        assert_eq!(main.matches("emit_to(").count(), 1);
    }

    #[test]
    fn a_window_ends_its_own_tabs_and_no_others() {
        let main = code(include_str!("main.rs"));
        assert!(main.contains(
            "tauri::WindowEvent::Destroyed=>{place::gone(window);letapp=window.app_handle();lettabs=app.state::<windows::Windows>().gone(window.label());fortabintabs{end_tab(app,&app.state::<Sessions>(),&app.state::<approval::Approvals>(),tab,);}app.state::<edit::Closings>().gone(window.label());app.state::<stage_inbox::Inbox>().frame().gone(window.label());app.state::<file_drop::Drops>().gone(window.label());ifapp.state::<needs::Needs>().gone(window.label()){tell_needs(app,&windows::open(app));}ifapp.state::<desk::Desk>().gone(window.label()){tell_desk(app);}}"
        ));
        // Every shell ends only when the app does.
        assert_eq!(main.matches("kill_all()").count(), 1);
        assert!(main.contains(
            "fnend_tab(app:&tauri::AppHandle,sessions:&Sessions,approvals:&approval::Approvals,id:u32){sessions.kill(id);app.state::<windows::Windows>().forget(id);"
        ));
        assert!(main.contains(
            "tauri::WindowEvent::Focused(true)=>{letapp=window.app_handle();app.state::<windows::Windows>().used(window.label());}"
        ));
        assert!(main.contains(
            "fnui_ready(app:tauri::AppHandle,window:tauri::WebviewWindow){app.state::<windows::Windows>().ready(window.label());"
        ));
        // Both variants of the start command (macOS has its own).
        assert_eq!(
            main.matches("if!held.takes_launch(window.label()){returnStartup::default();}")
                .count(),
            2
        );
    }

    #[test]
    fn a_window_holds_a_tab_out_of_a_list_or_none() {
        let w = Windows::default();
        w.own(1, "main");
        w.own(2, "side-1");
        assert!(w.held("main", &[1, 2]));
        assert!(w.held("side-1", &[2]));
        assert!(!w.held("side-1", &[1]));
        assert!(!w.held("main", &[]));
        assert!(!w.held("side-2", &[1, 2, 3]));
    }
}
