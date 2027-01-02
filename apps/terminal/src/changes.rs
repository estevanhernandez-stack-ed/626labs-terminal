//! What is not committed in a tab's folder: the files that git names, and
//! one file's diff. For the panel's second view, Changes.
//!
//! This is the one place where the Terminal starts `git`. The rules:
//!
//! - The view only shows. No command here writes to the repository, and
//!   git is asked to take no optional lock, so a look does not write the
//!   index.
//! - The folder is the tab's folder. It passes the folder checks
//!   (`folder.rs`) and is resolved (`doc::real`) before anything is looked
//!   for. The repository is the nearest folder above it that holds `.git`,
//!   found here and not by git, and git runs in that folder.
//! - `git` is a file found by its full path: the usual install folders,
//!   then the full folders of `PATH`. No shell reads the command, and a
//!   name with no folder is never started.
//! - Every argument is fixed but the path of one file, which comes after
//!   `--` and is read as a plain name (`--literal-pathspecs`). Its text is
//!   checked first ([`rel_ok`]).
//! - The program gets no input and no window. Its output is read up to a
//!   limit, and it has [`TIME`] to end. At most [`MAX_RUNNING`] run at once.
//! - A file that git does not know yet is read here, not by git: it must be
//!   a plain file under the repository, not a link, and text.
//!
//! A repository's own configuration can make git start a program. What git
//! has a switch for is turned off: the file system monitor
//! (`core.fsmonitor`), an external diff program (`--no-ext-diff`), a text
//! conversion (`--no-textconv`), a pager, and a folder that only looks like
//! a repository (`safe.bareRepository=explicit`). Submodules are not looked
//! into. Git has no switch for a clean filter or a filter process that its
//! configuration names (Git LFS is one): git runs it to compare a changed
//! file, as it does when the person runs `git status` in the tab.
//!
//! No test starts git, but one that is ignored and run by hand. The parsers
//! work on text and are tested on text.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{doc, folder};

/// The most files in a list.
pub const MAX_FILES: usize = 300;
/// The most bytes of one file's diff, and of one new file.
pub const MAX_FILE_BYTES: usize = 400 * 1024;
/// The most bytes of git's list that are read.
pub const MAX_LIST_BYTES: usize = 1024 * 1024;
/// The most lines of one diff that are given to the page.
pub const MAX_LINES: usize = 5000;
/// The most characters of one line. The rest of the line is cut.
pub const MAX_LINE_CHARS: usize = 2000;
/// How long git has to answer.
pub const TIME: Duration = Duration::from_secs(10);
/// How many git programs run at once, in all windows.
pub const MAX_RUNNING: usize = 4;
/// How many folders above the tab's folder are looked at for `.git`.
const MAX_UP: usize = 32;
/// The longest path of a file in a repository, in bytes.
const MAX_REL_BYTES: usize = 4096;

/// Before the command, in every call.
const FIXED: [&str; 7] = [
    "--no-pager",
    "--no-optional-locks",
    "--literal-pathspecs",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "safe.bareRepository=explicit",
];

/// The last commit, as git names it.
pub(crate) const HEAD: &str = "HEAD";

/// Where the default branch is looked for, in order, and the name each has
/// for the person. The names are fixed: no name that a repository gives
/// goes into an argument.
pub(crate) const BASES: [(&str, &str); 5] = [
    ("refs/remotes/origin/HEAD", "origin"),
    ("refs/remotes/origin/main", "origin/main"),
    ("refs/remotes/origin/master", "origin/master"),
    ("refs/heads/main", "main"),
    ("refs/heads/master", "master"),
];

/// The command for the short name of the branch that the remote's own
/// pointer names, such as `origin/main`.
pub(crate) const BASE_NAME: [&str; 3] = ["rev-parse", "--abbrev-ref", "refs/remotes/origin/HEAD"];

/// The most that git's answer to a question with one line may hold.
const MAX_ID_BYTES: usize = 512;
/// The longest name of a branch that the list shows.
const MAX_NAME_CHARS: usize = 100;

/// The list of files: every record ends in NUL, so a name needs no quotes.
const LIST: [&str; 6] = [
    "status",
    "--porcelain=v2",
    "--branch",
    "-z",
    "--untracked-files=all",
    "--ignore-submodules=all",
];

/// The switches of both diff calls.
const PLAIN: [&str; 6] = [
    "-M",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--no-relative",
    "--ignore-submodules=all",
];

/// The names of the environment that could point git at another
/// repository, another index or another program. They are not passed on.
const DROPPED: [&str; 10] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_EXTERNAL_DIFF",
    "GIT_DIFF_OPTS",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
];

/// The flag of `CreateProcess` for a program with no console window.
#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A rule of `folder.rs`, or the folder is missing.
    Folder,
    NoFolder,
    NoRepo,
    NoGit,
    /// Git ended with an error. Its words are not read.
    Failed,
    Slow,
    Busy,
    /// The text of the file's path.
    Name,
    TooLarge,
    NotAFile,
    Link,
    Gone,
    /// No default branch to compare the branch with.
    NoBase,
    /// The text of the commit to compare with.
    Base,
}

impl Refusal {
    /// Plain text for the window. Never holds a path.
    pub fn message(&self) -> &'static str {
        match self {
            Refusal::Folder => "This tab's folder cannot be read.",
            Refusal::NoFolder => "This tab has no folder.",
            Refusal::NoRepo => "This tab's folder is not in a git repository.",
            Refusal::NoGit => "Git was not found on this computer.",
            Refusal::Failed => "Git could not read this repository.",
            Refusal::Slow => "Git took too long.",
            Refusal::Busy => "Git is still at work. Try again in a moment.",
            Refusal::Name => "This file's name cannot be used here.",
            Refusal::TooLarge => "This file's changes are over 400 KB.",
            Refusal::NotAFile => "That is not a file.",
            Refusal::Link => "This is a link. Its target is not shown.",
            Refusal::Gone => "This file is gone.",
            Refusal::NoBase => "No default branch was found to compare this branch with.",
            Refusal::Base => "The commit to compare with cannot be used.",
        }
    }
}

/// What happened to a file since the last commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Modified,
    Added,
    Deleted,
    Renamed,
    /// Git does not know the file yet.
    New,
    Conflict,
}

/// One file of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    /// The path from the top of the repository, with `/`, as git gave it.
    pub path: String,
    /// The path for the window: `path`, masked in broadcast mode.
    pub shown: String,
    /// The path before a rename.
    pub orig: Option<String>,
    /// `orig` for the window, masked in broadcast mode.
    pub orig_shown: Option<String>,
    pub state: State,
    /// Lines added and removed, when git counted them.
    pub added: Option<u32>,
    pub removed: Option<u32>,
    pub binary: bool,
    /// A folder with a repository of its own. It has no diff here.
    pub folder: bool,
}

/// What the folder is compared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// What is not committed: the folder against the last commit.
    #[default]
    Work,
    /// The whole branch: the folder against the commit where the branch
    /// left the default branch.
    Branch,
}

/// The files that differ: those that are not committed, or those of the
/// whole branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    /// The name of the repository's folder.
    pub repo: String,
    /// The branch, or nothing when no branch is checked out.
    pub branch: Option<String>,
    /// The repository has no commit yet.
    pub initial: bool,
    pub files: Vec<File>,
    /// There are more files than the list holds.
    pub more: bool,
    /// The sums of the counts that are known.
    pub added: u32,
    pub removed: u32,
    /// The branch scope: the name of the default branch, for the person.
    pub base: Option<String>,
    /// The branch scope: the commit the files are compared with. The page
    /// gives it back for a file's diff, and it is checked again.
    pub base_id: Option<String>,
}

/// What a line of a diff is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Context,
    Added,
    Removed,
    /// Git's own words about the line before, such as a missing last line
    /// end.
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub kind: Kind,
    /// The line's number before the change and after it.
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hunk {
    /// Git's line above the hunk, or "New file".
    pub head: String,
    pub lines: Vec<Line>,
}

/// One file's changes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diff {
    pub hunks: Vec<Hunk>,
    /// One plain sentence in place of lines, or above them.
    pub note: Option<&'static str>,
    /// The diff has more lines than are given.
    pub cut: bool,
}

pub const NOTE_BINARY: &str = "A binary file. Its content is not shown.";
pub const NOTE_SAME: &str = "No lines differ.";
pub const NOTE_EMPTY: &str = "An empty file.";
pub const NOTE_CONFLICT: &str =
    "This file has a merge conflict. Git's combined diff is not drawn here.";
pub const NOTE_TO_LF: &str = "The removed lines end in CRLF and the added lines end in LF.";
pub const NOTE_TO_CRLF: &str = "The added lines end in CRLF and the removed lines end in LF.";
pub const NEW_FILE: &str = "New file";

// ---- the list ----------------------------------------------------------

/// What git's list says, before the counts are put in.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Status {
    pub branch: Option<String>,
    pub initial: bool,
    pub files: Vec<File>,
    pub more: bool,
}

impl Status {
    /// Takes one more file, up to the most that the list holds.
    fn keep(&mut self, found: File) {
        if self.files.len() < MAX_FILES {
            self.files.push(found);
        } else {
            self.more = true;
        }
    }
}

fn entry(path: &str, orig: Option<&str>, state: State) -> File {
    File {
        path: path.to_owned(),
        shown: path.to_owned(),
        orig: orig.map(str::to_owned),
        orig_shown: orig.map(str::to_owned),
        state,
        added: None,
        removed: None,
        binary: false,
        folder: path.ends_with('/'),
    }
}

/// The state of a file from git's two letters: the first is the change
/// that is staged, the second the change in the folder.
fn state_of(xy: &str) -> State {
    let mut letters = xy.chars();
    let staged = letters.next().unwrap_or('.');
    let folder = letters.next().unwrap_or('.');
    if folder == 'D' || staged == 'D' {
        State::Deleted
    } else if staged == 'A' {
        State::Added
    } else {
        State::Modified
    }
}

/// Reads `git status --porcelain=v2 --branch -z`. `cut` says that the text
/// ends before git's list did: the last record is then not whole, and is
/// left out. A record that is not understood is left out too.
pub(crate) fn parse_status(bytes: &[u8], cut: bool) -> Status {
    let mut out = Status {
        more: cut,
        ..Status::default()
    };
    let mut records: Vec<&[u8]> = bytes.split(|b| *b == 0).collect();
    // After the last NUL comes nothing, or a record that was cut.
    records.pop();
    let mut at = 0;
    while at < records.len() {
        // A record of a rename has a second record, the path before it.
        let pair = records[at].starts_with(b"2 ");
        let Ok(record) = std::str::from_utf8(records[at]) else {
            at += 1 + usize::from(pair);
            continue;
        };
        at += 1;
        let found = if let Some(head) = record.strip_prefix("# ") {
            if let Some(oid) = head.strip_prefix("branch.oid ") {
                out.initial = oid == "(initial)";
            } else if let Some(name) = head.strip_prefix("branch.head ") {
                out.branch = (name != "(detached)").then(|| name.to_owned());
            }
            None
        } else if let Some(path) = record.strip_prefix("? ") {
            Some(entry(path, None, State::New))
        } else if let Some(rest) = record.strip_prefix("1 ") {
            let parts: Vec<&str> = rest.splitn(8, ' ').collect();
            // A submodule is not looked into.
            (parts.len() == 8 && parts[1].starts_with('N'))
                .then(|| entry(parts[7], None, state_of(parts[0])))
        } else if let Some(rest) = record.strip_prefix("2 ") {
            let parts: Vec<&str> = rest.splitn(9, ' ').collect();
            // The path before the rename is the next record.
            let orig = records.get(at).and_then(|o| std::str::from_utf8(o).ok());
            at += 1;
            match orig {
                Some(orig) if parts.len() == 9 && parts[1].starts_with('N') => {
                    let state = if parts[0].contains('R') {
                        State::Renamed
                    } else {
                        State::Added
                    };
                    let orig = (state == State::Renamed).then_some(orig);
                    Some(entry(parts[8], orig, state))
                }
                _ => None,
            }
        } else if let Some(rest) = record.strip_prefix("u ") {
            let parts: Vec<&str> = rest.splitn(10, ' ').collect();
            (parts.len() == 10).then(|| entry(parts[9], None, State::Conflict))
        } else {
            None
        };
        if let Some(found) = found {
            out.keep(found);
        }
    }
    out
}

/// Reads `git diff --name-status -z`: a state, then the path in the next
/// record. A rename or a copy has two paths, the new one last. `cut` is as
/// in [`parse_status`].
pub(crate) fn parse_names(bytes: &[u8], cut: bool) -> Status {
    let mut out = Status {
        more: cut,
        ..Status::default()
    };
    let mut records: Vec<&[u8]> = bytes.split(|b| *b == 0).collect();
    records.pop();
    let mut at = 0;
    while at < records.len() {
        let state = records[at].first().copied();
        let paths = 1 + usize::from(matches!(state, Some(b'R' | b'C')));
        // The records of the paths are never read as a state.
        let text = |n: usize| records.get(n).and_then(|p| std::str::from_utf8(p).ok());
        let (first, last) = (text(at + 1), text(at + paths));
        at += 1 + paths;
        let (Some(first), Some(path)) = (first, last) else {
            continue;
        };
        let found = match state {
            Some(b'M' | b'T') => entry(path, None, State::Modified),
            Some(b'A' | b'C') => entry(path, None, State::Added),
            Some(b'D') => entry(path, None, State::Deleted),
            Some(b'R') => entry(path, Some(first), State::Renamed),
            Some(b'U') => entry(path, None, State::Conflict),
            _ => continue,
        };
        out.keep(found);
    }
    out
}

/// The branch's files and, after them, the files that git does not know
/// yet: those are in no diff, and come from the list of `status`. So does
/// a merge conflict: a diff against a commit calls such a file changed.
pub(crate) fn with_new(mut names: Status, status: Status) -> Status {
    for file in status.files {
        match file.state {
            State::New => names.keep(file),
            State::Conflict => match names.files.iter().position(|f| f.path == file.path) {
                Some(at) => names.files[at].state = State::Conflict,
                None => names.keep(file),
            },
            _ => {}
        }
    }
    names.more |= status.more;
    names.branch = status.branch;
    names
}

/// True for a commit's id as git prints it: 40 or 64 small hex digits. Such
/// a text is safe as an argument: it cannot be a switch or a path.
pub fn id_ok(id: &str) -> bool {
    (id.len() == 40 || id.len() == 64) && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The id in git's answer to `merge-base`: one line.
pub(crate) fn parse_id(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let id = text.strip_suffix('\n').unwrap_or(text);
    let id = id.strip_suffix('\r').unwrap_or(id);
    id_ok(id).then(|| id.to_owned())
}

/// A branch's name in git's answer, for the head of the list: one short
/// plain line, or nothing.
pub(crate) fn parse_name(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let name = text.strip_suffix('\n').unwrap_or(text);
    let name = name.strip_suffix('\r').unwrap_or(name);
    let plain = !name.is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.chars().any(char::is_control);
    plain.then(|| name.to_owned())
}

/// One file's counts from `git diff --numstat -z`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Count {
    pub path: String,
    /// Nothing for a binary file.
    pub lines: Option<(u32, u32)>,
}

/// Reads `git diff --numstat -z`. A file that was renamed has its two
/// paths in the two records that follow, the new one last.
pub(crate) fn parse_counts(bytes: &[u8]) -> Vec<Count> {
    let mut out = Vec::new();
    let mut records: Vec<&[u8]> = bytes.split(|b| *b == 0).collect();
    records.pop();
    let mut at = 0;
    while at < records.len() {
        let record = std::str::from_utf8(records[at]).unwrap_or("");
        at += 1;
        let parts: Vec<&str> = record.splitn(3, '\t').collect();
        if parts.len() != 3 {
            continue;
        }
        let path = if parts[2].is_empty() {
            let new = records
                .get(at + 1)
                .and_then(|p| std::str::from_utf8(p).ok());
            at += 2;
            match new {
                Some(new) => new,
                None => continue,
            }
        } else {
            parts[2]
        };
        let lines = match (parts[0].parse::<u32>(), parts[1].parse::<u32>()) {
            (Ok(added), Ok(removed)) => Some((added, removed)),
            _ if parts[0] == "-" && parts[1] == "-" => None,
            _ => continue,
        };
        out.push(Count {
            path: path.to_owned(),
            lines,
        });
    }
    out
}

/// The list with its counts. `repo` is the name of the repository's folder.
pub(crate) fn listing(repo: String, status: Status, counts: &[Count]) -> Listing {
    let mut files = status.files;
    let (mut added, mut removed) = (0u32, 0u32);
    for f in &mut files {
        let Some(count) = counts.iter().find(|c| c.path == f.path) else {
            continue;
        };
        match count.lines {
            Some((a, r)) => {
                f.added = Some(a);
                f.removed = Some(r);
                added = added.saturating_add(a);
                removed = removed.saturating_add(r);
            }
            None => f.binary = true,
        }
    }
    Listing {
        repo,
        branch: status.branch,
        initial: status.initial,
        files,
        more: status.more,
        added,
        removed,
        base: None,
        base_id: None,
    }
}

// ---- one file's diff ---------------------------------------------------

/// The two numbers a hunk starts at, from `@@ -a,b +c,d @@`.
fn hunk_start(head: &str) -> Option<(u32, u32)> {
    let rest = head.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let first = |side: &str| side.split(',').next()?.parse::<u32>().ok();
    Some((first(old)?, first(new)?))
}

/// A line for the page: no line end, and not longer than the page draws.
fn shown_line(text: &str) -> String {
    let text = text.strip_suffix('\r').unwrap_or(text);
    match text.char_indices().nth(MAX_LINE_CHARS) {
        Some((at, _)) => format!("{}\u{2026}", &text[..at]),
        None => text.to_owned(),
    }
}

/// Reads the text of `git diff --patch` for one file. The lines above the
/// first hunk name the file, which the page has already, and are not kept.
pub(crate) fn parse_diff(bytes: &[u8]) -> Diff {
    let text = String::from_utf8_lossy(bytes);
    let mut out = Diff::default();
    let mut lines = 0usize;
    let (mut old, mut new) = (0u32, 0u32);
    let mut in_hunk = false;
    // Lines that end in CR, and lines in all: removed, then added.
    let (mut cr, mut all) = ([0usize; 2], [0usize; 2]);
    // The text ends in a line end: what comes after it is not a line.
    let body = text.strip_suffix('\n').unwrap_or(&text);
    for raw in body.split('\n') {
        if raw.starts_with("@@@") {
            return Diff {
                note: Some(NOTE_CONFLICT),
                ..Diff::default()
            };
        }
        if raw.starts_with("@@ ") {
            let Some((a, b)) = hunk_start(raw) else {
                in_hunk = false;
                continue;
            };
            (old, new) = (a, b);
            in_hunk = true;
            out.hunks.push(Hunk {
                head: shown_line(raw),
                lines: Vec::new(),
            });
            continue;
        }
        if !in_hunk {
            if raw.starts_with("Binary files ") || raw.starts_with("GIT binary patch") {
                out.note = Some(NOTE_BINARY);
            }
            continue;
        }
        let (kind, body) = match raw.chars().next() {
            Some('+') => (Kind::Added, &raw[1..]),
            Some('-') => (Kind::Removed, &raw[1..]),
            Some(' ') => (Kind::Context, &raw[1..]),
            Some('\\') => (Kind::Note, raw[1..].trim_start()),
            // Git can leave the space out of an empty line.
            None => (Kind::Context, ""),
            // The next file's first line: this hunk is over.
            Some(_) => {
                in_hunk = false;
                continue;
            }
        };
        if lines >= MAX_LINES {
            out.cut = true;
            break;
        }
        lines += 1;
        let (was, now) = match kind {
            Kind::Added => (None, Some(new)),
            Kind::Removed => (Some(old), None),
            Kind::Context => (Some(old), Some(new)),
            Kind::Note => (None, None),
        };
        match kind {
            Kind::Added => new = new.saturating_add(1),
            Kind::Removed => old = old.saturating_add(1),
            Kind::Context => {
                old = old.saturating_add(1);
                new = new.saturating_add(1);
            }
            Kind::Note => {}
        }
        let side = match kind {
            Kind::Removed => Some(0),
            Kind::Added => Some(1),
            _ => None,
        };
        if let Some(side) = side {
            all[side] += 1;
            cr[side] += usize::from(body.ends_with('\r'));
        }
        if let Some(hunk) = out.hunks.last_mut() {
            hunk.lines.push(Line {
                kind,
                old: was,
                new: now,
                text: shown_line(body),
            });
        }
    }
    if out.note.is_none() {
        out.note = if out.hunks.is_empty() {
            Some(NOTE_SAME)
        } else if cr[0] > 0 && cr[0] == all[0] && cr[1] == 0 && all[1] > 0 {
            Some(NOTE_TO_LF)
        } else if cr[1] > 0 && cr[1] == all[1] && cr[0] == 0 && all[0] > 0 {
            Some(NOTE_TO_CRLF)
        } else {
            None
        };
    }
    out
}

/// A file that git does not know yet, as a diff: every line is added.
pub(crate) fn new_file(bytes: &[u8]) -> Diff {
    if bytes.is_empty() {
        return Diff {
            note: Some(NOTE_EMPTY),
            ..Diff::default()
        };
    }
    let text = match std::str::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => text,
        _ => {
            return Diff {
                note: Some(NOTE_BINARY),
                ..Diff::default()
            }
        }
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let body = text.strip_suffix('\n').unwrap_or(text);
    let mut lines = Vec::new();
    let mut cut = false;
    for (i, line) in body.split('\n').enumerate() {
        if i >= MAX_LINES {
            cut = true;
            break;
        }
        lines.push(Line {
            kind: Kind::Added,
            old: None,
            new: Some(i as u32 + 1),
            text: shown_line(line),
        });
    }
    Diff {
        hunks: vec![Hunk {
            head: NEW_FILE.to_owned(),
            lines,
        }],
        note: None,
        cut,
    }
}

// ---- the folder, the file and the program --------------------------------

/// True when `rel` is a path inside a repository that can be given to git
/// and joined to the repository's folder: parts with `/` between them, no
/// part that is empty, `.` or `..`, and no control character. On Windows
/// also no `\` and no `:`, which would name another folder or a stream.
pub fn rel_ok(rel: &str) -> bool {
    let plain = !rel.is_empty()
        && rel.len() <= MAX_REL_BYTES
        && !rel.chars().any(char::is_control)
        && rel
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    plain && (cfg!(not(windows)) || !rel.contains(['\\', ':']))
}

/// The repository that `folder` is in: the nearest folder, from `folder`
/// up, that holds `.git`.
pub(crate) fn root_of(folder: &Path) -> Option<PathBuf> {
    let mut at = Some(folder);
    for _ in 0..MAX_UP {
        let dir = at?;
        if dir.join(".git").symlink_metadata().is_ok() {
            return Some(dir.to_path_buf());
        }
        at = dir.parent();
    }
    None
}

/// The tab's folder, checked and resolved, and its repository.
fn repository(folder: Option<&str>) -> Result<PathBuf, Refusal> {
    let raw = folder.ok_or(Refusal::NoFolder)?;
    let asked = folder::check_folder(raw).map_err(|_| Refusal::Folder)?;
    let real = doc::real(&asked).map_err(|_| Refusal::Folder)?;
    root_of(&real).ok_or(Refusal::NoRepo)
}

/// The folders where git is looked for, in order: the usual installs, then
/// the full folders of `PATH`. `var` reads the environment.
#[cfg(windows)]
pub(crate) fn places(var: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for name in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(dir) = var(name) {
            out.push(format!("{dir}\\Git\\cmd"));
        }
    }
    if let Some(dir) = var("LOCALAPPDATA") {
        out.push(format!("{dir}\\Programs\\Git\\cmd"));
    }
    if let Some(path) = var("PATH") {
        out.extend(path.split(';').map(|dir| dir.trim().to_owned()));
    }
    full_folders(out)
}

/// The folders where git is looked for on macOS and Linux. `/usr/bin` is
/// not one of them on macOS: the program there is a stand-in that can ask
/// the person to install the developer tools.
#[cfg(not(windows))]
pub(crate) fn places(var: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut out: Vec<String> = [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/Library/Developer/CommandLineTools/usr/bin",
        "/Applications/Xcode.app/Contents/Developer/usr/bin",
    ]
    .iter()
    .map(|dir| (*dir).to_owned())
    .collect();
    if let Some(path) = var("PATH") {
        out.extend(path.split(':').map(str::to_owned));
    }
    if cfg!(target_os = "macos") {
        out.retain(|dir| dir.trim_end_matches('/') != "/usr/bin");
    }
    full_folders(out)
}

/// Only full local folders, each once: the text rules of `folder.rs`.
fn full_folders(list: Vec<String>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for dir in list {
        if let Ok(path) = folder::check_folder_text(&dir) {
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
    out
}

#[cfg(windows)]
const PROGRAM: &str = "git.exe";
#[cfg(not(windows))]
const PROGRAM: &str = "git";

/// The git program: the first of [`places`] that holds one.
fn find_git() -> Option<PathBuf> {
    places(|name| std::env::var(name).ok())
        .into_iter()
        .map(|dir| dir.join(PROGRAM))
        .find(|program| program.is_file())
}

/// The programs that run now.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// One of the [`MAX_RUNNING`] places. It is free again when this is dropped.
struct Slot(&'static AtomicUsize);

impl Slot {
    fn take(count: &'static AtomicUsize) -> Option<Slot> {
        let mut now = count.load(Ordering::SeqCst);
        while now < MAX_RUNNING {
            match count.compare_exchange(now, now + 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return Some(Slot(count)),
                Err(other) => now = other,
            }
        }
        None
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The arguments of one call: the fixed ones, the command's own, and the
/// file's paths after `--`.
pub(crate) fn arguments(command: &[&str], paths: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = FIXED.iter().map(|a| (*a).to_owned()).collect();
    out.extend(command.iter().map(|a| (*a).to_owned()));
    if !paths.is_empty() {
        out.push("--".to_owned());
        out.extend(paths.iter().map(|p| (*p).to_owned()));
    }
    out
}

/// The command for the counts of every file. `against` is [`HEAD`], or a
/// commit's id that passed [`id_ok`]: the folder is compared with it.
pub(crate) fn count_command(against: &str) -> Vec<&str> {
    let mut out = vec!["diff", against, "--numstat", "-z"];
    out.extend(PLAIN);
    out
}

/// The command for one file's diff. `against` as in [`count_command`].
pub(crate) fn file_command(against: &str) -> Vec<&str> {
    let mut out = vec!["diff", against, "--patch"];
    out.extend(PLAIN);
    out
}

/// The command for the files that differ from a commit, with their states.
/// `against` as in [`count_command`].
pub(crate) fn names_command(against: &str) -> Vec<&str> {
    let mut out = vec!["diff", against, "--name-status", "-z"];
    out.extend(PLAIN);
    out
}

/// The command for the commit where the branch left `name`, one of
/// [`BASES`].
pub(crate) fn base_command(name: &'static str) -> [&'static str; 3] {
    ["merge-base", "HEAD", name]
}

fn end(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Runs git in `root` and gives its output: at most `limit` bytes, and
/// whether there was more. The one place that starts a program.
fn run(git: &Path, root: &Path, args: &[String], limit: usize) -> Result<(Vec<u8>, bool), Refusal> {
    let slot = Slot::take(&RUNNING).ok_or(Refusal::Busy)?;
    let mut command = Command::new(git);
    command
        .current_dir(root)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0");
    for name in DROPPED {
        command.env_remove(name);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|_| Refusal::NoGit)?;
    let Some(mut output) = child.stdout.take() else {
        end(&mut child);
        return Err(Refusal::Failed);
    };
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        // The place is free when the output ends, not when the wait does.
        let _slot = slot;
        let mut bytes = Vec::new();
        let read = (&mut output).take(limit as u64 + 1).read_to_end(&mut bytes);
        let _ = tell.send(read.map(|_| bytes));
    });
    let started = Instant::now();
    let mut bytes = match told.recv_timeout(TIME) {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => {
            end(&mut child);
            return Err(Refusal::Failed);
        }
        Err(_) => {
            end(&mut child);
            return Err(Refusal::Slow);
        }
    };
    if bytes.len() > limit {
        end(&mut child);
        bytes.truncate(limit);
        return Ok((bytes, true));
    }
    // The output ended, so the program is about to end.
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok((bytes, false)),
            Ok(Some(_)) => return Err(Refusal::Failed),
            Ok(None) if started.elapsed() < TIME => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                end(&mut child);
                return Err(Refusal::Slow);
            }
        }
    }
}

/// The name of a folder, for the head of the list.
fn name_of(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The counts of every file against `against`. The list is still worth
/// showing with no counts, so an error is no counts.
fn counts(git: &Path, root: &Path, against: &str) -> Vec<Count> {
    let args = arguments(&count_command(against), &[]);
    match run(git, root, &args, MAX_LIST_BYTES) {
        Ok((bytes, _)) => parse_counts(&bytes),
        Err(_) => Vec::new(),
    }
}

/// The commit where the branch left the default branch, and that branch's
/// name for the person. The first of [`BASES`] that the repository has.
fn base(git: &Path, root: &Path) -> Result<(String, String), Refusal> {
    for (name, shown) in BASES {
        let args = arguments(&base_command(name), &[]);
        let id = match run(git, root, &args, MAX_ID_BYTES) {
            Ok((bytes, false)) => parse_id(&bytes),
            Ok((_, true)) => None,
            // Git's own error: the repository has no such name, or no
            // commit in common. The next name is tried.
            Err(Refusal::Failed) => None,
            Err(other) => return Err(other),
        };
        let Some(id) = id else {
            continue;
        };
        // What the remote's own pointer names, when that is the one.
        let named = (name == BASES[0].0)
            .then(|| run(git, root, &arguments(&BASE_NAME, &[]), MAX_ID_BYTES).ok())
            .flatten()
            .and_then(|(bytes, cut)| (!cut).then(|| parse_name(&bytes)).flatten());
        return Ok((id, named.unwrap_or_else(|| shown.to_owned())));
    }
    Err(Refusal::NoBase)
}

/// The files of the whole branch: what differs from the commit where the
/// branch left the default branch, and what git does not know yet.
fn branch_list(git: &Path, root: &Path, status: Status) -> Result<Listing, Refusal> {
    // With no commit there is nothing to compare with.
    if status.initial {
        return Err(Refusal::NoBase);
    }
    let (id, shown) = base(git, root)?;
    let args = arguments(&names_command(&id), &[]);
    let (bytes, cut) = run(git, root, &args, MAX_LIST_BYTES)?;
    let names = with_new(parse_names(&bytes, cut), status);
    let counts = if names.files.is_empty() {
        Vec::new()
    } else {
        counts(git, root, &id)
    };
    let mut out = listing(name_of(root), names, &counts);
    out.base = Some(shown);
    out.base_id = Some(id);
    Ok(out)
}

/// The files of the tab's folder that differ: those that are not committed,
/// or those of the whole branch.
pub fn list(folder: Option<&str>, scope: Scope) -> Result<Listing, Refusal> {
    let root = repository(folder)?;
    let git = find_git().ok_or(Refusal::NoGit)?;
    let (bytes, cut) = run(&git, &root, &arguments(&LIST, &[]), MAX_LIST_BYTES)?;
    let status = parse_status(&bytes, cut);
    if scope == Scope::Branch {
        return branch_list(&git, &root, status);
    }
    // With no commit there is nothing to count against.
    let counts = if status.initial || status.files.is_empty() {
        Vec::new()
    } else {
        counts(&git, &root, HEAD)
    };
    Ok(listing(name_of(&root), status, &counts))
}

/// Reads a file that git does not know yet. It must be a plain file under
/// the repository: not a link, and not behind one that leads outside.
fn read_new(root: &Path, rel: &str) -> Result<Diff, Refusal> {
    let mut path = root.to_path_buf();
    path.extend(rel.split('/'));
    let text = path.to_str().ok_or(Refusal::Name)?;
    let path = folder::check_folder_text(text).map_err(|_| Refusal::Name)?;
    let meta = path.symlink_metadata().map_err(|_| Refusal::Gone)?;
    if meta.file_type().is_symlink() {
        return Err(Refusal::Link);
    }
    if !meta.is_file() {
        return Err(Refusal::NotAFile);
    }
    let real = doc::real(&path).map_err(|_| Refusal::Gone)?;
    let top = doc::real(root).map_err(|_| Refusal::Folder)?;
    if !doc::within(&real, &top) {
        return Err(Refusal::Link);
    }
    if meta.len() > MAX_FILE_BYTES as u64 {
        return Err(Refusal::TooLarge);
    }
    let mut bytes = Vec::new();
    #[cfg(windows)]
    let opened = std::fs::File::open(&real).map_err(|_| Refusal::Gone)?;
    // The open follows no link and waits on no pipe.
    #[cfg(unix)]
    let opened = doc::open_file(&real).map_err(|_| Refusal::Gone)?;
    opened
        .take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Refusal::Gone)?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(Refusal::TooLarge);
    }
    Ok(new_file(&bytes))
}

/// One file's changes against the last commit. `fresh` says that nothing of
/// the file is committed (git does not know it, or there is no commit yet):
/// the file itself is then read, and git is not started.
pub fn file(
    folder: Option<&str>,
    rel: &str,
    orig: Option<&str>,
    fresh: bool,
    base: Option<&str>,
) -> Result<Diff, Refusal> {
    if !rel_ok(rel) || orig.is_some_and(|o| !rel_ok(o)) {
        return Err(Refusal::Name);
    }
    if base.is_some_and(|id| !id_ok(id)) {
        return Err(Refusal::Base);
    }
    let root = repository(folder)?;
    if fresh {
        return read_new(&root, rel);
    }
    let git = find_git().ok_or(Refusal::NoGit)?;
    let mut paths = vec![rel];
    paths.extend(orig);
    let args = arguments(&file_command(base.unwrap_or(HEAD)), &paths);
    match run(&git, &root, &args, MAX_FILE_BYTES)? {
        (_, true) => Err(Refusal::TooLarge),
        (bytes, false) => Ok(parse_diff(&bytes)),
    }
}

#[cfg(test)]
mod tests;
