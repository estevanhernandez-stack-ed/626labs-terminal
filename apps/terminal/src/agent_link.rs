//! The Terminal's link to the local Agent over the user-only pipe.
//!
//! One background thread connects and reconnects with backoff (1 s doubling
//! to 30 s) when the pipe drops or the Agent is not running. Propose,
//! RunApproved and Withdraw go to the approval machine (`approval.rs`) and
//! never to the window as raw messages; other messages go to the window as
//! the `agent-message` event. It is never fatal and never touches the Lab or
//! any network address.

use crate::approval::{self, Approvals, ProposeIn, ProposeOutcome};
use crate::pty::Sessions;
use crate::shell_report;
#[cfg(windows)]
use pipe::Backoff;
use pipe::Message;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
#[cfg(windows)]
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

/// Whether the pipe is up now (the window asks once at load and then follows
/// the `agent-link` event), and the stream to write Decisions to.
#[derive(Clone, Default)]
pub struct LinkState {
    pub up: Arc<AtomicBool>,
    #[cfg(windows)]
    pub stream: Arc<Mutex<Option<Arc<pipe::win::PipeStream>>>>,
}

impl LinkState {
    /// Sends one message to the Agent, if the pipe is up.
    #[cfg(windows)]
    pub fn send(&self, msg: &Message) -> Result<(), String> {
        let stream = self
            .stream
            .lock()
            .map_err(|_| "link unavailable".to_owned())?
            .clone()
            .ok_or_else(|| "The Agent is not connected.".to_owned())?;
        pipe::write_frame(&mut &*stream, msg).map_err(|_| "The Agent is not connected.".to_owned())
    }

    #[cfg(not(windows))]
    pub fn send(&self, _msg: &Message) -> Result<(), String> {
        Err("The Agent is not connected.".to_owned())
    }
}

#[derive(Clone, Serialize)]
struct Notice {
    message: String,
}

/// What the window needs to open an approval tab: the bar and the tab id.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenBar {
    bar: approval::BarView,
    tab: u32,
    folder: String,
    /// For a recipe that returns its result: what the marks from this tab's
    /// shell carry.
    nonce: Option<String>,
    /// The console host of the tab: see host.rs.
    host: crate::host::Host,
}

#[derive(Clone, Serialize)]
struct LinkEvent {
    connected: bool,
}

// Windows only until item 10 of the macOS port list wires the pipe.
#[cfg_attr(not(windows), allow(dead_code))]
fn set(app: &AppHandle, state: &LinkState, connected: bool) {
    state.up.store(connected, Ordering::SeqCst);
    let _ = app.emit("agent-link", LinkEvent { connected });
}

#[cfg(windows)]
pub fn start(app: AppHandle, state: LinkState) {
    std::thread::spawn(move || run(app, state));
}

#[cfg(not(windows))]
pub fn start(_app: AppHandle, _state: LinkState) {}

#[cfg(windows)]
fn run(app: AppHandle, state: LinkState) {
    use pipe::win::{connect_client, pipe_name, sibling_exe};
    use pipe::{read_frame, FrameError};

    let mut backoff = Backoff::new();
    loop {
        if let (Ok(name), Ok(agent)) = (pipe_name(), sibling_exe("agent.exe")) {
            if let Ok(stream) = connect_client(&name, &agent) {
                backoff.reset();
                if let Ok(mut slot) = state.stream.lock() {
                    *slot = Some(stream.clone());
                }
                set(&app, &state, true);
                loop {
                    match read_frame(&mut &*stream) {
                        Ok(msg) => handle(&app, &state, msg),
                        Err(FrameError::BadJson) => {}
                        Err(_) => break,
                    }
                }
                if let Ok(mut slot) = state.stream.lock() {
                    *slot = None;
                }
                set(&app, &state, false);
            }
        }
        std::thread::sleep(backoff.next_delay());
    }
}

fn notice(app: &AppHandle, message: &str) {
    let _ = app.emit(
        "terminal-notice",
        Notice {
            message: message.to_owned(),
        },
    );
}

fn emit_state(app: &AppHandle, id: &str) {
    let view = app
        .state::<Approvals>()
        .0
        .lock()
        .ok()
        .and_then(|m| m.view(id));
    if let Some(v) = view {
        let _ = app.emit("approval-state", v);
    }
    keep_on_top_while_waiting(app);
}

/// Keeps the window above other windows while a request waits in a bar, and
/// lets it drop back once none does. A short lift is not enough: a topmost
/// or full-screen window (a game launcher) covered the bar in a live test.
fn keep_on_top_while_waiting(app: &AppHandle) {
    let waiting = app
        .state::<Approvals>()
        .0
        .lock()
        .map(|m| m.any_waiting())
        .unwrap_or(false);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_always_on_top(waiting);
    }
}

/// Emits a state event for every id; used by the expiry tick and tab closes.
pub fn emit_states(app: &AppHandle, ids: &[String]) {
    for id in ids {
        emit_state(app, id);
    }
}

/// Brings the window to the front: restores it when minimized, and lifts it
/// above other windows for a moment, because Windows may refuse a plain
/// focus request from a background process.
fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_always_on_top(true);
        let _ = w.set_always_on_top(false);
        let _ = w.set_focus();
    }
}

const NO_POWERSHELL: &str = "no PowerShell found";

/// Opens a shell for a checked folder and tells the window to show the tab.
/// Returns the pty id. For a recipe that returns its result the shell starts
/// with the init of `shell_report`; every other tab starts plain.
fn open_tab(app: &AppHandle, id: &str, folder: &std::path::Path) -> Result<u32, String> {
    // Always PowerShell (pwsh, else powershell): the recipe quoting holds
    // only there. With neither, nothing opens and the caller refuses.
    let shell = crate::pty::approval_shell_here().ok_or_else(|| NO_POWERSHELL.to_owned())?;
    let returns = app
        .state::<Approvals>()
        .0
        .lock()
        .map(|m| m.returns_result(id))
        .unwrap_or(false);
    let nonce = if returns {
        shell_report::new_nonce()
    } else {
        None
    };
    let args = nonce
        .as_deref()
        .map(shell_report::shell_args)
        .unwrap_or_default();
    let sessions = app.state::<Sessions>();
    let spawned = sessions.spawn(
        app.clone(),
        Some(folder.to_string_lossy().into_owned()),
        Some(shell.to_owned()),
        &args,
        80,
        24,
    )?;
    let view = {
        let approvals = app.state::<Approvals>();
        let mut m = approvals.0.lock().map_err(|_| "approvals unavailable")?;
        m.bind_tab(id, spawned.id);
        if let Some(n) = &nonce {
            m.arm(id, n.clone());
        }
        m.view(id)
    };
    if let Some(bar) = view {
        let _ = app.emit(
            "approval-open",
            OpenBar {
                bar,
                tab: spawned.id,
                folder: spawned.folder.clone(),
                nonce,
                host: spawned.host,
            },
        );
    }
    show_window(app);
    keep_on_top_while_waiting(app);
    Ok(spawned.id)
}

/// Where an approved command is written to a shell: the command and a
/// carriage return, in one write. Callers pass only what `on_run_approved`
/// or `on_timed_run` produced. The one other writer of a command is
/// `tab_resume` in main.rs, which writes fixed text and a checked id.
fn run_in_tab(app: &AppHandle, tab: u32, command: &str) {
    let mut line = String::with_capacity(command.len() + 1);
    line.push_str(command);
    line.push('\r');
    if app.state::<Sessions>().write(tab, line.as_bytes()).is_err() {
        notice(app, "An approved command could not be sent to its tab.");
    }
}

// Windows only until item 10 of the macOS port list wires the pipe.
#[cfg_attr(not(windows), allow(dead_code))]
fn handle(app: &AppHandle, link: &LinkState, msg: Message) {
    let now = approval::now_ms();
    match msg {
        Message::Propose {
            id,
            sender_name,
            sender_kind,
            folder,
            command,
            recipe,
            choices,
            expires_at_ms,
            return_result,
        } => {
            let outcome = {
                let approvals = app.state::<Approvals>();
                let Ok(mut m) = approvals.0.lock() else {
                    return;
                };
                m.on_propose(ProposeIn {
                    id: id.clone(),
                    sender_name,
                    sender_kind,
                    folder,
                    command,
                    recipe,
                    choices,
                    expires_at_ms,
                    return_result,
                })
            };
            match outcome {
                ProposeOutcome::Duplicate => {}
                ProposeOutcome::Refused(reason) => {
                    let _ = link.send(&Message::Decision {
                        id,
                        choice: "deny".to_owned(),
                    });
                    notice(app, reason.message());
                }
                ProposeOutcome::Accepted { folder } => {
                    if let Err(why) = open_tab(app, &id, &folder) {
                        let failed = {
                            let approvals = app.state::<Approvals>();
                            approvals
                                .0
                                .lock()
                                .map(|mut m| m.on_spawn_failed(&id))
                                .unwrap_or(false)
                        };
                        if failed {
                            let _ = link.send(&Message::Decision {
                                id,
                                choice: "deny".to_owned(),
                            });
                        }
                        notice(
                            app,
                            if why == NO_POWERSHELL {
                                "A request to run a command was refused: PowerShell was not found."
                            } else {
                                "A request to run a command was refused: no shell could start."
                            },
                        );
                    }
                }
            }
        }
        Message::RunApproved {
            id,
            folder,
            command,
            label,
            return_result,
        } => {
            // One lock decides which path this is.
            enum Next {
                Proposal(Option<(u32, String)>),
                Timed(std::path::PathBuf),
                Refused,
            }
            let next = {
                let approvals = app.state::<Approvals>();
                let Ok(mut m) = approvals.0.lock() else {
                    return;
                };
                if m.knows(&id) {
                    Next::Proposal(m.on_run_approved(&id, &folder, &command, now, return_result))
                } else {
                    match m.on_timed_run(&id, &folder, &command, &label, return_result) {
                        Some(f) => Next::Timed(f),
                        None => Next::Refused,
                    }
                }
            };
            match next {
                Next::Proposal(Some((tab, cmd))) => {
                    run_in_tab(app, tab, &cmd);
                    crate::note_started(app, tab, &folder, &cmd);
                    emit_state(app, &id);
                }
                Next::Proposal(None) => emit_state(app, &id),
                Next::Timed(f) => match open_tab(app, &id, &f) {
                    Ok(tab) => {
                        run_in_tab(app, tab, &command);
                        crate::note_started(app, tab, &f.to_string_lossy(), &command);
                    }
                    Err(_) => notice(
                        app,
                        "A timed command did not run: PowerShell could not start.",
                    ),
                },
                Next::Refused => {
                    notice(app, "A request to run a command was refused: the folder or command is not allowed.");
                }
            }
        }
        Message::OpenTab { folder } => {
            // Same checks as `--dir`; a refused folder shows the notice and
            // opens no tab. Nothing is typed into the new tab.
            let item = crate::held_for_folder(&folder);
            if matches!(item, crate::Held::OpenTab(_)) {
                show_window(app);
            }
            crate::deliver(app, item);
        }
        Message::PhoneDecision { id, choice } => {
            let changed = app
                .state::<Approvals>()
                .0
                .lock()
                .map(|mut m| m.on_phone_decision(&id, &choice, now))
                .unwrap_or(false);
            if changed {
                emit_state(app, &id);
            }
        }
        Message::Withdraw { id } => {
            let changed = app
                .state::<Approvals>()
                .0
                .lock()
                .map(|mut m| m.on_withdraw(&id))
                .unwrap_or(false);
            if changed {
                emit_state(app, &id);
            }
        }
        other => {
            let _ = app.emit("agent-message", other);
        }
    }
}

/// Starts the one-second expiry tick.
pub fn start_ticker(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let changed = app
            .state::<Approvals>()
            .0
            .lock()
            .map(|mut m| m.tick(approval::now_ms()))
            .unwrap_or_default();
        emit_states(&app, &changed);
    });
}
