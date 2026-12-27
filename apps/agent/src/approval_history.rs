//! The last approvals, for the Status view (approval bar spec, Este's
//! answer 5: per repo).
//!
//! `approvals.json` in the Agent home keeps the last [`KEEP`] choices: when,
//! the Lab-stamped sender kind, the action, the repo and the choice. The repo
//! is the name of the folder that holds `.git` above the path, or else the
//! path's own folder name. A full path is never kept, and activity.log stays
//! kind and id only. JSON on disk is camelCase.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::policy::PathKind;

pub const FILE: &str = "approvals.json";
/// Entries kept on disk.
pub const KEEP: usize = 50;
/// Entries the Status view shows.
pub const SHOW: usize = 10;
/// How far up a `.git` folder is looked for.
const MAX_LEVELS: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// UTC epoch milliseconds.
    pub at_ms: u64,
    /// `oauth` or `agent`.
    pub sender_kind: String,
    /// `openFile` or `openTerminal`.
    pub action: String,
    pub repo: String,
    /// `once`, `always`, `deny` or `noAnswer`.
    pub choice: String,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The repo a path belongs to: the nearest folder above it that holds
/// `.git`, else the path's own folder. Only the folder's name is returned.
pub fn repo_name(path: &Path, kind: PathKind) -> String {
    let start = match kind {
        PathKind::File => path.parent(),
        PathKind::Folder => Some(path),
    };
    let Some(start) = start else {
        return "(unknown)".to_owned();
    };
    let name = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.display().to_string())
    };
    for folder in start.ancestors().take(MAX_LEVELS) {
        if folder.join(".git").exists() {
            return name(folder);
        }
    }
    name(start)
}

fn read(home: &Path) -> Vec<Entry> {
    fs::read_to_string(home.join(FILE))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Adds one entry and keeps the last [`KEEP`]. A damaged file starts over.
pub fn append(home: &Path, entry: Entry) -> io::Result<()> {
    let mut all = read(home);
    all.push(entry);
    let drop = all.len().saturating_sub(KEEP);
    all.drain(..drop);
    crate::files::make_dir(home)?;
    let tmp = home.join("approvals.json.tmp");
    crate::files::write(
        &tmp,
        serde_json::to_string_pretty(&all).map_err(io::Error::other)?,
    )?;
    fs::rename(&tmp, home.join(FILE))
}

/// The newest [`SHOW`] entries, newest first.
pub fn recent(home: &Path) -> Vec<Entry> {
    let mut all = read(home);
    all.reverse();
    all.truncate(SHOW);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: u64) -> Entry {
        Entry {
            at_ms: n,
            sender_kind: "agent".into(),
            action: "openFile".into(),
            repo: format!("repo{n}"),
            choice: "once".into(),
        }
    }

    #[test]
    fn keeps_the_last_fifty_and_shows_the_newest_ten_first() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..60 {
            append(dir.path(), entry(n)).unwrap();
        }
        let text = fs::read_to_string(dir.path().join(FILE)).unwrap();
        let all: Vec<Entry> = serde_json::from_str(&text).unwrap();
        assert_eq!(all.len(), KEEP);
        assert_eq!(all[0].at_ms, 10);
        assert!(text.contains("senderKind") && text.contains("atMs"));
        let shown = recent(dir.path());
        assert_eq!(shown.len(), SHOW);
        assert_eq!(shown[0].at_ms, 59);
        assert_eq!(shown[9].at_ms, 50);
    }

    #[test]
    fn a_damaged_file_starts_over() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE), "not json").unwrap();
        assert!(recent(dir.path()).is_empty());
        append(dir.path(), entry(1)).unwrap();
        assert_eq!(recent(dir.path()).len(), 1);
    }

    #[test]
    fn the_repo_is_the_folder_with_git_or_the_own_folder() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("my-app");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::create_dir_all(repo.join("docs").join("deep")).unwrap();
        let file = repo.join("docs").join("deep").join("plan.md");
        fs::write(&file, "x").unwrap();
        assert_eq!(repo_name(&file, PathKind::File), "my-app");
        assert_eq!(repo_name(&repo.join("docs"), PathKind::Folder), "my-app");
        let loose = dir.path().join("Notes");
        fs::create_dir_all(&loose).unwrap();
        assert_eq!(repo_name(&loose.join("a.md"), PathKind::File), "Notes");
        assert_eq!(repo_name(&loose, PathKind::Folder), "Notes");
    }
}
