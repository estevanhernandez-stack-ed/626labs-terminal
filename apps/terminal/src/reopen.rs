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
//! What a tab's record holds, and who says it:
//!
//! - `folder` and `shell` are what Rust started the tab with. The page
//!   never gives them: it gives the numbers of its tabs, in the order of
//!   the strip, and Rust looks each one up in its own notes.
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
//! (`folder.rs`) and starts the shell. A folder that is gone gives no tab.
//!
//! The file is not written again until every record of the last run was
//! asked for, so a start that is cut off in the middle keeps the old list.
//!
//! What does not come back: the text of a tab, the program that ran in it,
//! the Markdown panel, and the tabs of a side window. The folder is the one
//! the tab started in, not the one its shell was in at the end. Nothing is
//! written into a shell here.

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
}

/// What the page gets of one kept tab: its role, and nothing of its folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    pub role: Option<String>,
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

#[derive(Default)]
struct Inner {
    /// What each tab of this run started with: its folder and its shell.
    /// Only a tab that the person opened is here.
    open: HashMap<u32, (String, Option<String>)>,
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
            i.open
                .insert(id, (folder.to_owned(), shell.map(str::to_owned)));
        });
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
                let Some((folder, shell)) = i.open.get(&row.id) else {
                    continue;
                };
                seen.push(row.id);
                let tab = Tab {
                    folder: folder.clone(),
                    shell: shell.clone().filter(|s| shell_ok(s)),
                    role: row.role.clone().filter(|r| role_ok(r)),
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
    static WRITING: Mutex<()> = Mutex::new(());
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(bytes) = kept.list(rows, front, open, mine) {
        if save(profile, &bytes).is_err() {
            kept.not_written();
        }
    }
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
        }
    }

    fn row(id: u32, role: Option<&str>) -> Row {
        Row {
            id,
            role: role.map(str::to_owned),
        }
    }

    /// Text with no white space, as the other pin tests read it.
    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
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
                    role: Some("host".to_owned())
                },
                Seen { role: None }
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
    fn the_page_asks_for_each_tab_by_its_place_and_reports_only_numbers_and_roles() {
        let js = packed(include_str!("../ui/main.js"));
        // The start: the kept tabs first. With them a plain start opens no
        // new tab, and a launch that names a folder or a file opens one more.
        assert!(js.contains(
            "varback=r[4]?null:comeBack(info.tabs,info.front);if(back&&!info.folder&&!info.doc){firstTabMade();return;}varfirst=r[4]?arrive(r[4]):newTab(info.folder||null);"
        ));
        assert!(js.contains(
            "functioncomeBack(list,front){if(!Array.isArray(list)||!list.length)returnnull;varmade=list.map(function(kept,i){returnnewTab(null,{reopen:i,role:kept?kept.role:null});});vartab=made[typeoffront===\"number\"&&made[front]?front:0];activate(tab);returntab;}"
        ));
        // A kept tab sends its place in the list and the size of its
        // screen: no folder, no shell, no text.
        assert!(js.contains(
            "varback=opts&&typeofopts.reopen===\"number\"?opts.reopen:null;if(back!==null&&opts.role)window.Stage.cast(tab,opts.role);varstarted=back!==null?invoke(\"tab_reopen\",{index:back,cols:term.cols,rows:term.rows}):invoke(\"pty_spawn\",{folder:folder,shell:shell,cols:term.cols,rows:term.rows,});started.then("
        ));
        assert_eq!(js.matches("tab_reopen").count(), 1);
        // A kept tab that cannot start is no tab, the window keeps one tab,
        // and the words are fixed: the error's text is not shown.
        assert!(js.contains(
            "if(tabs.length===1)newTab(null);endTab(tab);showNotice(\"Atabofthelastruncouldnotcomeback.\");return;}titleEl.textContent=\"error\";"
        ));
        // The report: numbers, roles and the front.
        assert!(js.contains(
            "functionkeepTabs(){varrows=[];tabs.forEach(function(t){if(t.id!==null&&!t.closed)rows.push({id:t.id,role:t.role||null});});if(!rows.length)return;invoke(\"tab_list\",{rows:rows,front:active&&active.id!==null?active.id:null});}"
        ));
        assert_eq!(js.matches("tab_list").count(), 1);
        // It goes out when a tab has its shell, comes to the front, goes,
        // moves here or gets a role.
        let call = ["keepTabs", "();"].concat();
        assert_eq!(js.matches(&call).count(), 6);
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
    fn rust_opens_a_kept_tab_from_its_own_record_and_writes_nothing_into_it() {
        let main = packed(include_str!("main.rs"));
        let at = |needle: &str| main.find(needle).unwrap_or_else(|| panic!("{needle}"));
        let body = &main[at("fntab_reopen(")..at("fntab_list(")];
        // Only the first window's page, and each record once.
        assert!(body.contains(
            "ifwindow.label()!=front::MAIN{returnErr(reopen::GONE.to_owned());}lettab=kept.claim(index).ok_or(reopen::GONE)?;letfolder=folder::check_folder(&tab.folder).map_err(|_|reopen::GONE.to_owned())?;"
        ));
        // The page gives a place in the list and the size of the screen.
        assert!(body
            .contains("index:usize,cols:Option<u16>,rows:Option<u16>,)->Result<Spawned,String>{"));
        // A shell of this machine's list, or the first one; no argument.
        assert!(body.contains(
            "letshell=tab.shell.filter(|id|pty::shell_infos().iter().any(|s|s.id==id));letspawned=sessions.spawn(app.clone(),Some(window.label()),Some(folder.to_string_lossy().into_owned()),shell.clone(),&[],cols.unwrap_or(80),rows.unwrap_or(24),).map_err(|_|reopen::GONE.to_owned())?;"
        ));
        // Nothing is written into the shell, and no error text of the
        // system goes to the page.
        for word in ["send_line", ".write(", "agent_link", "to_string())"] {
            assert!(!body.contains(word), "{word}");
        }
        // The note of a tab is made where its shell starts for a page.
        let note = "kept.opened(spawned.id,&spawned.folder,shell.as_deref());";
        assert_eq!(main.matches(note).count(), 2);
        assert_eq!(body.matches(note).count(), 1);
        let spawn = &main[at("fnpty_spawn(")..at("fnpty_write(")];
        assert_eq!(spawn.matches(note).count(), 1);
        // The report: from the first window only, never in a smoke run,
        // and the page's part is numbers and roles.
        let list = &main[at("fntab_list(")..at("fntab_forget(")];
        assert!(list.contains("rows:Vec<reopen::Row>,front:Option<u32>,){ifwindow.label()!=front::MAIN||reopen::off(){return;}"));
        assert!(list.contains(
            "reopen::keep(&profile,&kept,&rows,front,&|id|sessions.is_open(id),&|id|held.of(id,&first).is_some(),);"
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
        // The Lab's side of the program does not reach any of it.
        for other in [include_str!("agent_link.rs"), include_str!("connected.rs")] {
            assert!(!other.contains("reopen"));
        }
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
}
