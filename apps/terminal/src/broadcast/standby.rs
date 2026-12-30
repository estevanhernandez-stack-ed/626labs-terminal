//! Stand by, as the person sets it for a show.
//!
//! The person writes it by hand in `broadcast.json`, beside the cast:
//!
//! ```json
//! {"standby": {"title": "Its Not Even Sports", "words": "Back soon", "picture": "standby"}}
//! ```
//!
//! Each of the three is optional. The title is the show's name, over the
//! plates of the cast. The words stand in place of "Stand by". The picture
//! is a name of the picture pack (`pack.rs`): the Stage shows that picture
//! whole in place of the words and the plates (`ui/stage.js`). A Host can
//! give other words for one Stand by with a line of its own; the title and
//! the picture are the person's alone.
//!
//! The title and the words are 1 to 40 and 1 to 60 characters: ASCII
//! letters, digits, single spaces and `' & , ! ? : -`, with a letter or a
//! digit first and no space last. So they hold no markup, no path, no dot
//! of an address and no mark that turns the direction of text. A `standby`
//! of any other shape gives nothing at all, and the window says so when the
//! mode goes on. The rest of the file still counts.

use super::pack;
use serde::Serialize;
use serde_json::{Map, Value};

/// The longest title, in characters.
pub const MAX_TITLE: usize = 40;
/// The longest words, in characters.
pub const MAX_WORDS: usize = 60;
/// The marks that the title and the words can hold beside letters, digits
/// and spaces (`MARKS` in `ui/stage.js`).
pub const MARKS: &str = "'&,!?:-";
/// The three entries. Any other makes the whole `standby` wrong.
const KEYS: [&str; 3] = ["title", "words", "picture"];

/// What the window says when the entry was not used.
pub const NOT_USED: &str = "The \"standby\" entry in broadcast.json was not used. It can have a title (1 to 40 characters), words (1 to 60) and a picture (a name of the picture pack). The title and the words take letters, digits, spaces and ' & , ! ? : -";

/// Stand by as the person set it. An entry that is not there is left out.
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
pub struct Standby {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

/// True for words that Stand by can show, `most` characters at most.
pub fn words_ok(words: &str, most: usize) -> bool {
    (1..=most).contains(&words.chars().count())
        && words
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == ' ' || MARKS.contains(c))
        && words.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !words.ends_with(' ')
        && !words.contains("  ")
}

/// One entry: not there, or text that `good` takes. `Err` for anything else.
fn entry(
    fields: &Map<String, Value>,
    key: &str,
    good: impl Fn(&str) -> bool,
) -> Result<Option<String>, ()> {
    match fields.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if good(text) => Ok(Some(text.clone())),
        Some(_) => Err(()),
    }
}

/// Stand by of a file's fields. With no `standby` nothing is set. `None`
/// when `standby` is there with a wrong shape: then nothing of it is used.
pub fn read(fields: &Map<String, Value>) -> Option<Standby> {
    match fields.get("standby") {
        None | Some(Value::Null) => Some(Standby::default()),
        Some(Value::Object(set)) => {
            if set.keys().any(|key| !KEYS.contains(&key.as_str())) {
                return None;
            }
            Some(Standby {
                title: entry(set, "title", |t| words_ok(t, MAX_TITLE)).ok()?,
                words: entry(set, "words", |t| words_ok(t, MAX_WORDS)).ok()?,
                picture: entry(set, "picture", pack::name_ok).ok()?,
            })
        }
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fields(v: Value) -> Map<String, Value> {
        match v {
            Value::Object(m) => m,
            _ => panic!("an object"),
        }
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_owned())
    }

    #[test]
    fn the_three_entries_are_read_and_each_can_be_left_out() {
        let all = read(&fields(json!({"standby": {
            "title": "It's Not Even Sports",
            "words": "Back after the hatch!",
            "picture": "standby"
        }})))
        .unwrap();
        assert_eq!(all.title, some("It's Not Even Sports"));
        assert_eq!(all.words, some("Back after the hatch!"));
        assert_eq!(all.picture, some("standby"));
        // No entry, a null entry and an empty entry set nothing, and that
        // is not wrong.
        for v in [json!({}), json!({"standby": null}), json!({"standby": {}})] {
            assert_eq!(read(&fields(v)), Some(Standby::default()));
        }
        let one = read(&fields(
            json!({"standby": {"picture": "title-card", "words": null}}),
        ));
        assert_eq!(
            one,
            Some(Standby {
                title: None,
                words: None,
                picture: some("title-card"),
            })
        );
        // The page gets only what is set.
        assert_eq!(
            serde_json::to_string(&one.unwrap()).unwrap(),
            r#"{"picture":"title-card"}"#
        );
        assert_eq!(serde_json::to_string(&Standby::default()).unwrap(), "{}");
    }

    #[test]
    fn a_wrong_entry_gives_nothing_at_all() {
        for wrong in [
            json!("Back soon"),
            json!(["Back soon"]),
            json!(7),
            json!({"title": 7}),
            json!({"words": ["Back soon"]}),
            json!({"words": ""}),
            json!({"title": "Good", "words": "<b>Back</b>"}),
            json!({"title": "Good", "colour": "red"}),
            // A picture is a name of the pack: no file name and no path.
            json!({"picture": "standby.jpg"}),
            json!({"picture": "Standby"}),
            json!({"picture": "..\\standby"}),
            json!({"picture": ""}),
        ] {
            assert_eq!(
                read(&fields(json!({"standby": wrong.clone()}))),
                None,
                "{wrong}"
            );
        }
    }

    #[test]
    fn the_words_hold_no_markup_no_path_and_no_address() {
        for good in [
            "Stand by",
            "It's Not Even Sports",
            "Howie & Aristotle",
            "Back at 9:30, really!",
            "Round 2 - who wins?",
            "A",
            "7",
        ] {
            assert!(words_ok(good, MAX_WORDS), "{good}");
        }
        for bad in [
            "",
            " Back",
            "Back ",
            "Back  soon",
            "!Back",
            "-Back",
            "<b>Back</b>",
            "Back\nsoon",
            "Back\tsoon",
            "C:\\Users\\name",
            "/home/name",
            "see example.com",
            "name@example",
            "50% off",
            "a_b",
            "caf\u{e9}",
            "Back \u{202e}soon",
            "Back\u{a0}soon",
            "[picture: x]",
            "`code`",
            "\"Back\"",
        ] {
            assert!(!words_ok(bad, MAX_WORDS), "{bad:?}");
        }
        // The length is in characters, and each has its own limit.
        assert!(words_ok(&"a".repeat(MAX_TITLE), MAX_TITLE));
        assert!(!words_ok(&"a".repeat(MAX_TITLE + 1), MAX_TITLE));
        assert!(words_ok(&"a".repeat(MAX_WORDS), MAX_WORDS));
        assert!(!words_ok(&"a".repeat(MAX_WORDS + 1), MAX_WORDS));
        assert_eq!((MAX_TITLE, MAX_WORDS), (40, 60));
        let limits = json!({"standby": {"title": "a".repeat(41)}});
        assert_eq!(read(&fields(limits)), None);
        let limits = json!({"standby": {"title": "a".repeat(40), "words": "b".repeat(60)}});
        assert!(read(&fields(limits)).is_some());
        // The notice names the marks that the rule takes.
        for mark in MARKS.chars() {
            assert!(NOT_USED.contains(mark), "{mark}");
        }
        assert!(NOT_USED.ends_with("' & , ! ? : -"));
    }
}
