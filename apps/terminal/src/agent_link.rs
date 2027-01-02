//! The Terminal's link to the local Agent over the user-only pipe.
//!
//! One background thread connects and reconnects with backoff (1 s doubling
//! to 30 s) when the pipe drops or the Agent is not running. Propose,
//! RunApproved and Withdraw go to the approval machine (`approval.rs`) and
//! never to the window as raw messages; other messages go to the window as
//! the `agent-message` event. It is never fatal and never touches the Lab or
//! any network address.
//!
//! Nothing is written to an approval tab before the person's answer and the
//! Agent's RunApproved: then one write, the command and a carriage return.
//! Windows and macOS share all of it but the shell's name in the notices and
//! how the shell of a recipe's result tab starts (`shell_report`).

use crate::approval::{self, Approvals, ProposeIn, ProposeOutcome};
use crate::pty::Sessions;
use crate::shell_report;
use pipe::Backoff;
use pipe::Message;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

/// Whether the pipe is up now (the window asks once at load and then follows
/// the `agent-link` event), and the stream to write Decisions to.
#[derive(Clone, Default)]
pub struct LinkState {
    pub up: Arc<AtomicBool>,
    pub stream: Arc<Mutex<Option<Arc<pipe::transport::PipeStream>>>>,
}

impl LinkState {
    /// Sends one message to the Agent, if the pipe is up.
    pub fn send(&self, msg: &Message) -> Result<(), String> {
        let stream = self
            .stream
            .lock()
            .map_err(|_| "link unavailable".to_owned())?
            .clone()
            .ok_or_else(|| "The Agent is not connected.".to_owned())?;
        pipe::write_frame(&mut &*stream, msg).map_err(|_| "The Agent is not connected.".to_owned())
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

fn set(app: &AppHandle, state: &LinkState, connected: bool) {
    state.up.store(connected, Ordering::SeqCst);
    let _ = app.emit("agent-link", LinkEvent { connected });
    #[cfg(target_os = "macos")]
    crate::menu::link_is(app, connected);
}

pub fn start(app: AppHandle, state: LinkState) {
    std::thread::spawn(move || run(app, state));
}

fn run(app: AppHandle, state: LinkState) {
    use pipe::transport::{connect_client, pipe_name, sibling_exe};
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
    crate::windows::emit_front(
        app,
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
        let v = app.state::<crate::broadcast::Broadcast>().bar(v);
        let _ = app.emit("approval-state", v);
    }
    keep_on_top_while_waiting(app);
}

/// Keeps the window above other windows while a request waits in a bar, and
/// lets it drop back once none does. A short lift is not enough: a topmost
/// or full-screen window (a game launcher) covered the bar in a live test.
/// On air the window is never kept above (`front.rs`).
fn keep_on_top_while_waiting(app: &AppHandle) {
    let waiting = app
        .state::<Approvals>()
        .0
        .lock()
        .map(|m| m.waiting_tabs())
        .unwrap_or_default();
    crate::front::keep_on_top(app, &waiting);
}

/// Emits a state event for every id; used by the expiry tick and tab closes.
pub fn emit_states(app: &AppHandle, ids: &[String]) {
    for id in ids {
        emit_state(app, id);
    }
}

/// Brings the window to the front for a request: restores it when
/// minimized, and lifts it above other windows for a moment. On air it only
/// asks for attention (`front.rs`).
fn show_window(app: &AppHandle, tab: Option<u32>) {
    crate::front::bring(app, tab, true);
}

/// Why `open_tab` had no shell. It never goes to the Agent: a deny carries no
/// reason.
#[cfg(windows)]
const NO_POWERSHELL: &str = "no PowerShell found";
#[cfg(unix)]
const NO_POWERSHELL: &str = "no shell found";

/// Why `open_tab` opened nothing though a shell is there: no window's page
/// listens. Like the reason above, it never goes to the Agent.
const NO_WINDOW: &str = "no window listens";

/// The notices that name the shell.
#[cfg(windows)]
const SHELL_NOT_FOUND: &str = "A request to run a command was refused: PowerShell was not found.";
#[cfg(unix)]
const SHELL_NOT_FOUND: &str = "A request to run a command was refused: no shell was found.";
#[cfg(windows)]
const TIMED_NOT_RUN: &str = "A timed command did not run: PowerShell could not start.";
#[cfg(unix)]
const TIMED_NOT_RUN: &str = "A timed command did not run: no shell could start.";

/// Opens a shell for a checked folder and tells the window to show the tab.
/// Returns the pty id. For a recipe that returns its result the shell starts
/// with the init of `shell_report`; every other tab starts plain.
fn open_tab(app: &AppHandle, id: &str, folder: &std::path::Path) -> Result<u32, String> {
    // The tab is for the window that the person used last, read once. With
    // no window whose page listens nobody would see the tab or its bar, so
    // nothing opens and the caller refuses.
    let window = crate::windows::front(app).ok_or_else(|| NO_WINDOW.to_owned())?;
    // Always PowerShell (pwsh, else powershell) on Windows, and zsh, else
    // bash, on Unix: the recipe quoting holds only there. With neither,
    // nothing opens and the caller refuses.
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
    // zsh and bash take start files. With none written the tab starts plain
    // and sends nothing.
    #[cfg(unix)]
    let init = nonce.as_deref().and_then(|n| {
        let zdotdir = std::env::var_os("ZDOTDIR");
        shell_report::unix::start(shell, n, &std::env::temp_dir(), zdotdir).ok()
    });
    #[cfg(unix)]
    let nonce = nonce.filter(|_| init.is_some());
    #[cfg(unix)]
    let args = init
        .as_ref()
        .map(|i| i.args.clone())
        .unwrap_or_else(|| crate::pty::approval_args(shell));
    #[cfg(windows)]
    let args = nonce
        .as_deref()
        .map(shell_report::shell_args)
        .unwrap_or_else(|| crate::pty::approval_args(shell));
    let sessions = app.state::<Sessions>();
    #[cfg(windows)]
    let spawned = sessions.spawn(
        app.clone(),
        Some(window.as_str()),
        Some(folder.to_string_lossy().into_owned()),
        Some(shell.to_owned()),
        &args,
        80,
        24,
    )?;
    #[cfg(unix)]
    let spawned = sessions.spawn_with(
        app.clone(),
        Some(window.as_str()),
        Some(folder.to_string_lossy().into_owned()),
        Some(shell.to_owned()),
        &args,
        init,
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
        // To the window that got the tab, and to no other.
        crate::windows::emit_tab(
            app,
            spawned.id,
            "approval-open",
            OpenBar {
                bar: app.state::<crate::broadcast::Broadcast>().bar(bar),
                tab: spawned.id,
                folder: spawned.folder.clone(),
                nonce,
                host: spawned.host,
            },
        );
    }
    show_window(app, Some(spawned.id));
    keep_on_top_while_waiting(app);
    Ok(spawned.id)
}

/// Where an approved command is written to a shell: the command and a
/// carriage return, in one write. Callers pass only what `on_run_approved`
/// or `on_timed_run` produced. The two other writers of a command are
/// `tab_resume` and `tab_reopen` in main.rs, which write the same fixed text
/// and a checked id with `send_line`.
fn run_in_tab(app: &AppHandle, tab: u32, command: &str) {
    if send_line(&app.state::<Sessions>(), tab, command).is_err() {
        notice(app, "An approved command could not be sent to its tab.");
    }
}

/// The write of `run_in_tab`, apart so a test can give it a real pty.
pub(crate) fn send_line(sessions: &Sessions, tab: u32, command: &str) -> Result<(), String> {
    let mut line = String::with_capacity(command.len() + 1);
    line.push_str(command);
    line.push('\r');
    sessions.write(tab, line.as_bytes())
}

/// The smoke run's stand-in for a frame from the Agent (`smoke_mac.rs`): the
/// message goes to the handler that the pipe's reader calls.
#[cfg(all(debug_assertions, target_os = "macos"))]
pub(crate) fn smoke_deliver(app: &AppHandle, msg: Message) {
    let link = app.state::<LinkState>().inner().clone();
    handle(app, &link, msg);
}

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
                                SHELL_NOT_FOUND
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
                    Err(_) => notice(app, TIMED_NOT_RUN),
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
                show_window(app, None);
            }
            crate::deliver(app, vec![item]);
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

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::*;

    /// The source without white space, up to its tests.
    fn code(source: &str) -> String {
        let source = source.replace("\r\n", "\n");
        let end = source
            .find("\n#[cfg(test)]\nmod tests {")
            .expect("the source has tests");
        source[..end].split_whitespace().collect()
    }

    /// The writes to a tab's shell, in all of the program: the approved line,
    /// Resume in a tab of its own, what the person types or pastes, Quote to
    /// tab, and the one line of an agent tab, which has no line end
    /// (`agent_tab.rs`). A new one must say what guards it.
    #[test]
    fn an_approved_line_has_one_writer_and_two_callers() {
        let link = code(include_str!("agent_link.rs"));
        assert_eq!(link.matches(".write(").count(), 1);
        assert!(link.contains(
            "letmutline=String::with_capacity(command.len()+1);line.push_str(command);\
             line.push('\\r');sessions.write(tab,line.as_bytes())}"
        ));
        assert_eq!(link.matches("send_line(").count(), 2);
        assert_eq!(link.matches("run_in_tab(").count(), 3);
        // Only what the machine handed out, or a run it just accepted as
        // timed.
        assert!(link.contains("Next::Proposal(Some((tab,cmd)))=>{run_in_tab(app,tab,&cmd);"));
        assert!(link.contains("Next::Timed(f)=>matchopen_tab(app,&id,&f){Ok(tab)=>{run_in_tab("));
        assert!(link.contains("matchm.on_timed_run(&id,&folder,&command,&label,return_result)"));
        // Opening the tab writes nothing.
        let open = &link[link.find("fnopen_tab(").unwrap()..link.find("fnrun_in_tab(").unwrap()];
        assert!(!open.contains("run_in_tab") && !open.contains(".write"));
        assert!(open.contains(".unwrap_or_else(||crate::pty::approval_args(shell));"));

        let main = code(include_str!("main.rs"));
        assert_eq!(main.matches(".write(").count(), 3);
        for write in [
            "sessions.write(id,data.as_bytes())",
            ".write(id,made.text.as_bytes())",
            ".write(id,line.as_bytes())",
        ] {
            assert!(main.contains(write), "{write}");
        }
        // Resume's line, which is fixed text, and the same line for a tab
        // of the last run (`reopen.rs`).
        assert_eq!(main.matches("send_line(").count(), 2);
        assert!(main.contains("agent_link::send_line(&sessions,spawned.id,&command)"));
        assert!(main.contains("agent_link::send_line(&sessions,spawned.id,&line)"));
    }

    /// The approved line is written as it is, so each of the person's
    /// writes asks the machine first, and writes nothing under a waiting bar:
    /// the keys, a quote, and the one line of an agent tab.
    #[test]
    fn the_persons_writes_ask_before_they_reach_a_shell() {
        let main = code(include_str!("main.rs"));
        for guarded in [
            ".may_type(id);if!free{returnOk(());}}sessions.write(id,data.as_bytes())",
            ".may_type(id);if!free{returnErr(approval::TYPING_HELD.to_owned());}\
             sessions.write(id,made.text.as_bytes())",
            ".may_type(id);if!free{returnErr(approval::TYPING_HELD.to_owned());}\
             sessions.write(id,line.as_bytes())",
        ] {
            assert!(main.contains(guarded), "{guarded}");
        }
        assert_eq!(main.matches(".may_type(").count(), 3);
        assert!(!main.contains("on_typed("));
        // The bar says so while it waits for the person.
        let ui = include_str!("../ui/main.js");
        assert!(ui.contains(r#"div("ap-typing", "Typing in this tab is off until you answer.")"#));
        assert!(ui.contains(r#"bar.typingEl.hidden = s !== "proposed";"#));
    }

    #[test]
    fn a_request_with_no_shell_is_denied_and_says_so() {
        let link = code(include_str!("agent_link.rs"));
        assert!(link.contains(
            "letshell=crate::pty::approval_shell_here().ok_or_else(||NO_POWERSHELL.to_owned())?;"
        ));
        assert!(link.contains(
            "iffailed{let_=link.send(&Message::Decision{id,choice:\"deny\".to_owned(),});}\
             notice(app,ifwhy==NO_POWERSHELL{SHELL_NOT_FOUND}else{"
        ));
        // Windows's words stay; a Mac's name no PowerShell.
        for words in [
            "\"no PowerShell found\"",
            "\"A request to run a command was refused: PowerShell was not found.\"",
            "\"A timed command did not run: PowerShell could not start.\"",
        ] {
            let words: String = words.split_whitespace().collect();
            assert!(link.contains(&words), "{words}");
        }
        #[cfg(unix)]
        assert_eq!(
            (NO_POWERSHELL, SHELL_NOT_FOUND, TIMED_NOT_RUN),
            (
                "no shell found",
                "A request to run a command was refused: no shell was found.",
                "A timed command did not run: no shell could start.",
            )
        );
    }

    /// A click of the person on a button is the only approval the page has:
    /// no key of either platform's table, no script and no focus on a button.
    #[test]
    fn the_page_approves_only_by_a_persons_click() {
        let keys = include_str!("../ui/keys.js").to_ascii_lowercase();
        assert!(!keys.contains("approv") && !keys.contains("decide") && !keys.contains("enter"));
        let js: String = include_str!("../ui/main.js").split_whitespace().collect();
        assert_eq!(js.matches("approval_decide").count(), 1);
        assert!(js.contains(
            "b.addEventListener(\"click\",function(e){\
             //Arealpointerclick,orEnterorSpaceonabuttontheperson\
             //reachedwithTab.Ascriptedclickeventisnottrusted.\
             if(!e.isTrusted||bar.buttons[0].disabled)return;setDisabled(bar,true);\
             invoke(\"approval_decide\","
        ));
        assert!(!js.contains(".click()") && !js.contains("autofocus"));
        assert!(!js.contains("dispatchEvent"));
        // The bar takes the focus, never one of its buttons.
        assert!(!js.contains("b.focus(") && !js.contains("].focus("));
        assert!(js.contains("if(tab.bar&&tab.bar.pending)tab.bar.el.focus();elsetab.term.focus();"));
        // What the bar shows is the machine's own command, as text.
        assert!(js.contains("cmd.textContent=view.command;"));
        // The marks are the machine's runs, each set as text: no markup.
        assert!(js.contains(
            "varmark=document.createElement(\"span\");mark.className=\"ap-odd\";\
             mark.textContent=p.text;cmd.appendChild(mark);"
        ));
        assert!(js.contains("cmd.appendChild(document.createTextNode(p.text));"));
        assert!(js.contains("if(odd){el.appendChild(div(\"ap-odd-note\","));
        assert!(!js.contains("innerHTML"));
    }
}
