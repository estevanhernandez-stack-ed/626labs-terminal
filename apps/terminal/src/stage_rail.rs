//! The limit of the Stage's work rail. On the rail each tool call of an agent
//! is one small cell (`ui/stage.js`). An agent can start many calls in a
//! moment, and a cell for each would flicker on a stream. So a tab gets at
//! most one new cell in [`EVERY`]; the calls that start sooner are counted,
//! and the page shows the count beside the last cell.
//!
//! A counted call has no cell, so its end is not sent. Its failure is sent:
//! the page marks the count.

use crate::stage_frame::Said;
use crate::stage_hook::Event;
use crate::stage_inbox::Card;
use serde::Serialize;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// A tab gets at most one new cell in this time.
pub const EVERY: Duration = Duration::from_millis(800);
/// The most tabs that are tracked. The one that was new first goes first.
const MAX_TABS: usize = 64;
/// The most counted calls of one tab whose end is still waited for.
const MAX_HIDDEN: usize = 256;

/// The calls of a tab that started with no cell, since its last cell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct More {
    pub tab: u32,
    /// Always `toolMore`.
    pub event: &'static str,
    pub count: u32,
}

/// What the page gets as one `stage` event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Shown {
    Card(Card),
    More(More),
    /// The word of the state frame (`stage_frame.rs`).
    Frame(Said),
}

impl Shown {
    /// The tab of the event: it goes to that tab's window (`windows.rs`).
    pub fn tab(&self) -> u32 {
        match self {
            Shown::Card(card) => card.tab,
            Shown::More(more) => more.tab,
            Shown::Frame(said) => said.tab,
        }
    }
}

struct Tab {
    tab: u32,
    /// When the tab's last cell came.
    cell: Instant,
    /// The calls counted since then.
    more: u32,
    /// The ids of counted calls that have not ended.
    hidden: VecDeque<String>,
}

impl Tab {
    /// Takes `id` out of the counted calls. True when it was one.
    fn was_hidden(&mut self, id: Option<&String>) -> bool {
        let at = id.and_then(|id| self.hidden.iter().position(|h| h == id));
        at.is_some_and(|at| self.hidden.remove(at).is_some())
    }
}

/// The limit, for every tab.
#[derive(Default)]
pub struct Rail {
    /// The oldest first.
    tabs: Vec<Tab>,
}

impl Rail {
    /// Takes the cards of one look, in their order, and gives what the page
    /// gets. A message passes as it is.
    pub fn step(&mut self, cards: Vec<Card>, now: Instant) -> Vec<Shown> {
        cards
            .into_iter()
            .filter_map(|card| self.one(card, now))
            .collect()
    }

    fn one(&mut self, card: Card, now: Instant) -> Option<Shown> {
        match &card.event {
            Event::ToolStart { tool_use_id, .. } => {
                let Some(tab) = self.tabs.iter_mut().find(|t| t.tab == card.tab) else {
                    self.add(card.tab, now);
                    return Some(Shown::Card(card));
                };
                if now.saturating_duration_since(tab.cell) >= EVERY {
                    tab.cell = now;
                    tab.more = 0;
                    return Some(Shown::Card(card));
                }
                tab.more = tab.more.saturating_add(1);
                if let Some(id) = tool_use_id {
                    if tab.hidden.len() >= MAX_HIDDEN {
                        tab.hidden.pop_front();
                    }
                    tab.hidden.push_back(id.clone());
                }
                Some(Shown::More(More {
                    tab: tab.tab,
                    event: "toolMore",
                    count: tab.more,
                }))
            }
            Event::ToolEnd { tool_use_id, .. } => {
                let hidden = self.hidden(card.tab, tool_use_id.as_ref());
                (!hidden).then_some(Shown::Card(card))
            }
            Event::ToolFailed { tool_use_id, .. } => {
                self.hidden(card.tab, tool_use_id.as_ref());
                Some(Shown::Card(card))
            }
            Event::Stop => {
                // The reply ended: no end of a counted call is waited for.
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.tab == card.tab) {
                    tab.hidden.clear();
                }
                Some(Shown::Card(card))
            }
            Event::Message { .. } => Some(Shown::Card(card)),
        }
    }

    fn hidden(&mut self, tab: u32, id: Option<&String>) -> bool {
        self.tabs
            .iter_mut()
            .find(|t| t.tab == tab)
            .is_some_and(|t| t.was_hidden(id))
    }

    fn add(&mut self, tab: u32, now: Instant) {
        if self.tabs.len() >= MAX_TABS {
            self.tabs.remove(0);
        }
        self.tabs.push(Tab {
            tab,
            cell: now,
            more: 0,
            hidden: VecDeque::new(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage_hook::ToolKind;

    fn start(tab: u32, id: &str) -> Card {
        Card {
            tab,
            event: Event::ToolStart {
                kind: ToolKind::Run,
                tool_use_id: Some(id.to_owned()),
            },
        }
    }

    fn end(tab: u32, id: &str) -> Card {
        Card {
            tab,
            event: Event::ToolEnd {
                kind: ToolKind::Run,
                tool_use_id: Some(id.to_owned()),
                duration_ms: Some(5),
            },
        }
    }

    fn failed(tab: u32, id: &str) -> Card {
        Card {
            tab,
            event: Event::ToolFailed {
                kind: ToolKind::Run,
                tool_use_id: Some(id.to_owned()),
                duration_ms: None,
            },
        }
    }

    fn stop(tab: u32) -> Card {
        Card {
            tab,
            event: Event::Stop,
        }
    }

    fn after(t: Instant, ms: u64) -> Instant {
        t + Duration::from_millis(ms)
    }

    fn cell(card: Card) -> Shown {
        Shown::Card(card)
    }

    fn more(tab: u32, count: u32) -> Shown {
        Shown::More(More {
            tab,
            event: "toolMore",
            count,
        })
    }

    #[test]
    fn a_tab_gets_one_new_cell_in_800_ms_and_the_rest_are_counted() {
        let (mut rail, t) = (Rail::default(), Instant::now());
        // Five calls in one look: one cell, four counted.
        let out = rail.step((0..5).map(|i| start(7, &format!("a{i}"))).collect(), t);
        assert_eq!(
            out,
            [
                cell(start(7, "a0")),
                more(7, 1),
                more(7, 2),
                more(7, 3),
                more(7, 4)
            ]
        );
        // Still inside the time: counted on.
        assert_eq!(rail.step(vec![start(7, "b")], after(t, 799)), [more(7, 5)]);
        // At 800 ms from the last cell: a cell, and the count starts again.
        assert_eq!(
            rail.step(vec![start(7, "c")], after(t, 800)),
            [cell(start(7, "c"))]
        );
        assert_eq!(
            rail.step(vec![start(7, "d")], after(t, 1_000)),
            [more(7, 1)]
        );
        // The time runs from the last cell, not from a counted call.
        assert_eq!(
            rail.step(vec![start(7, "e")], after(t, 1_600)),
            [cell(start(7, "e"))]
        );
    }

    #[test]
    fn calls_that_start_slowly_each_get_a_cell() {
        let (mut rail, t) = (Rail::default(), Instant::now());
        for i in 0..6u64 {
            let card = start(7, &format!("s{i}"));
            assert_eq!(
                rail.step(vec![card.clone()], after(t, i * 800)),
                [cell(card)]
            );
        }
    }

    #[test]
    fn each_tab_has_its_own_time() {
        let (mut rail, t) = (Rail::default(), Instant::now());
        let out = rail.step(vec![start(1, "a"), start(2, "b"), start(1, "c")], t);
        assert_eq!(out, [cell(start(1, "a")), cell(start(2, "b")), more(1, 1)]);
    }

    #[test]
    fn the_end_of_a_counted_call_is_not_sent_and_its_failure_is() {
        let (mut rail, t) = (Rail::default(), Instant::now());
        rail.step(vec![start(7, "cell"), start(7, "one"), start(7, "two")], t);
        // The cell's own end passes.
        assert_eq!(rail.step(vec![end(7, "cell")], t), [cell(end(7, "cell"))]);
        // A counted call: its end is dropped, once.
        assert!(rail.step(vec![end(7, "one")], t).is_empty());
        assert_eq!(rail.step(vec![end(7, "one")], t), [cell(end(7, "one"))]);
        // A counted call that failed is told.
        assert_eq!(
            rail.step(vec![failed(7, "two")], t),
            [cell(failed(7, "two"))]
        );
        // Another tab's call of the same id is not this tab's.
        rail.step(vec![start(8, "x"), start(8, "same")], t);
        assert_eq!(rail.step(vec![end(7, "same")], t), [cell(end(7, "same"))]);
        assert!(rail.step(vec![end(8, "same")], t).is_empty());
    }

    #[test]
    fn a_stop_passes_and_ends_the_wait_for_counted_calls() {
        let (mut rail, t) = (Rail::default(), Instant::now());
        rail.step(vec![start(7, "cell"), start(7, "one")], t);
        assert_eq!(rail.step(vec![stop(7)], t), [cell(stop(7))]);
        assert_eq!(rail.step(vec![end(7, "one")], t), [cell(end(7, "one"))]);
        // A stop for a tab with no call is fine.
        assert_eq!(rail.step(vec![stop(99)], t), [cell(stop(99))]);
    }

    #[test]
    fn a_message_passes_as_it_is() {
        let (mut rail, t) = (Rail::default(), Instant::now());
        let message = Card {
            tab: 7,
            event: Event::Message {
                message_id: "0f8fad5b-d9cb-469f-a165-70867728950e".to_owned(),
                index: 0,
                r#final: false,
                text: "Hi.".to_owned(),
            },
        };
        let out = rail.step(vec![message.clone(), message.clone()], t);
        assert_eq!(out, [cell(message.clone()), cell(message)]);
    }

    #[test]
    fn the_counted_calls_and_the_tabs_are_capped() {
        let (mut rail, t) = (Rail::default(), Instant::now());
        rail.step(vec![start(7, "cell")], t);
        let many = (0..=MAX_HIDDEN)
            .map(|i| start(7, &format!("h{i}")))
            .collect();
        rail.step(many, t);
        assert_eq!(rail.tabs[0].hidden.len(), MAX_HIDDEN);
        // The first counted call fell out: its end passes.
        assert_eq!(rail.step(vec![end(7, "h0")], t), [cell(end(7, "h0"))]);
        assert!(rail.step(vec![end(7, "h1")], t).is_empty());

        let mut rail = Rail::default();
        for tab in 0..=MAX_TABS as u32 {
            rail.step(vec![start(tab, "a")], t);
        }
        assert_eq!(rail.tabs.len(), MAX_TABS);
        // Tab 0 went: its next call is a cell again.
        assert_eq!(rail.step(vec![start(0, "b")], t), [cell(start(0, "b"))]);
        assert_eq!(rail.step(vec![start(5, "b")], t), [more(5, 1)]);
    }

    /// What the page reads: a card as before, and the count with no id.
    #[test]
    fn the_count_goes_to_the_page_as_its_own_event() {
        let json = |shown: &Shown| serde_json::to_string(shown).unwrap();
        assert_eq!(
            json(&more(7, 3)),
            r#"{"tab":7,"event":"toolMore","count":3}"#
        );
        assert_eq!(
            json(&cell(start(7, "toolu_01"))),
            r#"{"tab":7,"event":"toolStart","kind":"run","toolUseId":"toolu_01"}"#
        );
        assert_eq!(json(&cell(stop(7))), r#"{"tab":7,"event":"stop"}"#);
    }
}
