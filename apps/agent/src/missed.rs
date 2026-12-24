//! Missed prompts: questions and approval prompts that timed out with no
//! answer at this machine.
//!
//! `missed.json` in the Agent home keeps the last [`KEEP`] entries,
//! camelCase. A question entry holds the text that was already shown on
//! screen (plain text) and its options. An approval entry holds the action
//! and the repo name, never the path, as `approvals.json` does. A draft
//! (text typed before the question closed) stays in memory only.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::machine_call::MachineTransport;

pub const FILE: &str = "missed.json";
pub const KEEP: usize = 20;
/// The most draft text kept, in characters.
pub const DRAFT_MAX: usize = 1000;
/// How long after a miss its answer can still be sent. The Lab takes one
/// for 24 h after the question was sent; this stops 5 min short of that.
pub const LATE_WINDOW_MS: u64 = 24 * 60 * 60_000 - 5 * 60_000;
/// The longest late answer, in characters (the Lab's limit too).
pub const LATE_MAX: usize = 1000;
// The window ends before the Lab's 24 h, so a send near the end still lands.
const _: () = assert!(LATE_WINDOW_MS < 24 * 60 * 60_000);

pub const QUESTION: &str = "question";
pub const APPROVAL: &str = "approval";

/// What became of an entry.
pub const MISSED: &str = "missed";
pub const DISMISSED: &str = "dismissed";
pub const ANSWERED: &str = "answered";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub command_id: String,
    /// [`QUESTION`] or [`APPROVAL`].
    pub kind: String,
    /// The sender as the person saw it ("Duet (connected app)").
    pub sender: String,
    pub at_ms: u64,
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
    /// For an approval: the command name ("openFile").
    #[serde(default)]
    pub action: String,
    /// For an approval: the repo name, never the path.
    #[serde(default)]
    pub repo: String,
    /// [`MISSED`], [`DISMISSED`] or [`ANSWERED`].
    pub state: String,
}

/// An entry for the Missed view, with its draft if one is in memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    #[serde(flatten)]
    pub entry: Entry,
    pub draft: Option<String>,
    /// Until when an answer can still be sent; none when it cannot.
    pub late_until_ms: Option<u64>,
}

/// Why a late answer was not sent. Each one has fixed words for the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LateRefusal {
    NotFound,
    NotAQuestion,
    NotOpen,
    TooOld,
    BadText,
    NotAChoice,
}

impl LateRefusal {
    pub fn words(self) -> &'static str {
        match self {
            Self::NotFound => "That entry is gone.",
            Self::NotAQuestion => "Only a question can be answered late.",
            Self::NotOpen => "That entry was already answered or dismissed.",
            Self::TooOld => "It is too late to answer that one (24 h).",
            Self::BadText => "Type an answer of 1 to 1000 characters.",
            Self::NotAChoice => "Pick one of the question's choices.",
        }
    }
}

/// Until when an entry can still be answered, if it can.
fn late_until(e: &Entry, now_ms: u64) -> Option<u64> {
    let until = e.at_ms.saturating_add(LATE_WINDOW_MS);
    (e.kind == QUESTION && e.state == MISSED && now_ms < until).then_some(until)
}

/// Sends a checked late answer to the Lab. Fixed words on failure: the
/// Lab's own error text never reaches the window.
pub fn send_late(
    t: &dyn MachineTransport,
    command_id: &str,
    text: &str,
) -> Result<(), &'static str> {
    match t.call(
        "late_answer",
        &json!({ "commandId": command_id, "response": text }),
    ) {
        Ok((200, _)) => Ok(()),
        Ok((404, _)) => Err("The Lab does not take late answers yet."),
        Ok((403, _)) => Err("This machine is no longer enrolled."),
        Ok((400, _)) => Err("The Lab refused it. It may be over 24 h old, or already answered."),
        Ok(_) => Err("The Lab could not take it. Try again."),
        Err(_) => Err("Could not reach the Lab. Try again."),
    }
}

/// A command id from the Lab: 1 to 64 of A-Z, a-z, 0-9, `_` and `-`.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub struct Missed {
    home: PathBuf,
    drafts: Mutex<HashMap<String, String>>,
    write: Mutex<()>,
}

impl Missed {
    pub fn new(home: PathBuf) -> Self {
        Self {
            home,
            drafts: Mutex::new(HashMap::new()),
            write: Mutex::new(()),
        }
    }

    /// Adds an entry and keeps the last [`KEEP`]. A bad id is not stored.
    pub fn add(&self, entry: Entry, draft: Option<String>) -> io::Result<()> {
        if !valid_id(&entry.command_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "bad command id",
            ));
        }
        let _w = self.write.lock().unwrap();
        let mut all = load(&self.home);
        all.retain(|e| e.command_id != entry.command_id);
        let id = entry.command_id.clone();
        all.push(entry);
        let over = all.len().saturating_sub(KEEP);
        let gone: Vec<String> = all.drain(..over).map(|e| e.command_id).collect();
        save(&self.home, &all)?;
        let mut drafts = self.drafts.lock().unwrap();
        for g in gone {
            drafts.remove(&g);
        }
        match draft.map(|d| d.chars().take(DRAFT_MAX).collect::<String>()) {
            Some(d) if !d.trim().is_empty() => {
                drafts.insert(id, d);
            }
            _ => {}
        }
        Ok(())
    }

    /// Newest first.
    pub fn list(&self) -> Vec<View> {
        self.list_at(now_ms())
    }

    fn list_at(&self, now_ms: u64) -> Vec<View> {
        let drafts = self.drafts.lock().unwrap();
        load(&self.home)
            .into_iter()
            .rev()
            .map(|e| View {
                draft: drafts.get(&e.command_id).cloned(),
                late_until_ms: late_until(&e, now_ms),
                entry: e,
            })
            .collect()
    }

    /// Checks a late answer against its entry and returns the text to send:
    /// plain, trimmed, and one of the choices when the question had some.
    pub fn check_late(
        &self,
        command_id: &str,
        text: &str,
        now_ms: u64,
    ) -> Result<String, LateRefusal> {
        let all = load(&self.home);
        let e = all
            .iter()
            .find(|e| e.command_id == command_id)
            .ok_or(LateRefusal::NotFound)?;
        if e.kind != QUESTION {
            return Err(LateRefusal::NotAQuestion);
        }
        if e.state != MISSED {
            return Err(LateRefusal::NotOpen);
        }
        if late_until(e, now_ms).is_none() {
            return Err(LateRefusal::TooOld);
        }
        let clean = crate::actions::display_text(text, LATE_MAX);
        let clean = clean.trim();
        if clean.is_empty() || clean == "[no response]" || text.chars().count() > LATE_MAX {
            return Err(LateRefusal::BadText);
        }
        if !e.options.is_empty() && !e.options.iter().any(|o| o == clean) {
            return Err(LateRefusal::NotAChoice);
        }
        Ok(clean.to_owned())
    }

    /// Entries still waiting: not dismissed and not answered.
    pub fn open_count(&self) -> usize {
        load(&self.home)
            .iter()
            .filter(|e| e.state == MISSED)
            .count()
    }

    /// Marks an entry dismissed or answered. False when it is not there.
    pub fn set_state(&self, command_id: &str, state: &'static str) -> bool {
        let _w = self.write.lock().unwrap();
        let mut all = load(&self.home);
        let Some(e) = all.iter_mut().find(|e| e.command_id == command_id) else {
            return false;
        };
        e.state = state.to_owned();
        self.drafts.lock().unwrap().remove(command_id);
        save(&self.home, &all).is_ok()
    }
}

fn load(home: &Path) -> Vec<Entry> {
    fs::read(home.join(FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save(home: &Path, all: &[Entry]) -> io::Result<()> {
    crate::files::make_dir(home)?;
    let tmp = home.join(format!("{FILE}.tmp"));
    crate::files::write(&tmp, serde_json::to_vec_pretty(all)?)?;
    fs::rename(tmp, home.join(FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(id: &str) -> Entry {
        Entry {
            command_id: id.to_owned(),
            kind: QUESTION.to_owned(),
            sender: "Duet (connected app)".to_owned(),
            at_ms: 1,
            question: "Name?".to_owned(),
            options: Vec::new(),
            action: String::new(),
            repo: String::new(),
            state: MISSED.to_owned(),
        }
    }

    #[test]
    fn keeps_the_last_twenty_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let m = Missed::new(dir.path().to_path_buf());
        for i in 0..25 {
            m.add(question(&format!("c{i}")), None).unwrap();
        }
        let list = m.list();
        assert_eq!(list.len(), KEEP);
        assert_eq!(list[0].entry.command_id, "c24");
        assert_eq!(list[KEEP - 1].entry.command_id, "c5");
        assert_eq!(m.open_count(), KEEP);
    }

    #[test]
    fn a_draft_stays_in_memory_only() {
        let dir = tempfile::tempdir().unwrap();
        let m = Missed::new(dir.path().to_path_buf());
        m.add(question("c1"), Some("half an ans".into())).unwrap();
        m.add(question("c2"), Some("   ".into())).unwrap();
        assert_eq!(m.list()[1].draft.as_deref(), Some("half an ans"));
        assert_eq!(m.list()[0].draft, None);
        let disk = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!disk.contains("half an ans"));
        let again = Missed::new(dir.path().to_path_buf());
        assert_eq!(again.list()[1].draft, None, "gone after a restart");
    }

    #[test]
    fn dismiss_and_answer_leave_the_count() {
        let dir = tempfile::tempdir().unwrap();
        let m = Missed::new(dir.path().to_path_buf());
        m.add(question("c1"), Some("x".into())).unwrap();
        m.add(question("c2"), None).unwrap();
        assert!(m.set_state("c1", DISMISSED));
        assert!(!m.set_state("nope", DISMISSED));
        assert_eq!(m.open_count(), 1);
        assert_eq!(m.list()[1].draft, None, "a dismissed draft is dropped");
        assert!(m.set_state("c2", ANSWERED));
        assert_eq!(m.open_count(), 0);
    }

    #[test]
    fn a_bad_command_id_is_not_stored() {
        let dir = tempfile::tempdir().unwrap();
        let m = Missed::new(dir.path().to_path_buf());
        for bad in ["", "a/b", "..\\x", &"x".repeat(65)] {
            assert!(m.add(question(bad), None).is_err(), "{bad}");
        }
        assert!(m.list().is_empty());
    }

    struct Lab(
        Result<(u16, serde_json::Value), String>,
        std::sync::Mutex<Vec<serde_json::Value>>,
    );
    impl MachineTransport for Lab {
        fn call(
            &self,
            tool: &str,
            body: &serde_json::Value,
        ) -> Result<(u16, serde_json::Value), String> {
            assert_eq!(tool, "late_answer");
            self.1.lock().unwrap().push(body.clone());
            self.0.clone()
        }
    }

    #[test]
    fn a_late_answer_is_checked_before_it_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let m = Missed::new(dir.path().to_path_buf());
        let now = 1_000_000_000;
        m.add(
            Entry {
                at_ms: now,
                ..question("q1")
            },
            None,
        )
        .unwrap();
        m.add(
            Entry {
                at_ms: now,
                options: vec!["Yes".into(), "No".into()],
                ..question("q2")
            },
            None,
        )
        .unwrap();
        m.add(
            Entry {
                at_ms: now,
                kind: APPROVAL.into(),
                ..question("a1")
            },
            None,
        )
        .unwrap();
        m.add(
            Entry {
                at_ms: now - LATE_WINDOW_MS,
                ..question("old")
            },
            None,
        )
        .unwrap();

        assert_eq!(
            m.check_late("q1", "  ship it ", now),
            Ok("ship it".to_owned())
        );
        assert_eq!(m.check_late("q2", "Yes", now), Ok("Yes".to_owned()));
        assert_eq!(
            m.check_late("q2", "Maybe", now),
            Err(LateRefusal::NotAChoice)
        );
        assert_eq!(m.check_late("a1", "x", now), Err(LateRefusal::NotAQuestion));
        assert_eq!(m.check_late("old", "x", now), Err(LateRefusal::TooOld));
        assert_eq!(m.check_late("nope", "x", now), Err(LateRefusal::NotFound));
        for bad in ["   ", "[no response]", &"x".repeat(1001)] {
            assert_eq!(
                m.check_late("q1", bad, now),
                Err(LateRefusal::BadText),
                "{bad}"
            );
        }
        m.set_state("q1", DISMISSED);
        assert_eq!(m.check_late("q1", "x", now), Err(LateRefusal::NotOpen));

        let views = m.list_at(now);
        let until = |id: &str| {
            views
                .iter()
                .find(|v| v.entry.command_id == id)
                .unwrap()
                .late_until_ms
        };
        assert_eq!(until("q2"), Some(now + LATE_WINDOW_MS));
        assert_eq!(until("q1"), None, "dismissed");
        assert_eq!(until("a1"), None, "approval");
        assert_eq!(until("old"), None, "too old");
    }

    #[test]
    fn sending_maps_every_lab_answer_to_fixed_words() {
        let ok = Lab(Ok((200, json!({}))), Default::default());
        assert_eq!(send_late(&ok, "q1", "Yes"), Ok(()));
        assert_eq!(
            ok.1.lock().unwrap()[0],
            json!({ "commandId": "q1", "response": "Yes" })
        );
        for (code, words) in [
            (404, "The Lab does not take late answers yet."),
            (403, "This machine is no longer enrolled."),
            (
                400,
                "The Lab refused it. It may be over 24 h old, or already answered.",
            ),
            (500, "The Lab could not take it. Try again."),
        ] {
            let lab = Lab(
                Ok((code, json!({ "error": "<b>raw</b>" }))),
                Default::default(),
            );
            assert_eq!(send_late(&lab, "q1", "Yes"), Err(words));
        }
        let down = Lab(Err("dns".into()), Default::default());
        assert_eq!(
            send_late(&down, "q1", "Yes"),
            Err("Could not reach the Lab. Try again.")
        );
    }

    #[test]
    fn the_same_command_is_stored_once() {
        let dir = tempfile::tempdir().unwrap();
        let m = Missed::new(dir.path().to_path_buf());
        m.add(question("c1"), None).unwrap();
        m.add(question("c1"), None).unwrap();
        assert_eq!(m.list().len(), 1);
    }
}
