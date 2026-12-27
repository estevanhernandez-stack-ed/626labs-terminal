//! The Agent's rotating activity log.
//!
//! It records what happened by kind and id only. A command's payload (a path,
//! a question, a message) never reaches the log: the API takes a
//! [`CommandKind`] and a [`CommandId`], and neither can carry free text. An
//! id that is not a plain id is written as `invalid`.
//!
//! The file is `agent.log` in the Agent's home folder. At `max_bytes` it rolls
//! to `agent.1.log`, the older ones shift up, and only `keep` old files stay.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Default size at which the log rolls: 1 MiB.
pub const DEFAULT_MAX_BYTES: u64 = 1024 * 1024;
/// Default number of rolled files to keep.
pub const DEFAULT_KEEP: usize = 3;

/// The seven actions the Agent runs, plus anything else the Lab might send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandKind {
    ShowNotification,
    AskUser,
    OpenFile,
    OpenTerminal,
    ShowReport,
    ProposeCommand,
    RunRecipe,
    Other,
}

impl CommandKind {
    /// Maps the Lab's command name; an unknown name is [`CommandKind::Other`],
    /// so a name the Agent does not run still never lands in the log as text.
    pub fn from_name(name: &str) -> Self {
        match name {
            "showNotification" => Self::ShowNotification,
            "askUser" => Self::AskUser,
            "openFile" => Self::OpenFile,
            "openTerminal" => Self::OpenTerminal,
            "showReport" => Self::ShowReport,
            "proposeCommand" => Self::ProposeCommand,
            "runRecipe" => Self::RunRecipe,
            _ => Self::Other,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::ShowNotification => "showNotification",
            Self::AskUser => "askUser",
            Self::OpenFile => "openFile",
            Self::OpenTerminal => "openTerminal",
            Self::ShowReport => "showReport",
            Self::ProposeCommand => "proposeCommand",
            Self::RunRecipe => "runRecipe",
            Self::Other => "other",
        }
    }
}

/// A command id fit for the log: 1 to 64 of `[A-Za-z0-9_-]`, else `invalid`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandId(String);

impl CommandId {
    pub fn new(raw: &str) -> Self {
        let ok = !raw.is_empty()
            && raw.len() <= 64
            && raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        Self(if ok {
            raw.to_owned()
        } else {
            "invalid".to_owned()
        })
    }
}

/// How a command ended, as the Agent reports it to the Lab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Answered,
    Failed,
    Refused,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Answered => "answered",
            Self::Failed => "failed",
            Self::Refused => "refused",
        }
    }
}

/// One line in the log. Only fixed words, kinds and ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Started,
    Stopped,
    Received(CommandKind, CommandId),
    Finished(CommandKind, CommandId, Outcome),
    /// An update was downloaded. The version is digits and dots only
    /// (updater::clean_version).
    UpdateReady(String),
    /// The approval bar's outcome. The choice is a fixed word
    /// (approval::Choice::as_str); the path never reaches the log.
    Approval(CommandKind, CommandId, &'static str),
    /// A Remote Control session started from the window. The name is
    /// letters, digits, `-` and `_` only (sessions::valid_name).
    SessionStarted(String),
    /// It ended, with its exit code when Windows gave one.
    SessionEnded(String, Option<i64>),
    /// A `claude` that was found and not used: where it was and why, in
    /// fixed words, never its path.
    #[cfg(unix)]
    SessionClaudeSkipped(&'static str, &'static str),
    /// A session's reply was shown as its report. Name only, never text.
    SessionReport(String),
    /// An inbox file was refused, with a fixed reason word.
    SessionReportRefused(&'static str),
    /// The report window could not be built. No error text is logged.
    ReportWindowFailed,
    /// A late answer was sent from Missed, or not: id and a fixed word only.
    LateAnswer(CommandId, &'static str),
    /// What became of a recipe's result: id and a fixed word only, never
    /// the exit code or the text.
    RunResult(CommandId, &'static str),
    /// The Terminal said hello over the pipe.
    TerminalConnected,
    /// A pipe peer was refused, with a fixed word (`peer`, `handshake`,
    /// `version`). Its path never reaches the log.
    TerminalRefused(&'static str),
    /// recipes.json was saved from the window. The count only: never a name,
    /// a folder or a command.
    RecipesSaved(usize),
    /// A timed approval was granted. The grant's random id only: never a
    /// command, a folder or a label.
    TimedGranted(CommandId),
    /// A command ran under a timed approval. The id only.
    TimedRun(CommandId),
    /// A timed approval was revoked. The id only.
    TimedRevoked(CommandId),
    /// A phone was paired, removed, or suspended by the Lab. The id only:
    /// never its name or a key.
    PhonePaired(CommandId),
    PhoneRemoved(CommandId),
    PhoneSuspended(CommandId),
    /// An answer said to come from a phone failed a check. The command's id.
    PhoneAnswerRefused(CommandId),
}

impl Event {
    fn line(&self) -> String {
        match self {
            Self::Started => "started".to_owned(),
            Self::Stopped => "stopped".to_owned(),
            Self::Received(k, id) => format!("received {} {}", k.as_str(), id.0),
            Self::Finished(k, id, o) => format!("finished {} {} {}", k.as_str(), id.0, o.as_str()),
            Self::UpdateReady(v) => format!("update ready {v}"),
            Self::Approval(k, id, choice) => {
                format!("approval {} {} {choice}", k.as_str(), id.0)
            }
            Self::SessionStarted(name) => format!("session started {}", log_name(name)),
            Self::ReportWindowFailed => "report window failed".to_owned(),
            Self::TerminalConnected => "terminal connected".to_owned(),
            Self::TerminalRefused(why) => format!("terminal refused {why}"),
            Self::RecipesSaved(n) => format!("recipes saved {n}"),
            Self::TimedGranted(id) => format!("timed granted {}", id.0),
            Self::TimedRun(id) => format!("timed run {}", id.0),
            Self::TimedRevoked(id) => format!("timed revoked {}", id.0),
            Self::PhonePaired(id) => format!("phone paired {}", id.0),
            Self::PhoneRemoved(id) => format!("phone removed {}", id.0),
            Self::PhoneSuspended(id) => format!("phone suspended {}", id.0),
            Self::PhoneAnswerRefused(id) => format!("phone answer refused {}", id.0),
            Self::LateAnswer(id, how) => format!("late answer {} {how}", id.0),
            Self::RunResult(id, how) => format!("run result {} {how}", id.0),
            #[cfg(unix)]
            Self::SessionClaudeSkipped(place, why) => {
                format!("session claude skipped {place} {why}")
            }
            Self::SessionReport(name) => format!("session report {}", log_name(name)),
            Self::SessionReportRefused(why) => format!("session report refused {why}"),
            Self::SessionEnded(name, code) => match code {
                Some(c) => format!("session ended {} {c}", log_name(name)),
                None => format!("session ended {}", log_name(name)),
            },
        }
    }
}

/// A session name for a log line: it is already checked, but the log never
/// takes free text on trust.
fn log_name(name: &str) -> &str {
    if crate::sessions::valid_name(name) {
        name
    } else {
        "?"
    }
}

/// A size-rotated log file. Writes are serialized; a failed write is dropped,
/// because the log must never stop the Agent.
pub struct ActivityLog {
    dir: PathBuf,
    max_bytes: u64,
    keep: usize,
    lock: Mutex<()>,
}

impl ActivityLog {
    pub fn new(dir: &Path, max_bytes: u64, keep: usize) -> Self {
        Self {
            dir: dir.to_path_buf(),
            max_bytes: max_bytes.max(1),
            keep,
            lock: Mutex::new(()),
        }
    }

    fn file(&self, n: usize) -> PathBuf {
        if n == 0 {
            self.dir.join("agent.log")
        } else {
            self.dir.join(format!("agent.{n}.log"))
        }
    }

    fn rotate(&self) {
        if self.keep == 0 {
            let _ = fs::remove_file(self.file(0));
            return;
        }
        let _ = fs::remove_file(self.file(self.keep));
        for n in (0..self.keep).rev() {
            let from = self.file(n);
            if from.exists() {
                let _ = fs::rename(&from, self.file(n + 1));
            }
        }
    }

    /// Appends one event with a UTC epoch-millisecond timestamp.
    pub fn record(&self, event: &Event) {
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        self.record_at(at, event);
    }

    fn record_at(&self, at_ms: u128, event: &Event) {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        if crate::files::make_dir(&self.dir).is_err() {
            return;
        }
        if fs::metadata(self.file(0)).map(|m| m.len()).unwrap_or(0) >= self.max_bytes {
            self.rotate();
        }
        if let Ok(mut f) = crate::files::append(&self.file(0)) {
            let _ = writeln!(f, "{at_ms} {}", event.line());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("626labs-agent-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn writes_kind_and_id_only() {
        let dir = temp_dir("kind-id");
        let log = ActivityLog::new(&dir, DEFAULT_MAX_BYTES, DEFAULT_KEEP);
        log.record_at(
            1,
            &Event::Received(CommandKind::from_name("openFile"), CommandId::new("cmd_42")),
        );
        log.record_at(
            2,
            &Event::Finished(
                CommandKind::OpenFile,
                CommandId::new("cmd_42"),
                Outcome::Refused,
            ),
        );
        let text = fs::read_to_string(dir.join("agent.log")).unwrap();
        assert_eq!(
            text,
            "1 received openFile cmd_42\n2 finished openFile cmd_42 refused\n"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn free_text_never_reaches_the_log() {
        let dir = temp_dir("free-text");
        let log = ActivityLog::new(&dir, DEFAULT_MAX_BYTES, DEFAULT_KEEP);
        let secret = r"C:\Users\someone\secret plans.txt";
        log.record_at(
            1,
            &Event::Received(CommandKind::from_name(secret), CommandId::new(secret)),
        );
        log.record_at(
            2,
            &Event::Received(CommandKind::AskUser, CommandId::new("a\nb")),
        );
        let text = fs::read_to_string(dir.join("agent.log")).unwrap();
        assert_eq!(
            text,
            "1 received other invalid\n2 received askUser invalid\n"
        );
        assert!(!text.contains("secret"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn terminal_events_are_fixed_words() {
        assert_eq!(Event::TerminalConnected.line(), "terminal connected");
        assert_eq!(
            Event::TerminalRefused("peer").line(),
            "terminal refused peer"
        );
    }

    #[test]
    fn timed_events_carry_the_id_only() {
        let id = CommandId::new("0a1b2c");
        assert_eq!(
            Event::TimedGranted(id.clone()).line(),
            "timed granted 0a1b2c"
        );
        assert_eq!(Event::TimedRun(id.clone()).line(), "timed run 0a1b2c");
        assert_eq!(Event::TimedRevoked(id).line(), "timed revoked 0a1b2c");
        // An id that is not plain never reaches the line.
        let bad = CommandId::new("C:\\secret path");
        assert!(!Event::TimedRun(bad).line().contains("secret"));
    }

    #[test]
    fn recipes_saved_is_a_count_only() {
        assert_eq!(Event::RecipesSaved(3).line(), "recipes saved 3");
    }

    #[test]
    fn rejects_ids_that_are_not_plain() {
        assert_eq!(CommandId::new(""), CommandId::new("x y"));
        assert_eq!(CommandId::new(&"a".repeat(65)).0, "invalid");
        assert_eq!(CommandId::new(&"a".repeat(64)).0, "a".repeat(64));
        assert_eq!(CommandId::new("r_0f9A-z").0, "r_0f9A-z");
    }

    #[test]
    fn rotates_at_the_size_limit_and_keeps_only_n_files() {
        let dir = temp_dir("rotate");
        // Each line is "N started\n": 10 bytes for N under 10.
        let log = ActivityLog::new(&dir, 20, 2);
        for n in 1..=9 {
            log.record_at(n, &Event::Started);
        }
        let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap_or_default();
        assert_eq!(read("agent.log"), "9 started\n");
        assert_eq!(read("agent.1.log"), "7 started\n8 started\n");
        assert_eq!(read("agent.2.log"), "5 started\n6 started\n");
        assert!(!dir.join("agent.3.log").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
