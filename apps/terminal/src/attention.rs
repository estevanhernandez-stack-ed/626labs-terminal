//! Whether a tab asks for the person. A program asks by ringing the
//! terminal bell (BEL). Claude Code rings it when it needs a permission or
//! an answer, if its notification channel is set to the terminal bell.
//!
//! The title cannot say this: Claude Code shows the same glyph for "waits
//! for you" and for "done". So the bell is the only sign, and the rule here
//! is when the mark goes on and when it comes off.
//!
//! The window keeps one value for each tab, the time of the bell that set
//! the mark, and asks this module for the next value on each signal.

use serde::Deserialize;

/// A working title that comes this soon after a bell is the spinner's last
/// frame, not the session going on. It does not clear the mark.
pub const GRACE_MS: u64 = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Signal {
    /// The program rang the bell.
    Bell,
    /// The program's title says that it works.
    Working,
    /// The person chose the tab, clicked in it or typed in it.
    Touched,
}

/// The mark after `signal`. `asked_at` is the time of the bell that set the
/// mark, or `None` with no mark. `seen` is true when the person looks at
/// this tab: it is the chosen tab and the window has the keyboard.
pub fn next(asked_at: Option<u64>, signal: Signal, now: u64, seen: bool) -> Option<u64> {
    match signal {
        Signal::Touched => None,
        // A bell in the tab that the person looks at needs no mark. A
        // second bell keeps the time of the first.
        Signal::Bell if seen => asked_at,
        Signal::Bell => asked_at.or(Some(now)),
        Signal::Working => match asked_at {
            Some(t) if now.saturating_sub(t) >= GRACE_MS => None,
            other => other,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u64 = 1_800_000_000_000;

    #[test]
    fn a_bell_marks_a_tab_that_the_person_does_not_look_at() {
        assert_eq!(next(None, Signal::Bell, T, false), Some(T));
    }

    #[test]
    fn a_bell_in_the_tab_in_view_leaves_no_mark() {
        assert_eq!(next(None, Signal::Bell, T, true), None);
    }

    #[test]
    fn a_second_bell_keeps_the_first_time() {
        assert_eq!(next(Some(T), Signal::Bell, T + 9000, false), Some(T));
        assert_eq!(next(Some(T), Signal::Bell, T + 9000, true), Some(T));
    }

    #[test]
    fn a_touch_clears_the_mark() {
        assert_eq!(next(Some(T), Signal::Touched, T + 1, false), None);
        assert_eq!(next(Some(T), Signal::Touched, T + 1, true), None);
        assert_eq!(next(None, Signal::Touched, T, true), None);
    }

    #[test]
    fn the_spinners_last_frame_does_not_clear_the_mark() {
        for after in [0, 1, 500, GRACE_MS - 1] {
            assert_eq!(
                next(Some(T), Signal::Working, T + after, false),
                Some(T),
                "{after}"
            );
        }
    }

    #[test]
    fn a_session_that_goes_on_clears_the_mark() {
        for after in [GRACE_MS, GRACE_MS + 1, 60_000] {
            assert_eq!(
                next(Some(T), Signal::Working, T + after, false),
                None,
                "{after}"
            );
        }
    }

    #[test]
    fn working_with_no_mark_sets_none() {
        assert_eq!(next(None, Signal::Working, T, false), None);
    }

    #[test]
    fn a_clock_that_went_back_keeps_the_mark() {
        assert_eq!(next(Some(T), Signal::Working, T - 5000, false), Some(T));
    }

    #[test]
    fn the_window_sends_the_signal_names_in_camel_case() {
        // The window's side of the contract: main.js sends these strings.
        // serde is checked through the same derive that Tauri uses.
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
    }
}
