//! The desk: every tab of every window on one view.
//!
//! A person with several agents at work has tabs in several windows. The
//! desk is one view of all of them (Ctrl+Shift+D, Cmd+Shift+D on macOS):
//! a card for each tab, with its name, its folder, what its session does
//! and since when, and how full the session's context is. A click on a
//! card goes to that tab, in whichever window it is.
//!
//! Each window's page knows its own tabs only (`ui/desk.js`). It says what
//! they are, and this file keeps the last report of each window, so the
//! view in one window can show the tabs of all.
//!
//! **A card holds no text of a session.** No title that a program set, no
//! message, no prompt and no command comes here. A card's name is the one
//! that the person gave the tab, the name of an agent tab, or the last
//! part of the folder: the page picks it (`ui/desk.js`), and this file
//! takes plain text of a short length and nothing else.
//!
//! **The desk does not open on air.** A card names a folder, and a desk
//! shows every window's folders at once. [`Desk::list`] is asked only
//! while broadcast mode is off (`desk_list` in `main.rs`), and the page
//! closes the view when the app goes on air.
//!
//! This file touches no file and starts no program. The count of changed
//! files on a card comes from the changes view's own command
//! (`changes.rs`), which the page asks for each folder when the desk
//! opens.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

/// The most cards in one window's report.
pub const MAX_CARDS: usize = 64;

/// The most windows with a report: the first window and the side windows.
pub const MAX_WINDOWS: usize = crate::windows::MAX_SIDES + 1;

/// The most characters of a card's name.
pub const MAX_NAME: usize = 64;

/// The most characters of a card's folder.
pub const MAX_FOLDER: usize = 400;

/// The event that tells a window that some window's tabs changed.
pub const CHANGED: &str = "desk-changed";

/// The event that sends a window to one of its tabs.
pub const GO: &str = "desk-go";

/// What the desk says while broadcast mode is on.
pub const ON_AIR: &str = "The desk does not open on air.";

/// What a tab's session does. A tab with no such word is at rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// The session works.
    Working,
    /// The session asks the person.
    Asks,
    /// The session's turn ended.
    Done,
    /// The tab's shell ended.
    Ended,
}

/// One tab, as its window's page says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Card {
    /// The tab's number.
    pub tab: u32,
    /// The name: the person's, an agent tab's, or the folder's last part.
    pub name: String,
    /// The tab's folder, when it has one.
    pub folder: Option<String>,
    /// The name of an agent tab (`agent_tab.rs`).
    pub agent: Option<String>,
    /// What the session does.
    pub state: Option<State>,
    /// When that state began, in ms since 1970.
    pub since: Option<u64>,
    /// How full the session's context is, 0 to 100 (`tab_meter.rs`).
    pub percent: Option<u8>,
    /// The tab in front in its window.
    pub front: bool,
}

/// True for text that a card may show: no control character, and at most
/// `max` characters.
fn plain(text: &str, max: usize) -> bool {
    text.chars().count() <= max && !text.chars().any(char::is_control)
}

impl Card {
    /// True for a card that the desk may keep.
    pub fn fits(&self) -> bool {
        !self.name.trim().is_empty()
            && plain(&self.name, MAX_NAME)
            && self
                .folder
                .as_deref()
                .is_none_or(|f| !f.is_empty() && plain(f, MAX_FOLDER))
            && self.agent.as_deref().is_none_or(crate::agent_tab::name_ok)
            && self.percent.is_none_or(|p| p <= 100)
            && (self.state.is_some() || self.since.is_none())
    }
}

/// The cards of one window, for the view.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// The window's label.
    pub window: String,
    /// The window's name for the person.
    pub title: String,
    /// True for the window that asked.
    pub here: bool,
    /// Its tabs, in the order of its strip.
    pub cards: Vec<Card>,
}

/// The last report of each window.
#[derive(Default)]
pub struct Desk(Mutex<HashMap<String, Vec<Card>>>);

impl Desk {
    fn with<T>(&self, f: impl FnOnce(&mut HashMap<String, Vec<Card>>) -> T) -> T {
        let mut rows = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut rows)
    }

    /// A window's report. At most `MAX_CARDS` are read; a card is kept
    /// when it fits, when `owns` says that its tab is in that window, and
    /// once for each tab. At most one card is the tab in front: the first
    /// that says so. True when the report changed what is kept.
    pub fn report(&self, label: &str, cards: Vec<Card>, owns: impl Fn(u32) -> bool) -> bool {
        let mut kept: Vec<Card> = Vec::new();
        let mut front = false;
        for mut card in cards.into_iter().take(MAX_CARDS) {
            if !card.fits() || !owns(card.tab) || kept.iter().any(|k| k.tab == card.tab) {
                continue;
            }
            card.front = card.front && !front;
            front = front || card.front;
            kept.push(card);
        }
        self.with(|rows| {
            if kept.is_empty() {
                return rows.remove(label).is_some();
            }
            if rows.get(label) == Some(&kept) {
                return false;
            }
            if !rows.contains_key(label) && rows.len() >= MAX_WINDOWS {
                return false;
            }
            rows.insert(label.to_owned(), kept);
            true
        })
    }

    /// The window is gone. True when it had a report.
    pub fn gone(&self, label: &str) -> bool {
        self.with(|rows| rows.remove(label).is_some())
    }

    /// The cards of the windows in `order`, for the window `asks`: its own
    /// row first, then the others as `order` has them. A window with no
    /// report, or with no name for the person, is left out.
    pub fn list(&self, asks: &str, order: &[String]) -> Vec<Row> {
        let mut list: Vec<Row> = self.with(|rows| {
            order
                .iter()
                .filter_map(|label| {
                    Some(Row {
                        window: label.clone(),
                        title: crate::windows::title_of(label)?,
                        here: label == asks,
                        cards: rows.get(label)?.clone(),
                    })
                })
                .collect()
        });
        // A stable sort: the other windows keep their order.
        list.sort_by_key(|row| !row.here);
        list
    }

    /// True when the desk has a card for this tab in this window.
    pub fn has(&self, label: &str, tab: u32) -> bool {
        self.with(|rows| {
            rows.get(label)
                .is_some_and(|cards| cards.iter().any(|c| c.tab == tab))
        })
    }
}

#[cfg(test)]
mod tests;
