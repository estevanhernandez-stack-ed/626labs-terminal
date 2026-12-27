//! Resume a closed Claude Code tab.
//!
//! When an approved command starts Claude Code with `--session-id <id>`,
//! the Terminal keeps the id, the folder and the permission mode. A later
//! click on Resume opens a new tab and writes `claude --resume <id>` into
//! it. That is the third place where the Terminal writes a command to a
//! shell, after an approved run and a timed run, so the rules are narrow:
//!
//! - A record is made only from a command that the person approved.
//! - The command that Resume writes is fixed text. Its two variable parts
//!   are the id (8-4-4-4-12 lowercase hex, checked when it is read from the
//!   command, when it is read from disk and when it is used) and the
//!   permission mode (one of a short list, the same one as approved).
//! - A session started with `bypassPermissions` is not kept. Resume has no
//!   approval bar, and that mode should always pass one.
//! - The window sends only an id. It must match a record.
//! - Nothing here comes from the Lab. Resume is a click in the window.
//!
//! The id is in the approved command because the Agent put it there (the
//! `{session-id}` recipe placeholder). The tab's output never shows it.
//!
//! The command is read by the quoting of the shell it was typed into:
//! PowerShell here on Windows, zsh and bash in `resume/unix.rs`, which also
//! holds the Unix care for the file.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[cfg(unix)]
mod unix;

/// What the window is told when a record cannot be taken or written.
pub const GONE: &str = "That session cannot be resumed.";
/// The most records kept. The oldest goes first.
pub const MAX_RECORDS: usize = 20;
/// The longest name kept, in characters. The same as a tab's title.
pub const MAX_NAME_CHARS: usize = crate::title::MAX_TITLE_CHARS;
const MAX_FOLDER_CHARS: usize = 1024;

/// The permission modes that Resume may write again. `bypassPermissions`
/// is not here on purpose.
pub const MODES: [&str; 5] = ["acceptEdits", "auto", "dontAsk", "manual", "plan"];
/// The options that are refused in any form but the two plain ones:
/// `--session-id <id>` and `--permission-mode <mode>`.
const FLAGS: [&str; 4] = [
    "--session-id",
    "--permission-mode",
    "--dangerously",
    "--allow-dangerously",
];

/// One Claude Code session that the Terminal started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Record {
    pub id: String,
    pub folder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    pub name: String,
    pub started_at_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct File {
    version: u32,
    tabs: Vec<Record>,
}

/// What the window shows for a record. No full path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub id: String,
    pub name: String,
    pub folder_name: String,
    pub started_at_ms: u64,
    pub mode: Option<String>,
}

/// A session id as `claude` takes it: 8-4-4-4-12 lowercase hex.
pub fn session_id_ok(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(c),
        })
}

fn mode_ok(m: &str) -> bool {
    MODES.contains(&m)
}

#[cfg(windows)]
fn is_single_quote(c: char) -> bool {
    matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}')
}

#[cfg(windows)]
fn is_double_quote(c: char) -> bool {
    matches!(c, '"' | '\u{201C}' | '\u{201D}' | '\u{201E}')
}

/// One word of a command line. A word with a quote in it is opaque: its
/// text is a value (a task text), never an option. `words` keeps nothing
/// when such a word would reach `claude` as an option that is refused.
#[derive(Debug, PartialEq, Eq)]
enum Word {
    Plain(String),
    Quoted,
}

/// The words of a simple PowerShell command: one program and its
/// arguments, up to a `--`. `None` when the line is more than that (a second
/// command, a pipe, a variable, an escape) or a quote does not end.
/// PowerShell reads the typographic quotes as quotes too, so they count.
///
/// PowerShell drops the quotes before `claude` reads a word, so each word is
/// read as `claude` gets it: a quoted flag that would be refused bare is
/// refused too. Inside double quotes a `$` or a backtick keeps nothing,
/// because PowerShell puts a value or an escape there.
#[cfg(windows)]
fn words(command: &str) -> Option<Vec<Word>> {
    // Each word's value, and whether a quote was in it.
    let mut found: Vec<(String, bool)> = Vec::new();
    let mut word: Option<(String, bool)> = None;
    // 0 outside, 1 in single quotes, 2 in double quotes.
    let mut state = 0u8;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match state {
            1 => {
                let held = &mut word.as_mut()?.0;
                if !is_single_quote(c) {
                    held.push(c);
                } else if chars.peek().copied().is_some_and(is_single_quote) {
                    // A doubled quote is one quote of the text.
                    chars.next();
                    held.push('\'');
                } else {
                    state = 0;
                }
            }
            2 => {
                let held = &mut word.as_mut()?.0;
                if is_double_quote(c) {
                    if chars.peek().copied().is_some_and(is_double_quote) {
                        chars.next();
                        held.push('"');
                    } else {
                        state = 0;
                    }
                } else if matches!(c, '$' | '`') {
                    return None;
                } else {
                    held.push(c);
                }
            }
            _ => {
                if is_single_quote(c) {
                    state = 1;
                    word.get_or_insert_default().1 = true;
                } else if is_double_quote(c) {
                    state = 2;
                    word.get_or_insert_default().1 = true;
                } else if c.is_whitespace() {
                    if c != ' ' {
                        return None;
                    }
                    found.extend(word.take());
                } else if c.is_control()
                    || matches!(
                        c,
                        '`' | ';'
                            | '|'
                            | '&'
                            | '$'
                            | '('
                            | ')'
                            | '{'
                            | '}'
                            | '<'
                            | '>'
                            | '@'
                            | '#'
                            | ','
                            | '%'
                    )
                {
                    return None;
                } else {
                    word.get_or_insert_default().0.push(c);
                }
            }
        }
    }
    if state != 0 {
        return None;
    }
    found.extend(word);
    // `claude` reads no option at or after a `--`.
    if let Some(end) = found.iter().position(|(w, _)| w == "--") {
        found.truncate(end);
    }
    if found
        .iter()
        .any(|(w, quoted)| *quoted && FLAGS.iter().any(|f| w.starts_with(f)))
    {
        return None;
    }
    Some(
        found
            .into_iter()
            .map(|(w, quoted)| if quoted { Word::Quoted } else { Word::Plain(w) })
            .collect(),
    )
}

/// What an approved command says about the session it starts.
#[derive(Debug, PartialEq, Eq)]
pub struct Started {
    pub id: String,
    pub mode: Option<String>,
}

/// Reads an approved command. `Some` only for one plain `claude` command
/// that has `--session-id <id>` once, outside every quote, and a permission
/// mode that Resume may write again (or none).
pub fn started(command: &str) -> Option<Started> {
    #[cfg(unix)]
    use unix::words;
    let words = words(command)?;
    match words.first()? {
        Word::Plain(w) if w == "claude" || w == "claude.exe" => {}
        _ => return None,
    }
    let mut id: Option<String> = None;
    let mut mode: Option<String> = None;
    let mut i = 1;
    while i < words.len() {
        let Word::Plain(w) = &words[i] else {
            i += 1;
            continue;
        };
        if w == "--session-id" {
            let Some(Word::Plain(v)) = words.get(i + 1) else {
                return None;
            };
            if id.is_some() || !session_id_ok(v) {
                return None;
            }
            id = Some(v.clone());
            i += 2;
        } else if w == "--permission-mode" {
            let Some(Word::Plain(v)) = words.get(i + 1) else {
                return None;
            };
            if mode.is_some() || !mode_ok(v) {
                return None;
            }
            mode = Some(v.clone());
            i += 2;
        } else if FLAGS.iter().any(|f| w.starts_with(f)) {
            // The `--name=value` forms and the options that skip
            // permissions: not kept.
            return None;
        } else {
            i += 1;
        }
    }
    Some(Started { id: id?, mode })
}

/// The command that Resume writes. Fixed text; `None` if a part is not
/// what it must be.
pub fn resume_command(id: &str, mode: Option<&str>) -> Option<String> {
    if !session_id_ok(id) {
        return None;
    }
    match mode {
        None => Some(format!("claude --resume {id}")),
        Some(m) if mode_ok(m) => Some(format!("claude --resume {id} --permission-mode {m}")),
        Some(_) => None,
    }
}

/// What a Resume needs before a tab opens: the fixed command, and the
/// record's folder, which gets the checks of `--dir` again.
pub fn prepare(record: &Record) -> Result<(String, PathBuf), String> {
    let command = resume_command(&record.id, record.mode.as_deref()).ok_or(GONE.to_owned())?;
    let folder = crate::folder::check_folder(&record.folder).map_err(|r| r.message().to_owned())?;
    Ok((command, folder))
}

fn record_ok(r: &Record) -> bool {
    session_id_ok(&r.id)
        && r.mode.as_deref().is_none_or(mode_ok)
        && !r.folder.is_empty()
        && r.folder.chars().count() <= MAX_FOLDER_CHARS
        && !r.folder.chars().any(char::is_control)
        && r.name.chars().count() <= MAX_NAME_CHARS
        && !r
            .name
            .chars()
            .any(|c| c.is_control() || pipe::text::is_hidden(c))
}

/// The records, and which of them has an open tab now. The open tabs are
/// in memory only: after a restart, every record is closed.
#[derive(Default)]
pub struct Store {
    records: Vec<Record>,
    open: HashMap<String, u32>,
    /// Records that a Resume click took and whose new tab is not up yet.
    claimed: HashSet<String>,
}

impl Store {
    pub fn from_records(records: Vec<Record>) -> Self {
        let mut store = Self::default();
        for r in records {
            if record_ok(&r) && !store.records.iter().any(|x| x.id == r.id) {
                store.records.push(r);
            }
        }
        store.trim();
        store
    }

    pub fn records(&self) -> &[Record] {
        &self.records
    }

    fn trim(&mut self) {
        while self.records.len() > MAX_RECORDS {
            let gone = self.records.remove(0);
            self.open.remove(&gone.id);
            self.claimed.remove(&gone.id);
        }
    }

    /// An approved command ran in `tab`. Returns true when a record was
    /// kept, which is when the file must be saved.
    pub fn on_started(&mut self, tab: u32, folder: &str, command: &str, now_ms: u64) -> bool {
        let Some(s) = started(command) else {
            return false;
        };
        let record = Record {
            id: s.id,
            folder: folder.to_owned(),
            mode: s.mode,
            name: String::new(),
            started_at_ms: now_ms,
        };
        if !record_ok(&record) {
            return false;
        }
        self.records.retain(|r| r.id != record.id);
        self.open.insert(record.id.clone(), tab);
        self.records.push(record);
        self.trim();
        true
    }

    /// The session in `tab` has this name now. `name` is a tab title that
    /// already went through the title rule. Returns true when it changed.
    pub fn on_named(&mut self, tab: u32, name: &str) -> bool {
        let Some(id) = self
            .open
            .iter()
            .find(|(_, t)| **t == tab)
            .map(|(id, _)| id.clone())
        else {
            return false;
        };
        let name: String = name
            .chars()
            .filter(|c| !c.is_control() && !pipe::text::is_hidden(*c))
            .take(MAX_NAME_CHARS)
            .collect();
        match self.records.iter_mut().find(|r| r.id == id) {
            Some(r) if r.name != name => {
                r.name = name;
                true
            }
            _ => false,
        }
    }

    fn is_closed(&self, id: &str, alive: &dyn Fn(u32) -> bool) -> bool {
        !self.claimed.contains(id) && self.open.get(id).is_none_or(|tab| !alive(*tab))
    }

    /// The records with no open tab, newest first.
    pub fn closed(&self, alive: &dyn Fn(u32) -> bool) -> Vec<View> {
        self.records
            .iter()
            .rev()
            .filter(|r| self.is_closed(&r.id, alive))
            .map(|r| View {
                id: r.id.clone(),
                name: r.name.clone(),
                folder_name: crate::title::folder_name(&r.folder),
                started_at_ms: r.started_at_ms,
                mode: r.mode.clone(),
            })
            .collect()
    }

    /// Takes the record to resume: it must exist and have no open tab.
    /// Until `on_resumed` or `release`, a second click gets nothing, so one
    /// session is never resumed in two tabs.
    pub fn claim(&mut self, id: &str, alive: &dyn Fn(u32) -> bool) -> Option<Record> {
        if !session_id_ok(id) || !self.is_closed(id, alive) {
            return None;
        }
        let record = self.records.iter().find(|r| r.id == id).cloned()?;
        self.claimed.insert(record.id.clone());
        Some(record)
    }

    /// The resume did not start: the record can be taken again.
    pub fn release(&mut self, id: &str) {
        self.claimed.remove(id);
    }

    /// The resumed session runs in `tab` now.
    pub fn on_resumed(&mut self, id: &str, tab: u32) {
        self.claimed.remove(id);
        if self.records.iter().any(|r| r.id == id) {
            self.open.insert(id.to_owned(), tab);
        }
    }

    /// Drops a record that has no open tab. Returns true when one went.
    pub fn forget(&mut self, id: &str, alive: &dyn Fn(u32) -> bool) -> bool {
        if !self.is_closed(id, alive) {
            return false;
        }
        let before = self.records.len();
        self.records.retain(|r| r.id != id);
        self.open.remove(id);
        self.records.len() != before
    }
}

/// The store for the running Terminal, with its file. Every change that
/// the file holds is saved at once. A failed save is not an error for the
/// person: the record still works until the Terminal closes.
pub struct Resumes {
    store: Mutex<Store>,
    path: Option<PathBuf>,
}

impl Resumes {
    /// No records and no file, for a Terminal with no Agent (`connected.rs`):
    /// the Agent home is neither read nor written.
    pub fn none() -> Self {
        Self {
            store: Mutex::new(Store::default()),
            path: None,
        }
    }

    pub fn open() -> Self {
        let path = file_path();
        let records = path.as_deref().map(load).unwrap_or_default();
        Self {
            store: Mutex::new(Store::from_records(records)),
            path,
        }
    }

    /// Runs `f` on the store. `f` returns its answer and whether the
    /// records changed; a change is saved.
    pub fn with<T>(&self, f: impl FnOnce(&mut Store) -> (T, bool)) -> Option<T> {
        let mut store = self.store.lock().ok()?;
        let (answer, changed) = f(&mut store);
        if changed {
            if let Some(path) = &self.path {
                let _ = save(path, store.records());
            }
        }
        Some(answer)
    }
}

/// The file with the records, in the Agent's home folder. `None` when the
/// profile folder is not known: then nothing is kept on disk.
pub fn file_path() -> Option<PathBuf> {
    let profile = std::env::var_os(crate::folder::PROFILE_VAR)?;
    if profile.is_empty() {
        return None;
    }
    Some(
        PathBuf::from(profile)
            .join(".626labs")
            .join("agent")
            .join("terminal-tabs.json"),
    )
}

/// Reads the records. A missing or damaged file gives none: a record is
/// a convenience, never needed to run.
#[cfg(windows)]
pub fn load(path: &Path) -> Vec<Record> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    match serde_json::from_str::<File>(&text) {
        Ok(f) if f.version == 1 => Store::from_records(f.tabs).records,
        _ => Vec::new(),
    }
}

/// [`load`] with the Unix care for the file (`resume/unix.rs`).
#[cfg(unix)]
pub fn load(path: &Path) -> Vec<Record> {
    unix::load(path)
}

/// [`save`] with the Unix care for the file. It makes no folder.
#[cfg(unix)]
pub fn save(path: &Path, records: &[Record]) -> std::io::Result<()> {
    unix::save(path, records)
}

/// Writes the records: a new file beside the old one, then a rename.
#[cfg(windows)]
pub fn save(path: &Path, records: &[Record]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = File {
        version: 1,
        tabs: records.to_vec(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
    const ID2: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
    #[cfg(windows)]
    const FOLDER: &str = r"C:\Users\me\Projects\my-app";
    #[cfg(not(windows))]
    const FOLDER: &str = "/Users/someone/Projects/my-app";

    fn task(extra: &str) -> String {
        format!("claude 'fix the build' --worktree --permission-mode auto --session-id {ID}{extra}")
    }

    fn all_alive(_: u32) -> bool {
        true
    }
    fn none_alive(_: u32) -> bool {
        false
    }

    // Reading an approved command.

    #[cfg(windows)]
    #[test]
    fn a_task_command_gives_its_id_and_mode() {
        assert_eq!(
            started(&task("")),
            Some(Started {
                id: ID.to_owned(),
                mode: Some("auto".to_owned())
            })
        );
        assert_eq!(
            started(&format!("claude --session-id {ID}")),
            Some(Started {
                id: ID.to_owned(),
                mode: None
            })
        );
        assert_eq!(
            started(&format!(
                "claude.exe --session-id {ID} --permission-mode plan"
            )),
            Some(Started {
                id: ID.to_owned(),
                mode: Some("plan".to_owned())
            })
        );
    }

    #[test]
    fn a_command_without_a_session_id_is_not_kept() {
        for cmd in [
            "claude 'fix the build' --worktree --permission-mode auto",
            "claude",
            "cargo build",
            "",
            "   ",
        ] {
            assert_eq!(started(cmd), None, "{cmd:?}");
        }
    }

    #[test]
    fn only_a_plain_claude_command_is_kept() {
        for cmd in [
            format!("echo --session-id {ID}"),
            format!("git status; claude --session-id {ID}"),
            format!("claude --session-id {ID}; calc"),
            format!("claude --session-id {ID} | more"),
            format!("claude --session-id {ID} && calc"),
            format!("claude --session-id {ID} $(calc)"),
            format!("claude --session-id {ID} `calc"),
            format!("& claude --session-id {ID}"),
            format!("claude --session-id {ID} > out.txt"),
            format!("claude --session-id {ID}\ncalc"),
            format!("claude\t--session-id {ID}"),
            format!("'claude' --session-id {ID}"),
            format!("Claude --session-id {ID}"),
            format!(r"C:\tools\claude --session-id {ID}"),
        ] {
            assert_eq!(started(&cmd), None, "{cmd:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_character_that_powershell_acts_on_keeps_nothing() {
        // Each one alone, in a word of its own and inside a word.
        for c in "`;|&$(){}<>@#,%".chars() {
            for cmd in [
                format!("claude --session-id {ID} {c} x"),
                format!("claude --session-id {ID} x{c}y"),
                format!("claude {c}x --session-id {ID}"),
            ] {
                assert_eq!(started(&cmd), None, "{cmd:?}");
            }
        }
        // Inside the quoted task text they are only text.
        let text = format!("claude 'a; b | c & $d `e (f) {{g}} <h> @i #j ,k %l' --session-id {ID}");
        assert_eq!(started(&text).unwrap().id, ID);
    }

    #[cfg(windows)]
    #[test]
    fn an_id_inside_a_task_text_is_not_an_id() {
        // The sender writes the task text. It is quoted, so it is a value.
        let planted = format!("claude 'x --session-id {ID2}' --worktree --permission-mode auto");
        assert_eq!(started(&planted), None);
        let both = format!("claude 'x --session-id {ID2}' --session-id {ID}");
        assert_eq!(started(&both).unwrap().id, ID);
        let mode = format!("claude 'x --permission-mode bypassPermissions' --session-id {ID}");
        assert_eq!(started(&mode).unwrap().mode, None);
        // PowerShell reads the typographic quotes as quotes too.
        let curly = format!("claude \u{2018}x --session-id {ID2}\u{2019} --session-id {ID}");
        assert_eq!(started(&curly).unwrap().id, ID);
        // A doubled quote stays inside the text.
        let doubled = format!("claude 'it''s --session-id {ID2}' --session-id {ID}");
        assert_eq!(started(&doubled).unwrap().id, ID);
        let double = format!("claude \"x --session-id {ID2}\" --session-id {ID}");
        assert_eq!(started(&double).unwrap().id, ID);
        // A word with a quote in it is never read as an option. PowerShell
        // would join it, so the Terminal keeps nothing.
        assert_eq!(started(&format!("claude --sess''ion-id {ID}")), None);
        let hidden = format!("claude --session-id {ID} --perm''ission-mode auto");
        assert_eq!(started(&hidden), None);
    }

    /// PowerShell drops the quotes, so `claude` gets the flag. A record would
    /// let Resume bring back a session that skipped permissions.
    #[cfg(windows)]
    #[test]
    fn a_quoted_flag_that_is_refused_bare_is_refused() {
        for cmd in [
            format!("claude '--dangerously-skip-permissions' --session-id {ID}"),
            format!("claude \"--dangerously-skip-permissions\" --session-id {ID}"),
            format!("claude --dangerously''-skip-permissions --session-id {ID}"),
            format!("claude --allow-dangerously\"\"-skip-permissions --session-id {ID}"),
            format!("claude \u{2018}--dangerously-skip-permissions\u{2019} --session-id {ID}"),
            format!("claude --session-id {ID} --perm''ission-mode bypassPermissions"),
            format!("claude --session-id {ID} --sess''ion-id {ID2}"),
            format!("claude --session-id {ID} --permission-mode 'bypassPermissions'"),
            format!("claude --session-id {ID} '--permission-mode=bypassPermissions'"),
        ] {
            assert_eq!(started(&cmd), None, "{cmd:?}");
        }
        // A task text that only holds such words is still a value.
        let inside = format!("claude 'run it --dangerously-skip-permissions' --session-id {ID}");
        assert_eq!(started(&inside).unwrap().id, ID);
        let doubled = format!("claude 'it''s --dangerously-skip-permissions' --session-id {ID}");
        assert_eq!(started(&doubled).unwrap().id, ID);
    }

    /// PowerShell puts a value or an escape there, so the word is not what
    /// the Terminal reads.
    #[cfg(windows)]
    #[test]
    fn a_double_quoted_word_that_powershell_changes_keeps_nothing() {
        for cmd in [
            format!("claude \"$flag\" --session-id {ID}"),
            format!("claude \"x $(calc)\" --session-id {ID}"),
            format!("claude \"--danger`ously-skip-permissions\" --session-id {ID}"),
        ] {
            assert_eq!(started(&cmd), None, "{cmd:?}");
        }
        // In single quotes they are only text.
        let single = format!("claude 'x $(calc) `y' --session-id {ID}");
        assert_eq!(started(&single).unwrap().id, ID);
        let quote = format!("claude \"say \"\"hi\"\"\" --session-id {ID}");
        assert_eq!(started(&quote).unwrap().id, ID);
    }

    /// `claude` reads what follows a `--` as prompt text.
    #[cfg(windows)]
    #[test]
    fn nothing_at_or_after_two_dashes_is_an_option() {
        assert_eq!(started(&format!("claude -- --session-id {ID}")), None);
        assert_eq!(started(&format!("claude '--' --session-id {ID}")), None);
        let after = format!("claude --session-id {ID} -- --dangerously-skip-permissions");
        assert_eq!(
            started(&after),
            Some(Started {
                id: ID.to_owned(),
                mode: None
            })
        );
        let mode = format!("claude --session-id {ID} -- --permission-mode plan");
        assert_eq!(started(&mode).unwrap().mode, None);
    }

    #[test]
    fn a_quote_that_does_not_end_keeps_nothing() {
        assert_eq!(started(&format!("claude 'x --session-id {ID}")), None);
        assert_eq!(started(&format!("claude --session-id {ID} 'x")), None);
        assert_eq!(started(&format!("claude --session-id {ID} \"x")), None);
    }

    #[test]
    fn a_bad_or_second_id_keeps_nothing() {
        for cmd in [
            format!("claude --session-id {ID} --session-id {ID2}"),
            format!("claude --session-id {ID} --session-id {ID}"),
            "claude --session-id".to_owned(),
            "claude --session-id not-an-id".to_owned(),
            format!("claude --session-id {}", ID.to_uppercase()),
            format!("claude --session-id '{ID}'"),
            format!("claude --session-id={ID}"),
            format!("claude --session-id {ID}x"),
        ] {
            assert_eq!(started(&cmd), None, "{cmd:?}");
        }
    }

    #[test]
    fn a_mode_that_resume_may_not_write_keeps_nothing() {
        for cmd in [
            format!("claude --session-id {ID} --permission-mode bypassPermissions"),
            format!("claude --session-id {ID} --permission-mode nonsense"),
            format!("claude --session-id {ID} --permission-mode"),
            format!("claude --session-id {ID} --permission-mode 'auto'"),
            format!("claude --session-id {ID} --permission-mode=auto"),
            format!("claude --session-id {ID} --permission-mode auto --permission-mode plan"),
            format!("claude --session-id {ID} --dangerously-skip-permissions"),
            format!("claude --session-id {ID} --allow-dangerously-skip-permissions"),
        ] {
            assert_eq!(started(&cmd), None, "{cmd:?}");
        }
        for m in MODES {
            let cmd = format!("claude --session-id {ID} --permission-mode {m}");
            assert_eq!(started(&cmd).unwrap().mode.as_deref(), Some(m));
        }
        assert!(!MODES.contains(&"bypassPermissions"));
    }

    // The command that Resume writes.

    #[test]
    fn the_resume_command_is_fixed_text() {
        assert_eq!(
            resume_command(ID, None).as_deref(),
            Some("claude --resume 0f8fad5b-d9cb-469f-a165-70867728950e")
        );
        assert_eq!(
            resume_command(ID, Some("plan")).as_deref(),
            Some("claude --resume 0f8fad5b-d9cb-469f-a165-70867728950e --permission-mode plan")
        );
    }

    #[test]
    fn the_resume_command_refuses_a_bad_part() {
        for id in [
            "",
            "x",
            "0f8fad5b-d9cb-469f-a165-70867728950e; calc",
            "0f8fad5b-d9cb-469f-a165-70867728950E",
            "0f8fad5bad9cb-469f-a165-70867728950e",
            " 0f8fad5b-d9cb-469f-a165-70867728950e",
        ] {
            assert_eq!(resume_command(id, None), None, "{id:?}");
        }
        for mode in ["bypassPermissions", "auto; calc", "", "Auto", "auto "] {
            assert_eq!(resume_command(ID, Some(mode)), None, "{mode:?}");
        }
    }

    #[test]
    fn a_resume_command_does_not_read_back_as_a_new_session() {
        // Resume writes no --session-id, so it can make no record.
        assert_eq!(started(&resume_command(ID, Some("auto")).unwrap()), None);
    }

    // The store.

    #[test]
    fn a_started_session_is_kept_and_is_open() {
        let mut s = Store::default();
        assert!(s.on_started(3, FOLDER, &task(""), 1000));
        assert!(!s.on_started(4, FOLDER, "cargo build", 1001));
        assert_eq!(s.records().len(), 1);
        assert_eq!(s.records()[0].mode.as_deref(), Some("auto"));
        assert_eq!(s.closed(&all_alive), vec![]);
        // Its tab is gone: it is closed, and shows no full path.
        let closed = s.closed(&none_alive);
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].id, ID);
        assert_eq!(closed[0].folder_name, "my-app");
        assert_eq!(closed[0].started_at_ms, 1000);
    }

    #[test]
    fn a_name_goes_to_the_session_in_that_tab() {
        let mut s = Store::default();
        s.on_started(3, FOLDER, &task(""), 1000);
        assert!(!s.on_named(9, "Other tab"));
        assert!(s.on_named(3, "Fix the build"));
        assert!(!s.on_named(3, "Fix the build"));
        assert_eq!(s.records()[0].name, "Fix the build");
        let long = "a".repeat(200);
        assert!(s.on_named(3, &long));
        assert_eq!(s.records()[0].name.chars().count(), MAX_NAME_CHARS);
        assert!(s.on_named(3, "a\u{202E}b\nc"));
        assert_eq!(s.records()[0].name, "abc");
    }

    #[test]
    fn only_a_closed_record_can_be_resumed() {
        let mut s = Store::default();
        s.on_started(3, FOLDER, &task(""), 1000);
        assert_eq!(s.claim(ID, &all_alive), None);
        assert_eq!(s.claim(ID2, &none_alive), None);
        assert_eq!(s.claim("not-an-id", &none_alive), None);
        let r = s.claim(ID, &none_alive).unwrap();
        assert_eq!(r.folder, FOLDER);
        // A second click before the new tab is up gets nothing.
        assert_eq!(s.claim(ID, &none_alive), None);
        assert_eq!(s.closed(&none_alive), vec![]);
        assert!(!s.forget(ID, &none_alive));
        // The resume failed: it can be taken again.
        s.release(ID);
        assert!(s.claim(ID, &none_alive).is_some());
        // Resumed in tab 7: open again while that tab lives.
        s.on_resumed(ID, 7);
        assert_eq!(s.claim(ID, &|t| t == 7), None);
        assert!(s.claim(ID, &|t| t == 3).is_some());
        s.on_resumed(ID, 7);
        // The name follows the new tab.
        assert!(s.on_named(7, "Fix the build"));
        assert!(!s.on_named(3, "Old tab"));
    }

    #[test]
    fn forget_drops_only_a_closed_record() {
        let mut s = Store::default();
        s.on_started(3, FOLDER, &task(""), 1000);
        assert!(!s.forget(ID, &all_alive));
        assert_eq!(s.records().len(), 1);
        assert!(!s.forget(ID2, &none_alive));
        assert!(s.forget(ID, &none_alive));
        assert_eq!(s.records().len(), 0);
    }

    #[test]
    fn the_store_keeps_the_newest_twenty() {
        let mut s = Store::default();
        for n in 0..25u32 {
            let id = format!("00000000-0000-4000-8000-{n:012x}");
            assert!(s.on_started(n, FOLDER, &format!("claude --session-id {id}"), n as u64));
        }
        assert_eq!(s.records().len(), MAX_RECORDS);
        assert_eq!(s.records()[0].started_at_ms, 5);
        let closed = s.closed(&none_alive);
        assert_eq!(closed[0].started_at_ms, 24);
        assert_eq!(closed.len(), MAX_RECORDS);
    }

    #[test]
    fn the_same_id_twice_is_one_record() {
        let mut s = Store::default();
        s.on_started(3, FOLDER, &task(""), 1000);
        s.on_started(4, FOLDER, &task(""), 2000);
        assert_eq!(s.records().len(), 1);
        assert_eq!(s.records()[0].started_at_ms, 2000);
    }

    // The file.

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "626labs-terminal-resume-test-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        // On Unix a save makes no folder, and takes only a private one.
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir.join("agent"))
                .unwrap();
        }
        dir.join("agent").join("terminal-tabs.json")
    }

    #[test]
    fn records_survive_a_save_and_a_load() {
        let path = temp_file("roundtrip");
        let mut s = Store::default();
        s.on_started(3, FOLDER, &task(""), 1000);
        s.on_named(3, "Fix the build");
        s.on_started(4, FOLDER, &format!("claude --session-id {ID2}"), 2000);
        save(&path, s.records()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"startedAtMs\": 1000"), "{text}");
        assert!(!text.contains("started_at_ms"));
        let back = load(&path);
        assert_eq!(back, s.records());
        // After a restart every record is closed.
        let again = Store::from_records(back);
        assert_eq!(again.closed(&all_alive).len(), 2);
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn a_missing_or_damaged_file_gives_no_records() {
        let path = temp_file("damaged");
        assert_eq!(load(&path), vec![]);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        for text in [
            "",
            "not json",
            "{}",
            r#"{"version":2,"tabs":[]}"#,
            r#"{"version":2,"tabs":[{"id":"0f8fad5b-d9cb-469f-a165-70867728950e","folder":"C:\\x","name":"a","startedAtMs":1}]}"#,
            r#"{"version":1,"tabs":[],"extra":1}"#,
            r#"{"version":1,"tabs":[{"id":"x"}]}"#,
        ] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(load(&path), vec![], "{text:?}");
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn a_planted_record_is_dropped_when_the_file_is_read() {
        let path = temp_file("planted");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let good = format!(
            r#"{{"id":"{ID}","folder":"C:\\Users\\me\\Projects\\my-app","mode":"plan","name":"Fix","startedAtMs":5}}"#
        );
        let bad = [
            format!(r#"{{"id":"{ID2}; calc","folder":"C:\\x","name":"a","startedAtMs":1}}"#),
            format!(
                r#"{{"id":"{ID2}","folder":"C:\\x","mode":"bypassPermissions","name":"a","startedAtMs":1}}"#
            ),
            format!(
                r#"{{"id":"{ID2}","folder":"C:\\x","mode":"auto; calc","name":"a","startedAtMs":1}}"#
            ),
            format!(r#"{{"id":"{ID2}","folder":"","name":"a","startedAtMs":1}}"#),
            format!(r#"{{"id":"{ID2}","folder":"C:\\x\ny","name":"a","startedAtMs":1}}"#),
            format!(r#"{{"id":"{ID2}","folder":"C:\\x","name":"a\u202eb","startedAtMs":1}}"#),
            format!(
                r#"{{"id":"{ID2}","folder":"C:\\x","name":"{}","startedAtMs":1}}"#,
                "a".repeat(MAX_NAME_CHARS + 1)
            ),
            // The same id as the good record: one record only.
            good.clone(),
        ];
        for b in bad {
            let text = format!(r#"{{"version":1,"tabs":[{good},{b}]}}"#);
            std::fs::write(&path, &text).unwrap();
            let got = load(&path);
            assert_eq!(got.len(), 1, "{b}");
            assert_eq!(got[0].id, ID);
            assert_eq!(got[0].mode.as_deref(), Some("plan"));
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn a_folder_that_is_gone_is_refused_before_a_tab_opens() {
        let dir = std::env::temp_dir().join(format!(
            "626labs-terminal-resume-gone-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut record = Record {
            id: ID.to_owned(),
            folder: dir.to_string_lossy().into_owned(),
            mode: Some("plan".to_owned()),
            name: String::new(),
            started_at_ms: 1,
        };
        let (command, folder) = prepare(&record).unwrap();
        assert_eq!(command, resume_command(ID, Some("plan")).unwrap());
        assert_eq!(folder, dir);
        std::fs::remove_dir(&dir).unwrap();
        let gone = crate::folder::Refusal::NotFound.message().to_owned();
        assert_eq!(prepare(&record), Err(gone));
        record.mode = Some("bypassPermissions".to_owned());
        assert_eq!(prepare(&record), Err(GONE.to_owned()));
    }

    #[test]
    fn the_file_is_in_the_agent_home() {
        // Not AppData: see the ground rules.
        if let Some(p) = file_path() {
            let text = p.to_string_lossy().replace('\\', "/");
            assert!(
                text.ends_with("/.626labs/agent/terminal-tabs.json"),
                "{text}"
            );
        }
    }
}

/// Source pins. They run on every platform.
#[cfg(test)]
mod pin_tests {
    fn code(source: &str) -> String {
        source.split_whitespace().collect()
    }

    /// Resume writes a command with no approval bar, so only a person's
    /// click may ask for it, and no step of the smoke run does.
    #[test]
    fn only_a_persons_click_resumes() {
        let page = code(include_str!("../ui/main.js"));
        assert!(page.contains(
            "resume.addEventListener(\"click\",function(e){if(!e.isTrusted)return;\
             resume.disabled=true;forget.disabled=true;invoke(\"tab_resume\",{id:v.id})"
        ));
        assert_eq!(page.matches("tab_resume").count(), 1);
        assert!(!include_str!("../ui/smoke.js").contains("tab_resume"));
        assert!(!include_str!("smoke_mac.rs").contains("tab_resume"));
    }

    /// The folder is checked before a tab opens, the tab's shell is the
    /// approval shell with its arguments, and the line is written once.
    #[test]
    fn a_resume_checks_the_record_before_it_opens_a_tab() {
        let main = code(include_str!("main.rs"));
        let body = &main[main.find("fntab_resume(").unwrap()..main.find("fntab_forget(").unwrap()];
        let at = |text: &str| body.find(text).unwrap_or_else(|| panic!("{text}"));
        assert!(
            at("let(command,folder)=resume::prepare(&record)?;")
                < at("letshell=pty::approval_shell_here().ok_or(NO_SHELL.to_owned())?;")
        );
        assert!(at("letshell=") < at("sessions.spawn("));
        assert!(body.contains("Some(shell.to_owned()),&pty::approval_args(shell),80,24,)?;"));
        assert_eq!(body.matches("send_line(").count(), 1);
        assert!(body.contains("agent_link::send_line(&sessions,spawned.id,&command).is_err()"));
    }
}
