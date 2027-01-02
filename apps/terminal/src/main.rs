#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent_link;
#[cfg(target_os = "macos")]
mod agent_start;
mod agent_tab;
mod approval;
mod attention;
mod broadcast;
mod browse;
#[cfg(test)]
mod capture_pin;
mod changes;
mod connected;
mod desk;
mod display;
mod dll;
mod doc;
mod edit;
mod faces;
mod file_drop;
mod folder;
mod folder_mark;
mod frame;
#[cfg(test)]
mod frame_page;
mod front;
mod gpu;
mod host;
mod letters;
#[cfg(test)]
mod link_page;
#[cfg(test)]
mod mac_package_tests;
mod mdv;
#[cfg(target_os = "macos")]
mod menu;
#[cfg(test)]
mod move_page;
mod needs;
#[cfg(any(target_os = "macos", test))]
mod opened;
mod paste;
mod paths;
mod pick;
mod pictures;
mod place;
mod progress;
mod pty;
#[cfg(test)]
mod quiet;
mod quote;
mod reopen;
mod resume;
mod shell_report;
#[cfg(test)]
mod size_page;
#[cfg(debug_assertions)]
mod smoke;
#[cfg(all(debug_assertions, target_os = "macos"))]
mod smoke_mac;
mod stage;
mod stage_frame;
mod stage_hook;
mod stage_inbox;
#[cfg(test)]
mod stage_page;
mod stage_rail;
#[cfg(test)]
mod stream_windows;
#[cfg(test)]
mod strip_page;
mod tab_meter;
mod tab_meter_inbox;
mod tab_move;
mod tab_state;
mod tab_state_inbox;
mod tabmenu;
mod title;
mod vendor;
mod web;
mod width;
mod windows;

use pty::{Sessions, ShellInfo, Spawned};
use serde::Serialize;
use tauri::{Emitter, Manager, RunEvent, State};

/// What a launch asked for: a checked folder, a Markdown file for the
/// panel, or a message. For the first window's page it also holds the tabs
/// of the last run: a role for each, and the one that was in front
/// (`reopen.rs`).
#[derive(Clone, Serialize, Default)]
struct Startup {
    folder: Option<String>,
    doc: Option<doc::Asked>,
    message: Option<String>,
    tabs: Vec<reopen::Seen>,
    front: Option<usize>,
}

/// The launch with the tabs of the last run. The page gets no folder of
/// them: it asks for each tab by its place in the list (`tab_reopen`).
fn with_kept_tabs(mut launch: Startup, kept: &reopen::Reopen) -> Startup {
    let (tabs, front) = kept.plan();
    launch.tabs = tabs;
    launch.front = front;
    launch
}

#[derive(Clone, Serialize)]
struct OpenTab {
    folder: String,
}

#[derive(Clone, Serialize)]
struct Notice {
    message: String,
}

/// Rust-side events that wait for the window to listen.
#[derive(Debug, PartialEq)]
enum Held {
    OpenTab(String),
    OpenDoc(doc::Asked),
    Notice(String),
}

/// The window-ready gate. The pipe link starts on the first ready signal (or
/// the backstop), and events sent before the window listens are held.
#[derive(Default)]
struct UiGate {
    started: std::sync::atomic::AtomicBool,
    inner: std::sync::Mutex<(bool, Vec<Held>)>,
}

impl UiGate {
    /// True only for the first caller: that caller starts the link.
    fn claim_start(&self) -> bool {
        !self.started.swap(true, std::sync::atomic::Ordering::SeqCst)
    }

    /// Gives the items of one request back with the window to send them
    /// to, or holds them until a page listens. `listens` names the window
    /// that the person used last out of those whose page listens. With
    /// none (before the first page, or when the windows that listened are
    /// closed and a new one still loads) the items wait for the next page,
    /// in order, so a request is never sent to nobody.
    ///
    /// `listens` runs inside the gate's lock, and `ui_ready` marks its
    /// window before it takes that lock, so an item is either sent to a
    /// page that listens or is in what that page's `ui_ready` drains.
    fn pass_or_hold(
        &self,
        items: Vec<Held>,
        listens: impl FnOnce() -> Option<String>,
    ) -> Option<(String, Vec<Held>)> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.0 {
            if let Some(to) = listens() {
                return Some((to, items));
            }
        }
        g.1.extend(items);
        None
    }

    /// Marks the window ready and drains what was held (empty when nothing
    /// came while no page listened).
    fn mark_ready(&self) -> Vec<Held> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.0 = true;
        std::mem::take(&mut g.1)
    }

    /// Takes the first held tab, with the file that goes beside it, out of
    /// what waits for the window: it is then the first tab. Nothing is held
    /// once the window is ready.
    #[cfg(any(target_os = "macos", test))]
    fn take_first_open(&self) -> Option<Startup> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let at = g.1.iter().position(|i| matches!(i, Held::OpenTab(_)))?;
        let Held::OpenTab(folder) = g.1.remove(at) else {
            return None;
        };
        let doc = match g.1.get(at) {
            Some(Held::OpenDoc(asked)) => Some(asked.clone()),
            _ => None,
        };
        if doc.is_some() {
            g.1.remove(at);
        }
        Some(Startup {
            folder: Some(folder),
            doc,
            ..Startup::default()
        })
    }
}

fn emit_held(app: &tauri::AppHandle, to: &str, item: Held) {
    match item {
        Held::OpenTab(folder) => {
            windows::emit_window(app, to, "open-tab", OpenTab { folder });
        }
        Held::OpenDoc(asked) => {
            windows::emit_window(app, to, "open-doc", asked);
        }
        Held::Notice(message) => {
            windows::emit_window(app, to, "terminal-notice", Notice { message });
        }
    }
}

/// The item for a folder the Agent asked to open: a tab when the folder
/// passes the `--dir` checks, else the refusal notice.
fn held_for_folder(raw: &str) -> Held {
    match folder::check_folder(raw) {
        Ok(p) => Held::OpenTab(p.to_string_lossy().into_owned()),
        Err(r) => Held::Notice(r.message().to_owned()),
    }
}

/// Sends the items of one request (a second start, an Explorer open, a
/// folder from the Agent) to the window that the person used last, all to
/// that one window, or holds them until a page listens.
fn deliver(app: &tauri::AppHandle, items: Vec<Held>) {
    let passed = app
        .state::<UiGate>()
        .pass_or_hold(items, || windows::front(app));
    if let Some((to, items)) = passed {
        for item in items {
            emit_held(app, &to, item);
        }
    }
}

fn start_link_once(app: &tauri::AppHandle) {
    if connected::here() && app.state::<UiGate>().claim_start() {
        let state = app.state::<agent_link::LinkState>().inner().clone();
        agent_link::start(app.clone(), state);
    }
}

/// A window calls this once, after every `listen` is registered. From
/// then on it can get what belongs to no tab (`windows.rs`).
#[tauri::command]
fn ui_ready(app: tauri::AppHandle, window: tauri::WebviewWindow) {
    app.state::<windows::Windows>().ready(window.label());
    let held = app.state::<UiGate>().mark_ready();
    if !held.is_empty() {
        // What waited for a page: to the window used last, which can be
        // this one, and all of it to one window.
        let to = windows::front(&app).unwrap_or_else(|| window.label().to_owned());
        for item in held {
            emit_held(&app, &to, item);
        }
    }
    start_link_once(&app);
}

/// Reads `--dir` and `--md`. `cwd` is the folder the launch came from: a
/// `--md` path with no drive is read from there. A refused folder says so
/// and opens nothing else.
fn startup_from(args: &[String], cwd: Option<&str>) -> Startup {
    let folder = match folder::resolve(&folder::parse_args(args)) {
        Ok(p) => p.map(|p| p.to_string_lossy().into_owned()),
        Err(r) => {
            return Startup {
                message: Some(r.message().to_owned()),
                ..Startup::default()
            }
        }
    };
    match doc::asked(&doc::parse_args(args), cwd) {
        Ok(doc) => Startup {
            folder,
            doc,
            ..Startup::default()
        },
        Err(r) => Startup {
            folder,
            message: Some(r.message().to_owned()),
            ..Startup::default()
        },
    }
}

/// What a launch leads to, in order: the tab, the file, the message.
fn held_from(s: Startup) -> Vec<Held> {
    let mut items = Vec::new();
    if let Some(folder) = s.folder {
        items.push(Held::OpenTab(folder));
    }
    if let Some(mut asked) = s.doc {
        asked.new_tab = asked.tab.is_none() && matches!(items.first(), Some(Held::OpenTab(_)));
        items.push(Held::OpenDoc(asked));
    }
    if let Some(message) = s.message {
        items.push(Held::Notice(message));
    }
    items
}

/// What the addresses of one open event lead to (`opened.rs`). A folder is
/// a launch with `--dir`, and a Markdown file is a launch with `--dir` and
/// `--md`, so both get the same checks and the same words.
#[cfg(any(target_os = "macos", all(test, unix)))]
fn held_for_opens<S: AsRef<str>>(addresses: &[S]) -> Vec<Held> {
    let launch = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        held_from(startup_from(&args, None))
    };
    opened::plan(addresses)
        .into_iter()
        .flat_map(|open| match open {
            opened::Open::Folder(folder) => launch(&["--dir", &folder]),
            opened::Open::Markdown { folder, file } => launch(&["--dir", &folder, "--md", &file]),
            opened::Open::Refused(why) => vec![Held::Notice(why.to_owned())],
            opened::Open::Dropped(count) => vec![Held::Notice(opened::dropped_message(count))],
        })
        .collect()
}

/// macOS asked the app to open these addresses. The window comes forward,
/// but not in a default smoke run, and each item is delivered or held.
#[cfg(target_os = "macos")]
fn open_addresses<S: AsRef<str>>(app: &tauri::AppHandle, addresses: &[S]) {
    if addresses.is_empty() {
        return;
    }
    front::bring(app, None, false);
    deliver(app, held_for_opens(addresses));
}

/// What a window starts with. The launch belongs to the first window, once:
/// a side window, and a first window that was opened again, start with one
/// plain tab.
#[cfg(not(target_os = "macos"))]
#[tauri::command]
fn startup_info(
    window: tauri::WebviewWindow,
    held: State<'_, windows::Windows>,
    startup: State<'_, Startup>,
    kept: State<'_, reopen::Reopen>,
) -> Startup {
    if !held.takes_launch(window.label()) {
        return Startup::default();
    }
    with_kept_tabs(startup.inner().clone(), &kept)
}

/// On macOS an app that was started by an open has no `--dir`: the event
/// came before the window, and its first folder is the first tab's.
#[cfg(target_os = "macos")]
#[tauri::command]
fn startup_info(
    window: tauri::WebviewWindow,
    held: State<'_, windows::Windows>,
    startup: State<'_, Startup>,
    gate: State<'_, UiGate>,
    kept: State<'_, reopen::Reopen>,
) -> Startup {
    if !held.takes_launch(window.label()) {
        return Startup::default();
    }
    let launch = with_kept_tabs(startup.inner().clone(), &kept);
    if launch.folder.is_some() || launch.doc.is_some() || launch.message.is_some() {
        return launch;
    }
    gate.take_first_open()
        .map(|first| with_kept_tabs(first, &kept))
        .unwrap_or(launch)
}

/// Opens a Markdown file for the panel. `base` is the tab's folder, for a
/// path with no drive (a path printed in the tab). See `doc.rs` for the
/// checks. The error is plain text and never holds the path.
#[tauri::command(async)]
fn doc_open(
    mode: State<'_, broadcast::Broadcast>,
    path: String,
    base: Option<String>,
) -> Result<doc::View, String> {
    doc::open(base.as_deref(), &path, None)
        .map(|l| shown_doc(&mode, l))
        .map_err(|r| r.message().to_owned())
}

/// A file as the panel shows it: with broadcast mode on, its text is masked
/// before it is rendered, and so are its name and the path in the tooltip.
fn shown_doc(mode: &broadcast::Broadcast, loaded: doc::Loaded) -> doc::View {
    let mut view = doc::view(mode.doc(loaded));
    view.name = mode.display(&view.name);
    view.path_shown = mode.display(&view.path_shown);
    view
}

/// Opens the file that a link in the open file `from` names. It must stay
/// under the tab's folder, or under the file's own folder when the file is
/// not in the tab's folder.
#[tauri::command(async)]
fn doc_link(
    mode: State<'_, broadcast::Broadcast>,
    from: String,
    target: String,
    folder: Option<String>,
) -> Result<doc::View, String> {
    doc::open_link(&from, &target, folder.as_deref())
        .map(|l| shown_doc(&mode, l))
        .map_err(|r| r.message().to_owned())
}

/// The paths to Markdown files in one line of a tab's output, for the
/// window to mark. Text only: see `paths.rs`. A Ctrl+click on one comes
/// back as `doc_open`.
#[tauri::command]
fn doc_paths(line: String) -> Vec<paths::Found> {
    paths::find(&line)
}

/// The text of a Markdown file, as it is on disk, for "Copy all" as source.
/// The path is the one the panel shows; it gets every check again, like a
/// path that is opened. Read only: the text goes to the window and nowhere
/// else.
#[tauri::command(async)]
fn doc_source(path: String) -> Result<String, String> {
    doc::open(None, &path, None)
        .map(|loaded| loaded.text)
        .map_err(|r| r.message().to_owned())
}

/// The Markdown files under a tab's folder, for the panel's file list.
/// Names only: see `browse.rs`. A file in the list comes back as `doc_open`.
#[tauri::command(async)]
fn doc_list(folder: String) -> Result<browse::Listing, String> {
    browse::list(&folder).map_err(|r| r.message().to_owned())
}

/// A web address from a link in the panel, checked, with its host, for the
/// panel's confirm. It has no effect: see `web.rs`.
#[tauri::command]
fn doc_web(address: String) -> Result<web::Web, String> {
    web::check(&address).ok_or_else(|| web::REFUSED.to_owned())
}

/// "Open" in the confirm: the address goes to the default browser.
#[tauri::command]
fn doc_web_open(address: String) -> Result<(), String> {
    web::open(&address).map_err(str::to_owned)
}

/// What the file dialog gave, opened like any other path: nothing when the
/// person cancelled, else the file or the refusal.
fn picked(path: Option<std::path::PathBuf>) -> Result<Option<doc::View>, String> {
    let Some(path) = path else {
        return Ok(None);
    };
    doc::open(None, &path.to_string_lossy(), None)
        .map(doc::view)
        .map(Some)
        .map_err(|r| r.message().to_owned())
}

/// Shows the system's file dialog, in the tab's folder, and opens the file
/// the person picks. The dialog belongs to this window.
#[tauri::command(async)]
fn doc_pick(
    mode: State<'_, broadcast::Broadcast>,
    window: tauri::WebviewWindow,
    folder: Option<String>,
) -> Result<Option<doc::View>, String> {
    let start = folder.as_deref().and_then(|f| folder::check_folder(f).ok());
    #[cfg(windows)]
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    // The macOS open panel is a sheet of the window itself.
    #[cfg(not(windows))]
    let owner = window;
    let view = picked(pick::ask(owner, start.as_deref()))?;
    if !mode.is_on() {
        return Ok(view);
    }
    // Read again, masked: the text is masked before it is rendered.
    match view {
        None => Ok(None),
        Some(v) => doc::open(None, &v.path, None)
            .map(|l| Some(shown_doc(&mode, l)))
            .map_err(|r| r.message().to_owned()),
    }
}

/// The files of a tab's folder that differ, for the panel's Changes view:
/// those that are not committed, or with the scope `branch` those of the
/// whole branch. Rust runs git with fixed arguments and reads the result:
/// see `changes.rs`. Read only. With broadcast mode on, the names show
/// masked. For an agent tab, `agent` is its name and the folder that is read
/// is its worktree (`agent_tab::seat`).
#[tauri::command(async)]
fn changes_list(
    mode: State<'_, broadcast::Broadcast>,
    folder: Option<String>,
    agent: Option<String>,
    scope: changes::Scope,
) -> Result<changes::Listing, String> {
    let folder = agent_tab::seat(folder, agent.as_deref()).map_err(|r| r.message().to_owned())?;
    changes::list(folder.as_deref(), scope)
        .map(|list| mode.changes(list))
        .map_err(|r| r.message().to_owned())
}

/// One file's changes as lines, against the last commit, or against `base`,
/// the commit's id that `changes_list` gave for the branch scope. `path` is
/// a path inside the repository, as `changes_list` gave it. Both texts are
/// checked again. With broadcast mode on, every line is masked, as the text of a
/// Markdown file is.
#[tauri::command(async)]
fn changes_file(
    mode: State<'_, broadcast::Broadcast>,
    folder: Option<String>,
    agent: Option<String>,
    path: String,
    orig: Option<String>,
    fresh: bool,
    base: Option<String>,
) -> Result<changes::Diff, String> {
    let folder = agent_tab::seat(folder, agent.as_deref()).map_err(|r| r.message().to_owned())?;
    changes::file(
        folder.as_deref(),
        &path,
        orig.as_deref(),
        fresh,
        base.as_deref(),
    )
    .map(|diff| mode.diff(diff))
    .map_err(|r| r.message().to_owned())
}

/// Where a new agent tab opens, for the tab in `folder`: the top of its
/// repository (`agent_tab.rs`). The name is checked first. Nothing opens
/// here: the page then asks for a tab in that folder, as for any tab.
#[tauri::command(async)]
fn agent_place(folder: Option<String>, name: String) -> Result<String, String> {
    agent_tab::place(folder.as_deref(), &name)
        .map(|top| top.to_string_lossy().into_owned())
        .map_err(|r| r.message().to_owned())
}

/// Puts the one line of an agent tab into the prompt of its shell:
/// `claude --worktree <name>`, fixed text and a checked name
/// (`agent_tab.rs`). Nothing here presses Enter: the person sends the line,
/// or not. It counts as typing, so it is refused while a request in that
/// tab waits.
#[tauri::command]
fn agent_line(
    sessions: State<'_, Sessions>,
    approvals: State<'_, approval::Approvals>,
    id: u32,
    name: String,
) -> Result<(), String> {
    let line = agent_tab::line(&name).ok_or(agent_tab::Refusal::Name.message())?;
    let free = approvals
        .0
        .lock()
        .map_err(|_| "approvals are unavailable")?
        .may_type(id);
    if !free {
        return Err(approval::TYPING_HELD.to_owned());
    }
    sessions
        .write(id, line.as_bytes())
        .map_err(|_| "That tab has no shell.".to_owned())
}

/// When the open file last changed and its length, or nothing when it is
/// gone. The window asks once a second, to load the file again.
#[tauri::command]
fn doc_stamp(path: String) -> Option<doc::Stamp> {
    doc::stamp(&path)
}

/// The smoke scenario that the window is to run on itself, or null. A debug
/// build names one when the launch asked for a smoke run (`smoke.rs`). A
/// release build has nothing behind this and answers null. The command is in
/// both, so the page asks the same way.
#[tauri::command]
fn smoke_scenario() -> Option<&'static str> {
    #[cfg(debug_assertions)]
    {
        smoke::scenario()
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

#[tauri::command]
fn agent_link_status(link: State<'_, agent_link::LinkState>) -> bool {
    link.up.load(std::sync::atomic::Ordering::SeqCst)
}

#[tauri::command]
fn pty_shells() -> Vec<ShellInfo> {
    pty::shell_infos()
}

/// The name a tab shows for the title that the program in it set. The
/// window passes the raw title; the rule is in `title.rs`.
#[tauri::command]
fn tab_title(
    resumes: State<'_, resume::Resumes>,
    mode: State<'_, broadcast::Broadcast>,
    raw: String,
    folder: String,
    tab: Option<u32>,
) -> title::TabTitle {
    let t = title::tab_title(&raw, &folder);
    // A Claude session that the Terminal started keeps its name, so the
    // list of closed tabs can show it.
    if let (true, Some(tab)) = (t.named, tab) {
        resumes.with(|s| {
            let changed = s.on_named(tab, &t.text);
            ((), changed)
        });
    }
    // The name is kept as it is; only what shows is masked.
    mode.title(t)
}

/// The name that the person gave a tab, as the tab keeps it and as it
/// shows (`title::given`): one line of plain text, cut to length. A name
/// with nothing in it takes the name off. The name is kept as it is; only
/// what shows is masked.
#[tauri::command]
fn tab_name(mode: State<'_, broadcast::Broadcast>, raw: String) -> title::Named {
    let name = title::given(&raw);
    let shown = name.as_deref().map(|n| mode.display(n));
    title::Named { name, shown }
}

/// Text that only the page shows (a tab's folder and its tooltip), masked
/// while broadcast mode is on.
#[tauri::command]
fn mask_for_display(mode: State<'_, broadcast::Broadcast>, texts: Vec<String>) -> Vec<String> {
    texts.iter().take(64).map(|t| mode.display(t)).collect()
}

/// An approved command was written to `tab`. If it starts a Claude Code
/// session with a session id, the Terminal keeps it for Resume.
pub(crate) fn note_started(app: &tauri::AppHandle, tab: u32, folder: &str, command: &str) {
    app.state::<resume::Resumes>().with(|s| {
        let kept = s.on_started(tab, folder, command, approval::now_ms());
        ((), kept)
    });
}

/// The Claude sessions with no open tab, newest first.
#[tauri::command]
fn resumable(
    sessions: State<'_, Sessions>,
    resumes: State<'_, resume::Resumes>,
    mode: State<'_, broadcast::Broadcast>,
) -> Vec<resume::View> {
    let list = resumes
        .with(|s| (s.closed(&|t| sessions.is_open(t)), false))
        .unwrap_or_default();
    mode.closed(list)
}

#[cfg(windows)]
const NO_SHELL: &str = "PowerShell was not found.";
#[cfg(unix)]
const NO_SHELL: &str = "No shell was found.";

/// Resume: a new tab in the record's folder, and `claude --resume <id>`
/// written into it. The window sends only the id; every other part comes
/// from the record and is checked again here. See `resume.rs`.
#[tauri::command]
fn tab_resume(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    sessions: State<'_, Sessions>,
    resumes: State<'_, resume::Resumes>,
    id: String,
) -> Result<pty::Spawned, String> {
    let record = resumes
        .with(|s| (s.claim(&id, &|t| sessions.is_open(t)), false))
        .flatten()
        .ok_or(resume::GONE)?;
    let started = (|| {
        let (command, folder) = resume::prepare(&record)?;
        // PowerShell, as for an approved command; zsh, else bash, on Unix.
        let shell = pty::approval_shell_here().ok_or(NO_SHELL.to_owned())?;
        let spawned = sessions.spawn(
            app.clone(),
            Some(window.label()),
            Some(folder.to_string_lossy().into_owned()),
            Some(shell.to_owned()),
            &pty::approval_args(shell),
            80,
            24,
        )?;
        if agent_link::send_line(&sessions, spawned.id, &command).is_err() {
            sessions.kill(spawned.id);
            return Err("The resume command could not be sent to its tab.".to_owned());
        }
        Ok(spawned)
    })();
    resumes.with(|s| {
        match &started {
            Ok(spawned) => s.on_resumed(&record.id, spawned.id),
            Err(_) => s.release(&record.id),
        }
        ((), false)
    });
    started
}

/// Drops a closed session from the list.
#[tauri::command]
fn tab_forget(
    sessions: State<'_, Sessions>,
    resumes: State<'_, resume::Resumes>,
    id: String,
) -> bool {
    resumes
        .with(|s| {
            let gone = s.forget(&id, &|t| sessions.is_open(t));
            (gone, gone)
        })
        .unwrap_or(false)
}

/// Brings back one tab of the last run. The page gives the tab's place in
/// the list, and Rust has the rest: the record is given out once, its folder
/// is checked as for `--dir`, and a shell that this machine has no more is
/// the first one. Only the first window's page gets a tab. One line can be
/// written into the shell, and no other: Resume's fixed text with the id of
/// the session that reported to the Stage from this tab. See `reopen.rs`.
#[tauri::command]
fn tab_reopen(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    sessions: State<'_, Sessions>,
    kept: State<'_, reopen::Reopen>,
    index: usize,
    cols: Option<u16>,
    rows: Option<u16>,
) -> Result<Spawned, String> {
    if window.label() != front::MAIN {
        return Err(reopen::GONE.to_owned());
    }
    let tab = kept.claim(index).ok_or(reopen::GONE)?;
    let folder = reopen::place(&tab.folder, &|f| folder::check_folder(f)).ok_or(reopen::GONE)?;
    let shells = pty::shell_infos();
    let shell = tab.shell.filter(|id| shells.iter().any(|s| s.id == id));
    let spawned = sessions
        .spawn(
            app.clone(),
            Some(window.label()),
            Some(folder.to_string_lossy().into_owned()),
            shell.clone(),
            &[],
            cols.unwrap_or(80),
            rows.unwrap_or(24),
        )
        .map_err(|_| reopen::GONE.to_owned())?;
    kept.opened(spawned.id, &spawned.folder, shell.as_deref());
    // A tab with a role whose Claude session reported to the Stage: the
    // session comes back with it. The shell is the one the tab starts with.
    let starts = shell.as_deref().or(shells.first().map(|s| s.id));
    let session = tab.session.as_deref();
    if let Some(line) = reopen::line(tab.role.as_deref(), session, starts) {
        // The tab keeps the id for the next start only when the line went.
        if agent_link::send_line(&sessions, spawned.id, &line).is_ok() {
            kept.reported(spawned.id, session.unwrap_or_default());
        }
    }
    Ok(spawned)
}

/// Writes the list of the first window's tabs when it changed: for the
/// strip that the page reports, or with none for the strip of its last
/// report (`reopen.rs`).
fn keep_tabs(app: &tauri::AppHandle, report: Option<(&[reopen::Row], Option<u32>)>) {
    let Some(profile) = reopen::profile() else {
        return;
    };
    let sessions = app.state::<Sessions>();
    let held = app.state::<windows::Windows>();
    let kept = app.state::<reopen::Reopen>();
    let first = [front::MAIN.to_owned()];
    let open = |id: u32| sessions.is_open(id);
    let mine = |id: u32| held.of(id, &first).is_some();
    match report {
        Some((rows, front)) => reopen::keep(&profile, &kept, rows, front, &open, &mine),
        None => reopen::keep_again(&profile, &kept, &open, &mine),
    }
}

/// The Claude sessions that reported to the Stage, from drops whose token
/// was their tab's (`stage_inbox.rs`). Each id is noted for its tab, and a
/// new one writes the list again. Never in a smoke run.
pub(crate) fn note_sessions(app: &tauri::AppHandle, sessions: &[(u32, String)]) {
    if sessions.is_empty() || reopen::off() {
        return;
    }
    let kept = app.state::<reopen::Reopen>();
    let mut news = false;
    for (tab, session) in sessions {
        news |= kept.reported(*tab, session);
    }
    if news {
        keep_tabs(app, None);
    }
}

/// The folder that a tab's shell says it is in (`folder_mark.rs`), read by
/// Rust from the tab's output. It is noted for its tab, and a new one writes
/// the list again. Never in a smoke run.
pub(crate) fn note_folder(app: &tauri::AppHandle, tab: u32, folder: &str) {
    if reopen::off() {
        return;
    }
    if app.state::<reopen::Reopen>().moved(tab, folder) {
        keep_tabs(app, None);
    }
}

/// The strip of the first window, kept for the next start. The page gives
/// the numbers of its tabs, in order, with their roles; the folder and the
/// shell of each tab come from Rust's own note of it. The file is written
/// only when the list changed. See `reopen.rs`.
#[tauri::command]
fn tab_list(window: tauri::WebviewWindow, rows: Vec<reopen::Row>, front: Option<u32>) {
    if window.label() != front::MAIN || reopen::off() {
        return;
    }
    keep_tabs(window.app_handle(), Some((&rows, front)));
}

/// Files dropped on this window: their paths are typed into a tab of this
/// window, as a paste. Rust holds the paths (`file_drop.rs`); the page
/// gives the number of its tab in front and the terminal's paste mode. The
/// write is `pty_write`, so it counts as typing and is dropped while a
/// request in that tab waits.
#[tauri::command]
fn drop_type(
    window: tauri::WebviewWindow,
    sessions: State<'_, Sessions>,
    approvals: State<'_, approval::Approvals>,
    held: State<'_, windows::Windows>,
    drops: State<'_, file_drop::Drops>,
    id: u32,
    bracketed: bool,
) -> Result<(), String> {
    let refuse = |r: file_drop::Refused| r.message().to_owned();
    let paths = drops
        .take(window.label(), std::time::Instant::now())
        .ok_or_else(|| refuse(file_drop::Refused::Gone))?;
    if !held.held(window.label(), &[id]) {
        return Err(refuse(file_drop::Refused::Gone));
    }
    let text = file_drop::text(&paths, bracketed).map_err(refuse)?;
    pty_write(sessions, approvals, id, text).map_err(|_| refuse(file_drop::Refused::Shell))
}

/// The progress in a report that the program in a tab wrote (OSC 9;4). The
/// window passes the raw text; the rule is in `progress.rs`.
#[tauri::command]
fn tab_progress(raw: String) -> Option<progress::Progress> {
    progress::read(&raw)
}

/// A tab's mark after one signal: it asks for the person, it is done, or
/// no mark. The window keeps the mark for each tab; the rule is in
/// `attention.rs`.
#[tauri::command]
fn tab_attention(
    window: tauri::WebviewWindow,
    mark: Option<attention::Mark>,
    signal: attention::Signal,
    now: u64,
    seen: bool,
    worked_at: Option<u64>,
) -> Option<attention::Mark> {
    let next = attention::next(mark, signal, now, seen, worked_at);
    // A new mark while the person is in another program: the taskbar
    // button flashes once (on macOS the Dock icon bounces once). No sound, and never for a mark that is already up.
    if mark.is_none() && next.is_some() && !window.is_focused().unwrap_or(true) {
        let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }
    next
}

/// Tells each open window how many tabs need the person in the others.
fn tell_needs(app: &tauri::AppHandle, open: &[String]) {
    let needs = app.state::<needs::Needs>();
    for label in open {
        let n = needs.elsewhere(label, open);
        let _ = windows::emit_window(app, label, needs::ELSEWHERE, n);
    }
}

/// The tabs of this window that need the person (`needs.rs`), as the page
/// counts them. Only numbers of the window's own tabs are kept. Answers
/// with the count of such tabs in the other windows, and tells the other
/// windows when this window's tabs changed.
#[tauri::command]
fn tab_needs(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    needs: State<'_, needs::Needs>,
    asks: Vec<u32>,
    done: Vec<u32>,
) -> usize {
    let label = window.label();
    if !windows::is_ours(label) {
        return 0;
    }
    let open = windows::open(&app);
    let held = app.state::<windows::Windows>();
    let owns = |tab: u32| held.of(tab, &open).as_deref() == Some(label);
    if needs.report(label, &asks, &done, owns) {
        tell_needs(&app, &open);
    }
    needs.elsewhere(label, &open)
}

/// Tells each open window that some window's tabs changed (`desk.rs`), so
/// that an open desk reads the list again. The event holds nothing.
fn tell_desk(app: &tauri::AppHandle) {
    for label in windows::open(app) {
        let _ = windows::emit_window(app, &label, desk::CHANGED, ());
    }
}

/// The tabs of this window as cards, for the desk of every window
/// (`desk.rs`). A card that does not fit is dropped, and so is a card for
/// a tab of another window. A card holds no text of a session.
#[tauri::command]
fn desk_report(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    desk: State<'_, desk::Desk>,
    cards: Vec<desk::Card>,
) {
    let label = window.label();
    if !windows::is_ours(label) {
        return;
    }
    let open = windows::open(&app);
    let held = app.state::<windows::Windows>();
    let owns = |tab: u32| held.of(tab, &open).as_deref() == Some(label);
    if desk.report(label, cards, owns) {
        tell_desk(&app);
    }
}

/// The cards of every open window, this window's first and the others as
/// the person used them last (`desk.rs`). With broadcast mode on there is
/// no desk: the answer is a sentence, and no card.
#[tauri::command]
fn desk_list(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    desk: State<'_, desk::Desk>,
    mode: State<'_, broadcast::Broadcast>,
) -> Result<Vec<desk::Row>, String> {
    if mode.is_on() {
        return Err(desk::ON_AIR.to_owned());
    }
    let open = windows::open(&app);
    let order = app.state::<windows::Windows>().order(&open);
    Ok(desk.list(window.label(), &order))
}

/// A click on a card of another window: that window comes forward
/// (`front::bring`) and goes to the tab. Only for a tab that has a card in
/// the window that holds it now, and never with broadcast mode on. False
/// when nothing was done.
#[tauri::command]
fn desk_go(
    app: tauri::AppHandle,
    desk: State<'_, desk::Desk>,
    mode: State<'_, broadcast::Broadcast>,
    tab: u32,
) -> bool {
    if mode.is_on() {
        return false;
    }
    let Some(to) = windows::of(&app, tab) else {
        return false;
    };
    if !desk.has(&to, tab) {
        return false;
    }
    front::bring(&app, Some(tab), false);
    windows::emit_window(&app, &to, desk::GO, tab)
}

/// The person's key found no tab in this window: the window that the
/// person used before this one, with a tab that needs them, comes forward
/// (`front::bring`, so on air it only asks for attention) and goes to that
/// tab. False with no such window.
#[tauri::command]
fn needs_next(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    needs: State<'_, needs::Needs>,
) -> bool {
    let open = windows::open(&app);
    let order = app.state::<windows::Windows>().order(&open);
    let Some((to, tab)) = needs.next(window.label(), &order) else {
        return false;
    };
    // The tab moved to another window since the report: the next report
    // puts it right.
    if windows::of(&app, tab).as_deref() != Some(to.as_str()) {
        return false;
    }
    front::bring(&app, Some(tab), false);
    windows::emit_window(&app, &to, needs::GO, ())
}

/// The last tab closed. A tab with unsaved text asks before it closes, so
/// nothing is unsaved here.
#[tauri::command]
fn close_window(window: tauri::WebviewWindow, closing: State<'_, edit::Closings>) {
    closing.of(window.label()).decided(true);
    let _ = window.close();
}

/// One more window, for the person's key or menu item (`front.rs`). Not on
/// the main thread: making a window there hangs on Windows.
#[tauri::command(async)]
fn window_new(app: tauri::AppHandle) -> Result<(), String> {
    front::open_more(&app).map(|_| ())
}

/// The window says that a tab's editor has unsaved text, or that none has.
/// The window's close button asks first while one has (see `edit::on_close`).
#[tauri::command]
fn doc_unsaved(window: tauri::WebviewWindow, closing: State<'_, edit::Closings>, unsaved: bool) {
    closing.of(window.label()).set_unsaved(unsaved);
}

/// The window shows the ask about unsaved text.
#[tauri::command]
fn close_seen(window: tauri::WebviewWindow, closing: State<'_, edit::Closings>) {
    closing.of(window.label()).seen();
}

/// The person answered the ask about unsaved text: close, or stay.
#[tauri::command]
fn close_decided(window: tauri::WebviewWindow, closing: State<'_, edit::Closings>, close: bool) {
    closing.of(window.label()).decided(close);
    if close {
        let _ = window.close();
    }
}

/// The text of a file for the editor's text box, through every check that
/// opening runs, with the hash of the bytes on disk.
#[tauri::command(async)]
fn doc_edit_start(
    mode: State<'_, broadcast::Broadcast>,
    path: String,
) -> Result<edit::Draft, String> {
    // The editor shows the file's own text, and a save of masked text would
    // write the dots into the file.
    if mode.is_on() {
        return Err("Editing is off while broadcast mode is on.".to_owned());
    }
    edit::start(&path).map_err(|r| r.message().to_owned())
}

/// A save from the editor. The one command that writes a file the person
/// owns: only a file that passes every check of opening, and only when its
/// bytes on disk still have the hash that the edit started from. When they
/// do not, nothing is written and the answer holds the text on disk.
#[tauri::command(async)]
fn doc_edit_save(path: String, text: String, base: String) -> Result<edit::Answer, String> {
    edit::save(&path, &text, &base).map_err(|r| r.message().to_owned())
}

/// The person's text and the text on disk as one, between marker lines.
/// Text in, text out: no file is read or written.
#[tauri::command(async)]
fn doc_edit_both(mine: String, theirs: String) -> Result<String, String> {
    edit::both(&mine, &theirs).map_err(|r| r.message().to_owned())
}

#[tauri::command]
fn pty_spawn(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    sessions: State<'_, Sessions>,
    folder: Option<String>,
    shell: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
) -> Result<Spawned, String> {
    // The tab is in the window whose page asked.
    let spawned = sessions.spawn(
        app.clone(),
        Some(window.label()),
        folder,
        shell.clone(),
        &[],
        cols.unwrap_or(80),
        rows.unwrap_or(24),
    )?;
    // What it started with, for the next start (`reopen.rs`).
    let kept = app.state::<reopen::Reopen>();
    kept.opened(spawned.id, &spawned.folder, shell.as_deref());
    Ok(spawned)
}

#[tauri::command]
fn pty_write(
    sessions: State<'_, Sessions>,
    approvals: State<'_, approval::Approvals>,
    id: u32,
    data: String,
) -> Result<(), String> {
    // Marked before the write, so a result that could hold this input is
    // never sent. What xterm.js answers by itself is not typing. While a
    // request in this tab waits, typing is dropped: nothing may stand in
    // front of the line that the bar shows.
    if !shell_report::is_auto_reply(&data) {
        let free = approvals
            .0
            .lock()
            .map_err(|_| "approvals are unavailable")?
            .may_type(id);
        if !free {
            return Ok(());
        }
    }
    sessions.write(id, data.as_bytes())
}

/// "Quote to tab" in the Markdown panel. The window sends the pieces, and
/// Rust makes every byte that goes to the shell (see `quote.rs`): no
/// control character from a file, and no line end outside a paste that the
/// program asked for. Nothing here presses Enter. It counts as typing, so
/// no result that could hold the text is sent to the Lab, and it is refused
/// while a request in that tab waits.
#[tauri::command(async)]
fn doc_quote(
    sessions: State<'_, Sessions>,
    approvals: State<'_, approval::Approvals>,
    id: u32,
    folder: Option<String>,
    bracketed: bool,
    quotes: Vec<quote::Quote>,
) -> Result<quote::Form, String> {
    let made =
        quote::build(folder.as_deref(), &quotes, bracketed).map_err(|r| r.message().to_owned())?;
    let free = approvals
        .0
        .lock()
        .map_err(|_| "approvals are unavailable")?
        .may_type(id);
    if !free {
        return Err(approval::TYPING_HELD.to_owned());
    }
    sessions
        .write(id, made.text.as_bytes())
        .map_err(|_| "That tab has no shell.".to_owned())?;
    Ok(made.form)
}

/// Ctrl+V in a tab. The window sends the key here, with the terminal's
/// paste mode, and Rust picks what goes to the shell: the clipboard's text
/// where the Terminal pastes it, the image key for a screenshot on the
/// clipboard, Ctrl+V for all else (see `paste.rs`). It goes through
/// `pty_write`, so it counts as typing and is dropped while a request in
/// that tab waits.
#[tauri::command]
fn pty_paste_key(
    sessions: State<'_, Sessions>,
    approvals: State<'_, approval::Approvals>,
    id: u32,
    bracketed: bool,
) -> Result<(), String> {
    pty_write(
        sessions,
        approvals,
        id,
        paste::sent(paste::held(), bracketed, paste::text),
    )
}

/// Paste in a tab on macOS. The window holds the text of the paste event;
/// this says what to do with it (see `paste.rs`). An image alone sends the
/// shell Ctrl+V, which counts as typing.
#[cfg(target_os = "macos")]
#[tauri::command]
fn pty_paste(
    sessions: State<'_, Sessions>,
    approvals: State<'_, approval::Approvals>,
    id: u32,
) -> Result<&'static str, String> {
    let choice = paste::mac_choice(&paste::mac_types());
    if choice == paste::MacPaste::Image {
        pty_write(sessions, approvals, id, paste::CTRL_V.to_owned())?;
    }
    Ok(choice.word())
}

/// The platform whose keys the window uses (`ui/keys.js`). Every Unix that
/// is not macOS takes the macOS keys.
#[tauri::command]
fn platform() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else {
        "macos"
    }
}

#[tauri::command]
fn pty_resize(sessions: State<'_, Sessions>, id: u32, cols: u16, rows: u16) -> Result<(), String> {
    sessions.resize(id, cols, rows)
}

#[tauri::command]
fn pty_kill(
    app: tauri::AppHandle,
    sessions: State<'_, Sessions>,
    approvals: State<'_, approval::Approvals>,
    id: u32,
) {
    end_tab(&app, &sessions, &approvals, id);
}

/// A tab closed, or its window did: its shell ends, it is in no window,
/// and a proposal that waited on it can no longer run.
fn end_tab(app: &tauri::AppHandle, sessions: &Sessions, approvals: &approval::Approvals, id: u32) {
    sessions.kill(id);
    app.state::<windows::Windows>().forget(id);
    let changed = approvals
        .0
        .lock()
        .map(|mut m| m.on_tab_closed(id))
        .unwrap_or_default();
    agent_link::emit_states(app, &changed);
}

/// The person's answer to an approval bar. The decision logic is in
/// `approval.rs`; this only sends the Decision it returns.
#[tauri::command]
fn approval_decide(
    app: tauri::AppHandle,
    approvals: State<'_, approval::Approvals>,
    link: State<'_, agent_link::LinkState>,
    id: String,
    choice: String,
) -> Result<(), String> {
    let result = approval_decide_inner(&approvals, &link, &id, &choice);
    agent_link::emit_states(&app, std::slice::from_ref(&id));
    result
}

/// The window saw the command in a recipe's tab end. `approval.rs` decides
/// whether a result goes out and cleans it; a refusal is silent.
#[tauri::command(async)]
fn run_finished(
    approvals: State<'_, approval::Approvals>,
    link: State<'_, agent_link::LinkState>,
    tab: u32,
    nonce: String,
    exit_code: i64,
    output: String,
) {
    let msg = approvals
        .0
        .lock()
        .ok()
        .and_then(|mut m| m.on_finished(tab, &nonce, exit_code, &output));
    if let Some(msg) = msg {
        let _ = link.send(&msg);
    }
}

fn approval_decide_inner(
    approvals: &approval::Approvals,
    link: &agent_link::LinkState,
    id: &str,
    choice: &str,
) -> Result<(), String> {
    let stream = link
        .stream
        .lock()
        .map_err(|_| "link unavailable".to_owned())?
        .clone()
        .ok_or_else(|| "The Agent is not connected.".to_owned())?;
    approval::decide_and_send(approvals, id, choice, approval::now_ms(), &mut &*stream)
}

/// The profile folder that holds `.626labs\terminal\broadcast.json`.
fn profile_folder() -> Option<std::path::PathBuf> {
    std::env::var_os(folder::PROFILE_VAR)
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// Broadcast mode as the file left it.
fn broadcast_at_start() -> broadcast::Broadcast {
    let mode = broadcast::Broadcast::default();
    mode.load(profile_folder().as_deref());
    mode
}

/// Whether broadcast mode is on, for the window at start.
#[tauri::command]
fn get_broadcast(mode: State<'_, broadcast::Broadcast>) -> broadcast::View {
    mode.view()
}

/// A picture of the person's pack for the Stage (`broadcast/pack.rs`): its
/// bytes, checked, for a name of the pack's list. On air only. The page
/// gives a name and never a path.
#[tauri::command(async)]
fn stage_picture(
    mode: State<'_, broadcast::Broadcast>,
    name: String,
) -> Result<tauri::ipc::Response, String> {
    mode.picture(profile_folder().as_deref(), &name)
        .map(tauri::ipc::Response::new)
        .ok_or_else(|| "No picture.".to_owned())
}

/// Turns broadcast mode on or off for the whole window (the key, the tab
/// menu). Every part of the window hears the `broadcast` event.
#[tauri::command]
fn set_broadcast(
    app: tauri::AppHandle,
    mode: State<'_, broadcast::Broadcast>,
    on: bool,
) -> broadcast::View {
    let was_on = mode.is_on();
    let view = mode.switch(profile_folder().as_deref(), on);
    broadcast::tally::switched(
        profile_folder().as_deref(),
        was_on,
        view.on,
        approval::now_ms(),
    );
    app.state::<stage_inbox::Inbox>()
        .switched(profile_folder().as_deref(), was_on, view.on);
    front::mode_changed(&app);
    let _ = app.emit("broadcast", &view);
    view
}

/// The macOS menu item: the other state.
#[cfg(target_os = "macos")]
pub(crate) fn flip_broadcast(app: &tauri::AppHandle) {
    let mode = app.state::<broadcast::Broadcast>();
    let was_on = mode.is_on();
    let view = mode.switch(profile_folder().as_deref(), !was_on);
    broadcast::tally::switched(
        profile_folder().as_deref(),
        was_on,
        view.on,
        approval::now_ms(),
    );
    app.state::<stage_inbox::Inbox>()
        .switched(profile_folder().as_deref(), was_on, view.on);
    front::mode_changed(app);
    let _ = app.emit("broadcast", &view);
}

/// What the tab in front of a window does, for the Stage's state frame of
/// that window (`stage_frame.rs`) and, from the first window, for the tally
/// file (`broadcast/tally.rs`). The window is the one that called. Booleans and numbers only:
/// no text of a tab has a way in. Not `async`, so the reports and a switch of
/// the mode are written in the order they came.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn stage_tally(
    window: tauri::WebviewWindow,
    mode: State<'_, broadcast::Broadcast>,
    inbox: State<'_, stage_inbox::Inbox>,
    has_tab: bool,
    working: bool,
    asks: bool,
    percent: Option<u8>,
    tab: Option<u32>,
    rings: u32,
    seen_rings: u32,
) {
    let seen = stage_frame::Front {
        tab: tab.filter(|_| has_tab),
        working,
        asks,
        rings,
        seen_rings,
    };
    inbox
        .frame()
        .report(mode.is_on(), window.label(), seen, approval::now_ms());
    // The tally file is of the first window alone: it is the one that a
    // capture is bound to, so the light on a stream says what that window
    // does. A side window's tab in front never reaches the file.
    if window.label() != front::MAIN {
        return;
    }
    let front = broadcast::tally::Front {
        has_tab,
        working,
        asks,
        percent,
    };
    broadcast::tally::report(
        profile_folder().as_deref(),
        mode.is_on(),
        front,
        approval::now_ms(),
    );
}

fn main() {
    let _ = dll::limit();
    // A Claude Code hook: no window and no Tauri code (`stage_hook.rs`).
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == stage_hook::FLAG)
    {
        stage_hook::run();
        return;
    }
    // The status line's numbers for a tab: no window either
    // (`tab_meter.rs`).
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == tab_meter::FLAG)
    {
        tab_meter::run();
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    // A restart after an update, or the first run after an install.
    #[cfg(target_os = "macos")]
    if agent_start::run(&args) {
        return;
    }
    let cwd = std::env::current_dir()
        .ok()
        .map(|p| p.to_string_lossy().into_owned());
    let builder = tauri::Builder::default();
    // The macOS menu bar. Windows has no menu.
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu::build).on_menu_event(menu::on_event);
    let app = builder
        // A second launch exits and brings this window forward (on air it
        // only asks for attention, `front.rs`); with --dir it opens a tab
        // there and with --md a file in the panel, after the same checks.
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            front::bring(app, None, false);
            let args: Vec<String> = argv.into_iter().skip(1).collect();
            deliver(app, held_from(startup_from(&args, Some(&cwd))));
        }))
        .manage(Sessions::default())
        .manage(broadcast_at_start())
        .manage(agent_link::LinkState::default())
        .manage(approval::Approvals::default())
        .manage(UiGate::default())
        .manage(edit::Closings::default())
        .manage(windows::Windows::default())
        .manage(place::Kept::default())
        .manage(reopen::at_start())
        .manage(file_drop::Drops::default())
        .manage(needs::Needs::default())
        .manage(desk::Desk::default())
        .manage(stage_inbox::Inbox::default())
        .manage(if connected::here() {
            resume::Resumes::open()
        } else {
            resume::Resumes::none()
        })
        .setup(|app| {
            // Before the first tab: a tab is told of the file only when this
            // run wrote it (`stage.rs`).
            app.state::<Sessions>().stage.start(
                profile_folder().as_deref(),
                std::env::current_exe().ok().as_deref(),
            );
            // The reader of the hook's drops; it first clears what is left.
            stage_inbox::start(app.handle().clone());
            // The reader of the tab states, on air and off air.
            tab_state_inbox::start(app.handle().clone());
            tab_meter_inbox::start(app.handle().clone());
            // The one window. On air it opens without taking the keyboard.
            front::open_main(app)?;
            // The link waits for `ui_ready`; this starts it anyway after 15 s.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(15));
                start_link_once(&handle);
            });
            if connected::here() {
                agent_link::start_ticker(app.handle().clone());
            }
            #[cfg(debug_assertions)]
            smoke::watch(app.handle().clone());
            Ok(())
        })
        .manage(startup_from(&args, cwd.as_deref()))
        .invoke_handler(tauri::generate_handler![
            pty_spawn,
            pty_write,
            pty_paste_key,
            pty_resize,
            #[cfg(target_os = "macos")]
            pty_paste,
            platform,
            #[cfg(all(debug_assertions, target_os = "macos"))]
            smoke_mac::smoke_key,
            #[cfg(all(debug_assertions, target_os = "macos"))]
            smoke_mac::smoke_clipboard,
            #[cfg(all(debug_assertions, target_os = "macos"))]
            smoke_mac::smoke_bundle,
            #[cfg(all(debug_assertions, target_os = "macos"))]
            smoke_mac::smoke_agent_path,
            #[cfg(all(debug_assertions, target_os = "macos"))]
            smoke_mac::smoke_open,
            #[cfg(all(debug_assertions, target_os = "macos"))]
            smoke_mac::smoke_event,
            #[cfg(all(debug_assertions, target_os = "macos"))]
            smoke_mac::smoke_propose,
            #[cfg(all(debug_assertions, target_os = "macos"))]
            smoke_mac::smoke_result_tab,
            #[cfg(all(debug_assertions, target_os = "macos"))]
            smoke_mac::smoke_withdraw,
            #[cfg(all(debug_assertions, target_os = "macos"))]
            smoke_mac::smoke_request,
            #[cfg(all(debug_assertions, target_os = "macos"))]
            smoke_mac::smoke_closed_session,
            pty_kill,
            pty_shells,
            startup_info,
            doc_open,
            doc_link,
            doc_stamp,
            doc_paths,
            doc_pick,
            doc_web,
            doc_web_open,
            doc_list,
            doc_source,
            doc_quote,
            doc_edit_start,
            doc_edit_save,
            doc_edit_both,
            doc_unsaved,
            changes_list,
            changes_file,
            agent_place,
            agent_line,
            ui_ready,
            agent_link_status,
            connected::connected_terminal,
            get_broadcast,
            set_broadcast,
            stage_picture,
            frame::frame_minimize,
            frame::frame_toggle,
            frame::frame_state,
            frame::frame_drag,
            frame::frame_close,
            place::window_size,
            stage_tally,
            mask_for_display,
            smoke_scenario,
            #[cfg(debug_assertions)]
            smoke::smoke_report,
            #[cfg(debug_assertions)]
            smoke::smoke_full,
            #[cfg(debug_assertions)]
            smoke::smoke_second,
            #[cfg(all(debug_assertions, unix))]
            smoke::smoke_disk,
            #[cfg(all(debug_assertions, unix))]
            smoke::smoke_marker,
            #[cfg(all(debug_assertions, unix))]
            smoke::smoke_close,
            #[cfg(all(debug_assertions, unix))]
            smoke::smoke_agent_folder,
            approval_decide,
            run_finished,
            tab_title,
            tab_name,
            resumable,
            tab_resume,
            tab_reopen,
            tab_list,
            tab_forget,
            drop_type,
            tab_attention,
            tab_needs,
            needs_next,
            tab_progress,
            desk_report,
            desk_list,
            desk_go,
            close_window,
            close_seen,
            close_decided,
            window_new,
            tab_move::tab_move_hold,
            tab_move::tab_move_cancel,
            tab_move::tab_move_out,
            tab_move::tab_claim,
            tab_move::tab_move_done,
            tab_move::tab_move_targets
        ])
        .on_window_event(|window, event| match event {
            // Unsaved text in an editor of this window: the close is held
            // and this window asks the person.
            tauri::WindowEvent::CloseRequested { api, .. } => {
                let app = window.app_handle();
                if app.state::<edit::Closings>().of(window.label()).hold() {
                    api.prevent_close();
                    let _ = app.emit_to(window.label(), "close-asked", ());
                }
            }
            // The person is in this window: it gets what belongs to no tab.
            tauri::WindowEvent::Focused(true) => {
                let app = window.app_handle();
                app.state::<windows::Windows>().used(window.label());
            }
            // The first window's place is kept for the next start.
            tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => place::watch(window),
            // Files over this window, or dropped on it (`file_drop.rs`).
            tauri::WindowEvent::DragDrop(event) => file_drop::on_event(window, event),
            // The window's own tabs end with it. Another window's tabs go
            // on, and the app ends with its last window. The first window's
            // last place is written.
            tauri::WindowEvent::Destroyed => {
                place::gone(window);
                let app = window.app_handle();
                let tabs = app.state::<windows::Windows>().gone(window.label());
                for tab in tabs {
                    end_tab(
                        app,
                        &app.state::<Sessions>(),
                        &app.state::<approval::Approvals>(),
                        tab,
                    );
                }
                app.state::<edit::Closings>().gone(window.label());
                app.state::<stage_inbox::Inbox>()
                    .frame()
                    .gone(window.label());
                app.state::<file_drop::Drops>().gone(window.label());
                if app.state::<needs::Needs>().gone(window.label()) {
                    tell_needs(app, &windows::open(app));
                }
                if app.state::<desk::Desk>().gone(window.label()) {
                    tell_desk(app);
                }
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("the terminal window could not be built");
    // A default smoke run leaves the person's keyboard alone. The framework
    // activates the app at launch and again when the web view is made, and
    // neither can be turned off from here, so the app is one that cannot be
    // activated. An accessory app still came to the front.
    #[cfg(all(debug_assertions, target_os = "macos"))]
    let app = {
        let mut app = app;
        if smoke::quiet() {
            app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
        }
        app
    };
    app.run(|handle, event| {
        // A folder or a file from the Dock icon, "Open With" or `open -a`.
        #[cfg(target_os = "macos")]
        if let RunEvent::Opened { urls } = &event {
            let addresses: Vec<&str> = urls.iter().map(|u| u.as_str()).collect();
            open_addresses(handle, &addresses);
        }
        if let RunEvent::Exit = event {
            handle.state::<Sessions>().kill_all();
            // A smoke run that was closed from outside.
            #[cfg(all(debug_assertions, target_os = "macos"))]
            smoke_mac::restore();
            #[cfg(debug_assertions)]
            if let Some(code) = smoke::exit_code() {
                handle.cleanup_before_exit();
                std::process::exit(code);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_folder_gets_the_dir_checks() {
        let dir = std::env::temp_dir();
        let ok = held_for_folder(&dir.to_string_lossy());
        assert!(matches!(ok, Held::OpenTab(_)), "{ok:?}");
        for bad in [r"\\host\share\x", r"\\?\C:\x", "relative", ""] {
            assert!(matches!(held_for_folder(bad), Held::Notice(_)), "{bad}");
        }
        let missing = dir.join("626-no-such-folder-xyz");
        assert!(matches!(
            held_for_folder(&missing.to_string_lossy()),
            Held::Notice(_)
        ));
    }

    /// A release build has no smoke run, with the variable set or not. This
    /// test is in a release build of the tests only:
    /// `cargo test -p terminal --release smoke`.
    #[cfg(not(debug_assertions))]
    #[test]
    fn smoke_mode_is_off_in_a_release_build() {
        let out = std::env::temp_dir().join(format!("smoke-off-{}.json", std::process::id()));
        std::env::set_var("LABS_SMOKE_OUT", &out);
        let answer = smoke_scenario();
        std::env::remove_var("LABS_SMOKE_OUT");
        assert_eq!(answer, None);
        assert!(!out.exists());
    }

    #[test]
    fn gate_starts_link_once() {
        let g = UiGate::default();
        assert!(g.claim_start());
        assert!(!g.claim_start());
        assert!(!g.claim_start());
    }

    #[test]
    fn gate_holds_until_ready_then_passes() {
        let g = UiGate::default();
        let side = || Some("side-2".to_owned());
        let none = || None;
        // Before the first page nothing is sent, whatever listens.
        assert!(g
            .pass_or_hold(vec![Held::OpenTab("a".into())], side)
            .is_none());
        assert!(g
            .pass_or_hold(vec![Held::Notice("n".into())], none)
            .is_none());
        assert_eq!(
            g.mark_ready(),
            vec![Held::OpenTab("a".into()), Held::Notice("n".into())]
        );
        assert!(g.mark_ready().is_empty());
        // Then the items of one request go on together, with their window.
        let asked = doc::Asked {
            path: "/b/plan.md".into(),
            tab: None,
            new_tab: true,
        };
        assert_eq!(
            g.pass_or_hold(
                vec![Held::OpenTab("b".into()), Held::OpenDoc(asked.clone())],
                side
            ),
            Some((
                "side-2".to_owned(),
                vec![Held::OpenTab("b".into()), Held::OpenDoc(asked)]
            ))
        );
        assert!(g.mark_ready().is_empty());
    }

    /// The windows that listened are closed and a new one still loads: a
    /// request waits for that page. Before this it was sent to no window
    /// and was lost.
    #[test]
    fn a_request_waits_when_no_page_listens() {
        let g = UiGate::default();
        assert!(g.mark_ready().is_empty());
        let none = || None;
        assert!(g
            .pass_or_hold(
                vec![Held::OpenTab("c".into()), Held::Notice("d".into())],
                none
            )
            .is_none());
        assert!(g
            .pass_or_hold(vec![Held::OpenTab("e".into())], none)
            .is_none());
        // The next page gets all of it, in the order it came.
        assert_eq!(
            g.mark_ready(),
            vec![
                Held::OpenTab("c".into()),
                Held::Notice("d".into()),
                Held::OpenTab("e".into())
            ]
        );
        assert!(g.mark_ready().is_empty());
        // The window is asked for only after the first page, and once.
        let g = UiGate::default();
        let asked = std::cell::Cell::new(0);
        let count = || {
            asked.set(asked.get() + 1);
            None
        };
        assert!(g
            .pass_or_hold(vec![Held::Notice("x".into())], count)
            .is_none());
        assert_eq!(asked.get(), 0);
        g.mark_ready();
        let count = || {
            asked.set(asked.get() + 1);
            Some("main".to_owned())
        };
        assert!(g
            .pass_or_hold(vec![Held::Notice("y".into())], count)
            .is_some());
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn a_request_goes_to_one_window_or_waits_for_a_page() {
        let main = packed_code(include_str!("main.rs"));
        assert!(main.contains(
            "fndeliver(app:&tauri::AppHandle,items:Vec<Held>){letpassed=app.state::<UiGate>().pass_or_hold(items,||windows::front(app));ifletSome((to,items))=passed{foriteminitems{emit_held(app,&to,item);}}}"
        ));
        // A page marks its window before the gate is drained, so nothing
        // can be held after the drain while that page listens.
        assert!(main.contains(
            "app.state::<windows::Windows>().ready(window.label());letheld=app.state::<UiGate>().mark_ready();if!held.is_empty(){letto=windows::front(&app).unwrap_or_else(||window.label().to_owned());foriteminheld{emit_held(&app,&to,item);}}start_link_once(&app);"
        ));
        // A second start, and so an Explorer open: the window used last
        // comes forward (on air it only asks for attention), then the tab
        // and its file go there.
        let second = [
            "front::bri",
            "ng(app,None,false);letargs:Vec<String>=argv.into_iter().skip(1).collect();deliver(app,held_from(startup_from(&args,Some(&cwd))));",
        ]
        .concat();
        assert!(main.contains(&second));
        assert_eq!(main.matches("deliver(app,").count(), 2);
        assert_eq!(main.matches("pass_or_hold(").count(), 2);
        assert_eq!(main.matches("emit_held(").count(), 3);
        // A folder from the Agent takes the same way.
        let link = packed_code(include_str!("agent_link.rs"));
        assert_eq!(link.matches("crate::deliver(app,vec![item]);").count(), 1);
        assert_eq!(link.matches("deliver(").count(), 2);
    }

    /// The code of a file: no tests, no comment lines, no spaces.
    fn packed_code(text: &str) -> String {
        let text = text.split("\nmod tests {").next().unwrap_or(text);
        text.lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect()
    }

    #[test]
    fn an_open_before_the_window_gives_the_first_tab() {
        let g = UiGate::default();
        assert!(g.take_first_open().is_none());
        let asked = doc::Asked {
            path: "/a/plan.md".into(),
            tab: None,
            new_tab: false,
        };
        for item in [
            Held::Notice("n".into()),
            Held::OpenTab("/a".into()),
            Held::OpenDoc(asked.clone()),
            Held::OpenTab("/b".into()),
        ] {
            assert!(g.pass_or_hold(vec![item], || None).is_none());
        }
        let first = g.take_first_open().unwrap();
        assert_eq!(first.folder.as_deref(), Some("/a"));
        assert_eq!(first.doc, Some(asked));
        assert_eq!(
            g.mark_ready(),
            vec![Held::Notice("n".into()), Held::OpenTab("/b".into())]
        );
        assert!(g.take_first_open().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn an_open_is_a_launch_with_dir_and_md() {
        let dir = std::env::temp_dir().join(format!("terminal-opened-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let folder = dir.to_str().unwrap().trim_end_matches('/').to_owned();
        std::fs::write(dir.join("plan.md"), "# Plan\n").unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let address = |name: &str| format!("file://{folder}/{name}");
        let held = held_for_opens(&[
            format!("file://{folder}/"),
            address("plan.md"),
            address("notes.txt"),
            address("gone"),
            "https://example.com/".to_owned(),
        ]);
        let file = format!("{folder}/plan.md");
        let notice = |m: &str| Held::Notice(m.to_owned());
        assert_eq!(
            held,
            vec![
                Held::OpenTab(folder.clone()),
                Held::OpenTab(folder.clone()),
                Held::OpenDoc(doc::Asked {
                    path: file,
                    tab: None,
                    new_tab: true,
                }),
                notice("That path is not a folder."),
                notice("That folder does not exist."),
                notice("That address is not a file on this Mac."),
            ]
        );
        let ten = vec![format!("file://{folder}"); 10];
        let held = held_for_opens(&ten);
        assert_eq!(held.len(), 9);
        assert_eq!(
            held[8],
            notice("2 items were not opened. At most 8 open at once.")
        );
        assert!(held_for_opens::<&str>(&[]).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_from_args() {
        let none = startup_from(&[], None);
        assert!(none.folder.is_none() && none.message.is_none() && none.doc.is_none());
        let missing = startup_from(&["--dir".to_owned()], None);
        assert!(missing.folder.is_none() && missing.message.is_some());
        let bad = startup_from(&["--dir".to_owned(), r"\\h\s".to_owned()], None);
        assert!(bad.folder.is_none() && bad.message.is_some());
        let tmp = std::env::temp_dir();
        let ok = startup_from(
            &["--dir".to_owned(), tmp.to_string_lossy().into_owned()],
            None,
        );
        assert_eq!(ok.folder.as_deref(), tmp.to_str());
        assert!(ok.doc.is_none() && ok.message.is_none());
    }

    #[cfg(windows)]
    #[test]
    fn a_picked_file_is_opened_by_the_same_rules() {
        // Cancel: nothing, and no error.
        assert!(matches!(picked(None), Ok(None)));
        let dir = std::env::temp_dir().join(format!("pick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("plan.md");
        std::fs::write(&good, "# Plan\n").unwrap();
        let view = picked(Some(good)).unwrap().expect("a view");
        assert_eq!(view.name, "plan.md");
        assert!(view.html.contains("Plan"));
        // The dialog's filter is a help, not the rule: another type that
        // the person typed into the dialog is refused here.
        let other = dir.join("notes.txt");
        std::fs::write(&other, "x").unwrap();
        assert_eq!(
            picked(Some(other)).unwrap_err(),
            doc::Refusal::NotMarkdown.message()
        );
        assert!(picked(Some(dir.join("gone.md"))).is_err());
        assert!(picked(Some(std::path::PathBuf::from(r"\\host\share\a.md"))).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_picked_unix_file_is_opened_by_the_same_rules() {
        // Cancel: nothing, and no error.
        assert!(matches!(picked(None), Ok(None)));
        let dir = std::env::temp_dir().join(format!("upick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("plan.md");
        std::fs::write(&good, "# Plan\n").unwrap();
        let view = picked(Some(good)).unwrap().expect("a view");
        assert_eq!(view.name, "plan.md");
        assert!(view.html.contains("Plan"));
        // The panel's filter is a help, not the rule.
        let other = dir.join("notes.txt");
        std::fs::write(&other, "x").unwrap();
        assert_eq!(
            picked(Some(other)).unwrap_err(),
            doc::Refusal::NotMarkdown.message()
        );
        assert!(picked(Some(dir.join("gone.md"))).is_err());
        assert_eq!(
            picked(Some("//host/share/a.md".into())).unwrap_err(),
            "Files on the network do not open here."
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // No test calls `doc_web_open`: it would start a program on the
    // machine of whoever runs the tests. Its rule is tested in `web.rs`
    // with a stand-in for the start.
    #[cfg(windows)]
    #[test]
    fn the_source_command_gives_the_text_on_disk_after_every_check() {
        let dir = std::env::temp_dir().join(format!("terminal-source-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        let dir = dir.to_str().unwrap().trim_start_matches(r"\\?\").to_owned();
        // The text comes back byte for byte: its line ends and its marks.
        let text = "# Caf\u{e9}\r\n\r\n- [x] one\r\n<b>raw</b> *and* `code`\r\n";
        let file = format!("{dir}\\notes.md");
        std::fs::write(&file, text).unwrap();
        assert_eq!(doc_source(file.clone()), Ok(text.to_owned()));
        std::fs::write(format!("{dir}\\flow.mmd"), "graph TD\n  A --> B\n").unwrap();
        assert_eq!(
            doc_source(format!("{dir}\\flow.mmd")),
            Ok("graph TD\n  A --> B\n".to_owned())
        );
        // What `doc_open` refuses, this refuses, in the same words.
        std::fs::write(format!("{dir}\\secret.txt"), "no").unwrap();
        for (path, why) in [
            (
                format!("{dir}\\secret.txt"),
                "Only .md, .markdown and .mmd files open here.",
            ),
            (format!("{dir}\\gone.md"), "That file does not exist."),
            (
                "notes.md".to_owned(),
                "That file was not found from this tab's folder.",
            ),
            (
                "\\\\server\\share\\notes.md".to_owned(),
                "Files on the network do not open here.",
            ),
            (
                "C:\\..\\notes.md".to_owned(),
                "The file path goes above its drive.",
            ),
            (String::new(), "The file path is empty."),
        ] {
            assert_eq!(doc_source(path.clone()), Err(why.to_owned()), "{path}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_source_command_gives_a_unix_files_text_after_every_check() {
        let dir = std::env::temp_dir().join(format!("terminal-usource-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        let dir = dir.to_str().unwrap();
        // The text comes back byte for byte: its line ends and its marks.
        let text = "# Caf\u{e9}\r\n\r\n- [x] one\r\n<b>raw</b> *and* `code`\r\n";
        let file = format!("{dir}/notes.md");
        std::fs::write(&file, text).unwrap();
        assert_eq!(doc_source(file), Ok(text.to_owned()));
        std::fs::write(format!("{dir}/flow.mmd"), "graph TD\n  A --> B\n").unwrap();
        assert_eq!(
            doc_source(format!("{dir}/flow.mmd")),
            Ok("graph TD\n  A --> B\n".to_owned())
        );
        // What `doc_open` refuses, this refuses, in the same words.
        std::fs::write(format!("{dir}/secret.txt"), "no").unwrap();
        for (path, why) in [
            (
                format!("{dir}/secret.txt"),
                "Only .md, .markdown and .mmd files open here.",
            ),
            (format!("{dir}/gone.md"), "That file does not exist."),
            (
                "notes.md".to_owned(),
                "That file was not found from this tab's folder.",
            ),
            (
                "//server/share/notes.md".to_owned(),
                "Files on the network do not open here.",
            ),
            (
                "/../notes.md".to_owned(),
                "The file path goes above the top folder.",
            ),
            (String::new(), "The file path is empty."),
        ] {
            assert_eq!(doc_source(path.clone()), Err(why.to_owned()), "{path}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// With the link down (and in a smoke run) a click sends nothing and the
    /// proposal is not decided: nothing can run.
    #[test]
    fn an_answer_with_no_agent_decides_nothing() {
        let approvals = approval::Approvals::default();
        let link = agent_link::LinkState::default();
        assert_eq!(
            approval_decide_inner(&approvals, &link, "a", "once"),
            Err("The Agent is not connected.".to_owned())
        );
        assert!(link
            .send(&pipe::Message::Withdraw { id: "a".into() })
            .is_err());
    }

    #[test]
    fn the_web_check_takes_a_plain_web_address_only() {
        let web = doc_web("https://example.com/a?b=c".to_owned()).unwrap();
        assert_eq!(web.address, "https://example.com/a?b=c");
        assert_eq!(web.host, "example.com");
        let json = serde_json::to_value(&web).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "address": "https://example.com/a?b=c", "host": "example.com" })
        );
        for no in [
            "https://example.com",
            "calc.exe",
            "C:\\Windows\\System32\\calc.exe",
            "file:///C:/Windows/System32/calc.exe",
            "https://example.com@evil.example/",
            "ms-settings:display",
            "",
        ] {
            assert_eq!(doc_web(no.to_owned()), Err(web::REFUSED.to_owned()), "{no}");
        }
    }

    #[test]
    fn the_paths_command_gives_what_the_finder_gives() {
        let found = doc_paths("wrote docs/plan.md".to_owned());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].text, "docs/plan.md");
        assert_eq!((found[0].start, found[0].end), (6, 18));
        let json = serde_json::to_string(&found[0]).unwrap();
        assert_eq!(json, r#"{"start":6,"end":18,"text":"docs/plan.md"}"#);
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[cfg(windows)]
    #[test]
    fn a_launch_with_md_asks_for_the_file() {
        // A full path: no folder needed. The file need not exist yet; the
        // window's `doc_open` finds that out.
        let s = startup_from(
            &args(&["--md", r"C:\Projects\app\plan.md", "--tab", "7"]),
            None,
        );
        assert_eq!(
            s.doc,
            Some(doc::Asked {
                path: r"C:\Projects\app\plan.md".into(),
                tab: Some(7),
                new_tab: false,
            })
        );
        assert!(s.folder.is_none() && s.message.is_none());
        // A path with no drive is read from the folder of the launch.
        let s = startup_from(
            &args(&["--md", r"docs\..\plan.md"]),
            Some(r"C:\Projects\app"),
        );
        assert_eq!(s.doc.unwrap().path, r"C:\Projects\app\plan.md");
        // Refused: a message, and no file.
        for bad in [
            &["--md"][..],
            &["--md", "plan.md"],
            &["--md", r"C:\Projects\notes.txt"],
            &["--md", r"\\host\share\plan.md"],
            &["--md", r"\\?\C:\plan.md"],
            &["--md", r"C:\Projects\plan.md:stream"],
        ] {
            let s = startup_from(&args(bad), None);
            assert!(s.doc.is_none() && s.message.is_some(), "{bad:?}");
        }
        // A refused folder opens nothing.
        let s = startup_from(&args(&["--dir", r"\\h\s", "--md", r"C:\a\plan.md"]), None);
        assert!(s.folder.is_none() && s.doc.is_none() && s.message.is_some());
    }

    #[cfg(unix)]
    #[test]
    fn a_launch_with_a_unix_md_asks_for_the_file() {
        let s = startup_from(
            &args(&["--md", "/Users/someone/app/plan.md", "--tab", "7"]),
            None,
        );
        assert_eq!(
            s.doc,
            Some(doc::Asked {
                path: "/Users/someone/app/plan.md".into(),
                tab: Some(7),
                new_tab: false,
            })
        );
        assert!(s.folder.is_none() && s.message.is_none());
        // A relative path is read from the folder of the launch.
        let s = startup_from(
            &args(&["--md", "docs/../plan.md"]),
            Some("/Users/someone/app"),
        );
        assert_eq!(s.doc.unwrap().path, "/Users/someone/app/plan.md");
        // Refused: a message, and no file.
        for bad in [
            &["--md"][..],
            &["--md", "plan.md"],
            &["--md", "/Users/someone/notes.txt"],
            &["--md", "//host/share/plan.md"],
            &["--md", "/dev/plan.md"],
            &["--md", "/Users/someone/plan.md."],
        ] {
            let s = startup_from(&args(bad), None);
            assert!(s.doc.is_none() && s.message.is_some(), "{bad:?}");
        }
        // A refused folder opens nothing.
        let s = startup_from(&args(&["--dir", "//h/s", "--md", "/a/plan.md"]), None);
        assert!(s.folder.is_none() && s.doc.is_none() && s.message.is_some());
    }

    #[cfg(unix)]
    #[test]
    fn a_launch_leads_to_the_tab_then_the_unix_file() {
        let tmp = std::env::temp_dir().to_string_lossy().into_owned();
        let s = startup_from(&args(&["--md", "/a/plan.md", "--dir", &tmp]), None);
        let asked = doc::Asked {
            path: "/a/plan.md".into(),
            tab: None,
            new_tab: true,
        };
        assert_eq!(held_from(s), vec![Held::OpenTab(tmp), Held::OpenDoc(asked)]);
    }

    #[cfg(unix)]
    #[test]
    fn a_launch_leads_to_the_tab_then_the_message() {
        let tmp = std::env::temp_dir().to_string_lossy().into_owned();
        let s = startup_from(&args(&["--dir", &tmp, "--md", "x.txt"]), Some(&tmp));
        let held = held_from(s);
        assert_eq!(held.len(), 2);
        assert_eq!(held[0], Held::OpenTab(tmp));
        assert!(matches!(held[1], Held::Notice(_)));
        assert!(held_from(startup_from(&[], None)).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn a_launch_leads_to_the_tab_then_the_file_then_the_message() {
        let tmp = std::env::temp_dir().to_string_lossy().into_owned();
        let s = startup_from(&args(&["--md", r"C:\a\plan.md", "--dir", &tmp]), None);
        let asked = doc::Asked {
            path: r"C:\a\plan.md".into(),
            tab: None,
            new_tab: true,
        };
        assert_eq!(
            held_from(s),
            vec![Held::OpenTab(tmp.clone()), Held::OpenDoc(asked)]
        );
        let s = startup_from(&args(&["--dir", &tmp, "--md", "x.txt"]), Some(&tmp));
        let held = held_from(s);
        assert_eq!(held.len(), 2);
        assert_eq!(held[0], Held::OpenTab(tmp));
        assert!(matches!(held[1], Held::Notice(_)));
        assert!(held_from(startup_from(&[], None)).is_empty());
    }
}
