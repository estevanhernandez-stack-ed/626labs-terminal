//! The tabs of the first window come back at the next start.
//!
//! An update ends every Terminal window with no warning, and so does a
//! crash. So the list of tabs is not written when the window closes: it is
//! written each time it changes, to `tabs.json` in `.626labs\terminal` of
//! the profile folder, beside `window.json`:
//!
//! ```json
//! {"v":1,"tabs":[{"folder":"C:\\work\\show","shell":"pwsh","role":"host"}],"front":0}
//! ```
//!
//! A tab with a role can also hold `session`: see "The one line" below.
//!
//! What a tab's record holds, and who says it:
//!
//! - `folder` and `shell` are what Rust started the tab with. The page
//!   never gives them: it gives the numbers of its tabs, in the order of
//!   the strip, and Rust looks each one up in its own notes. `folder` can
//!   become the one that the tab's shell says it is in: see "The folder".
//! - `role` is the tab's role on the Stage, which the page knows. It is
//!   taken only as one of the fixed role names (`broadcast/cast.rs`).
//!
//! Only a tab whose shell the page asked for is kept (`pty_spawn`, and
//! `tab_reopen` here): the new-tab button, a folder from a launch, a tab
//! that came back. A tab that Rust opened by itself (an approval, a request
//! of the Agent, Resume) has no note, so it is not in the list. Only the
//! first window has a list, as only it has a place (`place.rs`). At most
//! [`MAX_TABS`] tabs are kept.
//!
//! At the next start the page gets the roles of the kept tabs and the one
//! that was in front (`startup_info`), and asks for each tab by its place
//! in the list (`tab_reopen`), as Resume asks by an id. Rust gives each
//! record out once, checks its folder with the checks of `--dir`
//! (`folder.rs`) and starts the shell. A folder that fails a check gives no
//! tab.
//!
//! The file is not written again until every record of the last run was
//! asked for, so a start that is cut off in the middle keeps the old list.
//!
//! What does not come back: the text of a tab, the Markdown panel, and the
//! tabs of a side window.
//!
//! # The folder
//!
//! A tab comes back in the folder where its shell was last, when the shell
//! said so (`folder_mark.rs`): PowerShell and Command Prompt tabs do, and a
//! zsh or bash whose own setup does. A tab that said nothing comes back in
//! the folder it started in. What the shell says is a hint from a program,
//! so it changes one thing only, the text of `folder` in the file, and that
//! text passes the checks of `--dir` at the next start like any other.
//!
//! A tab with a Claude session keeps the folder it started in, because
//! `claude --resume` finds a session only in the folder where it ran.
//!
//! A folder that is gone at the next start gives the nearest folder above
//! it that is there ([`place`]).
//!
//! # The one line
//!
//! A Claude session in a tab reports to the Stage through the hook
//! (`stage_hook.rs`), and each drop holds the session's id, in the shape
//! that `claude` takes. The inbox gives the id here only from a drop whose
//! token is its tab's (`stage_inbox.rs`). The id is kept for a tab that has
//! a role, and for no other tab.
//!
//! When such a tab comes back, Rust writes one line into its shell: the
//! fixed text of Resume with that id, `claude --resume <uuid>`
//! (`resume::resume_command`), with no permission mode. This is the fourth
//! place where the Terminal writes a command into a shell, after an
//! approved run, a timed run and Resume, and the first with no click, so
//! the rule is narrow:
//!
//! - the text is fixed, and its one free part is an id of 36 characters,
//!   lowercase hex and hyphens, checked when the file is read and again
//!   when the line is made;
//! - only a tab that Rust itself just opened from a record, once;
//! - only a record with a role and a session, and only a shell that Resume
//!   opens (PowerShell on Windows; zsh or bash on Unix);
//! - nothing from the Lab, the page or the pipe reaches it: the page sends
//!   a place in the list, and gets neither the id nor the line.
//!
//! The hook writes the id only on air, so off air no id is learned (off air
//! it writes the tab's state alone, `tab_state.rs`). A tab that got
//! the line keeps its id for the next start. The person stops it by closing
//! the tab or by taking its role away.

use crate::broadcast::cast::ROLES;
use crate::broadcast::stage_dir;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The file is in this folder under the profile folder.
const FOLDER: [&str; 2] = [".626labs", "terminal"];
pub const FILE: &str = "tabs.json";
/// A file larger than this is not read.
const MAX_BYTES: u64 = 64 * 1024;
/// The most tabs that are kept and that come back.
pub const MAX_TABS: usize = 8;
/// The most characters of a folder, as for `--dir` (`folder.rs`).
const MAX_FOLDER_CHARS: usize = 1024;
/// The most rows of one report that are read.
const MAX_ROWS: usize = 64;
/// The form of the file.
const V: u32 = 1;
/// What the person reads when a kept tab cannot start.
pub const GONE: &str = "A tab of the last run could not come back.";

/// One kept tab.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Tab {
    pub folder: String,
    /// The shell's id in the list of this machine, or none for the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// The id of the Claude session that reported to the Stage from this
    /// tab. Only a tab with a role has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The name that the person gave the tab, in the form of
    /// `title::given`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Stored {
    v: u32,
    tabs: Vec<Tab>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    front: Option<usize>,
}

/// What the page says of one tab of its strip.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: u32,
    #[serde(default)]
    pub role: Option<String>,
    /// The name that the person gave the tab.
    #[serde(default)]
    pub name: Option<String>,
}

/// What the page gets of one kept tab: its role and the name that the
/// person gave it, and nothing of its folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// A shell's id: the short fixed names of `pty::Shell`.
fn shell_ok(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn role_ok(role: &str) -> bool {
    ROLES.contains(&role)
}

fn tab_ok(tab: &Tab) -> bool {
    !tab.folder.trim().is_empty()
        && tab.folder.chars().count() <= MAX_FOLDER_CHARS
        && !tab.folder.chars().any(char::is_control)
        && tab.shell.as_deref().is_none_or(shell_ok)
        && tab.role.as_deref().is_none_or(role_ok)
        && tab
            .session
            .as_deref()
            .is_none_or(|s| tab.role.is_some() && crate::resume::session_id_ok(s))
        && tab.name.as_deref().is_none_or(crate::title::given_ok)
}

/// The shells that the line is written into: the ones that Resume opens.
#[cfg(windows)]
const LINE_SHELLS: [&str; 2] = ["pwsh", "powershell"];
#[cfg(unix)]
const LINE_SHELLS: [&str; 2] = ["zsh", "bash"];

/// The one line for a tab that came back, or none. `role` and `session` are
/// the record's, and `shell` is the id of the shell that the tab starts
/// with. The text is Resume's, with no permission mode.
pub fn line(role: Option<&str>, session: Option<&str>, shell: Option<&str>) -> Option<String> {
    if !role.is_some_and(role_ok) || !shell.is_some_and(|s| LINE_SHELLS.contains(&s)) {
        return None;
    }
    crate::resume::resume_command(session?, None)
}

/// The file's bytes, read: the tabs and the place of the one in front. One
/// wrong record, another form or a key that is not known gives nothing.
/// Tabs after [`MAX_TABS`] are left out. Pure.
pub fn parse(bytes: &[u8]) -> Option<(Vec<Tab>, Option<usize>)> {
    let stored = serde_json::from_slice::<Stored>(bytes).ok()?;
    if stored.v != V || !stored.tabs.iter().all(tab_ok) {
        return None;
    }
    let mut tabs = stored.tabs;
    tabs.truncate(MAX_TABS);
    let front = stored.front.filter(|at| *at < tabs.len());
    Some((tabs, front))
}

/// The bytes of the file for a list. Pure.
pub fn bytes(tabs: &[Tab], front: Option<usize>) -> Vec<u8> {
    let stored = Stored {
        v: V,
        tabs: tabs.to_vec(),
        front,
    };
    let mut out = serde_json::to_vec(&stored).unwrap_or_default();
    out.push(b'\n');
    out
}

pub fn path_in(profile: &Path) -> PathBuf {
    FOLDER
        .iter()
        .fold(profile.to_path_buf(), |p, part| p.join(part))
        .join(FILE)
}

/// The list in the file under `profile`, or none. A link, a folder or a
/// file over the limit gives none.
pub fn read(profile: &Path) -> Option<(Vec<Tab>, Option<usize>)> {
    let path = path_in(profile);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    parse(&std::fs::read(&path).ok()?)
}

/// Writes the file under `profile`: a temp file in the same folder, then
/// one rename. No part under the profile folder and not the file may be a
/// link (`stage_dir.rs`).
pub fn save(profile: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let folder = stage_dir::make(profile, &FOLDER)?;
    let temp = folder.join(format!("{FILE}.{}.626tmp", std::process::id()));
    stage_dir::put(&path_in(profile), &temp, bytes)
}

/// Rust's note of one open tab: what it started with, and the Claude
/// session that reported from it.
struct Note {
    folder: String,
    /// The folder that the shell last said it is in (`folder_mark.rs`).
    now: Option<String>,
    shell: Option<String>,
    session: Option<String>,
}

#[derive(Default)]
struct Inner {
    /// The note of each tab of this run whose shell a page asked for.
    open: HashMap<u32, Note>,
    /// The strip of the page's last report.
    strip: Option<(Vec<Row>, Option<u32>)>,
    /// The tabs of the last run. Each is given out once.
    last: Vec<Option<Tab>>,
    /// The roles of the last run's tabs, for the page, and the one in front.
    plan: Vec<Seen>,
    front: Option<usize>,
    /// What the file holds, as far as this run knows.
    written: Option<Vec<u8>>,
}

/// The kept tabs of the last run and the notes of this one.
#[derive(Default)]
pub struct Reopen(Mutex<Inner>);

impl Reopen {
    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> Option<T> {
        self.0.lock().ok().map(|mut inner| f(&mut inner))
    }

    /// The list that the file held at the start, once.
    pub fn start(&self, read: Option<(Vec<Tab>, Option<usize>)>) {
        let (tabs, front) = read.unwrap_or_default();
        self.with(|i| {
            i.written = Some(bytes(&tabs, front));
            i.plan = tabs
                .iter()
                .map(|t| Seen {
                    role: t.role.clone(),
                    name: t.name.clone(),
                })
                .collect();
            i.front = front;
            i.last = tabs.into_iter().map(Some).collect();
        });
    }

    /// What the page gets at the start: a role for each kept tab, and the
    /// place of the tab that was in front.
    pub fn plan(&self) -> (Vec<Seen>, Option<usize>) {
        self.with(|i| (i.plan.clone(), i.front)).unwrap_or_default()
    }

    /// The record at this place in the list, once.
    pub fn claim(&self, index: usize) -> Option<Tab> {
        self.with(|i| i.last.get_mut(index).and_then(Option::take))
            .flatten()
    }

    /// True while a record of the last run was not asked for yet.
    fn owes(inner: &Inner) -> bool {
        inner.last.iter().any(Option::is_some)
    }

    /// A tab that the person opened: what it started with.
    pub fn opened(&self, id: u32, folder: &str, shell: Option<&str>) {
        self.with(|i| {
            i.open.insert(
                id,
                Note {
                    folder: folder.to_owned(),
                    now: None,
                    shell: shell.map(str::to_owned),
                    session: None,
                },
            );
        });
    }

    /// A Claude session reported to the Stage from a tab, or a tab got the
    /// line for its session. True when it is news: the tab has a note, the
    /// id has the shape that `claude` takes, and it is not the id of before.
    pub fn reported(&self, tab: u32, session: &str) -> bool {
        if !crate::resume::session_id_ok(session) {
            return false;
        }
        self.with(|i| match i.open.get_mut(&tab) {
            Some(note) if note.session.as_deref() != Some(session) => {
                note.session = Some(session.to_owned());
                true
            }
            _ => false,
        })
        .unwrap_or(false)
    }

    /// The shell of a tab said which folder it is in. True when it is news:
    /// the tab has a note, and the folder is not the one of before. The text
    /// is a hint from a program, checked as text only (`folder_mark.rs`).
    pub fn moved(&self, tab: u32, folder: &str) -> bool {
        self.with(|i| match i.open.get_mut(&tab) {
            Some(note) if note.now.as_deref().unwrap_or(&note.folder) != folder => {
                note.now = Some(folder.to_owned());
                true
            }
            _ => false,
        })
        .unwrap_or(false)
    }

    /// [`Reopen::list`] for the strip of the page's last report: for a
    /// change that the page does not see, a session's id or a shell's
    /// folder. None before the first report.
    pub fn again(&self, open: &dyn Fn(u32) -> bool, mine: &dyn Fn(u32) -> bool) -> Option<Vec<u8>> {
        let (rows, front) = self.with(|i| i.strip.clone()).flatten()?;
        self.list(&rows, front, open, mine)
    }

    /// The bytes to write for the strip that the page reports, or none when
    /// nothing is to be written: the file holds them, or a record of the
    /// last run was not asked for yet. `open` says whether a tab has its
    /// shell, `mine` whether it is in the first window. A tab with no note
    /// is left out, a role that is not a role name is no role, and tabs
    /// after [`MAX_TABS`] are left out.
    pub fn list(
        &self,
        rows: &[Row],
        front: Option<u32>,
        open: &dyn Fn(u32) -> bool,
        mine: &dyn Fn(u32) -> bool,
    ) -> Option<Vec<u8>> {
        self.with(|i| {
            if Self::owes(i) {
                return None;
            }
            // Kept only from here on: a strip of the start, with some tabs
            // of the last run still to come, is never written again.
            i.strip = Some((rows.iter().take(MAX_ROWS).cloned().collect(), front));
            // A tab whose shell is gone has no note from here on. A tab in
            // another window keeps its note: it can come back.
            i.open.retain(|id, _| open(*id));
            let mut tabs = Vec::new();
            let mut at_front = None;
            let mut seen = Vec::new();
            for row in rows.iter().take(MAX_ROWS) {
                if tabs.len() == MAX_TABS || seen.contains(&row.id) || !mine(row.id) {
                    continue;
                }
                let Some(note) = i.open.get_mut(&row.id) else {
                    continue;
                };
                seen.push(row.id);
                let role = row.role.clone().filter(|r| role_ok(r));
                // A session is kept for a tab with a role only: a tab whose
                // role was taken away has none from here on.
                if role.is_none() {
                    note.session = None;
                }
                // The folder where the shell was last. A tab with a Claude
                // session keeps the folder it started in: `claude --resume`
                // finds a session only in the folder where it ran.
                let folder = match (&note.session, &note.now) {
                    (None, Some(now)) => now.clone(),
                    _ => note.folder.clone(),
                };
                let tab = Tab {
                    folder,
                    shell: note.shell.clone().filter(|s| shell_ok(s)),
                    session: note.session.clone(),
                    role,
                    // The page's text is cut here again, by the same rule.
                    name: row.name.as_deref().and_then(crate::title::given),
                };
                if !tab_ok(&tab) {
                    continue;
                }
                if front == Some(row.id) {
                    at_front = Some(tabs.len());
                }
                tabs.push(tab);
            }
            let out = bytes(&tabs, at_front);
            if i.written.as_deref() == Some(out.as_slice()) {
                return None;
            }
            i.written = Some(out.clone());
            Some(out)
        })
        .flatten()
    }

    /// The write did not happen: the next report tries again.
    pub fn not_written(&self) {
        self.with(|i| i.written = None);
    }
}

/// Writes the list for the strip that the page reports, when it changed.
/// One write at a time. A failure is silent, and the next report tries
/// again: until then the next start opens the list that the file holds.
pub fn keep(
    profile: &Path,
    kept: &Reopen,
    rows: &[Row],
    front: Option<u32>,
    open: &dyn Fn(u32) -> bool,
    mine: &dyn Fn(u32) -> bool,
) {
    write(profile, kept, || kept.list(rows, front, open, mine));
}

/// [`keep`] for the strip of the page's last report (`Reopen::again`).
pub fn keep_again(
    profile: &Path,
    kept: &Reopen,
    open: &dyn Fn(u32) -> bool,
    mine: &dyn Fn(u32) -> bool,
) {
    write(profile, kept, || kept.again(open, mine));
}

fn write(profile: &Path, kept: &Reopen, list: impl FnOnce() -> Option<Vec<u8>>) {
    static WRITING: Mutex<()> = Mutex::new(());
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(bytes) = list() {
        if save(profile, &bytes).is_err() {
            kept.not_written();
        }
    }
}

/// The most folders above a kept one that are tried when it is gone.
const MAX_UP: usize = 32;

/// Where a kept tab starts: its folder, or the nearest folder above it that
/// is there when it is gone. `check` is `folder::check_folder`: every folder
/// that is tried passes all of its checks, the text first. Any refusal but
/// "not found" ends it with no tab.
pub fn place(
    folder: &str,
    check: &dyn Fn(&str) -> Result<PathBuf, crate::folder::Refusal>,
) -> Option<PathBuf> {
    let mut at = PathBuf::from(folder);
    for _ in 0..=MAX_UP {
        match check(&at.to_string_lossy()) {
            Ok(found) => return Some(found),
            Err(crate::folder::Refusal::NotFound) => at = at.parent()?.to_path_buf(),
            Err(_) => return None,
        }
    }
    None
}

/// The state at the start of the program: the file is read here, once,
/// before the first window is made. A smoke run reads nothing.
pub fn at_start() -> Reopen {
    let kept = Reopen::default();
    if !off() {
        kept.start(profile().and_then(|p| read(&p)));
    }
    kept
}

/// True in a smoke run of a debug build: it leaves the person's file alone.
pub fn off() -> bool {
    #[cfg(debug_assertions)]
    {
        crate::smoke::scenario().is_some()
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

pub fn profile() -> Option<PathBuf> {
    std::env::var_os(crate::folder::PROFILE_VAR)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(folder: &str, shell: Option<&str>, role: Option<&str>) -> Tab {
        Tab {
            folder: folder.to_owned(),
            shell: shell.map(str::to_owned),
            role: role.map(str::to_owned),
            session: None,
            name: None,
        }
    }

    fn row(id: u32, role: Option<&str>) -> Row {
        Row {
            id,
            role: role.map(str::to_owned),
            name: None,
        }
    }

    /// Text with no white space, as the other pin tests read it.
    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    /// [`packed`] with no comment lines.
    fn code(text: &str) -> String {
        text.lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect()
    }

    /// A new empty folder of this test, in the system's temp folder.
    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("626-reopen-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_file_is_small_json_with_camel_case_names() {
        let tabs = [
            tab("C:\\work\\show", Some("pwsh"), Some("host")),
            tab("C:\\work", None, None),
        ];
        let out = bytes(&tabs, Some(1));
        assert_eq!(
            String::from_utf8(out.clone()).unwrap(),
            "{\"v\":1,\"tabs\":[{\"folder\":\"C:\\\\work\\\\show\",\"shell\":\"pwsh\",\"role\":\"host\"},{\"folder\":\"C:\\\\work\"}],\"front\":1}\n"
        );
        assert_eq!(parse(&out), Some((tabs.to_vec(), Some(1))));
        // No tabs is a file too: the next start opens one new tab.
        assert_eq!(parse(&bytes(&[], None)), Some((vec![], None)));
        assert_eq!(FILE, "tabs.json");
        assert!(path_in(Path::new("p"))
            .ends_with(Path::new(".626labs").join("terminal").join("tabs.json")));
    }

    #[test]
    fn a_file_that_is_not_right_gives_no_tab() {
        let good = "{\"v\":1,\"tabs\":[{\"folder\":\"C:\\\\a\"}]}";
        assert!(parse(good.as_bytes()).is_some());
        for wrong in [
            "",
            "[]",
            "{\"v\":2,\"tabs\":[]}",
            "{\"tabs\":[]}",
            "{\"v\":1}",
            "{\"v\":1,\"tabs\":[],\"more\":1}",
            "{\"v\":1,\"tabs\":[{}]}",
            "{\"v\":1,\"tabs\":[{\"folder\":\"\"}]}",
            "{\"v\":1,\"tabs\":[{\"folder\":\"  \"}]}",
            "{\"v\":1,\"tabs\":[{\"folder\":\"C:\\\\a\\nb\"}]}",
            "{\"v\":1,\"tabs\":[{\"folder\":\"C:\\\\a\",\"run\":\"x\"}]}",
            "{\"v\":1,\"tabs\":[{\"folder\":\"C:\\\\a\",\"role\":\"boss\"}]}",
            "{\"v\":1,\"tabs\":[{\"folder\":\"C:\\\\a\",\"role\":\"Host\"}]}",
            "{\"v\":1,\"tabs\":[{\"folder\":\"C:\\\\a\",\"shell\":\"C:\\\\x.exe\"}]}",
            "{\"v\":1,\"tabs\":[{\"folder\":\"C:\\\\a\",\"shell\":\"\"}]}",
            "{\"v\":1,\"tabs\":[{\"folder\":\"C:\\\\a\"},{\"folder\":7}]}",
        ] {
            assert_eq!(parse(wrong.as_bytes()), None, "{wrong}");
        }
        let long = format!(
            "{{\"v\":1,\"tabs\":[{{\"folder\":\"C:\\\\{}\"}}]}}",
            "a".repeat(MAX_FOLDER_CHARS)
        );
        assert_eq!(parse(long.as_bytes()), None);
        // Every role name of the cast is a role here, and no other word.
        for role in ROLES {
            assert!(role_ok(role));
        }
        assert!(!role_ok("") && !role_ok("host "));
        // More tabs than the limit: the first ones, and a front that is not
        // among them is no front.
        let many: Vec<Tab> = (0..MAX_TABS + 3)
            .map(|n| tab(&format!("C:\\t{n}"), None, None))
            .collect();
        let (tabs, front) = parse(&bytes(&many, Some(MAX_TABS + 1))).unwrap();
        assert_eq!(tabs.len(), MAX_TABS);
        assert_eq!(tabs, many[..MAX_TABS]);
        assert_eq!(front, None);
        assert_eq!(MAX_TABS, 8);
    }

    #[test]
    fn the_file_is_read_and_written_under_the_profile_only() {
        let dir = temp("file");
        assert_eq!(read(&dir), None);
        let tabs = [tab("C:\\work", Some("pwsh"), Some("driver"))];
        save(&dir, &bytes(&tabs, Some(0))).unwrap();
        assert_eq!(read(&dir), Some((tabs.to_vec(), Some(0))));
        // The folder holds the file and no temp file.
        let names: Vec<String> = std::fs::read_dir(path_in(&dir).parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["tabs.json"]);
        // A second write takes the place of the first.
        save(&dir, &bytes(&[], None)).unwrap();
        assert_eq!(read(&dir), Some((vec![], None)));
        // A file over the limit is not read, also when its text is right.
        let mut big = bytes(&tabs, Some(0));
        big.extend(std::iter::repeat_n(b' ', MAX_BYTES as usize));
        std::fs::write(path_in(&dir), &big).unwrap();
        assert_eq!(parse(&big), Some((tabs.to_vec(), Some(0))));
        assert_eq!(read(&dir), None);
        // A folder in the file's place is not read and not written over.
        std::fs::remove_file(path_in(&dir)).unwrap();
        std::fs::create_dir(path_in(&dir)).unwrap();
        assert_eq!(read(&dir), None);
        assert!(save(&dir, &bytes(&[], None)).is_err());
        assert!(path_in(&dir).is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_tab_of_the_last_run_is_given_out_once() {
        let kept = Reopen::default();
        // Before the file is read there is nothing.
        assert_eq!(kept.plan(), (vec![], None));
        assert_eq!(kept.claim(0), None);
        kept.start(Some((
            vec![
                tab("C:\\a", None, Some("host")),
                tab("C:\\b", Some("pwsh"), None),
            ],
            Some(1),
        )));
        // The page gets the roles and the front, and no folder.
        let (plan, front) = kept.plan();
        assert_eq!(
            plan,
            [
                Seen {
                    role: Some("host".to_owned()),
                    name: None,
                },
                Seen {
                    role: None,
                    name: None,
                }
            ]
        );
        assert_eq!(front, Some(1));
        let text = serde_json::to_string(&plan).unwrap();
        assert_eq!(text, "[{\"role\":\"host\"},{\"role\":null}]");
        assert_eq!(kept.claim(2), None);
        assert_eq!(kept.claim(1), Some(tab("C:\\b", Some("pwsh"), None)));
        assert_eq!(kept.claim(1), None);
        assert_eq!(kept.claim(0), Some(tab("C:\\a", None, Some("host"))));
        assert_eq!(kept.claim(0), None);
        // The plan is still there for a second look: only a claim takes.
        assert_eq!(kept.plan().0.len(), 2);
    }

    #[test]
    fn the_list_is_written_from_rust_s_own_notes_and_only_when_it_changes() {
        let kept = Reopen::default();
        kept.start(None);
        let all = |_: u32| true;
        // No file and no tab: the file would hold the same, so no write.
        assert_eq!(kept.list(&[], None, &all, &all), None);
        kept.opened(1, "C:\\a", Some("pwsh"));
        kept.opened(2, "C:\\b", None);
        // Tab 9 has no note: a program opened it. It is left out.
        let rows = [row(2, Some("host")), row(9, Some("driver")), row(1, None)];
        let out = kept.list(&rows, Some(1), &all, &all).unwrap();
        assert_eq!(
            parse(&out),
            Some((
                vec![
                    tab("C:\\b", None, Some("host")),
                    tab("C:\\a", Some("pwsh"), None)
                ],
                Some(1)
            ))
        );
        // The same strip again: nothing to write.
        assert_eq!(kept.list(&rows, Some(1), &all, &all), None);
        // A write that failed is tried again.
        kept.not_written();
        assert_eq!(kept.list(&rows, Some(1), &all, &all), Some(out));
        // Another tab in front is a change.
        let out = kept.list(&rows, Some(2), &all, &all).unwrap();
        assert_eq!(parse(&out).unwrap().1, Some(0));
        // A front that is not in the list is no front.
        let out = kept.list(&rows, Some(9), &all, &all).unwrap();
        assert_eq!(parse(&out).unwrap().1, None);
        // A word that is no role name is no role. A tab named twice is one.
        let rows = [row(1, Some("boss")), row(1, Some("host")), row(2, None)];
        let out = kept.list(&rows, None, &all, &all).unwrap();
        assert_eq!(
            parse(&out).unwrap().0,
            [tab("C:\\a", Some("pwsh"), None), tab("C:\\b", None, None)]
        );
        // A tab in another window is left out, and keeps its note: when it
        // is back in the first window it is in the list again.
        let out = kept.list(&rows, None, &all, &|id| id == 2).unwrap();
        assert_eq!(parse(&out).unwrap().0, [tab("C:\\b", None, None)]);
        let out = kept.list(&rows, None, &all, &all).unwrap();
        assert_eq!(parse(&out).unwrap().0.len(), 2);
        // A tab whose shell is gone is left out, and its note goes: the
        // same number does not come back.
        let out = kept.list(&rows, None, &|id| id == 2, &all).unwrap();
        assert_eq!(parse(&out).unwrap().0, [tab("C:\\b", None, None)]);
        let out = kept.list(&[row(1, None)], None, &all, &all).unwrap();
        assert_eq!(parse(&out), Some((vec![], None)));
    }

    #[test]
    fn nothing_is_written_until_every_tab_of_the_last_run_was_asked_for() {
        let kept = Reopen::default();
        kept.start(Some((
            vec![tab("C:\\a", None, None), tab("C:\\b", None, None)],
            Some(0),
        )));
        let all = |_: u32| true;
        kept.opened(5, "C:\\a", None);
        // One of two is back: a write now would lose the other one if the
        // program were ended here.
        assert!(kept.claim(0).is_some());
        assert_eq!(kept.list(&[row(5, None)], Some(5), &all, &all), None);
        // The second was asked for (it gives a tab or not): now the strip
        // is the truth.
        assert!(kept.claim(1).is_some());
        let out = kept.list(&[row(5, None)], Some(5), &all, &all).unwrap();
        assert_eq!(parse(&out), Some((vec![tab("C:\\a", None, None)], Some(0))));
        // The same two tabs as the file held: nothing to write.
        let same = Reopen::default();
        same.start(Some((vec![tab("C:\\a", None, None)], Some(0))));
        same.claim(0);
        same.opened(3, "C:\\a", None);
        assert_eq!(same.list(&[row(3, None)], Some(3), &all, &all), None);
    }

    #[test]
    fn the_page_asks_for_each_tab_by_its_place_and_reports_numbers_roles_and_names() {
        let js = packed(include_str!("../ui/main.js"));
        // The start: the kept tabs first. With them a plain start opens no
        // new tab, and a launch that names a folder or a file opens one more.
        assert!(js.contains(
            "varback=r[4]?null:comeBack(info.tabs,info.front);if(back&&!info.folder&&!info.doc){firstTabMade();return;}varfirst=r[4]?arrive(r[4]):newTab(info.folder||null);"
        ));
        assert!(js.contains(
            "functioncomeBack(list,front){if(!Array.isArray(list)||!list.length)returnnull;varmade=list.map(function(kept,i){returnnewTab(null,{reopen:i,role:kept?kept.role:null,name:kept?kept.name:null});});vartab=made[typeoffront===\"number\"&&made[front]?front:0];activate(tab);returntab;}"
        ));
        // A kept tab sends its place in the list and the size of its
        // screen: no folder, no shell, no text. Its name is the one that
        // Rust read from the file.
        assert!(js.contains(
            "varback=opts&&typeofopts.reopen===\"number\"?opts.reopen:null;if(back!==null&&opts.role)window.Stage.cast(tab,opts.role);if(back!==null&&opts.name){tab.name=String(opts.name);nameTab(tab,tab.name,false);}varstarted=back!==null?invoke(\"tab_reopen\",{index:back,cols:term.cols,rows:term.rows}):invoke(\"pty_spawn\",{folder:folder,shell:shell,cols:term.cols,rows:term.rows,});started.then("
        ));
        assert_eq!(js.matches("tab_reopen").count(), 1);
        // A kept tab that cannot start is no tab, the window keeps one tab,
        // and the words are fixed: the error's text is not shown.
        assert!(js.contains(
            "if(tabs.length===1)newTab(null);endTab(tab);showNotice(\"Atabofthelastruncouldnotcomeback.\");return;}titleEl.textContent=\"error\";"
        ));
        // The report: numbers, roles, the names that the person gave, and
        // the front.
        assert!(js.contains(
            "functionkeepTabs(){varrows=[];tabs.forEach(function(t){if(t.id!==null&&!t.closed)rows.push({id:t.id,role:t.role||null,name:t.name||null});});if(!rows.length)return;invoke(\"tab_list\",{rows:rows,front:active&&active.id!==null?active.id:null});}"
        ));
        assert_eq!(js.matches("tab_list").count(), 1);
        // It goes out when a tab has its shell, comes to the front, goes,
        // moves here, gets a role or gets a name.
        let call = ["keepTabs", "();"].concat();
        assert_eq!(js.matches(&call).count(), 7);
        assert!(js.contains("drawTab(tab);if(keep)keepTabs();},function(){});}"));
        // A tab that moved here has its name before the report.
        assert!(js.contains(
            "if(carry.name){tab.name=String(carry.name);nameTab(tab,tab.name,false);}if(carry.role)window.Stage.cast(tab,carry.role);keepTabs();"
        ));
        assert!(js.contains("elsetab.term.focus();keepTabs();if(tab.heldDoc){"));
        assert!(
            js.contains("if(active===tab&&!(tab.bar&&tab.bar.pending))term.focus();keepTabs();},")
        );
        assert!(js.contains("if(carry.role)window.Stage.cast(tab,carry.role);keepTabs();"));
        // An empty strip is the window on its way out: no report, so the
        // tabs of a window that the person closed come back.
        assert!(js.contains(
            "if(tabs.length===0){invoke(\"close_window\");return;}if(active===tab)activate(tabs[Math.min(idx,tabs.length-1)]);elsekeepTabs();}"
        ));
        // The smoke run does not use the two commands.
        for other in [
            include_str!("../ui/smoke.js"),
            include_str!("../ui/stage.js"),
        ] {
            assert!(!other.contains("tab_reopen") && !other.contains("tab_list"));
        }
    }

    #[test]
    fn rust_opens_a_kept_tab_from_its_own_record_and_writes_one_fixed_line_at_most() {
        let main = code(include_str!("main.rs"));
        let at = |needle: &str| main.find(needle).unwrap_or_else(|| panic!("{needle}"));
        let body = &main[at("fntab_reopen(")..at("fnkeep_tabs(")];
        // Only the first window's page, and each record once.
        assert!(body.contains(
            "ifwindow.label()!=front::MAIN{returnErr(reopen::GONE.to_owned());}lettab=kept.claim(index).ok_or(reopen::GONE)?;letfolder=reopen::place(&tab.folder,&|f|folder::check_folder(f)).ok_or(reopen::GONE)?;"
        ));
        // The page gives a place in the list and the size of the screen.
        assert!(body
            .contains("index:usize,cols:Option<u16>,rows:Option<u16>,)->Result<Spawned,String>{"));
        // A shell of this machine's list, or the first one; no argument.
        assert!(body.contains(
            "letshells=pty::shell_infos();letshell=tab.shell.filter(|id|shells.iter().any(|s|s.id==id));letspawned=sessions.spawn(app.clone(),Some(window.label()),Some(folder.to_string_lossy().into_owned()),shell.clone(),&[],cols.unwrap_or(80),rows.unwrap_or(24),).map_err(|_|reopen::GONE.to_owned())?;"
        ));
        // One line can be written into the shell, after the shell's note:
        // the one that `line` made of the record's own role and session,
        // for the shell that the tab starts with. The id stays with the
        // tab only when the line went.
        let end = &body[body.find("kept.opened(").unwrap()..];
        assert_eq!(
            end,
            "kept.opened(spawned.id,&spawned.folder,shell.as_deref());\
             letstarts=shell.as_deref().or(shells.first().map(|s|s.id));\
             letsession=tab.session.as_deref();\
             ifletSome(line)=reopen::line(tab.role.as_deref(),session,starts){\
             ifagent_link::send_line(&sessions,spawned.id,&line).is_ok(){\
             kept.reported(spawned.id,session.unwrap_or_default());}}Ok(spawned)}"
        );
        assert_eq!(main.matches("reopen::line(").count(), 1);
        // No other write, no text made here, and no error text of the
        // system goes to the page.
        for word in [".write(", "format!", "to_string())", "resume::"] {
            assert!(!body.contains(word), "{word}");
        }
        // The command has no argument that could carry text from the page.
        for word in ["String,", "&str", "Value"] {
            assert!(!body[..body.find("{").unwrap()].contains(word), "{word}");
        }
        // The note of a tab is made where its shell starts for a page.
        let note = "kept.opened(spawned.id,&spawned.folder,shell.as_deref());";
        assert_eq!(main.matches(note).count(), 2);
        assert_eq!(body.matches(note).count(), 1);
        let spawn = &main[at("fnpty_spawn(")..at("fnpty_write(")];
        assert_eq!(spawn.matches(note).count(), 1);
        // The report: from the first window only, never in a smoke run,
        // and the page's part is numbers and roles.
        let list = &main[at("fntab_list(")..at("fntab_progress(")];
        assert!(list.contains(
            "fntab_list(window:tauri::WebviewWindow,rows:Vec<reopen::Row>,front:Option<u32>){\
             ifwindow.label()!=front::MAIN||reopen::off(){return;}\
             keep_tabs(window.app_handle(),Some((&rows,front)));}"
        ));
        let keep = &main[at("fnkeep_tabs(")..at("fnnote_sessions(")];
        assert!(keep.contains(
            "letfirst=[front::MAIN.to_owned()];letopen=|id:u32|sessions.is_open(id);\
             letmine=|id:u32|held.of(id,&first).is_some();matchreport{\
             Some((rows,front))=>reopen::keep(&profile,&kept,rows,front,&open,&mine),\
             None=>reopen::keep_again(&profile,&kept,&open,&mine),}"
        ));
        // The start: the plan goes with the launch, to the first window's
        // page only, and the file is read once, before any window.
        assert!(main.contains(
            "fnwith_kept_tabs(mutlaunch:Startup,kept:&reopen::Reopen)->Startup{let(tabs,front)=kept.plan();launch.tabs=tabs;launch.front=front;launch}"
        ));
        assert_eq!(
            main.matches("with_kept_tabs(startup.inner().clone(),&kept)")
                .count(),
            2
        );
        assert_eq!(main.matches(".manage(reopen::at_start())").count(), 1);
        assert!(main.contains("tab_resume,tab_reopen,tab_list,tab_forget,"));
        // The Lab's side of the program does not reach any of it. The one
        // word of it in agent_link.rs is in the note on who writes a line.
        let link = include_str!("agent_link.rs");
        let link = link.split("mod tests {").next().unwrap();
        assert_eq!(link.matches("reopen").count(), 1);
        assert!(link.contains("/// `tab_resume` and `tab_reopen` in main.rs"));
        assert!(!include_str!("connected.rs").contains("reopen"));
    }

    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
    const ID2: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";

    #[test]
    fn the_file_holds_a_session_for_a_tab_with_a_role_only() {
        let mut host = tab("C:\\work\\show", Some("pwsh"), Some("host"));
        host.session = Some(ID.to_owned());
        let out = bytes(std::slice::from_ref(&host), Some(0));
        assert_eq!(
            String::from_utf8(out.clone()).unwrap(),
            format!(
                r#"{{"v":1,"tabs":[{{"folder":"C:\\work\\show","shell":"pwsh","role":"host","session":"{ID}"}}],"front":0}}{}"#,
                "\n"
            )
        );
        assert_eq!(parse(&out), Some((vec![host.clone()], Some(0))));
        // A tab with no session has no such name in the file.
        let plain = bytes(&[tab("C:\\work", None, Some("host"))], None);
        assert!(!String::from_utf8(plain).unwrap().contains("session"));
        // A session with no role, or one that is not an id of `claude`,
        // makes the whole file wrong: nothing of it is used.
        let with = |role: Option<&str>, session: &str| {
            let mut t = tab("C:\\work", Some("pwsh"), role);
            t.session = Some(session.to_owned());
            parse(&bytes(&[t], None))
        };
        assert!(with(Some("host"), ID).is_some());
        assert_eq!(with(None, ID), None);
        for bad in [
            "",
            "0F8FAD5B-D9CB-469F-A165-70867728950E",
            "0f8fad5b-d9cb-469f-a165-70867728950",
            "0f8fad5b-d9cb-469f-a165-70867728950e0",
            "0f8fad5b-d9cb-469f-a165-70867728950e; calc",
            "0f8fad5b d9cb 469f a165 70867728950e",
            "--dangerously-skip-permissions-000000",
            "$(calc)-d9cb-469f-a165-70867728950e",
        ] {
            assert_eq!(with(Some("host"), bad), None, "{bad}");
        }
    }

    #[test]
    fn the_one_line_is_the_fixed_text_of_resume_with_a_checked_id() {
        let shell = LINE_SHELLS[0];
        let made = line(Some("host"), Some(ID), Some(shell));
        assert_eq!(made, Some(format!("claude --resume {ID}")));
        assert_eq!(made, crate::resume::resume_command(ID, None));
        for role in crate::broadcast::cast::ROLES {
            assert!(line(Some(role), Some(ID), Some(shell)).is_some(), "{role}");
        }
        for shell in LINE_SHELLS {
            assert!(
                line(Some("host"), Some(ID), Some(shell)).is_some(),
                "{shell}"
            );
        }
        // No role, no session, another shell or no shell known: no line.
        assert_eq!(line(None, Some(ID), Some(shell)), None);
        assert_eq!(line(Some("guest"), Some(ID), Some(shell)), None);
        assert_eq!(line(Some("host"), None, Some(shell)), None);
        assert_eq!(line(Some("host"), Some(ID), None), None);
        for other in ["cmd", "fish", "", "pwsh.exe"] {
            assert_eq!(line(Some("host"), Some(ID), Some(other)), None, "{other}");
        }
        // An id of another shape gives no line, whatever it holds.
        for bad in [
            "",
            "latest",
            "0f8fad5b-d9cb-469f-a165-70867728950e; calc",
            "0f8fad5b-d9cb-469f-a165-70867728950e --dangerously-skip-permissions",
            "0F8FAD5B-D9CB-469F-A165-70867728950E",
            "0f8fad5b-d9cb-469f-a165-7086772895\r\n",
        ] {
            assert_eq!(line(Some("host"), Some(bad), Some(shell)), None, "{bad}");
        }
        // Every line it can make is that text and 36 characters of an id.
        let made = made.unwrap();
        assert_eq!(made.len(), "claude --resume ".len() + 36);
        assert!(made
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b' ' || b == b'-'));
        // The text comes from Resume's function, in one place.
        let here = packed(include_str!("reopen.rs"));
        let code = here.split("modtests{").next().unwrap();
        assert_eq!(code.matches("resume_command(").count(), 1);
        assert!(code.contains(
            "pubfnline(role:Option<&str>,session:Option<&str>,shell:Option<&str>)->Option<String>{\
             if!role.is_some_and(role_ok)||!shell.is_some_and(|s|LINE_SHELLS.contains(&s)){returnNone;}\
             crate::resume::resume_command(session?,None)}"
        ));
        assert!(!code.contains("format!(\"claude") && !code.contains("--continue\""));
    }

    #[test]
    fn a_session_is_noted_for_an_open_tab_and_kept_while_the_tab_has_a_role() {
        let kept = Reopen::default();
        kept.start(None);
        let all = |_: u32| true;
        // A tab with no note, and an id of another shape: no news.
        assert!(!kept.reported(1, ID));
        kept.opened(1, "C:\\work\\show", Some("pwsh"));
        kept.opened(2, "C:\\work", Some("pwsh"));
        assert!(!kept.reported(1, "latest"));
        assert!(!kept.reported(1, ""));
        // News once, then the same id is no news, and a new id is.
        assert!(kept.reported(1, ID));
        assert!(!kept.reported(1, ID));
        assert!(kept.reported(2, ID2));
        let rows = [row(1, Some("host")), row(2, None)];
        let out = kept.list(&rows, Some(1), &all, &all).unwrap();
        let (tabs, _) = parse(&out).unwrap();
        assert_eq!(tabs[0].session.as_deref(), Some(ID));
        // The tab with no role has no session in the file.
        assert_eq!(tabs[1].session, None);
        assert_eq!(
            String::from_utf8(out).unwrap().matches("session").count(),
            1
        );
        // A later session of the same tab replaces the first.
        assert!(kept.reported(1, ID2));
        let out = kept.list(&rows, Some(1), &all, &all).unwrap();
        assert_eq!(parse(&out).unwrap().0[0].session.as_deref(), Some(ID2));
        // The role taken away: the session goes, and does not come back
        // with the role.
        let none = [row(1, None), row(2, None)];
        let out = kept.list(&none, Some(1), &all, &all).unwrap();
        assert!(!String::from_utf8(out).unwrap().contains("session"));
        let out = kept.list(&rows, Some(1), &all, &all).unwrap();
        assert!(!String::from_utf8(out).unwrap().contains("session"));
        // A role that is no role name is no role.
        assert!(kept.reported(1, ID));
        let odd = [row(1, Some("guest")), row(2, None)];
        let out = String::from_utf8(kept.list(&odd, Some(1), &all, &all).unwrap()).unwrap();
        assert!(!out.contains("session") && !out.contains("guest") && !out.contains("role"));
        assert!(!kept.reported(3, ID));
    }

    #[test]
    fn a_new_session_writes_the_list_of_the_last_report_again() {
        let kept = Reopen::default();
        kept.start(None);
        let all = |_: u32| true;
        kept.opened(1, "C:\\work\\show", Some("pwsh"));
        // Before the page's first report there is no strip to write.
        assert!(kept.reported(1, ID));
        assert!(kept.again(&all, &all).is_none());
        let first = kept
            .list(&[row(1, Some("host"))], Some(1), &all, &all)
            .unwrap();
        assert!(String::from_utf8(first).unwrap().contains(ID));
        // No change: nothing to write.
        assert!(kept.again(&all, &all).is_none());
        // A new session: the same strip again, with the new id.
        assert!(kept.reported(1, ID2));
        let out = kept.again(&all, &all).unwrap();
        let (tabs, front) = parse(&out).unwrap();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].role.as_deref(), Some("host"));
        assert_eq!(tabs[0].session.as_deref(), Some(ID2));
        assert_eq!(front, Some(0));
        assert!(kept.again(&all, &all).is_none());
        // While a tab of the last run was not asked for, nothing is
        // written, by this way too.
        let waits = Reopen::default();
        waits.start(Some((vec![tab("C:\\old", None, None)], None)));
        waits.opened(5, "C:\\work", Some("pwsh"));
        assert!(waits
            .list(&[row(5, Some("host"))], Some(5), &all, &all)
            .is_none());
        assert!(waits.reported(5, ID));
        assert!(waits.again(&all, &all).is_none());
        // On disk: one file, written again for the new id.
        let profile = temp("again");
        let disk = Reopen::default();
        disk.start(None);
        disk.opened(1, "C:\\work\\show", Some("pwsh"));
        keep(
            &profile,
            &disk,
            &[row(1, Some("host"))],
            Some(1),
            &all,
            &all,
        );
        assert!(disk.reported(1, ID));
        keep_again(&profile, &disk, &all, &all);
        let (tabs, _) = read(&profile).unwrap();
        assert_eq!(tabs[0].session.as_deref(), Some(ID));
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_kept_tab_gives_its_session_to_rust_and_not_to_the_page() {
        let mut host = tab("C:\\work\\show", Some("pwsh"), Some("host"));
        host.session = Some(ID.to_owned());
        let kept = Reopen::default();
        kept.start(Some((vec![host], Some(0))));
        // The page gets the role, and nothing else of the record.
        let (plan, front) = kept.plan();
        assert_eq!(
            serde_json::to_string(&(plan, front)).unwrap(),
            r#"[[{"role":"host"}],0]"#
        );
        let here = packed(include_str!("reopen.rs"));
        assert!(here.contains("pubstructSeen{pubrole:Option<String>,}"));
        // Rust gets the session with the record, once.
        assert_eq!(kept.claim(0).unwrap().session.as_deref(), Some(ID));
        assert!(kept.claim(0).is_none());
        // The page's files hold no word of it.
        for page in [
            include_str!("../ui/main.js"),
            include_str!("../ui/stage.js"),
        ] {
            for word in ["--resume", "session:", "sessionId", "session_id"] {
                assert!(!page.contains(word), "{word}");
            }
        }
        // The sessions reach the notes from the inbox's own pass only, and
        // never in a smoke run.
        let main = packed(include_str!("main.rs"));
        assert!(main.contains(
            "pub(crate)fnnote_sessions(app:&tauri::AppHandle,sessions:&[(u32,String)]){\
             ifsessions.is_empty()||reopen::off(){return;}\
             letkept=app.state::<reopen::Reopen>();letmutnews=false;\
             for(tab,session)insessions{news|=kept.reported(*tab,session);}\
             ifnews{keep_tabs(app,None);}}"
        ));
        assert_eq!(main.matches("note_sessions(").count(), 1);
        assert_eq!(main.matches(".reported(").count(), 2);
        let inbox = packed(include_str!("stage_inbox.rs"));
        let inbox = inbox.split("modtests{").next().unwrap();
        assert_eq!(inbox.matches("note_sessions(").count(), 1);
        assert!(inbox.contains("crate::note_sessions(&app,&done.sessions);"));
    }

    #[test]
    fn at_most_eight_tabs_are_kept() {
        let kept = Reopen::default();
        kept.start(None);
        let rows: Vec<Row> = (1..=12).map(|id| row(id, None)).collect();
        for id in 1..=12 {
            kept.opened(id, &format!("C:\\t{id}"), None);
        }
        let all = |_: u32| true;
        let out = kept.list(&rows, Some(12), &all, &all).unwrap();
        // The bytes themselves hold eight: the reader's own limit is not
        // what keeps the file small.
        let text = String::from_utf8(out.clone()).unwrap();
        assert_eq!(text.matches("\"folder\"").count(), MAX_TABS);
        let (tabs, front) = parse(&out).unwrap();
        assert_eq!(tabs.len(), MAX_TABS);
        assert_eq!(tabs[7].folder, "C:\\t8");
        assert_eq!(front, None);
        // A report is read up to its limit: a row after it is not looked at.
        let mut long: Vec<Row> = (100..100 + MAX_ROWS as u32)
            .map(|id| row(id, None))
            .collect();
        long.push(row(3, None));
        let out = kept.list(&long, None, &all, &all).unwrap();
        assert_eq!(parse(&out), Some((vec![], None)));
        assert_eq!(MAX_ROWS, 64);
    }

    #[test]
    fn a_change_of_the_strip_is_one_small_write_and_a_failed_write_is_tried_again() {
        let dir = temp("keep");
        let kept = Reopen::default();
        kept.start(read(&dir));
        let all = |_: u32| true;
        // Nothing changed: no file is made.
        keep(&dir, &kept, &[], None, &all, &all);
        assert!(!path_in(&dir).exists());
        kept.opened(4, "C:\\work", Some("pwsh"));
        keep(&dir, &kept, &[row(4, Some("host"))], Some(4), &all, &all);
        let want = (vec![tab("C:\\work", Some("pwsh"), Some("host"))], Some(0));
        assert_eq!(read(&dir), Some(want.clone()));
        // The next start reads what this run wrote.
        let next = Reopen::default();
        next.start(read(&dir));
        assert_eq!(next.plan().0.len(), 1);
        assert_eq!(next.claim(0), Some(want.0[0].clone()));
        // A folder in the file's place: the write fails, the folder stays,
        // and the same report is tried again when the way is free.
        std::fs::remove_file(path_in(&dir)).unwrap();
        std::fs::create_dir(path_in(&dir)).unwrap();
        keep(&dir, &kept, &[row(4, None)], Some(4), &all, &all);
        assert!(path_in(&dir).is_dir());
        std::fs::remove_dir(path_in(&dir)).unwrap();
        keep(&dir, &kept, &[row(4, None)], Some(4), &all, &all);
        assert_eq!(
            read(&dir),
            Some((vec![tab("C:\\work", Some("pwsh"), None)], Some(0)))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_file_holds_the_name_that_the_person_gave_a_tab() {
        let mut named = tab("C:\\a", None, None);
        named.name = Some("My build".to_owned());
        let plain = tab("C:\\b", None, None);
        let out = bytes(&[named.clone(), plain.clone()], Some(0));
        // Only a tab with a name has the part, after its other parts.
        let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(json["tabs"][0]["name"], "My build");
        assert!(json["tabs"][1].get("name").is_none());
        let text = String::from_utf8(out.clone()).unwrap();
        assert_eq!(text.matches("\"name\"").count(), 1);
        assert!(text.find("\"folder\"").unwrap() < text.find("\"name\"").unwrap());
        assert_eq!(parse(&out), Some((vec![named, plain.clone()], Some(0))));
        // A file with no name in it is the file of the version before.
        let old = bytes(&[plain], Some(0));
        assert!(!String::from_utf8(old.clone()).unwrap().contains("name"));
        assert_eq!(parse(&old).unwrap().0[0].name, None);
        // A name that is not in the form of Rust's rule makes the file
        // wrong, as any other bad part does.
        let long = "n".repeat(41);
        for bad in [
            "",
            " Build",
            "Build ",
            "a  b",
            "a\nb",
            "a\u{202E}b",
            long.as_str(),
        ] {
            let mut t = tab("C:\\a", None, None);
            t.name = Some(bad.to_owned());
            assert_eq!(parse(&bytes(&[t], Some(0))), None, "{bad:?}");
        }
        let most = "n".repeat(40);
        let mut t = tab("C:\\a", None, None);
        t.name = Some(most);
        assert!(parse(&bytes(&[t], Some(0))).is_some());
    }

    #[test]
    fn a_name_goes_from_the_page_to_the_file_cut_by_rusts_rule() {
        let all = |_: u32| true;
        let kept = Reopen::default();
        kept.start(None);
        kept.opened(1, "C:\\a", None);
        kept.opened(2, "C:\\b", None);
        let named = |id: u32, name: &str| Row {
            id,
            role: None,
            name: Some(name.to_owned()),
        };
        let tabs_of = |out: Option<Vec<u8>>| parse(&out.expect("written")).expect("a good file").0;
        // The page's text is cut again here.
        let rows = [named(1, "  My   build\u{202E} "), row(2, None)];
        let tabs = tabs_of(kept.list(&rows, Some(1), &all, &all));
        assert_eq!(tabs[0].name.as_deref(), Some("My build"));
        assert_eq!(tabs[1].name, None);
        // The same name again: nothing to write.
        let rows = [named(1, "My build"), row(2, None)];
        assert_eq!(kept.list(&rows, Some(1), &all, &all), None);
        // Another name, and then none: the file follows.
        let rows = [named(1, "Deploy"), row(2, None)];
        let tabs = tabs_of(kept.list(&rows, Some(1), &all, &all));
        assert_eq!(tabs[0].name.as_deref(), Some("Deploy"));
        let rows = [named(1, " \t"), row(2, None)];
        let tabs = tabs_of(kept.list(&rows, Some(1), &all, &all));
        assert_eq!(tabs[0].name, None);
        // A name of any length never makes its tab leave the file.
        let rows = [named(1, &"n".repeat(500)), row(2, None)];
        let tabs = tabs_of(kept.list(&rows, Some(1), &all, &all));
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].name.as_deref().map(str::len), Some(40));
        // The report of the last list again keeps the name (`again`).
        assert!(kept.reported(1, "0f8fad5b-d9cb-469f-a165-70867728950e"));
        assert_eq!(kept.again(&all, &all), None);
        // The page's row reads with a name and with none.
        let rows: Vec<Row> =
            serde_json::from_str(r#"[{"id":1,"role":null,"name":"A"},{"id":2}]"#).unwrap();
        assert_eq!(rows[0].name.as_deref(), Some("A"));
        assert_eq!(rows[1].name, None);
        // One place makes the name of a kept tab.
        let here = code(include_str!("reopen.rs"));
        let here = here.split("modtests{").next().unwrap();
        assert!(here.contains("name:row.name.as_deref().and_then(crate::title::given),"));
        assert!(here.contains("&&tab.name.as_deref().is_none_or(crate::title::given_ok)}"));
    }

    #[test]
    fn a_kept_tab_gives_the_page_its_name_with_its_role() {
        let mut named = tab("C:\\a", None, Some("host"));
        named.name = Some("My build".to_owned());
        let kept = Reopen::default();
        kept.start(Some((vec![named, tab("C:\\b", None, None)], Some(0))));
        let (plan, _) = kept.plan();
        assert_eq!(
            plan,
            [
                Seen {
                    role: Some("host".to_owned()),
                    name: Some("My build".to_owned()),
                },
                Seen {
                    role: None,
                    name: None,
                }
            ]
        );
        // As the page reads it: no name for a tab that has none, and never
        // a folder.
        assert_eq!(
            serde_json::to_string(&plan).unwrap(),
            r#"[{"role":"host","name":"My build"},{"role":null}]"#
        );
    }

    #[test]
    fn a_tab_comes_back_where_its_shell_was_last() {
        let kept = Reopen::default();
        kept.start(None);
        let all = |_: u32| true;
        let folder_of = |bytes: Vec<u8>, at: usize| parse(&bytes).unwrap().0[at].folder.clone();
        kept.opened(1, "C:\\work\\show", Some("pwsh"));
        // The folder it started in is no news, and neither is a tab with no
        // note.
        assert!(!kept.moved(1, "C:\\work\\show"));
        assert!(!kept.moved(9, "C:\\work\\other"));
        let first = kept.list(&[row(1, None)], Some(1), &all, &all).unwrap();
        assert_eq!(folder_of(first, 0), "C:\\work\\show");
        // The shell went to another folder: the same strip is written again.
        assert!(kept.moved(1, "C:\\work\\other"));
        assert!(!kept.moved(1, "C:\\work\\other"));
        let out = kept.again(&all, &all).unwrap();
        assert_eq!(folder_of(out, 0), "C:\\work\\other");
        assert!(kept.again(&all, &all).is_none());
        // And back again.
        assert!(kept.moved(1, "C:\\work\\show"));
        assert_eq!(
            folder_of(kept.again(&all, &all).unwrap(), 0),
            "C:\\work\\show"
        );
        // The shell and the place in front stay as they were.
        assert!(kept.moved(1, "D:\\x"));
        let (tabs, front) = parse(&kept.again(&all, &all).unwrap()).unwrap();
        assert_eq!(tabs, vec![tab("D:\\x", Some("pwsh"), None)]);
        assert_eq!(front, Some(0));
        // Text that the file's own rule refuses keeps the tab out of the
        // list, as for any record.
        assert!(kept.moved(1, "  "));
        let (tabs, _) = parse(&kept.again(&all, &all).unwrap()).unwrap();
        assert!(tabs.is_empty());
    }

    #[test]
    fn a_tab_with_a_claude_session_keeps_the_folder_it_started_in() {
        let kept = Reopen::default();
        kept.start(None);
        let all = |_: u32| true;
        kept.opened(1, "C:\\work\\show", Some("pwsh"));
        kept.opened(2, "C:\\work\\show", Some("pwsh"));
        assert!(kept.reported(1, ID));
        let rows = [row(1, Some("host")), row(2, Some("driver"))];
        assert!(kept.list(&rows, Some(1), &all, &all).is_some());
        // Both shells went elsewhere. The tab with the session stays where
        // `claude --resume` finds it; the tab with a role alone follows.
        assert!(kept.moved(1, "C:\\work\\other"));
        assert!(kept.moved(2, "C:\\work\\other"));
        let (tabs, _) = parse(&kept.again(&all, &all).unwrap()).unwrap();
        assert_eq!(tabs[0].folder, "C:\\work\\show");
        assert_eq!(tabs[0].session.as_deref(), Some(ID));
        assert_eq!(tabs[1].folder, "C:\\work\\other");
        assert_eq!(tabs[1].session, None);
        // A session that comes later takes the tab back to its start.
        assert!(kept.reported(2, ID2));
        let (tabs, _) = parse(&kept.again(&all, &all).unwrap()).unwrap();
        assert_eq!(tabs[1].folder, "C:\\work\\show");
        // The role is taken away: no session from here on, and the tab
        // follows its shell.
        let rows = [row(1, None), row(2, Some("driver"))];
        let (tabs, _) = parse(&kept.list(&rows, Some(1), &all, &all).unwrap()).unwrap();
        assert_eq!(tabs[0].folder, "C:\\work\\other");
        assert_eq!(tabs[0].session, None);
    }

    #[test]
    fn a_shell_s_folder_is_written_by_the_way_of_a_session_s_id() {
        let all = |_: u32| true;
        // Before the page's first report there is no strip to write.
        let early = Reopen::default();
        early.start(None);
        early.opened(1, "C:\\work\\show", None);
        assert!(early.moved(1, "C:\\work\\other"));
        assert!(early.again(&all, &all).is_none());
        // The first report then holds the folder of the shell.
        let out = early.list(&[row(1, None)], Some(1), &all, &all).unwrap();
        assert_eq!(parse(&out).unwrap().0[0].folder, "C:\\work\\other");
        // While a tab of the last run was not asked for, nothing is written.
        let waits = Reopen::default();
        waits.start(Some((vec![tab("C:\\old", None, None)], None)));
        waits.opened(5, "C:\\work", Some("pwsh"));
        assert!(waits.moved(5, "C:\\work\\other"));
        assert!(waits.again(&all, &all).is_none());
        // A tab whose shell is gone has no note, so its folder is no news.
        let gone = Reopen::default();
        gone.start(None);
        gone.opened(1, "C:\\work\\show", None);
        assert!(gone.moved(1, "C:\\work\\other"));
        let _ = gone.list(&[row(1, None)], Some(1), &|_| false, &all);
        assert!(!gone.moved(1, "C:\\work\\show"));
        // On disk: one file, written again for the new folder.
        let profile = temp("moved");
        let disk = Reopen::default();
        disk.start(None);
        disk.opened(1, "C:\\work\\show", Some("pwsh"));
        keep(&profile, &disk, &[row(1, None)], Some(1), &all, &all);
        assert!(disk.moved(1, "C:\\work\\other"));
        keep_again(&profile, &disk, &all, &all);
        let (tabs, _) = read(&profile).unwrap();
        assert_eq!(tabs, vec![tab("C:\\work\\other", Some("pwsh"), None)]);
        let _ = std::fs::remove_dir_all(&profile);
        // The form of the file is the same: no new key.
        assert_eq!(V, 1);
        let keys = code(include_str!("reopen.rs"));
        assert!(keys.contains(
            "pubstructTab{pubfolder:String,#[serde(default,skip_serializing_if=\"Option::is_none\")]pubshell:Option<String>,#[serde(default,skip_serializing_if=\"Option::is_none\")]pubrole:Option<String>,#[serde(default,skip_serializing_if=\"Option::is_none\")]pubsession:Option<String>,#[serde(default,skip_serializing_if=\"Option::is_none\")]pubname:Option<String>,}"
        ));
    }

    /// Rust reads the folder from the tab's output itself. The page gives
    /// none and gets none.
    #[test]
    fn the_shell_s_folder_reaches_the_note_from_rust_s_own_reader() {
        let main = code(include_str!("main.rs"));
        assert!(main.contains(
            "pub(crate)fnnote_folder(app:&tauri::AppHandle,tab:u32,folder:&str){\
             ifreopen::off(){return;}\
             ifapp.state::<reopen::Reopen>().moved(tab,folder){keep_tabs(app,None);}}"
        ));
        // Not a command of the page, and the one caller is the reader.
        assert!(!main.contains("#[tauri::command]pub(crate)fnnote_folder"));
        assert_eq!(main.matches("note_folder").count(), 1);
        assert_eq!(main.matches(".moved(").count(), 1);
        let pty = include_str!("pty.rs");
        let pty = code(pty.split("mod tests {").next().unwrap());
        assert_eq!(
            pty.matches(
                "lettold=app.clone();std::thread::spawn(move||{\
                 letmutmarks=crate::folder_mark::Reader::new(crate::folder_mark::this_host());\
                 read_chunks(reader,tx,|text|{\
                 ifletSome(folder)=marks.push(text){crate::note_folder(&told,id,&folder);}});});"
            )
            .count(),
            1
        );
        assert_eq!(pty.matches("note_folder").count(), 1);
        // The reader sees the text as the shell wrote it: before the mask.
        let seen = pty.find("seen(&data);").expect("the reader's call");
        assert!(seen < pty.find("iftx.send(data).is_err()").unwrap());
        assert_eq!(pty.matches("seen(&data);").count(), 1);
        // The other two readers of chunks look at nothing.
        assert!(include_str!("broadcast.rs").contains("tx, |_| {});"));
        assert!(include_str!("broadcast/replay.rs").contains("tx, |_| {}));"));
        // The page has no part in it: no command takes a folder for a tab
        // that is open, and the page's scripts do not read the sequence.
        for page in [
            include_str!("../ui/main.js"),
            include_str!("../ui/carry.js"),
        ] {
            for word in ["9;9", "file://", "note_folder", "tab_folder"] {
                assert!(!page.contains(word), "{word}");
            }
        }
        // At the next start the text is one more folder for the checks of
        // `--dir`, before any shell.
        let body = &main[main.find("fntab_reopen(").unwrap()..main.find("fnkeep_tabs(").unwrap()];
        let place = "letfolder=reopen::place(&tab.folder,&|f|folder::check_folder(f)).ok_or(reopen::GONE)?;";
        assert!(body.find(place).unwrap() < body.find("sessions.spawn(").unwrap());
        assert_eq!(main.matches("reopen::place(").count(), 1);
    }

    #[test]
    fn a_kept_tab_whose_folder_is_gone_starts_in_the_nearest_folder_above() {
        use crate::folder::Refusal;
        use std::cell::RefCell;
        #[cfg(windows)]
        let (deep, there, top) = ("C:\\work\\gone\\deep\\er", "C:\\work", "C:\\");
        #[cfg(unix)]
        let (deep, there, top) = ("/work/gone/deep/er", "/work", "/");
        let asked = RefCell::new(Vec::new());
        let asked = &asked;
        let only = |good: &'static str| {
            move |f: &str| {
                asked.borrow_mut().push(f.to_owned());
                if f == good {
                    Ok(PathBuf::from(f))
                } else {
                    Err(Refusal::NotFound)
                }
            }
        };
        // The folder itself when it is there.
        assert_eq!(place(deep, &only(deep)), Some(PathBuf::from(deep)));
        assert_eq!(asked.borrow().len(), 1);
        // Else each folder above it in turn, and the first that is there.
        asked.borrow_mut().clear();
        assert_eq!(place(deep, &only(there)), Some(PathBuf::from(there)));
        assert_eq!(asked.borrow().len(), 4);
        assert_eq!(asked.borrow()[0], deep);
        assert_eq!(asked.borrow()[3], there);
        // Up to the top of the disk, and no further.
        asked.borrow_mut().clear();
        assert_eq!(place(deep, &only(top)), Some(PathBuf::from(top)));
        asked.borrow_mut().clear();
        assert_eq!(place(deep, &only("nowhere")), None);
        assert_eq!(asked.borrow().last().map(String::as_str), Some(top));
        // Any other refusal ends it at once: nothing above is tried.
        for refusal in [
            Refusal::NetworkPath,
            Refusal::DevicePath,
            Refusal::NotADirectory,
            Refusal::NotAbsolute,
            Refusal::ParentReference,
            Refusal::ControlCharacters,
            Refusal::PathTooLong,
            Refusal::EmptyPath,
        ] {
            let calls = RefCell::new(0);
            let refuse = |_: &str| {
                *calls.borrow_mut() += 1;
                Err(refusal)
            };
            assert_eq!(place(deep, &refuse), None, "{refusal:?}");
            assert_eq!(*calls.borrow(), 1, "{refusal:?}");
        }
        // A refusal above a folder that is gone gives no tab either.
        let mixed = |f: &str| {
            if f == deep {
                Err(Refusal::NotFound)
            } else {
                Err(Refusal::NotADirectory)
            }
        };
        assert_eq!(place(deep, &mixed), None);
        // A very deep one that is gone: the walk ends.
        let calls = RefCell::new(0);
        let never = |_: &str| {
            *calls.borrow_mut() += 1;
            Err(Refusal::NotFound)
        };
        let long = format!("{top}{}", vec!["a"; 60].join(std::path::MAIN_SEPARATOR_STR));
        assert_eq!(place(&long, &never), None);
        assert_eq!(*calls.borrow(), MAX_UP + 1);
        // With the real checks, in a folder of this test.
        let root = temp("place");
        let sub = root.join("was-here").join("deeper");
        let real = |f: &str| crate::folder::check_folder(f);
        assert_eq!(place(&sub.to_string_lossy(), &real), Some(root.clone()));
        std::fs::create_dir_all(&sub).unwrap();
        assert_eq!(place(&sub.to_string_lossy(), &real), Some(sub.clone()));
        // A file in the way is not a folder: no tab, as before.
        let file = root.join("a-file");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(place(&file.to_string_lossy(), &real), None);
        // The text checks come first, for the folder and all above it.
        #[cfg(windows)]
        for bad in [
            "\\\\server\\share\\gone",
            "\\\\?\\C:\\gone",
            "work\\gone",
            "C:\\a\\..\\b",
        ] {
            assert_eq!(place(bad, &real), None, "{bad}");
        }
        #[cfg(unix)]
        for bad in ["//server/share/gone", "/dev/gone", "work/gone", "/a/../b"] {
            assert_eq!(place(bad, &real), None, "{bad}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
