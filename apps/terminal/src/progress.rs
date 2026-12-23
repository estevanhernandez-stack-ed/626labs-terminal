//! The progress that a program in a tab reports, shown on the tab.
//!
//! The report is the ConEmu sequence that Windows Terminal also reads:
//! `OSC 9 ; 4 ; state ; value ST`. Claude Code sends it during long work.
//!
//! | state | meaning | value |
//! |---|---|---|
//! | 0 | no progress, remove the bar | not used |
//! | 1 | so far done | 0 to 100 |
//! | 2 | an error | 0 to 100, or none |
//! | 3 | busy, amount not known | not used |
//! | 4 | paused | 0 to 100, or none |
//!
//! The text comes from a program, so it is treated as untrusted. Only this
//! exact form is read: digits and `;`, a short length, a state from the
//! table. A value over 100 counts as 100. Anything else changes nothing on
//! the tab. No part of the text is shown: the tab shows a bar and words of
//! our own.

use serde::Serialize;

/// The longest report that is read: `4;1;100` is 7 characters.
const MAX_CHARS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// No bar.
    None,
    /// `percent` of the work is done.
    Value,
    /// Something went wrong. `percent` is where, when the program said.
    Error,
    /// At work, amount not known.
    Busy,
    /// Stopped for now. `percent` is where, when the program said.
    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub state: State,
    /// 0 to 100.
    pub percent: Option<u8>,
}

/// The progress in `raw`, the text of an OSC 9 after `9;`. `None` when the
/// text is not a progress report in the exact form: the tab then stays as
/// it is.
pub fn read(raw: &str) -> Option<Progress> {
    if raw.len() > MAX_CHARS {
        return None;
    }
    let mut parts = raw.split(';');
    if parts.next() != Some("4") {
        return None;
    }
    let state = match parts.next()? {
        "0" => State::None,
        "1" => State::Value,
        "2" => State::Error,
        "3" => State::Busy,
        "4" => State::Paused,
        _ => return None,
    };
    let value = match parts.next() {
        None | Some("") => None,
        Some(text) => Some(percent(text)?),
    };
    if parts.next().is_some() {
        return None;
    }
    let percent = match state {
        State::None | State::Busy => None,
        // A value report with no value is the start: nothing done yet.
        State::Value => Some(value.unwrap_or(0)),
        State::Error | State::Paused => value,
    };
    Some(Progress { state, percent })
}

/// One to three digits, and at most 100.
fn percent(text: &str) -> Option<u8> {
    if text.is_empty() || text.len() > 3 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u16 = text.parse().ok()?;
    Some(n.min(100) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(state: State, percent: Option<u8>) -> Option<Progress> {
        Some(Progress { state, percent })
    }

    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    #[test]
    fn each_state_of_the_table_is_read() {
        assert_eq!(read("4;0"), some(State::None, None));
        assert_eq!(read("4;0;0"), some(State::None, None));
        assert_eq!(read("4;1;40"), some(State::Value, Some(40)));
        assert_eq!(read("4;1;0"), some(State::Value, Some(0)));
        assert_eq!(read("4;1;100"), some(State::Value, Some(100)));
        assert_eq!(read("4;2"), some(State::Error, None));
        assert_eq!(read("4;2;70"), some(State::Error, Some(70)));
        assert_eq!(read("4;3"), some(State::Busy, None));
        assert_eq!(read("4;3;55"), some(State::Busy, None));
        assert_eq!(read("4;4"), some(State::Paused, None));
        assert_eq!(read("4;4;25"), some(State::Paused, Some(25)));
    }

    #[test]
    fn a_value_report_with_no_value_is_the_start() {
        assert_eq!(read("4;1"), some(State::Value, Some(0)));
        assert_eq!(read("4;1;"), some(State::Value, Some(0)));
    }

    #[test]
    fn a_value_over_100_counts_as_100() {
        assert_eq!(read("4;1;101"), some(State::Value, Some(100)));
        assert_eq!(read("4;1;999"), some(State::Value, Some(100)));
    }

    #[test]
    fn anything_else_changes_nothing() {
        for raw in [
            "",
            "4",
            "4;",
            "4;5",
            "4;9;10",
            "4;-1",
            "4;1;-5",
            "4;1;4 0",
            "4;1;40%",
            "4;1;4e1",
            "4;1;1000",
            "4;1;40;1",
            "4;01;40",
            " 4;1;40",
            "4;1;40\n",
            "04;1;40",
            "5;1;40",
            // Another use of OSC 9: a notification with words.
            "Build done",
            "4;1;\u{0664}\u{0660}",
            "4;1;0000000000000000040",
        ] {
            assert_eq!(read(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn the_page_gets_plain_words_for_the_state() {
        let json = serde_json::to_string(&read("4;1;40").unwrap()).unwrap();
        assert_eq!(json, r#"{"state":"value","percent":40}"#);
        let json = serde_json::to_string(&read("4;3").unwrap()).unwrap();
        assert_eq!(json, r#"{"state":"busy","percent":null}"#);
    }

    /// The page takes only an OSC 9 that starts as a progress report and is
    /// short, and asks Rust for the rule. Another OSC 9 is left alone.
    #[test]
    fn the_page_asks_rust_for_each_progress_report() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains(
            "term.parser.registerOscHandler(9,function(data){if(data.slice(0,2)!==\"4;\")returnfalse;if(data.length>12)returntrue;varseq=++tab.progressSeq;invoke(\"tab_progress\",{raw:data}).then(function(p){if(tab.closed||tab.exited||seq!==tab.progressSeq||!p)return;showProgress(tab,p);});returntrue;});"
        ));
        assert_eq!(js.matches("registerOscHandler(9,").count(), 1);
        let main = packed(include_str!("main.rs"));
        assert!(main.contains(
            "fntab_progress(raw:String)->Option<progress::Progress>{progress::read(&raw)}"
        ));
    }

    /// The bar's width is a number that Rust checked, and the words are our
    /// own. No text from the program reaches the tab.
    #[test]
    fn the_tab_shows_a_bar_and_words_of_our_own() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains(
            "functionprogressWords(p){if(!p||p.state===\"none\")return\"\";varat=typeofp.percent===\"number\"?\"\"+p.percent+\"%\":\"\";if(p.state===\"value\")returnat;if(p.state===\"busy\")return\"Busy\";if(p.state===\"error\")returnat?\"Error\"+at:\"Error\";if(p.state===\"paused\")returnat?\"Paused\"+at:\"Paused\";return\"\";}"
        ));
        assert!(js.contains(
            "varwide=p.state===\"busy\"?null:typeofp.percent===\"number\"?p.percent:100;tab.progressEl.style.width=wide===null?\"\":wide+\"%\";"
        ));
        // The state is in the tooltip and in the name for a screen reader,
        // not in a colour alone.
        assert!(js.contains("varmore=progressWords(tab.progress);"));
    }

    /// A tab whose program ended shows no progress.
    #[test]
    fn the_bar_goes_when_the_program_ends() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains("tab.exited=true;showProgress(tab,null);"));
    }

    /// The moving bar stands still for a person who asked for less motion.
    #[test]
    fn the_busy_bar_stands_still_on_request() {
        let css = packed(include_str!("../ui/style.css"));
        assert!(css.contains(
            "@media(prefers-reduced-motion:reduce){.tab.progress-busy.tab-progress{animation:none;left:30%;}}"
        ));
    }
}
