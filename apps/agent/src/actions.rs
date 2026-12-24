//! The actions (build plan B6, then proposeCommand and runRecipe in
//! `propose.rs`).
//!
//! Every command is checked here before anything happens on the desktop:
//! 1. The action is one the Agent runs and the Lab-stamped sender kind is in
//!    this machine's policy. Nothing can approve past this.
//! 2. The arguments: text is cleaned to plain text, a path goes through the
//!    policy's path checks (text first, then links resolved) before any use.
//! 3. The policy check: the action is on for the sender kind, and the path is
//!    inside an allowed folder. For openFile and openTerminal, a refusal here
//!    opens the approval bar (`approval.rs`) when approvals are set up.
//! 4. Only then the desktop is asked to act, through [`Desktop`], so tests
//!    never touch the real desktop.
//!
//! A refusal goes back to the sender as `rejected` with a fixed reason that
//! never repeats the path or the payload.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use pipe::Message;
use serde_json::Value;

use crate::activity_log::{ActivityLog, CommandId, CommandKind, Event, Outcome};
use crate::approval::{self, Ask, Choice, RateLimit};
use crate::approval_history;
use crate::connection::{Command, Executor, Reply};
use crate::missed::{self, Missed};
use crate::pipe_hub::Terminal;
use crate::policy::{Loaded, PathKind, Placed, Refusal};
use crate::propose::{Proposals, ENSURE_WAIT};
use crate::report;
use crate::settings::{self, Grant};

/// How long the Lab's blocking askUser call waits, counted from the send.
pub const LAB_ASK_WAIT: Duration = Duration::from_secs(60);
/// How long a question waits for an answer, counted from when the Agent
/// takes it. Shorter than [`LAB_ASK_WAIT`], so "[no response]" reaches a
/// waiting caller before the Lab's own call gives up: the 3 s poll and the
/// report back both happen inside the Lab's 60 s.
pub const ASK_TIMEOUT: Duration = Duration::from_secs(50);
/// The answer sent when nobody answered in time.
pub const NO_RESPONSE: &str = "[no response]";
/// A toast holds at most five buttons.
pub const MAX_OPTIONS: usize = 5;

/// File types the default app may open. Anything else could be a program or
/// a script (an .exe, a .bat, a .py whose default app is Python), so it opens
/// only in VS Code, which edits a file and never runs it.
pub const DEFAULT_APP_TYPES: [&str; 17] = [
    "md", "markdown", "txt", "log", "csv", "tsv", "json", "yaml", "yml", "toml", "pdf", "png",
    "jpg", "jpeg", "gif", "webp", "bmp",
];

/// What the desktop does once a command has passed every check.
pub trait Desktop: Send + Sync {
    fn notify(&self, title: &str, body: &str) -> Result<(), String>;
    /// Asks a question. With options, the answer is one of them. `None` when
    /// nobody answered in time.
    fn ask(
        &self,
        title: &str,
        question: &str,
        options: &[String],
        timeout: Duration,
    ) -> Result<Option<String>, String>;
    fn open_default(&self, file: &Path) -> Result<(), String>;
    /// Errors when VS Code is not installed.
    fn open_in_vscode(&self, file: &Path, line: Option<u32>) -> Result<(), String>;
    fn open_terminal(&self, folder: &Path) -> Result<(), String>;
    /// Announces a stored report: a toast whose click opens it in the
    /// report window.
    fn announce_report(&self, title: &str, body: &str, report_id: &str) -> Result<(), String>;
    /// A toast that says a prompt was missed; a click opens the Missed view.
    fn announce_missed(&self, _title: &str, _body: &str) -> Result<(), String> {
        Ok(())
    }
    /// What the person typed into the last free-text question that ran out
    /// of time, taken once.
    fn take_missed_draft(&self) -> Option<String> {
        None
    }
    /// Time since the last keyboard or mouse input. Zero when unknown.
    fn idle_time(&self) -> Duration {
        Duration::ZERO
    }
}

/// What the approval bar needs beyond the desktop: where policy.json lives,
/// the profile (for the broad-folder rule), the log, the cap on prompts and
/// the one-prompt-at-a-time turn.
pub struct Approvals {
    home: PathBuf,
    profile: PathBuf,
    log: Option<Arc<ActivityLog>>,
    limit: RateLimit,
    turn: Mutex<()>,
}

impl Approvals {
    pub fn new(home: PathBuf, profile: PathBuf, log: Option<Arc<ActivityLog>>) -> Self {
        Self {
            home,
            profile,
            log,
            limit: RateLimit::default(),
            turn: Mutex::new(()),
        }
    }
}

/// Text fit to show a person: no control or invisible format characters, no
/// markdown link pair, one line, at most `max` characters.
pub fn display_text(raw: &str, max: usize) -> String {
    let invisible = |c: char| {
        c.is_control()
            || matches!(c,
                '\u{00AD}' | '\u{061C}' | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}')
    };
    let spaced: String = raw
        .chars()
        .map(|c| if invisible(c) { ' ' } else { c })
        .collect();
    let joined = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.replace("](", "] (").chars().take(max).collect()
}

/// The sender in fixed words, plus the Lab's label for it when there is one.
/// The kind words come first so a label cannot pose as another kind.
pub fn sender_words(command: &Command) -> String {
    let kind = match command.sender_kind.as_str() {
        "oauth" => "connected app",
        "agent" => "agent key",
        _ => "unknown sender",
    };
    let name = display_text(&command.sender_name, 60);
    if name.is_empty() {
        kind.to_owned()
    } else {
        format!("{name} ({kind})")
    }
}

/// `C:\x` for `\\?\C:\x`. Canonical paths come back in the long form, which
/// some programs do not take. A `\\?\UNC\` path is never stripped (and never
/// gets here: the policy refuses network paths).
pub fn plain_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

pub(crate) fn refused(reason: &str) -> Reply {
    Reply {
        outcome: Outcome::Refused,
        response: format!("Refused: {reason}."),
    }
}

fn failed(what: &str) -> Reply {
    // The desktop's error text can name a path; it stays on the machine.
    Reply {
        outcome: Outcome::Failed,
        response: format!("{what} did not work on this machine."),
    }
}

pub(crate) fn answered(text: &str) -> Reply {
    Reply {
        outcome: Outcome::Answered,
        response: text.to_owned(),
    }
}

/// The executor with the four actions.
pub struct Actions {
    pub(crate) policy: Arc<RwLock<Loaded>>,
    pub(crate) desktop: Arc<dyn Desktop>,
    approvals: Option<Approvals>,
    reports: Option<Reports>,
    missed: Option<Arc<Missed>>,
    pub(crate) proposals: Option<Proposals>,
    terminal_route: Option<TerminalRoute>,
}

/// How openTerminal reaches the 626 Labs Terminal: the pipe link, and a check
/// for `terminal.exe` beside this exe (a closure so tests can set it).
pub struct TerminalRoute {
    terminal: Arc<dyn Terminal>,
    installed: Box<dyn Fn() -> bool + Send + Sync>,
}

impl TerminalRoute {
    pub fn new(
        terminal: Arc<dyn Terminal>,
        installed: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            terminal,
            installed: Box::new(installed),
        }
    }
}

/// Where reports are kept, and their cap per sender kind.
pub struct Reports {
    home: PathBuf,
    limit: RateLimit,
}

/// Reports a minute per sender kind (report viewer spec).
pub const REPORTS_PER_MINUTE: usize = 10;

impl Reports {
    pub fn new(home: PathBuf) -> Self {
        Self {
            home,
            limit: RateLimit::new(REPORTS_PER_MINUTE),
        }
    }
}

impl Actions {
    /// No approval bar: every policy refusal is final.
    pub fn new(policy: Arc<RwLock<Loaded>>, desktop: Arc<dyn Desktop>) -> Self {
        Self {
            policy,
            desktop,
            approvals: None,
            reports: None,
            missed: None,
            proposals: None,
            terminal_route: None,
        }
    }

    /// Lets openTerminal open a tab in the 626 Labs Terminal when it sits
    /// beside this exe. Without it, openTerminal always uses Windows Terminal.
    pub fn with_terminal_route(mut self, route: TerminalRoute) -> Self {
        self.terminal_route = Some(route);
        self
    }

    /// Turns on proposeCommand and runRecipe (`propose.rs`). Without it both
    /// are refused.
    pub fn with_proposals(mut self, proposals: Proposals) -> Self {
        self.proposals = Some(proposals);
        self
    }

    /// Records missed prompts and announces them.
    pub fn with_missed(mut self, missed: Arc<Missed>) -> Self {
        self.missed = Some(missed);
        self
    }

    /// Stores a missed prompt and shows the toast. Never fails the command.
    pub(crate) fn record_missed(&self, entry: missed::Entry, draft: Option<String>) {
        let Some(m) = &self.missed else { return };
        let what = if entry.kind == missed::QUESTION {
            "a question"
        } else {
            "an approval prompt"
        };
        let title = format!("You missed {what} from {}", entry.sender);
        if m.add(entry, draft).is_ok() {
            let _ = self
                .desktop
                .announce_missed(&title, "Open Missed to see it.");
        }
    }

    pub fn with_approvals(mut self, approvals: Approvals) -> Self {
        self.approvals = Some(approvals);
        self
    }

    pub fn with_reports(mut self, reports: Reports) -> Self {
        self.reports = Some(reports);
        self
    }

    /// The path checks. A path outside the allowed folders comes back as
    /// [`Placed::Outside`]; [`Actions::clear`] decides whether it may run.
    fn place(&self, raw: &Value, kind: PathKind) -> Result<Placed, Reply> {
        let Some(raw) = raw.as_str() else {
            return Err(refused("the command needs args.path"));
        };
        let policy = self.policy.read().unwrap();
        match policy.policy().place_path(raw, kind) {
            Ok(Placed::Inside(p)) => Ok(Placed::Inside(plain_path(&p))),
            Ok(Placed::Outside(p)) => Ok(Placed::Outside(plain_path(&p))),
            Err(r) => Err(refused(r.reason())),
        }
    }

    /// The folder check for openFile and openTerminal. A path inside an
    /// allowed folder runs. A real path outside opens the approval bar, when
    /// it is set up. Ok holds a note for the reply ("" when nothing was
    /// asked). An action turned off never gets here: `run` refused it.
    fn clear(&self, c: &Command, placed: &Placed, kind: PathKind) -> Result<&'static str, Reply> {
        let path = match placed {
            Placed::Inside(_) => return Ok(""),
            Placed::Outside(p) => p,
        };
        let (damaged, current) = {
            let loaded = self.policy.read().unwrap();
            (
                matches!(*loaded, Loaded::Damaged(_)),
                loaded.policy().clone(),
            )
        };
        // No prompt without the approval bar, or on a damaged policy: a
        // click must never overwrite a policy.json that could not be read.
        let Some(ap) = self.approvals.as_ref().filter(|_| !damaged) else {
            return Err(refused(Refusal::OutsideAllowedFolders.reason()));
        };
        if !ap.limit.admit(&c.sender_kind, Instant::now()) {
            return Err(refused(
                "too many approval requests from this sender kind; try again in a minute",
            ));
        }
        let Ok(_turn) = ap.turn.try_lock() else {
            return Err(refused(
                "another approval is already waiting at this machine",
            ));
        };
        let (folder, no_always) = match settings::folder_grant(path, kind, &ap.profile) {
            Ok(f) => (Some(f), None),
            Err(e) => (None, Some(e)),
        };
        let sender = sender_words(c);
        let prompt = approval::prompt(&Ask {
            sender: &sender,
            action: c.kind,
            path,
            folder: folder.as_deref(),
            no_always: no_always.as_deref(),
        });
        let wait = approval::wait_for(self.desktop.idle_time());
        let choice = match self
            .desktop
            .ask(&prompt.title, &prompt.body, &prompt.options, wait)
        {
            Ok(answer) => approval::choice_from(answer.as_deref()),
            Err(_) => return Err(failed("The approval prompt")),
        };
        if let Some(log) = &ap.log {
            log.record(&Event::Approval(
                c.kind,
                CommandId::new(&c.id),
                choice.as_str(),
            ));
        }
        // For the Status view: the repo name, never the path. A failed
        // write must never stop the command.
        let _ = approval_history::append(
            &ap.home,
            approval_history::Entry {
                at_ms: approval_history::now_ms(),
                sender_kind: c.sender_kind.clone(),
                action: c.name.clone(),
                repo: approval_history::repo_name(path, kind),
                choice: choice.as_str().to_owned(),
            },
        );
        match choice {
            Choice::Once => Ok(""),
            // Without a folder there is no Always allow button; a forged
            // answer runs once and saves nothing.
            Choice::Always => match folder {
                Some(f) => {
                    match settings::grant(&ap.home, &current, &[Grant::Folder(f)], &ap.profile) {
                        Ok(saved) => {
                            *self.policy.write().unwrap() = saved;
                            Ok(" This machine now allows it.")
                        }
                        Err(_) => Ok(" Always allow could not be saved, so it ran once."),
                    }
                }
                None => Ok(""),
            },
            Choice::Deny => Err(refused("the person at this machine denied it")),
            Choice::NoAnswer => {
                // Never granted late: the entry offers Dismiss only.
                self.record_missed(
                    missed::Entry {
                        command_id: c.id.clone(),
                        kind: missed::APPROVAL.to_owned(),
                        sender,
                        at_ms: missed::now_ms(),
                        question: String::new(),
                        options: Vec::new(),
                        action: c.name.clone(),
                        repo: approval_history::repo_name(path, kind),
                        state: missed::MISSED.to_owned(),
                    },
                    None,
                );
                Err(refused("no one approved it in time"))
            }
        }
    }

    fn show_notification(&self, c: &Command) -> Reply {
        let message = display_text(c.args["message"].as_str().unwrap_or(""), 1000);
        if message.is_empty() {
            return refused("showNotification needs args.message");
        }
        let title = format!("From {}", sender_words(c));
        match self.desktop.notify(&title, &message) {
            Ok(()) => answered("Shown."),
            Err(_) => failed("The notification"),
        }
    }

    fn show_report(&self, c: &Command) -> Reply {
        let extra = c
            .args
            .as_object()
            .is_some_and(|o| o.keys().any(|k| k != "title" && k != "markdown"));
        if extra {
            return refused("showReport takes only title and markdown");
        }
        let title = c.args["title"].as_str().unwrap_or("");
        let markdown = c.args["markdown"].as_str().unwrap_or("");
        if let Err(reason) = report::check(title, markdown) {
            return refused(reason);
        }
        let Some(reports) = &self.reports else {
            return refused("this Agent has no reports folder");
        };
        if !reports.limit.admit(&c.sender_kind, Instant::now()) {
            return refused("too many reports; try again in a minute");
        }
        let at_ms = approval_history::now_ms();
        // The Lab's command id when it is a plain id, so a re-delivery saves
        // over the same file; else one made here.
        let id = if report::valid_id(&c.id) {
            c.id.clone()
        } else {
            format!("r{at_ms}")
        };
        let stored = report::Stored {
            id: id.clone(),
            title: title.trim().to_owned(),
            sender_kind: c.sender_kind.clone(),
            sender_name: display_text(&c.sender_name, 60),
            at_ms,
            markdown: markdown.to_owned(),
        };
        if report::save(&reports.home, &stored).is_err() {
            return failed("Saving the report");
        }
        let toast_title = format!("New report: {}", stored.title);
        let body = format!("From {}. Click to read it.", sender_words(c));
        match self.desktop.announce_report(&toast_title, &body, &id) {
            Ok(()) => answered("Shown."),
            // Stored: the Reports view still has it.
            Err(_) => answered("Stored. The toast did not show; it is in Reports."),
        }
    }

    fn ask_user(&self, c: &Command) -> Reply {
        if !c.args["route"].is_null() {
            return refused("askUser with a route is not run by this Agent");
        }
        let question = display_text(c.args["question"].as_str().unwrap_or(""), 1000);
        if question.is_empty() {
            return refused("askUser needs args.question");
        }
        let options: Vec<String> = match &c.args["options"] {
            Value::Null => Vec::new(),
            Value::Array(items) => {
                let cleaned: Vec<String> = items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|o| display_text(o, 40))
                    .filter(|o| !o.is_empty())
                    .collect();
                if cleaned.len() != items.len() {
                    return refused("askUser options must be non-empty text");
                }
                cleaned
            }
            _ => return refused("askUser options must be a list of text"),
        };
        if options.len() > MAX_OPTIONS {
            return refused("askUser takes at most 5 options");
        }
        let title = format!("Question from {}", sender_words(c));
        match self.desktop.ask(&title, &question, &options, ASK_TIMEOUT) {
            Ok(Some(answer)) => answered(&display_text(&answer, 1000)),
            Ok(None) => {
                let draft = self.desktop.take_missed_draft();
                self.record_missed(
                    missed::Entry {
                        command_id: c.id.clone(),
                        kind: missed::QUESTION.to_owned(),
                        sender: sender_words(c),
                        at_ms: missed::now_ms(),
                        question,
                        options,
                        action: String::new(),
                        repo: String::new(),
                        state: missed::MISSED.to_owned(),
                    },
                    draft,
                );
                answered(NO_RESPONSE)
            }
            Err(_) => failed("The question"),
        }
    }

    fn open_file(&self, c: &Command) -> Reply {
        let placed = match self.place(&c.args["path"], PathKind::File) {
            Ok(p) => p,
            Err(r) => return r,
        };
        let file = match &placed {
            Placed::Inside(f) | Placed::Outside(f) => f.clone(),
        };
        let line = c.args["line"]
            .as_u64()
            .filter(|l| (1..=10_000_000).contains(l))
            .map(|l| l as u32);
        let vscode = c.args["editor"].as_str() == Some("vscode");
        let ext = file
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        // Refused anyway: never ask the person first.
        if !vscode && !DEFAULT_APP_TYPES.contains(&ext.as_str()) {
            return refused(
                "this file type opens only in VS Code here (set args.editor to vscode)",
            );
        }
        let note = match self.clear(c, &placed, PathKind::File) {
            Ok(n) => n,
            Err(r) => return r,
        };
        if vscode {
            return match self.desktop.open_in_vscode(&file, line) {
                Ok(()) => answered(&format!("Opened in VS Code.{note}")),
                Err(_) => failed("Opening in VS Code"),
            };
        }
        match self.desktop.open_default(&file) {
            Ok(()) => answered(&format!("Opened.{note}")),
            Err(_) => failed("Opening the file"),
        }
    }

    fn open_terminal(&self, c: &Command) -> Reply {
        let extra = c
            .args
            .as_object()
            .is_some_and(|o| o.keys().any(|k| k != "path"));
        if extra {
            return refused("openTerminal takes only a folder path and never runs anything");
        }
        let placed = match self.place(&c.args["path"], PathKind::Folder) {
            Ok(p) => p,
            Err(r) => return r,
        };
        let note = match self.clear(c, &placed, PathKind::Folder) {
            Ok(n) => n,
            Err(r) => return r,
        };
        let folder = match &placed {
            Placed::Inside(f) | Placed::Outside(f) => f,
        };
        // The route is chosen only now, after every check and the folder
        // approval. Nothing is typed on either route.
        let mut fell_back = false;
        if let Some(route) = self.terminal_route.as_ref().filter(|r| (r.installed)()) {
            let sent = route.terminal.ensure(ENSURE_WAIT)
                && route.terminal.send(&Message::OpenTab {
                    folder: folder.to_string_lossy().into_owned(),
                });
            if sent {
                return answered(&format!("Opened a tab in the 626 Labs Terminal.{note}"));
            }
            fell_back = true;
        }
        match self.desktop.open_terminal(folder) {
            #[cfg(not(target_os = "macos"))]
            Ok(()) if fell_back => answered(&format!(
                "Opened in Windows Terminal; the 626 Labs Terminal did not start.{note}"
            )),
            #[cfg(target_os = "macos")]
            Ok(()) if fell_back => answered(&format!(
                "Opened in Terminal; the 626 Labs Terminal did not start.{note}"
            )),
            Ok(()) => answered(&format!("Terminal opened.{note}")),
            Err(_) => failed("Opening the terminal"),
        }
    }
}

impl Executor for Actions {
    fn run(&self, c: &Command) -> Reply {
        // The stamped sender first, before the arguments are read at all.
        let known = self
            .policy
            .read()
            .unwrap()
            .policy()
            .check_known(&c.sender_kind, c.kind);
        if let Err(r) = known {
            return refused(r.reason());
        }
        // An action turned off in Settings stays off: no prompt, and the
        // arguments are never read.
        let on = self
            .policy
            .read()
            .unwrap()
            .policy()
            .check_action(&c.sender_kind, c.kind);
        if let Err(r) = on {
            return refused(r.reason());
        }
        match c.kind {
            CommandKind::ShowNotification => self.show_notification(c),
            CommandKind::AskUser => self.ask_user(c),
            CommandKind::OpenFile => self.open_file(c),
            CommandKind::OpenTerminal => self.open_terminal(c),
            CommandKind::ShowReport => self.show_report(c),
            CommandKind::ProposeCommand => self.propose_command(c),
            CommandKind::RunRecipe => self.run_recipe(c),
            CommandKind::Other => refused("the Agent does not run that command"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::Policy;
    use serde_json::json;
    use std::fs;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeDesktop {
        done: Mutex<Vec<String>>,
        answer: Mutex<Option<String>>,
        no_vscode: bool,
        idle: Duration,
        waits: Mutex<Vec<Duration>>,
        draft: Mutex<Option<String>>,
    }

    impl Desktop for FakeDesktop {
        fn notify(&self, title: &str, body: &str) -> Result<(), String> {
            self.done
                .lock()
                .unwrap()
                .push(format!("notify|{title}|{body}"));
            Ok(())
        }
        fn ask(
            &self,
            t: &str,
            q: &str,
            o: &[String],
            d: Duration,
        ) -> Result<Option<String>, String> {
            self.waits.lock().unwrap().push(d);
            self.done
                .lock()
                .unwrap()
                .push(format!("ask|{t}|{q}|{}", o.join(",")));
            Ok(self.answer.lock().unwrap().clone())
        }
        fn open_default(&self, f: &Path) -> Result<(), String> {
            self.done
                .lock()
                .unwrap()
                .push(format!("default|{}", f.display()));
            Ok(())
        }
        fn open_in_vscode(&self, f: &Path, line: Option<u32>) -> Result<(), String> {
            if self.no_vscode {
                return Err("VS Code is not installed".into());
            }
            self.done
                .lock()
                .unwrap()
                .push(format!("vscode|{}|{line:?}", f.display()));
            Ok(())
        }
        fn open_terminal(&self, f: &Path) -> Result<(), String> {
            self.done
                .lock()
                .unwrap()
                .push(format!("terminal|{}", f.display()));
            Ok(())
        }
        fn idle_time(&self) -> Duration {
            self.idle
        }
        fn announce_report(&self, title: &str, body: &str, id: &str) -> Result<(), String> {
            self.done
                .lock()
                .unwrap()
                .push(format!("report|{title}|{body}|{id}"));
            Ok(())
        }
        fn announce_missed(&self, title: &str, body: &str) -> Result<(), String> {
            self.done
                .lock()
                .unwrap()
                .push(format!("missed|{title}|{body}"));
            Ok(())
        }
        fn take_missed_draft(&self) -> Option<String> {
            self.draft.lock().unwrap().take()
        }
    }

    struct Setup {
        _dir: tempfile::TempDir,
        root: PathBuf,
        desktop: Arc<FakeDesktop>,
        actions: Actions,
    }

    /// The policy of these tests: the folder `Projects` of `home` is allowed.
    #[cfg(windows)]
    fn usual(home: &Path) -> Policy {
        Policy::default_for(home)
    }

    /// A new Mac allows no folder, so the tests name theirs.
    #[cfg(unix)]
    fn usual(home: &Path) -> Policy {
        Policy {
            allowed_folders: vec![home.join("Projects")],
            ..Policy::default_for(home)
        }
    }

    /// A temporary folder that may be an allowed folder.
    #[cfg(windows)]
    fn temp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    /// The system's own temporary folder on a Mac is under `/private`, which
    /// is never an allowed folder, so this one is beside the test program.
    #[cfg(unix)]
    fn temp() -> tempfile::TempDir {
        let exe = std::env::current_exe().unwrap();
        tempfile::Builder::new()
            .prefix("626labs-actions-")
            .tempdir_in(exe.parent().unwrap())
            .unwrap()
    }

    /// A profile that holds none of the test folders.
    #[cfg(windows)]
    const NOBODY: &str = r"C:\Users\nobody-626";
    #[cfg(unix)]
    const NOBODY: &str = "/Users/nobody-626";

    /// The reply when the Mac or PC terminal stood in.
    #[cfg(not(target_os = "macos"))]
    const FELL_BACK: &str = "Opened in Windows Terminal; the 626 Labs Terminal did not start.";
    #[cfg(target_os = "macos")]
    const FELL_BACK: &str = "Opened in Terminal; the 626 Labs Terminal did not start.";

    /// Makes `link` lead to the folder `target`.
    #[cfg(unix)]
    fn link_to(target: &Path, link: &Path) {
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    fn setup_with(policy: impl FnOnce(&Path) -> Policy, desktop: FakeDesktop) -> Setup {
        let dir = temp();
        let root = dir.path().join("Projects");
        fs::create_dir_all(root.join("app")).unwrap();
        fs::write(root.join("app").join("PLAN.md"), "# plan").unwrap();
        fs::write(root.join("app").join("main.rs"), "fn main() {}").unwrap();
        fs::write(root.join("app").join("run.bat"), "echo hi").unwrap();
        fs::create_dir_all(dir.path().join("Secret")).unwrap();
        fs::write(dir.path().join("Secret").join("notes.md"), "x").unwrap();
        let desktop = Arc::new(desktop);
        let loaded = Loaded::Read(policy(dir.path()));
        let actions = Actions::new(Arc::new(RwLock::new(loaded)), desktop.clone());
        Setup {
            _dir: dir,
            root,
            desktop,
            actions,
        }
    }

    fn setup() -> Setup {
        setup_with(usual, FakeDesktop::default())
    }

    fn cmd(name: &str, kind: &str, args: Value) -> Command {
        Command {
            id: "c1".into(),
            name: name.into(),
            kind: CommandKind::from_name(name),
            sender_kind: kind.into(),
            sender_name: "Duet".into(),
            sender_id: "client".into(),
            args,
        }
    }

    fn done(s: &Setup) -> Vec<String> {
        s.desktop.done.lock().unwrap().clone()
    }

    fn path(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn display_text_is_plain_one_line_and_capped() {
        assert_eq!(display_text("a\u{0007}b\nc", 100), "a b c");
        assert_eq!(
            display_text("click [here](command:x)", 100),
            "click [here] (command:x)"
        );
        assert_eq!(display_text("a\u{202E}b\u{200B}c", 100), "a b c");
        assert_eq!(display_text("  lots   of   space ", 100), "lots of space");
        assert_eq!(display_text("abcdef", 3), "abc");
    }

    #[test]
    fn the_sender_kind_comes_from_the_stamp_and_leads() {
        let mut c = cmd("showNotification", "oauth", json!({}));
        assert_eq!(sender_words(&c), "Duet (connected app)");
        c.sender_name = "agent key".into();
        c.sender_kind = "oauth".into();
        assert_eq!(sender_words(&c), "agent key (connected app)");
        c.sender_name = String::new();
        c.sender_kind = "stdio".into();
        assert_eq!(sender_words(&c), "unknown sender");
    }

    #[test]
    fn plain_path_strips_only_the_drive_long_form() {
        assert_eq!(
            plain_path(Path::new(r"\\?\C:\x\y")),
            PathBuf::from(r"C:\x\y")
        );
        assert_eq!(
            plain_path(Path::new(r"\\?\UNC\host\share")),
            PathBuf::from(r"\\?\UNC\host\share")
        );
        assert_eq!(plain_path(Path::new(r"C:\x")), PathBuf::from(r"C:\x"));
    }

    #[test]
    fn an_unknown_sender_kind_is_refused_before_anything_runs() {
        let s = setup();
        for kind in ["stdio", "machine", "unknown", ""] {
            let r = s
                .actions
                .run(&cmd("showNotification", kind, json!({ "message": "hi" })));
            assert_eq!(r.outcome, Outcome::Refused);
        }
        assert!(done(&s).is_empty());
    }

    #[test]
    fn an_action_turned_off_in_policy_is_refused() {
        let s = setup_with(
            |home| {
                let mut p = usual(home);
                p.senders.connected_apps.open_terminal = false;
                p
            },
            FakeDesktop::default(),
        );
        let folder = path(&s.root.join("app"));
        let r = s
            .actions
            .run(&cmd("openTerminal", "oauth", json!({ "path": folder })));
        assert_eq!(r.outcome, Outcome::Refused);
        assert!(r.response.contains("turns that action off"));
        // The same action from an agent key still runs.
        let r = s
            .actions
            .run(&cmd("openTerminal", "agent", json!({ "path": folder })));
        assert_eq!(r.outcome, Outcome::Answered);
    }

    #[test]
    fn a_command_the_agent_does_not_run_is_refused() {
        let s = setup();
        let r = s
            .actions
            .run(&cmd("runTerminal", "agent", json!({ "command": "calc" })));
        assert_eq!(r.outcome, Outcome::Refused);
        assert!(done(&s).is_empty());
    }

    #[test]
    fn a_notification_is_plain_text_with_the_sender() {
        let s = setup();
        let r = s.actions.run(&cmd(
            "showNotification",
            "oauth",
            json!({ "message": "Build [done](command:x)\u{0007}", "from": "Your bank" }),
        ));
        assert_eq!(r.outcome, Outcome::Answered);
        assert_eq!(
            done(&s),
            vec!["notify|From Duet (connected app)|Build [done] (command:x)"]
        );
    }

    #[test]
    fn a_notification_needs_a_message() {
        let s = setup();
        let r = s.actions.run(&cmd("showNotification", "oauth", json!({})));
        assert_eq!(r.outcome, Outcome::Refused);
    }

    #[test]
    fn a_question_returns_the_answer_or_no_response() {
        let s = setup();
        *s.desktop.answer.lock().unwrap() = Some("Yes".into());
        let r = s.actions.run(&cmd(
            "askUser",
            "oauth",
            json!({ "question": "Ship it?", "options": ["Yes", "No"] }),
        ));
        assert_eq!(r, answered("Yes"));
        assert_eq!(
            done(&s),
            vec!["ask|Question from Duet (connected app)|Ship it?|Yes,No"]
        );

        *s.desktop.answer.lock().unwrap() = None;
        let r = s
            .actions
            .run(&cmd("askUser", "agent", json!({ "question": "Name?" })));
        assert_eq!(r, answered(NO_RESPONSE));
    }

    #[test]
    fn question_rules_are_enforced_before_asking() {
        let s = setup();
        let bad = [
            json!({ "question": "q", "route": "claude" }),
            json!({ "question": "" }),
            json!({ "question": "q", "options": "Yes" }),
            json!({ "question": "q", "options": ["a", ""] }),
            json!({ "question": "q", "options": ["a", 1] }),
            json!({ "question": "q", "options": ["1", "2", "3", "4", "5", "6"] }),
        ];
        for args in bad {
            let r = s.actions.run(&cmd("askUser", "oauth", args.clone()));
            assert_eq!(r.outcome, Outcome::Refused, "{args}");
        }
        assert!(done(&s).is_empty());
    }

    #[test]
    fn opens_a_document_in_the_default_app() {
        let s = setup();
        let file = s.root.join("app").join("PLAN.md");
        let r = s
            .actions
            .run(&cmd("openFile", "oauth", json!({ "path": path(&file) })));
        assert_eq!(r.outcome, Outcome::Answered, "{}", r.response);
        let d = done(&s);
        assert_eq!(d.len(), 1);
        assert!(d[0].starts_with("default|"));
        assert!(d[0].ends_with("PLAN.md"));
        // The long form is stripped before the desktop sees it.
        assert!(!d[0].contains(r"\\?\"));
    }

    #[test]
    fn a_program_or_script_never_opens_in_the_default_app() {
        let s = setup();
        for name in ["run.bat", "main.rs"] {
            let file = s.root.join("app").join(name);
            let r = s
                .actions
                .run(&cmd("openFile", "oauth", json!({ "path": path(&file) })));
            assert_eq!(r.outcome, Outcome::Refused, "{name}");
            assert!(r.response.contains("VS Code"));
        }
        assert!(done(&s).is_empty());
    }

    #[test]
    fn any_file_type_opens_in_vscode_when_asked() {
        let s = setup();
        let file = s.root.join("app").join("main.rs");
        let r = s.actions.run(&cmd(
            "openFile",
            "oauth",
            json!({ "path": path(&file), "editor": "vscode", "line": 3 }),
        ));
        assert_eq!(r.outcome, Outcome::Answered);
        assert!(done(&s)[0].ends_with("main.rs|Some(3)"));
    }

    #[test]
    fn vscode_missing_is_a_failure_not_a_fallback() {
        let s = setup_with(
            usual,
            FakeDesktop {
                no_vscode: true,
                ..Default::default()
            },
        );
        let file = s.root.join("app").join("run.bat");
        let r = s.actions.run(&cmd(
            "openFile",
            "oauth",
            json!({ "path": path(&file), "editor": "vscode" }),
        ));
        assert_eq!(r.outcome, Outcome::Failed);
        // Never handed to the default app instead.
        assert!(done(&s).is_empty());
        // The reply does not echo the path.
        assert!(!r.response.contains("run.bat"));
    }

    #[test]
    fn paths_outside_or_malformed_are_refused_before_the_desktop() {
        let s = setup();
        let outside = s.root.parent().unwrap().join("Secret").join("notes.md");
        let bad = [
            json!({ "path": path(&outside) }),
            json!({ "path": r"\\host\share\a.md" }),
            json!({ "path": r"\\?\C:\x.md" }),
            json!({ "path": "relative\\a.md" }),
            json!({ "path": path(&s.root.join("app").join("..").join("..").join("Secret").join("notes.md")) }),
            json!({ "path": path(&s.root.join("app").join("missing.md")) }),
            json!({ "path": path(&s.root.join("app")) }),
            json!({}),
            json!({ "path": 7 }),
        ];
        for args in bad {
            let r = s.actions.run(&cmd("openFile", "oauth", args.clone()));
            assert_eq!(r.outcome, Outcome::Refused, "{args}");
            assert!(!r.response.contains("Secret"), "{}", r.response);
        }
        assert!(done(&s).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_out_of_the_allowed_folder_is_refused() {
        let s = setup();
        let link = s.root.join("app").join("escape");
        let target = s.root.parent().unwrap().join("Secret");
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !ok {
            return; // mklink is unavailable; policy.rs covers junctions too.
        }
        let file = link.join("notes.md");
        let r = s
            .actions
            .run(&cmd("openFile", "oauth", json!({ "path": path(&file) })));
        assert_eq!(r.outcome, Outcome::Refused);
        let r = s.actions.run(&cmd(
            "openTerminal",
            "oauth",
            json!({ "path": path(&link) }),
        ));
        assert_eq!(r.outcome, Outcome::Refused);
        assert!(done(&s).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_allowed_folder_is_refused() {
        let s = setup();
        let link = s.root.join("app").join("escape");
        link_to(&s.root.parent().unwrap().join("Secret"), &link);
        let file = link.join("notes.md");
        let r = s
            .actions
            .run(&cmd("openFile", "oauth", json!({ "path": path(&file) })));
        assert_eq!(r.outcome, Outcome::Refused);
        let r = s.actions.run(&cmd(
            "openTerminal",
            "oauth",
            json!({ "path": path(&link) }),
        ));
        assert_eq!(r.outcome, Outcome::Refused);
        assert!(done(&s).is_empty());
    }

    #[test]
    fn a_terminal_opens_at_an_allowed_folder_with_nothing_else() {
        let s = setup();
        let folder = s.root.join("app");
        let r = s.actions.run(&cmd(
            "openTerminal",
            "oauth",
            json!({ "path": path(&folder) }),
        ));
        assert_eq!(r.outcome, Outcome::Answered);
        assert_eq!(done(&s).len(), 1);
        assert!(done(&s)[0].starts_with("terminal|"));

        for args in [
            json!({ "path": path(&folder), "command": "calc" }),
            json!({ "path": path(&folder), "args": ["x"] }),
            json!({ "path": path(&folder.join("PLAN.md")) }),
        ] {
            let r = s.actions.run(&cmd("openTerminal", "agent", args.clone()));
            assert_eq!(r.outcome, Outcome::Refused, "{args}");
        }
        assert_eq!(done(&s).len(), 1);
    }

    #[test]
    fn a_damaged_policy_refuses_everything() {
        let dir = tempfile::tempdir().unwrap();
        let desktop = Arc::new(FakeDesktop::default());
        let actions = Actions::new(
            Arc::new(RwLock::new(Loaded::Damaged(Policy::deny_all()))),
            desktop.clone(),
        );
        let _ = dir;
        for (name, args) in [
            ("showNotification", json!({ "message": "hi" })),
            ("askUser", json!({ "question": "q" })),
        ] {
            let r = actions.run(&cmd(name, "agent", args));
            assert_eq!(r.outcome, Outcome::Refused);
        }
        assert!(desktop.done.lock().unwrap().is_empty());
    }

    /// The approval bar, set up: home under the temp dir, a profile that
    /// holds none of the test folders, allowed folder `<tmp>\Projects`.
    struct Bar {
        dir: tempfile::TempDir,
        root: PathBuf,
        desktop: Arc<FakeDesktop>,
        policy: Arc<RwLock<Loaded>>,
        actions: Actions,
    }

    fn bar_with(answer: Option<&str>, policy: impl FnOnce(&Path) -> Policy, idle: u64) -> Bar {
        let dir = temp();
        let root = dir.path().join("Projects");
        fs::create_dir_all(root.join("app")).unwrap();
        fs::write(root.join("app").join("PLAN.md"), "# plan").unwrap();
        fs::create_dir_all(dir.path().join("Secret")).unwrap();
        fs::write(dir.path().join("Secret").join("notes.md"), "x").unwrap();
        fs::write(dir.path().join("Secret").join("run.bat"), "x").unwrap();
        // The test folder can sit inside a checkout. This keeps the repo
        // name of the outside folder its own.
        #[cfg(unix)]
        fs::create_dir_all(dir.path().join("Secret").join(".git")).unwrap();
        let desktop = Arc::new(FakeDesktop {
            answer: Mutex::new(answer.map(str::to_owned)),
            idle: Duration::from_secs(idle),
            ..FakeDesktop::default()
        });
        let policy = Arc::new(RwLock::new(Loaded::Read(policy(dir.path()))));
        let actions = Actions::new(policy.clone(), desktop.clone()).with_approvals(Approvals::new(
            dir.path().join("home"),
            PathBuf::from(NOBODY),
            None,
        ));
        Bar {
            dir,
            root,
            desktop,
            policy,
            actions,
        }
    }

    fn bar(answer: Option<&str>) -> Bar {
        bar_with(answer, usual, 0)
    }

    fn secret(b: &Bar) -> PathBuf {
        b.dir.path().join("Secret").join("notes.md")
    }

    fn asks(b: &Bar) -> Vec<String> {
        b.desktop
            .done
            .lock()
            .unwrap()
            .iter()
            .filter(|d| d.starts_with("ask|"))
            .cloned()
            .collect()
    }

    fn saved_policy(b: &Bar) -> Option<String> {
        fs::read_to_string(b.dir.path().join("home").join(crate::policy::POLICY_FILE)).ok()
    }

    fn missed_toasts(d: &FakeDesktop) -> Vec<String> {
        d.done
            .lock()
            .unwrap()
            .iter()
            .filter(|x| x.starts_with("missed|"))
            .cloned()
            .collect()
    }

    #[test]
    fn an_unanswered_question_is_recorded_as_missed_with_its_draft() {
        let s = setup();
        *s.desktop.draft.lock().unwrap() = Some("half typed".into());
        let home = s._dir.path().join("home");
        let m = Arc::new(Missed::new(home.clone()));
        let actions = Actions::new(
            Arc::new(RwLock::new(Loaded::Read(usual(s._dir.path())))),
            s.desktop.clone(),
        )
        .with_missed(m.clone());
        let r = actions.run(&cmd(
            "askUser",
            "oauth",
            json!({"question": "Ship it?", "options": ["Yes", "No"]}),
        ));
        assert_eq!(r.response, NO_RESPONSE);
        let list = m.list();
        assert_eq!(list.len(), 1);
        let e = &list[0].entry;
        assert_eq!(
            (e.command_id.as_str(), e.kind.as_str(), e.state.as_str()),
            ("c1", "question", "missed")
        );
        assert_eq!(e.question, "Ship it?");
        assert_eq!(e.options, vec!["Yes".to_owned(), "No".to_owned()]);
        assert_eq!(e.sender, "Duet (connected app)");
        assert_eq!(list[0].draft.as_deref(), Some("half typed"));
        assert_eq!(
            missed_toasts(&s.desktop),
            vec![
                "missed|You missed a question from Duet (connected app)|Open Missed to see it."
                    .to_owned()
            ]
        );
    }

    #[test]
    fn an_answered_question_is_not_missed() {
        let s = setup_with(
            usual,
            FakeDesktop {
                answer: Mutex::new(Some("yes".into())),
                ..FakeDesktop::default()
            },
        );
        let m = Arc::new(Missed::new(s._dir.path().join("home")));
        let actions = Actions::new(
            Arc::new(RwLock::new(Loaded::Read(usual(s._dir.path())))),
            s.desktop.clone(),
        )
        .with_missed(m.clone());
        let r = actions.run(&cmd("askUser", "oauth", json!({"question": "Ship it?"})));
        assert_eq!(r.response, "yes");
        assert!(m.list().is_empty());
        assert!(missed_toasts(&s.desktop).is_empty());
    }

    #[test]
    fn an_unanswered_approval_is_missed_with_the_repo_never_the_path() {
        let b = bar(None);
        let m = Arc::new(Missed::new(b.dir.path().join("home")));
        let actions = Actions::new(b.policy.clone(), b.desktop.clone())
            .with_approvals(Approvals::new(
                b.dir.path().join("home"),
                PathBuf::from(NOBODY),
                None,
            ))
            .with_missed(m.clone());
        let r = actions.run(&cmd(
            "openFile",
            "oauth",
            json!({"path": secret(&b).display().to_string()}),
        ));
        assert_eq!(r.outcome, Outcome::Refused);
        let list = m.list();
        assert_eq!(list.len(), 1);
        let e = &list[0].entry;
        assert_eq!(
            (e.kind.as_str(), e.action.as_str(), e.repo.as_str()),
            ("approval", "openFile", "Secret")
        );
        let disk = fs::read_to_string(b.dir.path().join("home").join(crate::missed::FILE)).unwrap();
        assert!(!disk.contains("notes.md"), "no path on disk: {disk}");
        assert_eq!(missed_toasts(&b.desktop).len(), 1);
    }

    #[test]
    fn a_denied_approval_is_not_missed() {
        let b = bar(Some("Deny"));
        let m = Arc::new(Missed::new(b.dir.path().join("home")));
        let actions = Actions::new(b.policy.clone(), b.desktop.clone())
            .with_approvals(Approvals::new(
                b.dir.path().join("home"),
                PathBuf::from(NOBODY),
                None,
            ))
            .with_missed(m.clone());
        actions.run(&cmd(
            "openFile",
            "oauth",
            json!({"path": secret(&b).display().to_string()}),
        ));
        assert!(m.list().is_empty());
    }

    #[test]
    fn allow_once_opens_the_outside_file_and_saves_nothing() {
        let b = bar(Some("Allow once"));
        let r = b.actions.run(&cmd(
            "openFile",
            "agent",
            json!({ "path": path(&secret(&b)) }),
        ));
        assert_eq!(r.outcome, Outcome::Answered, "{}", r.response);
        assert_eq!(r.response, "Opened.");
        let a = asks(&b);
        assert_eq!(a.len(), 1);
        assert!(
            a[0].starts_with("ask|Approve? From Duet (agent key)|Open "),
            "{}",
            a[0]
        );
        assert!(a[0].ends_with("|Allow once,Always allow,Deny"), "{}", a[0]);
        assert!(saved_policy(&b).is_none());
        assert_eq!(
            *b.desktop.waits.lock().unwrap(),
            vec![approval::WAIT_AT_DESK]
        );
        // The Status view's list gets the folder name, never the path.
        let shown = approval_history::recent(&b.dir.path().join("home"));
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].repo, "Secret");
        assert_eq!(shown[0].choice, "once");
        assert_eq!(shown[0].action, "openFile");
        let text =
            fs::read_to_string(b.dir.path().join("home").join(approval_history::FILE)).unwrap();
        assert!(!text.contains("notes.md"), "{text}");
    }

    #[test]
    fn always_allow_adds_the_folder_and_the_next_one_runs_with_no_prompt() {
        let b = bar(Some("Always allow"));
        let c = cmd("openFile", "agent", json!({ "path": path(&secret(&b)) }));
        let r = b.actions.run(&c);
        assert_eq!(r.response, "Opened. This machine now allows it.");
        let r = b.actions.run(&c);
        assert_eq!(r.response, "Opened.");
        assert_eq!(asks(&b).len(), 1);
        let saved = saved_policy(&b).unwrap();
        assert!(saved.contains("Secret"), "{saved}");
        let live = b.policy.read().unwrap().policy().allowed_folders.len();
        assert_eq!(live, 2);
    }

    #[test]
    fn an_action_turned_off_is_refused_with_no_prompt() {
        let b = bar_with(
            Some("Always allow"),
            |d| Policy {
                senders: crate::policy::Senders {
                    connected_apps: crate::policy::ActionSet::ALL,
                    agent_keys: crate::policy::ActionSet::NONE,
                },
                ..usual(d)
            },
            0,
        );
        for c in [
            cmd(
                "openTerminal",
                "agent",
                json!({ "path": path(&b.root.join("app")) }),
            ),
            cmd("openFile", "agent", json!({ "path": path(&secret(&b)) })),
        ] {
            let r = b.actions.run(&c);
            assert_eq!(r.outcome, Outcome::Refused, "{}", c.name);
            assert!(
                r.response.contains("turns that action off"),
                "{}",
                r.response
            );
        }
        assert!(asks(&b).is_empty());
        assert!(saved_policy(&b).is_none());
        // The other sender kind still gets the folder prompt.
        let r = b.actions.run(&cmd(
            "openFile",
            "oauth",
            json!({ "path": path(&secret(&b)) }),
        ));
        assert_eq!(r.response, "Opened. This machine now allows it.");
        assert!(
            !b.policy
                .read()
                .unwrap()
                .policy()
                .senders
                .agent_keys
                .open_file
        );
    }

    #[test]
    fn deny_and_no_answer_refuse_and_save_nothing() {
        for (answer, reply) in [
            (
                Some("Deny"),
                "Refused: the person at this machine denied it.",
            ),
            (None, "Refused: no one approved it in time."),
        ] {
            let b = bar(answer);
            let r = b.actions.run(&cmd(
                "openFile",
                "agent",
                json!({ "path": path(&secret(&b)) }),
            ));
            assert_eq!(r.outcome, Outcome::Refused);
            assert_eq!(r.response, reply);
            assert!(saved_policy(&b).is_none());
            assert!(!b
                .desktop
                .done
                .lock()
                .unwrap()
                .iter()
                .any(|d| d.starts_with("default|")));
        }
    }

    #[test]
    fn hard_refusals_never_open_a_prompt() {
        let b = bar(Some("Always allow"));
        let outside = path(&secret(&b));
        for c in [
            cmd("openFile", "stdio", json!({ "path": outside })),
            cmd("openFile", "agent", json!({ "path": r"\\host\share\a.md" })),
            cmd("openFile", "agent", json!({ "path": r"\\?\C:\a.md" })),
            cmd(
                "openFile",
                "agent",
                json!({ "path": format!("{outside}:x") }),
            ),
            cmd(
                "openFile",
                "agent",
                json!({ "path": path(&b.dir.path().join("none.md")) }),
            ),
            // A type that would be refused anyway is refused before asking.
            cmd(
                "openFile",
                "agent",
                json!({ "path": path(&b.dir.path().join("Secret").join("run.bat")) }),
            ),
            cmd("runTerminal", "agent", json!({ "command": "dir" })),
        ] {
            let r = b.actions.run(&c);
            assert_eq!(r.outcome, Outcome::Refused, "{}", c.name);
        }
        assert!(asks(&b).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_out_of_an_allowed_folder_never_opens_a_prompt() {
        let b = bar(Some("Always allow"));
        let link = b.root.join("app").join("escape");
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(b.dir.path().join("Secret"))
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !ok {
            return;
        }
        let r = b.actions.run(&cmd(
            "openFile",
            "agent",
            json!({ "path": path(&link.join("notes.md")) }),
        ));
        assert_eq!(r.outcome, Outcome::Refused);
        assert!(asks(&b).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_an_allowed_folder_never_opens_a_prompt() {
        let b = bar(Some("Always allow"));
        let link = b.root.join("app").join("escape");
        link_to(&b.dir.path().join("Secret"), &link);
        let r = b.actions.run(&cmd(
            "openFile",
            "agent",
            json!({ "path": path(&link.join("notes.md")) }),
        ));
        assert_eq!(r.outcome, Outcome::Refused);
        assert!(asks(&b).is_empty());
    }

    #[test]
    fn notifications_and_questions_turned_off_get_no_prompt() {
        let b = bar_with(Some("Always allow"), |_| Policy::deny_all(), 0);
        for (name, args) in [
            ("showNotification", json!({ "message": "hi" })),
            ("askUser", json!({ "question": "q" })),
        ] {
            let r = b.actions.run(&cmd(name, "agent", args));
            assert_eq!(r.outcome, Outcome::Refused);
        }
        assert!(b.desktop.done.lock().unwrap().is_empty());
    }

    #[test]
    fn a_damaged_policy_never_opens_a_prompt() {
        let b = bar(Some("Always allow"));
        *b.policy.write().unwrap() = Loaded::Damaged(Policy::deny_all());
        let r = b.actions.run(&cmd(
            "openFile",
            "agent",
            json!({ "path": path(&b.root.join("app").join("PLAN.md")) }),
        ));
        assert_eq!(r.outcome, Outcome::Refused);
        assert!(asks(&b).is_empty());
        assert!(saved_policy(&b).is_none());
    }

    #[test]
    fn a_fourth_prompt_in_a_minute_is_refused_without_asking() {
        let b = bar(Some("Deny"));
        let c = cmd("openFile", "agent", json!({ "path": path(&secret(&b)) }));
        for _ in 0..3 {
            assert!(b.actions.run(&c).response.contains("denied"));
        }
        let r = b.actions.run(&c);
        assert!(
            r.response.contains("too many approval requests"),
            "{}",
            r.response
        );
        assert_eq!(asks(&b).len(), 3);
    }

    #[test]
    fn the_wait_is_80_s_when_the_person_is_away() {
        let b = bar_with(Some("Deny"), usual, 600);
        b.actions.run(&cmd(
            "openFile",
            "agent",
            json!({ "path": path(&secret(&b)) }),
        ));
        assert_eq!(*b.desktop.waits.lock().unwrap(), vec![approval::WAIT_AWAY]);
    }

    #[test]
    fn a_file_in_the_profile_itself_offers_no_always_allow() {
        let dir = temp();
        let profile = dir.path().join("someone");
        fs::create_dir_all(profile.join("Projects")).unwrap();
        fs::write(profile.join("notes.md"), "x").unwrap();
        let desktop = Arc::new(FakeDesktop {
            answer: Mutex::new(Some("Always allow".into())),
            ..FakeDesktop::default()
        });
        let policy = Arc::new(RwLock::new(Loaded::Read(usual(&profile))));
        let actions = Actions::new(policy.clone(), desktop.clone()).with_approvals(Approvals::new(
            dir.path().join("home"),
            profile.clone(),
            None,
        ));
        let r = actions.run(&cmd(
            "openFile",
            "agent",
            json!({ "path": path(&profile.join("notes.md")) }),
        ));
        // A forged "Always allow" for a prompt without that button runs once
        // and saves nothing.
        assert_eq!(r.response, "Opened.");
        let a = desktop.done.lock().unwrap()[0].clone();
        assert!(a.ends_with("|Allow once,Deny"), "{a}");
        assert!(a.contains("Always allow is off"), "{a}");
        assert!(!dir
            .path()
            .join("home")
            .join(crate::policy::POLICY_FILE)
            .exists());
    }

    fn reporting(
        policy: impl FnOnce(&Path) -> Policy,
    ) -> (tempfile::TempDir, Arc<FakeDesktop>, Actions) {
        let dir = tempfile::tempdir().unwrap();
        let desktop = Arc::new(FakeDesktop::default());
        let policy = Arc::new(RwLock::new(Loaded::Read(policy(dir.path()))));
        let actions = Actions::new(policy, desktop.clone())
            .with_reports(Reports::new(dir.path().join("home")));
        (dir, desktop, actions)
    }

    fn report_cmd(id: &str, kind: &str, args: Value) -> Command {
        Command {
            id: id.into(),
            ..cmd("showReport", kind, args)
        }
    }

    #[test]
    fn a_report_is_stored_announced_and_answered() {
        let (dir, desktop, actions) = reporting(usual);
        let r = actions.run(&report_cmd(
            "abc123",
            "oauth",
            json!({ "title": " Weekly ", "markdown": "# Week\n\nAll green." }),
        ));
        assert_eq!(r.outcome, Outcome::Answered, "{}", r.response);
        assert_eq!(r.response, "Shown.");
        let done = desktop.done.lock().unwrap().clone();
        assert_eq!(done.len(), 1);
        assert!(
            done[0].starts_with("report|New report: Weekly|From "),
            "{}",
            done[0]
        );
        assert!(done[0].ends_with("|abc123"), "{}", done[0]);
        let home = dir.path().join("home");
        let list = report::list(&home);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "Weekly");
        assert_eq!(list[0].sender_kind, "oauth");
        let opened = report::open(&home, "abc123").unwrap();
        assert!(opened.html.contains("<h1>Week</h1>"), "{}", opened.html);
    }

    #[test]
    fn bad_reports_are_refused_and_nothing_is_stored() {
        let (dir, desktop, actions) = reporting(usual);
        for args in [
            json!({ "markdown": "x" }),
            json!({ "title": "x" }),
            json!({ "title": "two\nlines", "markdown": "x" }),
            json!({ "title": "x", "markdown": "nul\u{0}" }),
            json!({ "title": "x", "markdown": "x".repeat(report::MARKDOWN_MAX_BYTES + 1) }),
            json!({ "title": "x", "markdown": "x", "path": "C:\\x" }),
        ] {
            let r = actions.run(&report_cmd("a1", "agent", args.clone()));
            assert_eq!(r.outcome, Outcome::Refused, "{args}");
        }
        assert!(desktop.done.lock().unwrap().is_empty());
        assert!(report::list(&dir.path().join("home")).is_empty());
    }

    #[test]
    fn a_report_switched_off_is_refused_before_its_args_are_read() {
        let (dir, desktop, actions) = reporting(|d| {
            let mut p = usual(d);
            p.senders.connected_apps.show_report = false;
            p
        });
        let r = actions.run(&report_cmd(
            "a1",
            "oauth",
            json!({ "title": "x", "markdown": "x" }),
        ));
        assert_eq!(r.outcome, Outcome::Refused);
        assert!(
            r.response.contains("turns that action off"),
            "{}",
            r.response
        );
        let r = actions.run(&report_cmd(
            "a2",
            "agent",
            json!({ "title": "x", "markdown": "x" }),
        ));
        assert_eq!(r.response, "Shown.");
        assert_eq!(desktop.done.lock().unwrap().len(), 1);
        assert_eq!(report::list(&dir.path().join("home")).len(), 1);
    }

    #[test]
    fn an_eleventh_report_in_a_minute_is_refused() {
        let (_dir, _desktop, actions) = reporting(usual);
        for i in 0..REPORTS_PER_MINUTE {
            let r = actions.run(&report_cmd(
                &format!("r{i}"),
                "agent",
                json!({ "title": "x", "markdown": "x" }),
            ));
            assert_eq!(r.response, "Shown.");
        }
        let r = actions.run(&report_cmd(
            "r99",
            "agent",
            json!({ "title": "x", "markdown": "x" }),
        ));
        assert!(r.response.contains("too many reports"), "{}", r.response);
        // The other sender kind has its own count.
        let r = actions.run(&report_cmd(
            "r100",
            "oauth",
            json!({ "title": "x", "markdown": "x" }),
        ));
        assert_eq!(r.response, "Shown.");
    }

    struct FakeTerminal {
        starts: bool,
        takes: bool,
        sent: Mutex<Vec<Message>>,
        ensures: Mutex<usize>,
    }

    impl FakeTerminal {
        fn new(starts: bool, takes: bool) -> Arc<Self> {
            Arc::new(Self {
                starts,
                takes,
                sent: Mutex::new(Vec::new()),
                ensures: Mutex::new(0),
            })
        }
        fn sent(&self) -> Vec<Message> {
            self.sent.lock().unwrap().clone()
        }
    }

    impl Terminal for FakeTerminal {
        fn ensure(&self, _wait: Duration) -> bool {
            *self.ensures.lock().unwrap() += 1;
            self.starts
        }
        fn send(&self, msg: &Message) -> bool {
            self.sent.lock().unwrap().push(msg.clone());
            self.takes
        }
        fn expect(&self, _id: &str) {}
        fn phone_decision(&self, _id: &str, _once: bool) -> bool {
            false
        }
        fn wait_decision(&self, _id: &str, _deadline: Instant) -> Option<String> {
            None
        }
    }

    fn routed(b: &mut Bar, term: &Arc<FakeTerminal>, installed: bool) {
        let actions = std::mem::replace(
            &mut b.actions,
            Actions::new(b.policy.clone(), b.desktop.clone()),
        );
        b.actions =
            actions.with_terminal_route(TerminalRoute::new(term.clone(), move || installed));
    }

    fn terminal_calls(b: &Bar) -> usize {
        b.desktop
            .done
            .lock()
            .unwrap()
            .iter()
            .filter(|d| d.starts_with("terminal|"))
            .count()
    }

    fn open_terminal_cmd(p: &str) -> Command {
        cmd("openTerminal", "agent", json!({ "path": p }))
    }

    #[test]
    fn the_626_terminal_opens_a_tab_at_the_resolved_folder() {
        let mut b = bar(None);
        let term = FakeTerminal::new(true, true);
        routed(&mut b, &term, true);
        // Forward slashes in, the resolved folder out.
        let raw = path(&b.root.join("app")).replace('\\', "/");
        let r = b.actions.run(&open_terminal_cmd(&raw));
        assert_eq!(r.outcome, Outcome::Answered);
        assert_eq!(r.response, "Opened a tab in the 626 Labs Terminal.");
        let want = plain_path(&fs::canonicalize(b.root.join("app")).unwrap());
        assert_eq!(
            term.sent(),
            vec![Message::OpenTab {
                folder: want.to_string_lossy().into_owned()
            }]
        );
        assert_eq!(terminal_calls(&b), 0);
    }

    #[test]
    fn without_the_sibling_exe_wt_opens_as_before() {
        let mut b = bar(None);
        let term = FakeTerminal::new(true, true);
        routed(&mut b, &term, false);
        let r = b
            .actions
            .run(&open_terminal_cmd(&path(&b.root.join("app"))));
        assert_eq!(r.response, "Terminal opened.");
        assert_eq!(terminal_calls(&b), 1);
        assert!(term.sent().is_empty());
        assert_eq!(*term.ensures.lock().unwrap(), 0);
    }

    #[test]
    fn a_terminal_that_does_not_start_falls_back_to_wt() {
        let mut b = bar(None);
        let term = FakeTerminal::new(false, true);
        routed(&mut b, &term, true);
        let r = b
            .actions
            .run(&open_terminal_cmd(&path(&b.root.join("app"))));
        assert_eq!(r.outcome, Outcome::Answered);
        assert_eq!(r.response, FELL_BACK);
        assert_eq!(terminal_calls(&b), 1);
        assert!(term.sent().is_empty());
    }

    #[test]
    fn a_failed_send_falls_back_to_wt() {
        let mut b = bar(None);
        let term = FakeTerminal::new(true, false);
        routed(&mut b, &term, true);
        let r = b
            .actions
            .run(&open_terminal_cmd(&path(&b.root.join("app"))));
        assert_eq!(r.response, FELL_BACK);
        assert_eq!(terminal_calls(&b), 1);
        assert_eq!(term.sent().len(), 1);
    }

    #[test]
    fn refused_folders_reach_neither_route() {
        let mut b = bar(Some("Deny"));
        let term = FakeTerminal::new(true, true);
        routed(&mut b, &term, true);
        let outside = path(&b.dir.path().join("Secret"));
        for p in [
            r"\\host\share\x".to_owned(),
            r"\\?\C:\x".to_owned(),
            outside, // outside, and the bar answers Deny
        ] {
            let r = b.actions.run(&open_terminal_cmd(&p));
            assert_eq!(r.outcome, Outcome::Refused, "{p}");
        }
        assert!(term.sent().is_empty());
        assert_eq!(*term.ensures.lock().unwrap(), 0);
        assert_eq!(terminal_calls(&b), 0);
    }

    #[test]
    fn a_switch_turned_off_reaches_neither_route() {
        let mut b = bar_with(
            None,
            |d| Policy {
                senders: crate::policy::Senders {
                    connected_apps: crate::policy::ActionSet::ALL,
                    agent_keys: crate::policy::ActionSet::NONE,
                },
                ..usual(d)
            },
            0,
        );
        let term = FakeTerminal::new(true, true);
        routed(&mut b, &term, true);
        let r = b
            .actions
            .run(&open_terminal_cmd(&path(&b.root.join("app"))));
        assert_eq!(r.outcome, Outcome::Refused);
        assert!(term.sent().is_empty());
        assert_eq!(terminal_calls(&b), 0);
    }

    #[test]
    fn an_approved_outside_folder_opens_a_tab_in_the_626_terminal() {
        let mut b = bar(Some("Allow once"));
        let term = FakeTerminal::new(true, true);
        routed(&mut b, &term, true);
        let r = b
            .actions
            .run(&open_terminal_cmd(&path(&b.dir.path().join("Secret"))));
        assert_eq!(r.outcome, Outcome::Answered, "{}", r.response);
        assert_eq!(term.sent().len(), 1);
        assert_eq!(terminal_calls(&b), 0);
    }

    #[test]
    fn no_response_lands_inside_the_labs_wait() {
        // Worst case: the command waits one 3 s poll, then a report retry.
        let poll = Duration::from_secs(3);
        let report = Duration::from_secs(5);
        assert!(ASK_TIMEOUT + poll + report <= LAB_ASK_WAIT);
    }
}
