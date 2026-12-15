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

pub const FILE: &str = "missed.json";
pub const KEEP: usize = 20;
/// The most draft text kept, in characters.
pub const DRAFT_MAX: usize = 1000;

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
        let drafts = self.drafts.lock().unwrap();
        load(&self.home)
            .into_iter()
            .rev()
            .map(|e| View {
                draft: drafts.get(&e.command_id).cloned(),
                entry: e,
            })
            .collect()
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
    fs::create_dir_all(home)?;
    let tmp = home.join(format!("{FILE}.tmp"));
    fs::write(&tmp, serde_json::to_vec_pretty(all)?)?;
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

    #[test]
    fn the_same_command_is_stored_once() {
        let dir = tempfile::tempdir().unwrap();
        let m = Missed::new(dir.path().to_path_buf());
        m.add(question("c1"), None).unwrap();
        m.add(question("c1"), None).unwrap();
        assert_eq!(m.list().len(), 1);
    }
}
