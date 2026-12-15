//! The four actions (build plan B6).
//!
//! Every command is checked here before anything happens on the desktop:
//! 1. The Lab-stamped sender kind against this machine's policy.
//! 2. The arguments: text is cleaned to plain text, a path goes through the
//!    policy's path checks (text first, then links resolved) before any use.
//! 3. Only then the desktop is asked to act, through [`Desktop`], so tests
//!    never touch the real desktop.
//!
//! A refusal goes back to the sender as `rejected` with a fixed reason that
//! never repeats the path or the payload.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde_json::Value;

use crate::activity_log::{CommandKind, Outcome};
use crate::connection::{Command, Executor, Reply};
use crate::policy::{Loaded, PathKind};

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

fn refused(reason: &str) -> Reply {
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

fn answered(text: &str) -> Reply {
    Reply {
        outcome: Outcome::Answered,
        response: text.to_owned(),
    }
}

/// The executor with the four actions.
pub struct Actions {
    policy: Arc<RwLock<Loaded>>,
    desktop: Arc<dyn Desktop>,
}

impl Actions {
    pub fn new(policy: Arc<RwLock<Loaded>>, desktop: Arc<dyn Desktop>) -> Self {
        Self { policy, desktop }
    }

    fn check_path(&self, raw: &Value, kind: PathKind) -> Result<PathBuf, Reply> {
        let Some(raw) = raw.as_str() else {
            return Err(refused("the command needs args.path"));
        };
        let policy = self.policy.read().unwrap();
        policy
            .policy()
            .check_path(raw, kind)
            .map(|p| plain_path(&p))
            .map_err(|r| refused(r.reason()))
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
            Ok(None) => answered(NO_RESPONSE),
            Err(_) => failed("The question"),
        }
    }

    fn open_file(&self, c: &Command) -> Reply {
        let file = match self.check_path(&c.args["path"], PathKind::File) {
            Ok(f) => f,
            Err(r) => return r,
        };
        let line = c.args["line"]
            .as_u64()
            .filter(|l| (1..=10_000_000).contains(l))
            .map(|l| l as u32);
        if c.args["editor"].as_str() == Some("vscode") {
            return match self.desktop.open_in_vscode(&file, line) {
                Ok(()) => answered("Opened in VS Code."),
                Err(_) => failed("Opening in VS Code"),
            };
        }
        let ext = file
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !DEFAULT_APP_TYPES.contains(&ext.as_str()) {
            return refused(
                "this file type opens only in VS Code here (set args.editor to vscode)",
            );
        }
        match self.desktop.open_default(&file) {
            Ok(()) => answered("Opened."),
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
        let folder = match self.check_path(&c.args["path"], PathKind::Folder) {
            Ok(f) => f,
            Err(r) => return r,
        };
        match self.desktop.open_terminal(&folder) {
            Ok(()) => answered("Terminal opened."),
            Err(_) => failed("Opening the terminal"),
        }
    }
}

impl Executor for Actions {
    fn run(&self, c: &Command) -> Reply {
        // The stamped sender first, before the arguments are read at all.
        let allowed = self
            .policy
            .read()
            .unwrap()
            .policy()
            .check_sender(&c.sender_kind, c.kind);
        if let Err(r) = allowed {
            return refused(r.reason());
        }
        match c.kind {
            CommandKind::ShowNotification => self.show_notification(c),
            CommandKind::AskUser => self.ask_user(c),
            CommandKind::OpenFile => self.open_file(c),
            CommandKind::OpenTerminal => self.open_terminal(c),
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
            _d: Duration,
        ) -> Result<Option<String>, String> {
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
    }

    struct Setup {
        _dir: tempfile::TempDir,
        root: PathBuf,
        desktop: Arc<FakeDesktop>,
        actions: Actions,
    }

    fn setup_with(policy: impl FnOnce(&Path) -> Policy, desktop: FakeDesktop) -> Setup {
        let dir = tempfile::tempdir().unwrap();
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
        setup_with(Policy::default_for, FakeDesktop::default())
    }

    fn cmd(name: &str, kind: &str, args: Value) -> Command {
        Command {
            id: "c1".into(),
            name: name.into(),
            kind: CommandKind::from_name(name),
            sender_kind: kind.into(),
            sender_name: "Duet".into(),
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
                let mut p = Policy::default_for(home);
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
            Policy::default_for,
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

    #[test]
    fn no_response_lands_inside_the_labs_wait() {
        // Worst case: the command waits one 3 s poll, then a report retry.
        let poll = Duration::from_secs(3);
        let report = Duration::from_secs(5);
        assert!(ASK_TIMEOUT + poll + report <= LAB_ASK_WAIT);
    }
}
