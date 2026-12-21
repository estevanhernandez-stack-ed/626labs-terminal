#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent_link;
mod approval;
mod attention;
mod folder;
mod paste;
mod pty;
mod resume;
mod shell_report;
mod title;
mod vendor;

use pty::{Sessions, ShellInfo, Spawned};
use serde::Serialize;
use tauri::{Emitter, Manager, RunEvent, State};

/// What the first launch asked for: a checked folder, or a message.
#[derive(Clone, Serialize, Default)]
struct Startup {
    folder: Option<String>,
    message: Option<String>,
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

    /// Returns the item to emit now, or holds it until the window is ready.
    fn emit_or_hold(&self, item: Held) -> Option<Held> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.0 {
            Some(item)
        } else {
            g.1.push(item);
            None
        }
    }

    /// Marks the window ready and drains what was held (empty after the first call).
    fn mark_ready(&self) -> Vec<Held> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.0 = true;
        std::mem::take(&mut g.1)
    }
}

fn emit_held(app: &tauri::AppHandle, item: Held) {
    match item {
        Held::OpenTab(folder) => {
            let _ = app.emit("open-tab", OpenTab { folder });
        }
        Held::Notice(message) => {
            let _ = app.emit("terminal-notice", Notice { message });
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

/// Emits an item now, or holds it until the window is ready.
fn deliver(app: &tauri::AppHandle, item: Held) {
    if let Some(item) = app.state::<UiGate>().emit_or_hold(item) {
        emit_held(app, item);
    }
}

fn start_link_once(app: &tauri::AppHandle) {
    if app.state::<UiGate>().claim_start() {
        let state = app.state::<agent_link::LinkState>().inner().clone();
        agent_link::start(app.clone(), state);
    }
}

/// The window calls this once, after every `listen` is registered.
#[tauri::command]
fn ui_ready(app: tauri::AppHandle) {
    let held = app.state::<UiGate>().mark_ready();
    for item in held {
        emit_held(&app, item);
    }
    start_link_once(&app);
}

fn startup_from(args: &[String]) -> Startup {
    match folder::resolve(&folder::parse_args(args)) {
        Ok(Some(p)) => Startup {
            folder: Some(p.to_string_lossy().into_owned()),
            message: None,
        },
        Ok(None) => Startup::default(),
        Err(r) => Startup {
            folder: None,
            message: Some(r.message().to_owned()),
        },
    }
}

#[tauri::command]
fn startup_info(startup: State<'_, Startup>) -> Startup {
    startup.inner().clone()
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
    t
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
) -> Vec<resume::View> {
    resumes
        .with(|s| (s.closed(&|t| sessions.is_open(t)), false))
        .unwrap_or_default()
}

/// Resume: a new tab in the record's folder, and `claude --resume <id>`
/// written into it. The window sends only the id; every other part comes
/// from the record and is checked again here. See `resume.rs`.
#[tauri::command]
fn tab_resume(
    app: tauri::AppHandle,
    sessions: State<'_, Sessions>,
    resumes: State<'_, resume::Resumes>,
    id: String,
) -> Result<pty::Spawned, String> {
    const GONE: &str = "That session cannot be resumed.";
    let record = resumes
        .with(|s| (s.claim(&id, &|t| sessions.is_open(t)), false))
        .flatten()
        .ok_or(GONE)?;
    let started = (|| {
        let command =
            resume::resume_command(&record.id, record.mode.as_deref()).ok_or(GONE.to_owned())?;
        let folder = folder::check_folder(&record.folder).map_err(|r| r.message().to_owned())?;
        // PowerShell, as for an approved command.
        let shell = pty::approval_shell_here().ok_or("PowerShell was not found.")?;
        let spawned = sessions.spawn(
            app.clone(),
            Some(folder.to_string_lossy().into_owned()),
            Some(shell.to_owned()),
            &[],
            80,
            24,
        )?;
        let mut line = command;
        line.push('\r');
        if sessions.write(spawned.id, line.as_bytes()).is_err() {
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
    // button flashes once. No sound, and never for a mark that is already up.
    if mark.is_none() && next.is_some() && !window.is_focused().unwrap_or(true) {
        let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }
    next
}

#[tauri::command]
fn close_window(window: tauri::WebviewWindow) {
    let _ = window.close();
}

#[tauri::command]
fn pty_spawn(
    app: tauri::AppHandle,
    sessions: State<'_, Sessions>,
    folder: Option<String>,
    shell: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
) -> Result<Spawned, String> {
    sessions.spawn(
        app,
        folder,
        shell,
        &[],
        cols.unwrap_or(80),
        rows.unwrap_or(24),
    )
}

#[tauri::command]
fn pty_write(
    sessions: State<'_, Sessions>,
    approvals: State<'_, approval::Approvals>,
    id: u32,
    data: String,
) -> Result<(), String> {
    // Marked before the write, so a result that could hold this input is
    // never sent. What xterm.js answers by itself is not typing.
    if !shell_report::is_auto_reply(&data) {
        approvals
            .0
            .lock()
            .map_err(|_| "approvals are unavailable")?
            .on_typed(id);
    }
    sessions.write(id, data.as_bytes())
}

/// Ctrl+V in a tab. The window sends the key here and Rust picks what goes
/// to the shell: the image key for a screenshot on the clipboard, Ctrl+V
/// for all else (see `paste.rs`).
#[tauri::command]
fn pty_paste_key(
    sessions: State<'_, Sessions>,
    approvals: State<'_, approval::Approvals>,
    id: u32,
) -> Result<(), String> {
    pty_write(
        sessions,
        approvals,
        id,
        paste::key_for(paste::held()).to_owned(),
    )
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
    sessions.kill(id);
    // A proposal waiting on this tab can no longer run.
    let changed = approvals
        .0
        .lock()
        .map(|mut m| m.on_tab_closed(id))
        .unwrap_or_default();
    agent_link::emit_states(&app, &changed);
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

#[cfg(windows)]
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

#[cfg(not(windows))]
fn approval_decide_inner(
    _approvals: &approval::Approvals,
    _link: &agent_link::LinkState,
    _id: &str,
    _choice: &str,
) -> Result<(), String> {
    Err("The Agent is not connected.".to_owned())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let app = tauri::Builder::default()
        // A second launch exits and brings this window forward; with --dir it
        // opens a tab there, after the same checks.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
            let args: Vec<String> = argv.into_iter().skip(1).collect();
            let s = startup_from(&args);
            let item = match (s.folder, s.message) {
                (Some(folder), _) => Some(Held::OpenTab(folder)),
                (None, Some(message)) => Some(Held::Notice(message)),
                _ => None,
            };
            if let Some(item) = item {
                if let Some(item) = app.state::<UiGate>().emit_or_hold(item) {
                    emit_held(app, item);
                }
            }
        }))
        .manage(Sessions::default())
        .manage(agent_link::LinkState::default())
        .manage(approval::Approvals::default())
        .manage(UiGate::default())
        .manage(resume::Resumes::open())
        .setup(|app| {
            // The link waits for `ui_ready`; this starts it anyway after 15 s.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(15));
                start_link_once(&handle);
            });
            agent_link::start_ticker(app.handle().clone());
            Ok(())
        })
        .manage(startup_from(&args))
        .invoke_handler(tauri::generate_handler![
            pty_spawn,
            pty_write,
            pty_paste_key,
            pty_resize,
            pty_kill,
            pty_shells,
            startup_info,
            ui_ready,
            agent_link_status,
            approval_decide,
            run_finished,
            tab_title,
            resumable,
            tab_resume,
            tab_forget,
            tab_attention,
            close_window
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                window.app_handle().state::<Sessions>().kill_all();
            }
        })
        .build(tauri::generate_context!())
        .expect("the terminal window could not be built");
    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            handle.state::<Sessions>().kill_all();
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
        assert!(g.emit_or_hold(Held::OpenTab("a".into())).is_none());
        assert!(g.emit_or_hold(Held::Notice("n".into())).is_none());
        assert_eq!(
            g.mark_ready(),
            vec![Held::OpenTab("a".into()), Held::Notice("n".into())]
        );
        assert!(g.mark_ready().is_empty());
        assert_eq!(
            g.emit_or_hold(Held::OpenTab("b".into())),
            Some(Held::OpenTab("b".into()))
        );
    }

    #[test]
    fn startup_from_args() {
        let none = startup_from(&[]);
        assert!(none.folder.is_none() && none.message.is_none());
        let missing = startup_from(&["--dir".to_owned()]);
        assert!(missing.folder.is_none() && missing.message.is_some());
        let bad = startup_from(&["--dir".to_owned(), r"\\h\s".to_owned()]);
        assert!(bad.folder.is_none() && bad.message.is_some());
        let tmp = std::env::temp_dir();
        let ok = startup_from(&["--dir".to_owned(), tmp.to_string_lossy().into_owned()]);
        assert_eq!(ok.folder.as_deref(), tmp.to_str());
    }
}
