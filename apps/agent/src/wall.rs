//! The app's side of the lane switch (`lane.rs` has the rule and the order):
//! what a person's click does to this process, what the Status view shows of
//! it, and the restart.
//!
//! The restart starts this same program, the Agent's own and never the outer
//! app, and then exits as Quit does. The new process gets a pipe as its
//! standard input and builds nothing until the old one is gone ([`wait_for_old`]).
//! The system closes the old end of that pipe when the old process ends,
//! however it ends, so no time is guessed. Then the single-instance lock and
//! the pipe lock are free, and the sessions' watchers have seen their own
//! pipes close.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::activity_log::{ActivityLog, Event};
use crate::lane::{Acts, Chooser, Click, Next, Shown, Switch};
use crate::sessions::Sessions;
use crate::startup::{AUTOSTART_ARG, SHOW_STATUS_ARG};
use crate::tray::{self, View};
use crate::ConnectionSlot;

/// The first argument of a restarted process. It waits for the old one, and no
/// update is installed at that start (`updater.rs`).
pub const AFTER_RESTART_ARG: &str = "--after-restart";

/// The arguments of a restart: quiet like a login start, with the Status view
/// shown once it is up.
const RESTART_ARGS: [&str; 3] = [AFTER_RESTART_ARG, AUTOSTART_ARG, SHOW_STATUS_ARG];

fn running(app: &AppHandle) -> usize {
    app.try_state::<Arc<Sessions>>().map_or(0, |s| s.running())
}

/// A person's click, from the menu item (`tray.rs`) or from the Status view
/// (`lib.rs`). Nothing else calls this: the pins in `lane.rs` hold the list.
pub fn press(app: &AppHandle, click: Click) {
    let Some(switch) = app.try_state::<Arc<Switch>>() else {
        return;
    };
    let view = app.state::<Chooser>().view();
    match switch.clicked(click, view, running(app)) {
        Next::Nothing => {}
        Next::Show => tray::show_view(app, View::Status),
        Next::Run(to) => {
            // Off the window's thread: stopping sessions can take seconds.
            let (switch, acts) = (Arc::clone(switch.inner()), AppActs(app.clone()));
            std::thread::spawn(move || switch.run(to, &acts));
        }
    }
}

/// The question of the switch, when it is up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Question {
    text: String,
    /// The words of the button that does it.
    yes: &'static str,
    /// Whether the two caution lines of the page show with it.
    caution: bool,
}

/// What the Status view shows of the wall. Every text is set with textContent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WallView {
    state: &'static str,
    /// The switch, when there is one to click.
    button: Option<&'static str>,
    question: Option<Question>,
    damaged: bool,
    note: Option<&'static str>,
}

/// The Status view's state line in the local lane. The wall is the Agent's:
/// a Claude Code session with its own Lab connector is not behind it.
const LOCAL_STATE: &str = "Wall up. The Agent sends nothing to the Lab.";

fn stops(running: usize) -> Option<String> {
    match running {
        0 => None,
        1 => Some("1 session will stop.".to_owned()),
        n => Some(format!("{n} sessions will stop.")),
    }
}

fn view(shown: Shown, asking: bool, note: Option<&'static str>, running: usize) -> WallView {
    let menu = tray::lane_menu(shown);
    let question = match shown {
        Shown::Lab if asking => Some(Question {
            text: match stops(running) {
                Some(stops) => format!("{stops} Put the wall up?"),
                None => "Put the wall up?".to_owned(),
            },
            yes: "Put the wall up",
            caution: false,
        }),
        Shown::Local if asking => {
            let ask = "Connect this machine to the Lab?";
            Some(Question {
                text: match stops(running) {
                    Some(stops) => format!("{stops} {ask}"),
                    None => ask.to_owned(),
                },
                yes: "Take the wall down",
                caution: true,
            })
        }
        _ => None,
    };
    WallView {
        // The view has room to say what the wall means. The menu does not.
        state: if shown == Shown::Local {
            LOCAL_STATE
        } else {
            menu.state
        },
        // The first-run question has its own buttons.
        button: matches!(shown, Shown::Lab | Shown::Local).then_some(menu.switch),
        question,
        damaged: shown == Shown::Damaged,
        note,
    }
}

/// [`view`] of the running app.
pub fn status(app: &AppHandle) -> Option<WallView> {
    let switch = app.try_state::<Arc<Switch>>()?;
    let shown = switch.shown(app.state::<Chooser>().view());
    Some(view(shown, switch.asking(), switch.note(), running(app)))
}

/// The running app, for [`Switch::run`].
struct AppActs(AppHandle);

impl Acts for AppActs {
    fn stop_sessions(&self) {
        if let Some(s) = self.0.try_state::<Arc<Sessions>>() {
            s.stop_all();
        }
        tray::set_sessions(&self.0, 0);
    }

    fn end_connection(&self) {
        self.0.state::<ConnectionSlot>().stop();
    }

    fn restart(&self) -> io::Result<()> {
        restart(&self.0)
    }

    fn quit(&self) {
        stopped(&self.0);
        self.0.exit(0);
    }

    fn tell(&self) {
        tray::show_view(&self.0, View::Status);
    }
}

fn stopped(app: &AppHandle) {
    if let Some(log) = app.try_state::<Arc<ActivityLog>>() {
        log.record(&Event::Stopped);
    }
}

/// Starts this program again and ends this process. An error means that
/// nothing was started and this process goes on.
pub(crate) fn restart(app: &AppHandle) -> io::Result<()> {
    spawn_again(&std::env::current_exe()?)?;
    stopped(app);
    app.exit(0);
    Ok(())
}

/// Starts `program` with the arguments of a restart, waiting on this process.
/// The caller then ends: the new process does nothing before that.
pub fn spawn_again(program: &Path) -> io::Result<()> {
    let mut command = Command::new(program);
    command
        .args(RESTART_ARGS)
        .stdin(Stdio::piped())
        .stdout(Stdio::null());
    // A group of its own: when a job of launchd ends (the login start), launchd
    // kills what is left in the job's group.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn()?;
    // Never closed here: the system closes it when this process ends.
    std::mem::forget(child.stdin.take());
    Ok(())
}

/// Whether a start with these arguments came from [`spawn_again`].
fn after_restart<S: AsRef<str>>(args: &[S]) -> bool {
    args.get(1).is_some_and(|a| a.as_ref() == AFTER_RESTART_ARG)
}

/// In a restarted process: returns when the old one is gone. In any other it
/// returns at once. `args` are the program's, its own name first.
pub fn wait_for_old<S: AsRef<str>>(args: &[S]) {
    if !after_restart(args) {
        return;
    }
    // SAFETY: getppid takes nothing and cannot fail.
    #[cfg(unix)]
    let old = unsafe { libc::getppid() };
    // Opened before the read: this process then holds the old one itself, and
    // not only its id, which the system may give to another process later.
    #[cfg(windows)]
    let old = old::find();
    // Nothing is written to it: it ends when the old process does.
    let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
    // The system closes a process's files one by one, the locks among them.
    // It gives the children away only after the last one. So this wait is for
    // that, and it is over at once or in a moment.
    // SAFETY: getppid takes nothing and cannot fail.
    #[cfg(unix)]
    while old > 1 && unsafe { libc::getppid() } == old {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Windows closes them one by one too, the single-instance name and the
    // Terminal's pipe among them, and signals the process after the last one.
    #[cfg(windows)]
    if let Some(old) = &old {
        old::gone(old, old::CAP_MS);
    }
}

/// The process that started this one, on Windows.
///
/// A restarted Agent that builds while the old one still holds its names goes
/// wrong with no word to the person. The pipe's name is taken, and the Agent
/// runs with no pipe for the Terminal. Or the single-instance plugin finds the
/// old name: it ends the new process when the old window is still there, and
/// else the new one runs with no guard against a second start. The system
/// does not say in which order it closes what a process held, so the pipe on
/// standard input alone does not tell that these are free.
#[cfg(windows)]
mod old {
    use windows_sys::Win32::Foundation::{
        CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, GetProcessTimes, OpenProcess, WaitForSingleObject,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };

    /// The longest wait for the end of the old process, in milliseconds. It
    /// starts when the old process has closed the pipe, so only the system's
    /// own last steps are left. After it the Agent starts as it did before.
    pub const CAP_MS: u32 = 5_000;

    /// An open handle. Closed when dropped.
    pub struct Open(HANDLE);

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: the handle is open and this is its only owner.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// The id of the process that started this one, as the system wrote it
    /// down then. That process can be gone, and its id in use again.
    pub fn parent_id() -> Option<u32> {
        // SAFETY: the call takes nothing and cannot fail.
        let me = unsafe { GetCurrentProcessId() };
        // SAFETY: the call takes two numbers.
        let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if list == INVALID_HANDLE_VALUE {
            return None;
        }
        let list = Open(list);
        // SAFETY: the struct is plain numbers and a name: all zero is valid.
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        // SAFETY: the list is open and `entry` has its size set.
        let mut more = unsafe { Process32FirstW(list.0, &mut entry) };
        while more != 0 {
            if entry.th32ProcessID == me {
                let parent = entry.th32ParentProcessID;
                return (parent != 0 && parent != me).then_some(parent);
            }
            // SAFETY: as above.
            more = unsafe { Process32NextW(list.0, &mut entry) };
        }
        None
    }

    /// Opens a process to wait for it and to read when it started. Nothing
    /// more can be done with this handle.
    pub fn open(id: u32) -> Option<Open> {
        let rights = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
        // SAFETY: the call takes three numbers.
        let handle = unsafe { OpenProcess(rights, 0, id) };
        (!handle.is_null()).then(|| Open(handle))
    }

    /// When a process started, in the system's own count.
    fn started(handle: HANDLE) -> Option<u64> {
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut start, mut end, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the handle is open and the four places are this function's.
        let ok = unsafe { GetProcessTimes(handle, &mut start, &mut end, &mut kernel, &mut user) };
        (ok != 0).then(|| u64::from(start.dwHighDateTime) << 32 | u64::from(start.dwLowDateTime))
    }

    /// Whether `process` started before this one. A process that got the id
    /// of the old one started later, so it is never waited for.
    pub fn older(process: &Open) -> bool {
        // SAFETY: the call takes nothing and gives a handle that is not closed.
        let me = unsafe { GetCurrentProcess() };
        matches!((started(process.0), started(me)), (Some(theirs), Some(ours)) if theirs < ours)
    }

    /// The process that started this one, when it is still that process.
    pub fn find() -> Option<Open> {
        parent_id().and_then(open).filter(older)
    }

    /// Waits for the end of `process`, for `cap_ms` at most. True when it
    /// ended: the system has then closed everything that it held.
    pub fn gone(process: &Open, cap_ms: u32) -> bool {
        // SAFETY: the handle is open and has the right to wait.
        unsafe { WaitForSingleObject(process.0, cap_ms) == WAIT_OBJECT_0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(shown: Shown, running: usize) -> Option<String> {
        view(shown, true, None, running).question.map(|q| q.text)
    }

    #[test]
    fn the_status_view_shows_the_menu_words_and_one_switch() {
        for (shown, button) in [
            (Shown::Lab, Some("Put the wall up")),
            (Shown::Local, Some("Take the wall down…")),
            (Shown::Ask, None),
            (Shown::Damaged, None),
        ] {
            let v = view(shown, false, None, 2);
            // The local lane's line says what the wall means, once.
            let state = if shown == Shown::Local {
                "Wall up. The Agent sends nothing to the Lab."
            } else {
                tray::lane_menu(shown).state
            };
            assert_eq!(v.state, state);
            assert_eq!(v.button, button, "{shown:?}");
            // The switch is the menu's, word for word.
            if let Some(button) = button {
                assert_eq!(button, tray::lane_menu(shown).switch);
            }
            assert_eq!(v.question, None, "{shown:?}");
            assert_eq!(v.damaged, shown == Shown::Damaged, "{shown:?}");
        }
        assert_eq!(view(Shown::Lab, false, Some("x"), 0).note, Some("x"));
    }

    #[test]
    fn the_question_names_the_sessions_that_stop() {
        assert_eq!(
            text(Shown::Lab, 2).unwrap(),
            "2 sessions will stop. Put the wall up?"
        );
        assert_eq!(
            text(Shown::Lab, 1).unwrap(),
            "1 session will stop. Put the wall up?"
        );
        // The last session ended while the question was up.
        assert_eq!(text(Shown::Lab, 0).unwrap(), "Put the wall up?");
        assert_eq!(
            text(Shown::Local, 0).unwrap(),
            "Connect this machine to the Lab?"
        );
        assert_eq!(
            text(Shown::Local, 3).unwrap(),
            "3 sessions will stop. Connect this machine to the Lab?"
        );
        assert_eq!(text(Shown::Ask, 1), None);
        assert_eq!(text(Shown::Damaged, 1), None);
    }

    #[test]
    fn only_the_way_down_carries_the_caution() {
        let up = view(Shown::Lab, true, None, 1).question.unwrap();
        assert!(!up.caution);
        assert_eq!(up.yes, "Put the wall up");
        let down = view(Shown::Local, true, None, 0).question.unwrap();
        assert!(down.caution);
        assert_eq!(down.yes, "Take the wall down");
    }

    #[test]
    fn a_restart_is_known_by_its_first_argument_only() {
        assert_eq!(
            RESTART_ARGS,
            ["--after-restart", "--autostart", "--show-status"]
        );
        assert!(after_restart(&["agent", "--after-restart"]));
        for args in [
            vec!["agent"],
            vec!["agent", "--autostart"],
            vec!["agent", "--autostart", "--after-restart"],
            vec!["--after-restart"],
        ] {
            assert!(!after_restart(&args), "{args:?}");
        }
        // No wait, and so no read of standard input, for any other start.
        wait_for_old(&["agent", "--autostart"]);
    }

    /// This test program in list mode: it prints its test names and ends.
    #[cfg(windows)]
    fn short_lived() -> std::process::Child {
        Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn a_process_finds_the_one_that_started_it() {
        let parent = old::parent_id().expect("the test runner");
        assert_ne!(parent, std::process::id());
        // The runner started before this process and is still there.
        assert!(old::find().is_some());
    }

    /// The system can give the id of the old process to a new one. A new one
    /// started later, and a restarted Agent must not wait for it.
    #[cfg(windows)]
    #[test]
    fn a_process_that_started_later_is_not_the_old_one() {
        let mut child = short_lived();
        let later = old::open(child.id()).expect("the child");
        assert!(!old::older(&later));
        let me = old::open(std::process::id()).expect("this process");
        assert!(!old::older(&me));
        child.wait().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn the_wait_ends_with_the_process_or_at_the_cap() {
        let me = old::open(std::process::id()).expect("this process");
        assert!(!old::gone(&me, 20));
        let mut child = short_lived();
        let ended = old::open(child.id()).expect("the child");
        assert!(old::gone(&ended, 60_000));
        child.wait().unwrap();
    }
}

/// These read the source, so they run on every platform.
#[cfg(test)]
mod pin_tests {
    fn source() -> String {
        let src = include_str!("wall.rs").replace("\r\n", "\n");
        src[..src.find("\n#[cfg(test)]\nmod tests {").unwrap()].to_owned()
    }

    fn function<'a>(code: &'a str, head: &str) -> &'a str {
        let start = code.find(head).expect(head);
        let indent = &code[code[..start].rfind('\n').map_or(0, |i| i + 1)..start];
        let close = format!("\n{indent}}}\n");
        &code[start..start + code[start..].find(&close).expect(head)]
    }

    /// The hand-over: the new process holds a pipe that only the end of this
    /// one closes, and launchd does not take it with this one's group.
    #[test]
    fn the_new_process_waits_on_a_pipe_and_leaves_the_group() {
        let code = source();
        let spawn = function(&code, "pub fn spawn_again(");
        for needle in [
            ".stdin(Stdio::piped())",
            "process_group(&mut command, 0)",
            "std::mem::forget(child.stdin.take());",
        ] {
            assert!(spawn.contains(needle), "{needle}");
        }
        // One program, this one, with no shell and nothing from outside.
        assert_eq!(code.matches("Command::new(").count(), 1);
        assert!(spawn.contains("Command::new(program)"));
        assert!(code.contains("spawn_again(&std::env::current_exe()?)?;"));
    }

    #[test]
    fn the_app_stops_sessions_and_the_connection_as_quit_does() {
        let code = source();
        assert!(function(&code, "fn stop_sessions(").contains("s.stop_all();"));
        assert!(function(&code, "fn end_connection(").contains("state::<ConnectionSlot>().stop();"));
        assert!(function(&code, "fn quit(").contains("self.0.exit(0);"));
    }

    /// On Windows the pipe closes while the old process still holds other
    /// things. The handle is taken before the read and waited for after it.
    #[test]
    fn a_restarted_agent_waits_for_the_old_process_itself() {
        let code = source();
        let wait = function(&code, "pub fn wait_for_old<");
        let find = wait.find("let old = old::find();").expect("the handle");
        let read = wait.find("io::copy(").expect("the read");
        let gone = wait.find("old::gone(old, old::CAP_MS);").expect("the wait");
        assert!(find < read && read < gone);
        assert!(function(&code, "pub fn find(").contains(".filter(older)"));
    }

    /// The wait comes before the app, its single instance and its pipe.
    #[test]
    fn a_restarted_agent_builds_nothing_before_the_old_one_is_gone() {
        let lib = include_str!("lib.rs").replace("\r\n", "\n");
        let run = &lib[lib.find("\npub fn run()").unwrap()..];
        let wait = run.find("wall::wait_for_old(&args);").expect("the wait");
        assert!(wait < run.find("tauri::Builder::default()").unwrap());
    }
}
