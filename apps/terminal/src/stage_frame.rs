//! The word of the Stage's state frame: what the tab in front does, as one
//! of four words. The page draws the word and a frame in its colour
//! (`ui/stage.js`); no text of a program is part of it.
//!
//! The word comes from the page's report for the tally file
//! (`broadcast/tally.rs`): the same booleans, the tab's number, and two
//! counts for its bell. So the frame and the tally file cannot disagree
//! about what a tab does.
//!
//! - NEEDS A HUMAN: an approval bar waits, the tab's mark is "asks", or the
//!   tab rang its bell right after work and nobody has touched it since.
//!   The bell of the tab in front counts here; `attention.rs` gives such a
//!   tab no mark, because the person looks at it. A viewer does not.
//! - WORKING: the tab's title says that it works.
//! - DONE: work ended in the last minute, or the tab rang its idle bell.
//! - WAITING: none of these.
//!
//! A word stays for at least [`HOLD_MS`]. A state that comes and goes inside
//! that time is never shown, so the frame cannot flicker on a stream.

use crate::attention::{self, Kind, Mark, Signal};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

/// A word stays this long before another takes its place.
pub const HOLD_MS: u64 = 3_000;
/// After work ends, the word is DONE for this long. Claude Code's idle bell
/// comes at the same moment and keeps the word.
pub const DONE_MS: u64 = 60_000;

/// The only words the frame can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Word {
    Working,
    Waiting,
    /// It needs a person.
    Human,
    Done,
}

/// What the page says about the tab in front.
#[derive(Clone, Copy, Debug)]
pub struct Front {
    /// The tab's number. None with no tab.
    pub tab: Option<u32>,
    pub working: bool,
    /// The tab's mark is "asks", or its approval bar waits.
    pub asks: bool,
    /// How many times the tab rang its bell.
    pub rings: u32,
    /// The value of `rings` when the person last touched the tab.
    pub seen_rings: u32,
}

/// What the page gets when the word changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Said {
    pub tab: u32,
    /// Always `frame`.
    pub event: &'static str,
    pub state: Word,
}

/// The word. A need for a person wins over work, and work over its end.
pub fn word_of(human: bool, working: bool, done: bool) -> Word {
    if human {
        Word::Human
    } else if working {
        Word::Working
    } else if done {
        Word::Done
    } else {
        Word::Waiting
    }
}

/// What is known of the tab in front.
#[derive(Default)]
struct Seen {
    tab: Option<u32>,
    working: bool,
    asks: bool,
    /// When the tab last worked, in ms.
    worked_at: Option<u64>,
    /// When its work ended.
    ended_at: Option<u64>,
    rings: u32,
    /// The mark of its bell, by the rule of `attention.rs` for a tab that
    /// nobody looks at.
    mark: Option<Mark>,
    /// The word on the page, and since when.
    shown: Option<(Word, u64)>,
}

impl Seen {
    fn report(&mut self, front: Front, now: u64) {
        if front.tab != self.tab {
            // Another tab came to the front: nothing of the last one counts,
            // and its bells so far are not this moment's.
            *self = Seen {
                tab: front.tab,
                rings: front.rings,
                ..Seen::default()
            };
        }
        if front.tab.is_none() {
            return;
        }
        let started = front.working && !self.working;
        if front.working {
            self.worked_at = Some(now);
            self.ended_at = None;
        } else if self.working {
            self.worked_at = Some(now);
            self.ended_at = Some(now);
        }
        let signal = |mark, signal| attention::next(mark, signal, now, false, self.worked_at);
        if front.rings != self.rings {
            self.mark = signal(self.mark, Signal::Bell);
        }
        if front.seen_rings == front.rings {
            self.mark = signal(self.mark, Signal::Touched);
        }
        if started {
            // The session went on by itself.
            self.mark = signal(self.mark, Signal::Working);
        }
        self.rings = front.rings;
        self.working = front.working;
        self.asks = front.asks;
    }

    fn wanted(&self, now: u64) -> Word {
        let bell = self.mark.map(|m| m.kind);
        let ended = self
            .ended_at
            .is_some_and(|t| now.saturating_sub(t) < DONE_MS);
        word_of(
            self.asks || bell == Some(Kind::Asks),
            self.working,
            ended || bell == Some(Kind::Done),
        )
    }

    fn tick(&mut self, now: u64) -> Option<Said> {
        let tab = self.tab?;
        let wanted = self.wanted(now);
        match self.shown {
            Some((word, _)) if word == wanted => None,
            Some((_, since)) if now.saturating_sub(since) < HOLD_MS => None,
            _ => {
                self.shown = Some((wanted, now));
                Some(Said {
                    tab,
                    event: "frame",
                    state: wanted,
                })
            }
        }
    }
}

/// The most windows with a frame: the first window and the side windows.
pub const MAX_WINDOWS: usize = crate::windows::MAX_SIDES + 1;

/// The frame's state, one for each window: each window has its own tab in
/// front and its own Stage, so the report of one window never changes the
/// word of another. Off air nothing is kept and nothing is said.
#[derive(Default)]
pub struct Frame(Mutex<BTreeMap<String, Seen>>);

impl Frame {
    fn seen(&self) -> MutexGuard<'_, BTreeMap<String, Seen>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The report of a window's page. `on` comes from the switch and
    /// `window` from the framework, never from the page.
    pub fn report(&self, on: bool, window: &str, front: Front, now: u64) {
        if !on {
            return;
        }
        let mut all = self.seen();
        if !all.contains_key(window) && all.len() >= MAX_WINDOWS {
            return;
        }
        all.entry(window.to_owned()).or_default().report(front, now);
    }

    /// One look of the reader's loop: the word of each window whose word
    /// changes.
    pub fn tick(&self, on: bool, now: u64) -> Vec<Said> {
        if !on {
            return Vec::new();
        }
        self.seen()
            .values_mut()
            .filter_map(|seen| seen.tick(now))
            .collect()
    }

    /// After a switch of the mode: the next report starts new.
    pub fn switched(&self, was_on: bool, on: bool) {
        if was_on != on {
            self.seen().clear();
        }
    }

    /// The window is gone: nothing of it is kept.
    pub fn gone(&self, window: &str) {
        self.seen().remove(window);
    }

    #[cfg(test)]
    fn tab_of(&self, window: &str) -> Option<u32> {
        self.seen().get(window).and_then(|seen| seen.tab)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u64 = 1_800_000_000_000;

    fn front(working: bool, asks: bool) -> Front {
        Front {
            tab: Some(7),
            working,
            asks,
            rings: 0,
            seen_rings: 0,
        }
    }

    fn rang(working: bool, rings: u32, seen_rings: u32) -> Front {
        Front {
            rings,
            seen_rings,
            ..front(working, false)
        }
    }

    fn said(state: Word) -> Option<Said> {
        Some(Said {
            tab: 7,
            event: "frame",
            state,
        })
    }

    /// A report and a look at the same moment.
    fn step(seen: &mut Seen, front: Front, now: u64) -> Option<Said> {
        seen.report(front, now);
        seen.tick(now)
    }

    #[test]
    fn the_word_is_one_of_four_and_a_need_for_a_person_wins() {
        for (human, working, done, word) in [
            (false, false, false, Word::Waiting),
            (false, false, true, Word::Done),
            (false, true, false, Word::Working),
            (false, true, true, Word::Working),
            (true, false, false, Word::Human),
            (true, false, true, Word::Human),
            (true, true, false, Word::Human),
            (true, true, true, Word::Human),
        ] {
            assert_eq!(word_of(human, working, done), word);
        }
    }

    #[test]
    fn the_first_word_shows_at_once_and_a_word_holds_3_s() {
        let mut seen = Seen::default();
        assert_eq!(step(&mut seen, front(false, false), T), said(Word::Waiting));
        // Work starts 1 s on: the word waits for the hold.
        assert_eq!(step(&mut seen, front(true, false), T + 1_000), None);
        assert_eq!(seen.tick(T + 2_999), None);
        assert_eq!(seen.tick(T + 3_000), said(Word::Working));
        // The new word has its own 3 s.
        assert_eq!(step(&mut seen, front(true, true), T + 3_100), None);
        assert_eq!(seen.tick(T + 5_999), None);
        assert_eq!(seen.tick(T + 6_000), said(Word::Human));
        // The same word again says nothing.
        assert_eq!(seen.tick(T + 60_000), None);
    }

    #[test]
    fn a_state_that_comes_and_goes_inside_the_hold_is_never_shown() {
        let mut seen = Seen::default();
        assert_eq!(step(&mut seen, front(true, false), T), said(Word::Working));
        // A question for 1 s, answered.
        assert_eq!(step(&mut seen, front(true, true), T + 500), None);
        assert_eq!(step(&mut seen, front(true, false), T + 1_500), None);
        for at in [T + 3_000, T + 4_000, T + 30_000] {
            assert_eq!(seen.tick(at), None, "{at}");
        }
        // Three changes inside one hold: the last one shows, the others never.
        let mut seen = Seen::default();
        step(&mut seen, front(false, false), T);
        step(&mut seen, front(true, false), T + 100);
        step(&mut seen, front(true, true), T + 200);
        step(&mut seen, front(true, false), T + 300);
        assert_eq!(seen.tick(T + 3_000), said(Word::Working));
    }

    #[test]
    fn done_shows_for_a_minute_after_work_and_then_waiting() {
        let mut seen = Seen::default();
        assert_eq!(step(&mut seen, front(true, false), T), said(Word::Working));
        assert_eq!(
            step(&mut seen, front(false, false), T + 10_000),
            said(Word::Done)
        );
        // The 5 s beat of the page changes nothing.
        for at in (15_000..70_000).step_by(5_000) {
            assert_eq!(step(&mut seen, front(false, false), T + at), None, "{at}");
        }
        assert_eq!(seen.tick(T + 69_999), None);
        assert_eq!(seen.tick(T + 70_000), said(Word::Waiting));
        // A tab that never worked waits.
        let mut seen = Seen::default();
        assert_eq!(step(&mut seen, front(false, false), T), said(Word::Waiting));
        assert_eq!(seen.tick(T + 600_000), None);
    }

    #[test]
    fn work_that_starts_again_ends_done() {
        let mut seen = Seen::default();
        step(&mut seen, front(true, false), T);
        assert_eq!(
            step(&mut seen, front(false, false), T + 5_000),
            said(Word::Done)
        );
        assert_eq!(
            step(&mut seen, front(true, false), T + 9_000),
            said(Word::Working)
        );
        // It ended once more: the minute starts from this end.
        assert_eq!(
            step(&mut seen, front(false, false), T + 20_000),
            said(Word::Done)
        );
        assert_eq!(seen.tick(T + 79_999), None);
        assert_eq!(seen.tick(T + 80_000), said(Word::Waiting));
    }

    #[test]
    fn the_front_tab_s_bell_right_after_work_needs_a_human() {
        let mut seen = Seen::default();
        step(&mut seen, rang(true, 0, 0), T);
        // Work stops and the bell rings: a question.
        assert_eq!(
            step(&mut seen, rang(false, 1, 0), T + 5_000),
            said(Word::Human)
        );
        // It stays while nobody touches the tab, also past the minute.
        assert_eq!(step(&mut seen, rang(false, 1, 0), T + 300_000), None);
        // The idle bell that follows keeps the question.
        assert_eq!(step(&mut seen, rang(false, 2, 0), T + 301_000), None);
        // A touch ends it. The work ended long ago: the tab waits.
        assert_eq!(
            step(&mut seen, rang(false, 2, 2), T + 302_000),
            said(Word::Waiting)
        );
    }

    #[test]
    fn a_bell_long_after_work_is_done_until_a_touch() {
        let mut seen = Seen::default();
        step(&mut seen, rang(true, 0, 0), T);
        step(&mut seen, rang(false, 0, 0), T + 5_000);
        // Claude Code's idle bell, 60 s after the turn ended.
        assert_eq!(step(&mut seen, rang(false, 1, 0), T + 65_000), None);
        assert_eq!(seen.tick(T + 600_000), None);
        assert_eq!(seen.shown, Some((Word::Done, T + 5_000)));
        assert_eq!(
            step(&mut seen, rang(false, 1, 1), T + 601_000),
            said(Word::Waiting)
        );
        // A program that never worked and rings: done, not a question.
        let mut seen = Seen::default();
        step(&mut seen, rang(false, 0, 0), T);
        assert_eq!(
            step(&mut seen, rang(false, 1, 0), T + 4_000),
            said(Word::Done)
        );
    }

    #[test]
    fn a_bell_and_a_touch_in_one_report_leave_no_mark() {
        let mut seen = Seen::default();
        step(&mut seen, rang(true, 0, 0), T);
        seen.report(rang(false, 1, 1), T + 4_000);
        assert_eq!(seen.mark, None);
        assert_eq!(seen.tick(T + 4_000), said(Word::Done));
    }

    #[test]
    fn a_session_that_goes_on_by_itself_ends_the_question() {
        let mut seen = Seen::default();
        step(&mut seen, rang(true, 0, 0), T);
        assert_eq!(
            step(&mut seen, rang(false, 1, 0), T + 5_000),
            said(Word::Human)
        );
        // The spinner's last frame, inside the grace of `attention.rs`: the
        // question stays.
        seen.report(rang(true, 1, 0), T + 5_000 + attention::GRACE_MS - 1);
        seen.report(rang(false, 1, 0), T + 5_000 + attention::GRACE_MS);
        assert!(seen.mark.is_some());
        // Work starts again with no touch (an answer from another place).
        assert_eq!(
            step(&mut seen, rang(true, 1, 0), T + 20_000),
            said(Word::Working)
        );
        assert_eq!(seen.mark, None);
        // Work that only goes on is no new start: a bell in it stays.
        seen.report(rang(true, 2, 0), T + 30_000);
        seen.report(rang(true, 2, 0), T + 35_000);
        seen.report(rang(true, 2, 0), T + 40_000);
        assert_eq!(seen.mark.map(|m| m.kind), Some(Kind::Asks));
    }

    #[test]
    fn another_tab_in_front_shows_its_word_at_once_and_starts_new() {
        let mut seen = Seen::default();
        step(&mut seen, rang(true, 3, 0), T);
        step(&mut seen, rang(false, 4, 0), T + 5_000);
        assert_eq!(seen.shown.map(|s| s.0), Some(Word::Human));
        // Tab 9 comes to the front 1 s on, with bells from before.
        let other = Front {
            tab: Some(9),
            working: false,
            asks: false,
            rings: 6,
            seen_rings: 2,
        };
        assert_eq!(
            step(&mut seen, other, T + 6_000),
            Some(Said {
                tab: 9,
                event: "frame",
                state: Word::Waiting,
            })
        );
        assert_eq!(seen.mark, None);
        // A new bell of tab 9 counts.
        let again = Front { rings: 7, ..other };
        seen.report(again, T + 7_000);
        assert!(seen.mark.is_some());
    }

    #[test]
    fn with_no_tab_nothing_is_said() {
        let mut seen = Seen::default();
        let none = Front {
            tab: None,
            ..front(true, true)
        };
        assert_eq!(step(&mut seen, none, T), None);
        assert_eq!(seen.tick(T + 10_000), None);
        // After a tab, no tab: the word of the old tab is forgotten.
        step(&mut seen, front(true, false), T + 11_000);
        assert_eq!(step(&mut seen, none, T + 12_000), None);
        assert_eq!(
            step(&mut seen, front(true, false), T + 12_500),
            said(Word::Working)
        );
    }

    #[test]
    fn a_clock_that_goes_back_does_not_break_the_hold() {
        let mut seen = Seen::default();
        step(&mut seen, front(true, false), T);
        assert_eq!(step(&mut seen, front(false, false), T - 50_000), None);
        assert_eq!(seen.tick(T + 3_000), said(Word::Done));
    }

    #[test]
    fn off_air_nothing_is_kept_and_a_switch_starts_new() {
        let frame = Frame::default();
        let one = |word| said(word).into_iter().collect::<Vec<_>>();
        frame.report(false, "main", front(true, true), T);
        assert_eq!(frame.tab_of("main"), None);
        assert!(frame.seen().is_empty());
        assert_eq!(frame.tick(false, T), Vec::new());
        assert_eq!(frame.tick(true, T), Vec::new());

        frame.report(true, "main", front(true, false), T);
        assert_eq!(frame.tick(true, T), one(Word::Working));
        // The look says nothing off air, whatever is kept.
        frame.report(true, "main", front(true, true), T + 5_000);
        assert_eq!(frame.tick(false, T + 5_000), Vec::new());
        // No change of the mode: the word is kept.
        frame.switched(true, true);
        assert_eq!(frame.tab_of("main"), Some(7));
        frame.switched(true, false);
        assert_eq!(frame.tab_of("main"), None);
        assert!(frame.seen().is_empty());
        assert_eq!(frame.tick(true, T + 9_000), Vec::new());
        // On again: the first report shows at once.
        frame.switched(false, true);
        frame.report(true, "main", front(false, false), T + 10_000);
        assert_eq!(frame.tick(true, T + 10_000), one(Word::Waiting));
    }

    /// Two windows report at the same pace, each its own tab in front. One
    /// shared state would start new at every report and never hold a word.
    #[test]
    fn each_window_has_its_own_word() {
        let frame = Frame::default();
        let other = Front {
            tab: Some(9),
            ..front(false, true)
        };
        let words = |list: Vec<Said>| list.iter().map(|s| (s.tab, s.state)).collect::<Vec<_>>();
        frame.report(true, "main", front(true, false), T);
        frame.report(true, "side-1", other, T);
        // In the order of the labels.
        assert_eq!(
            words(frame.tick(true, T)),
            vec![(7, Word::Working), (9, Word::Human)]
        );
        // Report after report, each window keeps what it knows.
        for step in 1..=20 {
            let now = T + step * 250;
            frame.report(true, "main", front(true, false), now);
            frame.report(true, "side-1", other, now);
            assert_eq!(frame.tick(true, now), Vec::new(), "{step}");
        }
        assert_eq!(frame.tab_of("main"), Some(7));
        assert_eq!(frame.tab_of("side-1"), Some(9));
        // The end of work in one window is that window's word only, and it
        // is DONE because the window still knows that the tab worked.
        frame.report(true, "main", front(false, false), T + 6_000);
        frame.report(true, "side-1", other, T + 6_000);
        assert_eq!(words(frame.tick(true, T + 6_000)), vec![(7, Word::Done)]);
        // A window that is gone says nothing more, and the other goes on.
        frame.gone("main");
        assert_eq!(frame.tab_of("main"), None);
        assert_eq!(frame.tab_of("side-1"), Some(9));
        let free = Front {
            tab: Some(9),
            ..front(false, false)
        };
        frame.report(true, "side-1", free, T + 10_000);
        assert_eq!(
            words(frame.tick(true, T + 10_000)),
            vec![(9, Word::Waiting)]
        );
    }

    /// No more frames than windows, whatever the label.
    #[test]
    fn at_most_one_frame_for_each_window_that_can_be_open() {
        assert_eq!(MAX_WINDOWS, 8);
        let frame = Frame::default();
        for n in 0..20 {
            frame.report(true, &format!("side-{n}"), front(true, false), T);
        }
        assert_eq!(frame.seen().len(), MAX_WINDOWS);
        assert_eq!(frame.tick(true, T).len(), MAX_WINDOWS);
        // A window that has a frame still reports, and a place comes free
        // when a window goes.
        frame.report(true, "side-0", front(false, true), T + 4_000);
        assert_eq!(frame.tick(true, T + 4_000).len(), 1);
        frame.report(true, "main", front(true, false), T + 4_000);
        assert_eq!(frame.tab_of("main"), None);
        frame.gone("side-3");
        frame.report(true, "main", front(true, false), T + 4_000);
        assert_eq!(frame.tab_of("main"), Some(7));
    }

    /// What the page reads.
    #[test]
    fn the_word_goes_to_the_page_as_its_own_event() {
        for (word, text) in [
            (Word::Working, "working"),
            (Word::Waiting, "waiting"),
            (Word::Human, "human"),
            (Word::Done, "done"),
        ] {
            assert_eq!(
                serde_json::to_string(&said(word).unwrap()).unwrap(),
                format!(r#"{{"tab":7,"event":"frame","state":"{text}"}}"#)
            );
        }
    }

    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    /// The word is an enum and the event holds no text of a tab.
    #[test]
    fn no_text_of_a_tab_can_be_part_of_the_frame() {
        let code = include_str!("stage_frame.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap();
        let code = packed(code);
        assert!(code.contains("pubstructSaid{pubtab:u32,"));
        assert!(code.contains("pubstate:Word,}"));
        // The one text in the file is the label of a window, which the
        // framework gives: the key of the frames, and no part of an event.
        assert!(code.contains("pubstructFrame(Mutex<BTreeMap<String,Seen>>);"));
        assert_eq!(code.matches("String").count(), 2);
        assert_eq!(code.matches("window:&str").count(), 2);
        assert_eq!(code.matches("&str").count(), 2);
        assert!(code.contains("pubconstHOLD_MS:u64=3_000;"));
    }
}
