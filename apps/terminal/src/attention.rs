//! Whether a tab wants the person. A program says so by ringing the
//! terminal bell (BEL). Claude Code rings it, if its notification channel is
//! set to the terminal bell, at two moments (seen on 2.1.353):
//!
//! - at once when it needs a permission or an answer
//! - 60 s after a turn ended, when the session sits idle
//!
//! The title cannot tell these apart: it shows the same glyph for "waits
//! for an answer" and for "done". The time since the title last said
//! "working" can. A bell right after work is a question. A bell long after
//! work is a session that is done.
//!
//! The window keeps one mark for each tab and asks this module for the next
//! mark on each signal. A new mark while the person is elsewhere flashes the
//! taskbar button once on Windows and bounces the Dock icon once on macOS
//! (`tab_attention` in `main.rs`). No sound.

use serde::{Deserialize, Serialize};

/// A working title that comes this soon after a bell is the spinner's last
/// frame, not the session going on. It does not clear the mark.
pub const GRACE_MS: u64 = 1500;

/// A bell this soon after the title last said "working" is a question.
/// Later, it is the idle bell of a session that is done (60 s).
pub const ASK_WINDOW_MS: u64 = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Signal {
    /// The program rang the bell.
    Bell,
    /// The program's title says that it works.
    Working,
    /// The person chose the tab, clicked in it or pressed a key in it.
    Touched,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// The program stopped in the middle of work and rang: it needs a
    /// permission or an answer.
    Asks,
    /// The program rang with no recent work: it is done, or it is a
    /// program that rings when it ends.
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    /// When the bell that set the mark rang, in ms.
    pub at: u64,
    pub kind: Kind,
}

/// The mark after `signal`. `seen` is true when the person looks at this
/// tab: it is the chosen tab and the window has the keyboard. `worked_at`
/// is when the tab's title last said "working".
pub fn next(
    mark: Option<Mark>,
    signal: Signal,
    now: u64,
    seen: bool,
    worked_at: Option<u64>,
) -> Option<Mark> {
    match signal {
        Signal::Touched => None,
        // A bell in the tab that the person looks at needs no mark.
        Signal::Bell if seen => mark,
        // A second bell keeps the first mark: a question that nobody
        // answered stays a question when the idle bell follows it.
        Signal::Bell => mark.or_else(|| {
            let fresh = worked_at.is_some_and(|w| now.saturating_sub(w) <= ASK_WINDOW_MS);
            Some(Mark {
                at: now,
                kind: if fresh { Kind::Asks } else { Kind::Done },
            })
        }),
        Signal::Working => match mark {
            Some(m) if now.saturating_sub(m.at) >= GRACE_MS => None,
            other => other,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u64 = 1_800_000_000_000;
    const ASKS: Option<Mark> = Some(Mark {
        at: T,
        kind: Kind::Asks,
    });
    const DONE: Option<Mark> = Some(Mark {
        at: T,
        kind: Kind::Done,
    });

    #[test]
    fn a_bell_right_after_work_is_a_question() {
        for ago in [0, 300, 1000, ASK_WINDOW_MS] {
            assert_eq!(
                next(None, Signal::Bell, T, false, Some(T - ago)),
                ASKS,
                "{ago}"
            );
        }
    }

    #[test]
    fn a_bell_long_after_work_is_a_session_that_is_done() {
        // Claude Code's idle bell comes 60 s after the turn ended.
        for ago in [ASK_WINDOW_MS + 1, 60_000, 3_600_000] {
            assert_eq!(
                next(None, Signal::Bell, T, false, Some(T - ago)),
                DONE,
                "{ago}"
            );
        }
    }

    #[test]
    fn a_bell_from_a_program_that_never_worked_is_done() {
        assert_eq!(next(None, Signal::Bell, T, false, None), DONE);
    }

    #[test]
    fn a_bell_in_the_tab_in_view_leaves_no_mark() {
        assert_eq!(next(None, Signal::Bell, T, true, Some(T)), None);
        assert_eq!(next(None, Signal::Bell, T, true, None), None);
    }

    #[test]
    fn a_second_bell_keeps_the_first_mark() {
        // A question that nobody answered: the idle bell follows 60 s on.
        assert_eq!(next(ASKS, Signal::Bell, T + 60_000, false, Some(T)), ASKS);
        assert_eq!(next(ASKS, Signal::Bell, T + 60_000, true, Some(T)), ASKS);
        assert_eq!(
            next(DONE, Signal::Bell, T + 9000, false, Some(T + 9000)),
            DONE
        );
    }

    #[test]
    fn a_touch_clears_the_mark() {
        for mark in [ASKS, DONE, None] {
            assert_eq!(next(mark, Signal::Touched, T + 1, false, None), None);
            assert_eq!(next(mark, Signal::Touched, T + 1, true, Some(T)), None);
        }
    }

    #[test]
    fn the_spinners_last_frame_does_not_clear_the_mark() {
        for after in [0, 1, 500, GRACE_MS - 1] {
            assert_eq!(
                next(ASKS, Signal::Working, T + after, false, Some(T + after)),
                ASKS,
                "{after}"
            );
        }
    }

    #[test]
    fn a_session_that_goes_on_clears_the_mark() {
        for after in [GRACE_MS, GRACE_MS + 1, 60_000] {
            for mark in [ASKS, DONE] {
                assert_eq!(
                    next(mark, Signal::Working, T + after, false, Some(T + after)),
                    None,
                    "{after}"
                );
            }
        }
    }

    #[test]
    fn working_with_no_mark_sets_none() {
        assert_eq!(next(None, Signal::Working, T, false, Some(T)), None);
    }

    #[test]
    fn a_clock_that_went_back_keeps_the_mark_and_reads_as_a_question() {
        assert_eq!(next(ASKS, Signal::Working, T - 5000, false, None), ASKS);
        // The last work is "after" the bell: no time has passed.
        assert_eq!(next(None, Signal::Bell, T, false, Some(T + 5000)), ASKS);
    }

    #[test]
    fn the_window_and_rust_agree_on_the_names() {
        // main.js sends the signal names and reads the kind's name. serde is
        // checked through the same derives that Tauri uses.
        use serde::de::value::{Error, StrDeserializer};
        use serde::de::IntoDeserializer;
        for (name, signal) in [
            ("bell", Signal::Bell),
            ("working", Signal::Working),
            ("touched", Signal::Touched),
        ] {
            let de: StrDeserializer<Error> = name.into_deserializer();
            assert_eq!(Signal::deserialize(de), Ok(signal), "{name}");
        }
        let de: StrDeserializer<Error> = "Bell".into_deserializer();
        assert!(Signal::deserialize(de).is_err());
        for (name, kind) in [("asks", Kind::Asks), ("done", Kind::Done)] {
            let de: StrDeserializer<Error> = name.into_deserializer();
            assert_eq!(Kind::deserialize(de), Ok(kind), "{name}");
        }
    }
}
