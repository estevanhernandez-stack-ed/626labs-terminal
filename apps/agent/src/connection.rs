//! The connection loop (build plan B5).
//!
//! One loop per machine. It registers the session, polls for commands every
//! 3 seconds and registers again every 30 as a heartbeat. After 5 minutes
//! with no command it polls every 10 seconds, until the next command comes
//! (each poll costs the Lab database reads and a write). On a failure it
//! backs off with jitter; a 403 means the machine was revoked and the loop
//! stops. Each command runs on its own thread so a question that waits for an
//! answer never holds up the poll.
//!
//! The Lab re-delivers a command whose lease ran out. The last 500 finished
//! command ids are kept on disk, so a re-delivery is reported again and never
//! run twice, also across a restart.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::activity_log::{ActivityLog, CommandId, CommandKind, Event, Outcome};
use crate::lane::Lane;
use crate::machine_call::MachineTransport;
use crate::run_result::RunResults;

/// Where finished command ids are kept in the Agent home folder.
pub const FINISHED_FILE: &str = "finished.json";
/// How many finished ids are kept.
pub const FINISHED_KEEP: usize = 500;
/// The actions this Agent can run, sent with each heartbeat.
pub const CAPABILITIES: [&str; 7] = [
    "showNotification",
    "askUser",
    "openFile",
    "openTerminal",
    "showReport",
    "proposeCommand",
    "runRecipe",
];

/// The loop's intervals. The defaults are the build plan's; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub poll_every: Duration,
    /// The poll interval when the machine is quiet.
    pub quiet_poll_every: Duration,
    /// The machine is quiet when no command came for this long, none runs,
    /// and nothing on the machine says that it is busy.
    pub quiet_after: Duration,
    pub heartbeat_every: Duration,
    pub backoff_base: Duration,
    pub backoff_max: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            poll_every: Duration::from_secs(3),
            // Well inside the Lab's limits: a command waits 2 minutes to be
            // fetched, and a machine counts as online for 90 seconds.
            quiet_poll_every: Duration::from_secs(10),
            quiet_after: Duration::from_secs(5 * 60),
            heartbeat_every: Duration::from_secs(30),
            backoff_base: Duration::from_secs(1),
            backoff_max: Duration::from_secs(60),
        }
    }
}

/// What the tray and the Status view show. camelCase for the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ConnectionView {
    Stopped,
    Connecting,
    Connected,
    Reconnecting { attempt: u32 },
    Revoked,
}

impl ConnectionView {
    /// The tray's words for this state.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Stopped => "Not connected",
            Self::Connecting => "Connecting",
            Self::Connected => "Connected",
            Self::Reconnecting { .. } => "Reconnecting",
            Self::Revoked => "Revoked",
        }
    }
}

/// One command as the Lab delivers it. The sender kind is the Lab's stamp
/// (`sender.kind`); nothing else in the payload names who sent it.
#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub id: String,
    pub name: String,
    pub kind: CommandKind,
    pub sender_kind: String,
    /// The Lab's name for the sender's key or grant. A label to show, never
    /// an identity: decisions use [`Command::sender_kind`] only.
    pub sender_name: String,
    /// The Lab's id for the sender's key or grant, from the stamped `sender`
    /// object only, never from `args`. Empty when the Lab sent none. It is
    /// part of a timed approval's key (`timed.rs`).
    pub sender_id: String,
    pub args: Value,
}

/// How a command ended, with the text that goes back to the sender.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub outcome: Outcome,
    pub response: String,
}

/// Runs one command. B6 supplies the four actions.
pub trait Executor: Send + Sync {
    fn run(&self, command: &Command) -> Reply;
}

/// The executor until the actions land (B6): every command is refused.
pub struct RefuseAll;

impl Executor for RefuseAll {
    fn run(&self, _command: &Command) -> Reply {
        Reply {
            outcome: Outcome::Refused,
            response: "This Agent version does not run commands yet.".to_owned(),
        }
    }
}

/// The Lab's word for an outcome in `complete_ide_command`.
pub fn lab_status(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Answered => "answered",
        Outcome::Failed => "failed",
        Outcome::Refused => "rejected",
    }
}

fn valid_id(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The commands in a `poll_ide_commands` result (a JSON array as text). An
/// entry without a usable id or command name is dropped: there is nothing
/// to report it against.
pub fn parse_commands(result: &str) -> Vec<Command> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(result) else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter_map(|item| {
            let id = item.get("id")?.as_str()?.to_owned();
            let name = item.get("command")?.as_str()?.to_owned();
            if !valid_id(&id) {
                return None;
            }
            let sender_kind = item
                .get("sender")
                .and_then(|s| s.get("kind"))
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_owned();
            let sender_name = item
                .get("sender")
                .and_then(|s| s.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let sender_id = item
                .get("sender")
                .and_then(|s| s.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            Some(Command {
                kind: CommandKind::from_name(&name),
                args: item.get("args").cloned().unwrap_or(Value::Null),
                id,
                name,
                sender_kind,
                sender_name,
                sender_id,
            })
        })
        .collect()
}

/// The wait before retry number `attempt` (1, 2, …): the base doubled per
/// attempt up to the cap, then a random point in its upper half, so machines
/// that lost the Lab together do not come back together.
pub fn backoff_delay(timing: &Timing, attempt: u32, unit: f64) -> Duration {
    let doublings = attempt.saturating_sub(1).min(16);
    let cap = timing
        .backoff_base
        .saturating_mul(1u32 << doublings)
        .min(timing.backoff_max);
    let unit = unit.clamp(0.0, 1.0);
    cap / 2 + cap.mul_f64(unit / 2.0)
}

fn random_unit() -> f64 {
    let mut b = [0u8; 4];
    if getrandom::getrandom(&mut b).is_err() {
        return 0.5;
    }
    f64::from(u32::from_le_bytes(b)) / f64::from(u32::MAX)
}

/// One finished command as kept on disk: its id and the Lab status sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishedEntry {
    pub id: String,
    pub status: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FinishedFile {
    version: u32,
    finished: Vec<FinishedEntry>,
}

/// The last [`FINISHED_KEEP`] finished commands, oldest first.
pub struct Finished {
    entries: VecDeque<FinishedEntry>,
    ids: HashSet<String>,
    path: Option<PathBuf>,
}

impl Finished {
    pub fn in_memory() -> Self {
        Self {
            entries: VecDeque::new(),
            ids: HashSet::new(),
            path: None,
        }
    }

    /// Reads the file in `home`. A missing or damaged file starts empty.
    pub fn load(home: &Path) -> Self {
        let path = home.join(FINISHED_FILE);
        let mut me = Self::in_memory();
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(file) = serde_json::from_str::<FinishedFile>(&text) {
                for e in file.finished.into_iter().filter(|e| valid_id(&e.id)) {
                    me.push(e);
                }
            }
        }
        me.path = Some(path);
        me
    }

    fn push(&mut self, entry: FinishedEntry) {
        if self.ids.insert(entry.id.clone()) {
            self.entries.push_back(entry);
        }
        while self.entries.len() > FINISHED_KEEP {
            if let Some(old) = self.entries.pop_front() {
                self.ids.remove(&old.id);
            }
        }
    }

    pub fn status_of(&self, id: &str) -> Option<&str> {
        if !self.ids.contains(id) {
            return None;
        }
        self.entries
            .iter()
            .rev()
            .find(|e| e.id == id)
            .map(|e| e.status.as_str())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Records a finished command and saves the file (temp file, then rename).
    pub fn record(&mut self, id: &str, status: &str) {
        self.push(FinishedEntry {
            id: id.to_owned(),
            status: status.to_owned(),
        });
        if let Some(path) = &self.path {
            let file = FinishedFile {
                version: 1,
                finished: self.entries.iter().cloned().collect(),
            };
            if let Ok(text) = serde_json::to_string(&file) {
                let tmp = path.with_extension("json.tmp");
                if crate::files::write(&tmp, text).is_ok() {
                    let _ = fs::rename(&tmp, path);
                }
            }
        }
    }
}

/// The text a re-delivered, already finished command is reported with.
pub const ALREADY_FINISHED: &str = "Already finished on this machine.";

/// Called after each heartbeat the Lab accepted, with the signed line to it.
/// It runs on the loop's thread, so it must return at once.
pub type OnHeartbeat = Box<dyn Fn(&Arc<dyn MachineTransport>) + Send + Sync>;

/// Says if something on this machine makes a command likely soon, such as a
/// running session. The loop then keeps the short poll interval.
pub type IsBusy = Box<dyn Fn() -> bool + Send + Sync>;

/// Called when the connection state changes (the tray tooltip).
pub type OnChange = Box<dyn Fn(&ConnectionView) + Send + Sync>;

/// The running loop for one enrolled machine.
pub struct Connection {
    lane: Lane,
    transport: Arc<dyn MachineTransport>,
    executor: Arc<dyn Executor>,
    log: Option<Arc<ActivityLog>>,
    finished: Mutex<Finished>,
    in_flight: Mutex<HashSet<String>>,
    view: Mutex<ConnectionView>,
    stop: AtomicBool,
    timing: Timing,
    on_change: Option<OnChange>,
    /// Told when the Lab accepted a command as answered: a recipe's result
    /// may go out only after that.
    results: Option<Arc<RunResults>>,
    on_heartbeat: Mutex<Option<OnHeartbeat>>,
    is_busy: Mutex<Option<IsBusy>>,
    /// When the Lab last delivered a command.
    last_command: Mutex<Option<Instant>>,
}

impl Connection {
    // The lane is first and has no default: a loop cannot be made without one.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        lane: Lane,
        transport: Arc<dyn MachineTransport>,
        executor: Arc<dyn Executor>,
        log: Option<Arc<ActivityLog>>,
        finished: Finished,
        timing: Timing,
        on_change: Option<OnChange>,
        results: Option<Arc<RunResults>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            lane,
            transport,
            executor,
            log,
            finished: Mutex::new(finished),
            in_flight: Mutex::new(HashSet::new()),
            view: Mutex::new(ConnectionView::Stopped),
            stop: AtomicBool::new(false),
            timing,
            on_change,
            results,
            on_heartbeat: Mutex::new(None),
            is_busy: Mutex::new(None),
            last_command: Mutex::new(None),
        })
    }

    pub fn view(&self) -> ConnectionView {
        self.view.lock().unwrap().clone()
    }

    fn set_view(&self, view: ConnectionView) {
        let changed = {
            let mut v = self.view.lock().unwrap();
            let changed = *v != view;
            *v = view.clone();
            changed
        };
        if changed {
            if let Some(f) = &self.on_change {
                f(&view);
            }
        }
    }

    /// Set before `start`.
    pub fn set_on_heartbeat(&self, f: OnHeartbeat) {
        *self.on_heartbeat.lock().unwrap() = Some(f);
    }

    /// Set before `start`.
    pub fn set_is_busy(&self, f: IsBusy) {
        *self.is_busy.lock().unwrap() = Some(f);
    }

    /// How long to wait before the next poll. Short while a command runs,
    /// for `quiet_after` from the last delivered command, and while the
    /// machine says that it is busy. Long at all other times.
    fn poll_interval(&self) -> Duration {
        let recent = self
            .last_command
            .lock()
            .unwrap()
            .is_some_and(|t| t.elapsed() < self.timing.quiet_after);
        if recent
            || !self.in_flight.lock().unwrap().is_empty()
            || self.is_busy.lock().unwrap().as_ref().is_some_and(|f| f())
        {
            self.timing.poll_every
        } else {
            self.timing.quiet_poll_every.max(self.timing.poll_every)
        }
    }

    /// Starts the loop on its own thread.
    pub fn start(self: &Arc<Self>) {
        if !self.lane.may_call_lab() {
            return;
        }
        let me = Arc::clone(self);
        std::thread::spawn(move || me.run());
    }

    /// Asks the loop to end. A command already running still reports back.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(r) = &self.results {
            r.clear();
        }
        if self.view() != ConnectionView::Revoked {
            self.set_view(ConnectionView::Stopped);
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Sleeps in short steps so a stop is seen quickly.
    fn pause(&self, total: Duration) {
        let step = Duration::from_millis(50).min(total.max(Duration::from_millis(1)));
        let until = Instant::now() + total;
        while !self.stopped() && Instant::now() < until {
            std::thread::sleep(step.min(until.saturating_duration_since(Instant::now())));
        }
    }

    fn record(&self, event: Event) {
        if let Some(log) = &self.log {
            log.record(&event);
        }
    }

    pub(crate) fn run(self: Arc<Self>) {
        if !self.lane.may_call_lab() {
            return;
        }
        self.set_view(ConnectionView::Connecting);
        let mut last_heartbeat: Option<Instant> = None;
        let mut attempt: u32 = 0;
        while !self.stopped() {
            let due = last_heartbeat.is_none_or(|t| t.elapsed() >= self.timing.heartbeat_every);
            let step = if due {
                self.call(
                    "register_ide_session",
                    &json!({ "capabilities": CAPABILITIES }),
                )
                .map(|_| {
                    last_heartbeat = Some(Instant::now());
                    if let Some(f) = self.on_heartbeat.lock().unwrap().as_ref() {
                        f(&self.transport);
                    }
                })
            } else {
                Ok(())
            }
            .and_then(|()| self.call("poll_ide_commands", &json!({})))
            .map(|body| {
                let result = body.get("result").and_then(Value::as_str).unwrap_or("[]");
                for command in parse_commands(result) {
                    // Also a re-delivery: the sender is still at work.
                    *self.last_command.lock().unwrap() = Some(Instant::now());
                    self.dispatch(command);
                }
            });
            if self.stopped() {
                break;
            }
            match step {
                Ok(_) => {
                    attempt = 0;
                    self.set_view(ConnectionView::Connected);
                    self.pause(self.poll_interval());
                }
                Err(CallError::Revoked) => {
                    self.set_view(ConnectionView::Revoked);
                    self.stop.store(true, Ordering::SeqCst);
                    break;
                }
                Err(CallError::Retry) => {
                    attempt = attempt.saturating_add(1);
                    // The heartbeat goes first on the next good round.
                    last_heartbeat = None;
                    self.set_view(ConnectionView::Reconnecting { attempt });
                    self.pause(backoff_delay(&self.timing, attempt, random_unit()));
                }
            }
        }
    }

    fn call(&self, tool: &str, body: &Value) -> Result<Value, CallError> {
        if !self.lane.may_call_lab() {
            return Err(CallError::Retry);
        }
        match self.transport.call(tool, body) {
            Ok((200, json)) => Ok(json),
            Ok((403, _)) => Err(CallError::Revoked),
            _ => Err(CallError::Retry),
        }
    }

    fn dispatch(self: &Arc<Self>, command: Command) {
        // Checked first: a command still running here is ignored, also once
        // it is recorded as finished and its report is still on the way.
        // A redelivery in that gap must not send a second report, or the
        // placeholder below could replace the real answer at the Lab.
        if self.in_flight.lock().unwrap().contains(&command.id) {
            return;
        }
        let previous = self
            .finished
            .lock()
            .unwrap()
            .status_of(&command.id)
            .map(str::to_owned);
        if let Some(status) = previous {
            // Finished before, but the report did not land: report again.
            self.complete(&command.id, &status, ALREADY_FINISHED);
            return;
        }
        if !self.in_flight.lock().unwrap().insert(command.id.clone()) {
            return;
        }
        let log_id = CommandId::new(&command.id);
        self.record(Event::Received(command.kind, log_id.clone()));
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            let reply = me.executor.run(&command);
            let status = lab_status(reply.outcome);
            // Recorded before reporting, so a crash mid-report never re-runs it.
            me.finished.lock().unwrap().record(&command.id, status);
            me.complete(&command.id, status, &reply.response);
            me.in_flight.lock().unwrap().remove(&command.id);
            me.record(Event::Finished(command.kind, log_id, reply.outcome));
        });
    }

    /// Reports an outcome, with a few quick retries. A refusal from the Lab
    /// (a 400, such as a lease taken by another machine) is final.
    fn complete(&self, id: &str, status: &str, response: &str) {
        if !self.lane.may_call_lab() {
            return;
        }
        let body = json!({ "commandId": id, "status": status, "response": response });
        for attempt in 1..=3u32 {
            match self.transport.call("complete_ide_command", &body) {
                Ok((200, _)) => {
                    if let (Some(r), "answered") = (&self.results, status) {
                        r.accepted(id, &self.transport);
                    }
                    return;
                }
                Ok((400 | 403, _)) => return,
                _ => self.pause(backoff_delay(&self.timing, attempt, random_unit())),
            }
        }
    }
}

enum CallError {
    Revoked,
    Retry,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn fast() -> Timing {
        Timing {
            poll_every: Duration::from_millis(10),
            quiet_poll_every: Duration::from_millis(10),
            quiet_after: Duration::from_secs(60),
            heartbeat_every: Duration::from_millis(200),
            backoff_base: Duration::from_millis(5),
            backoff_max: Duration::from_millis(20),
        }
    }

    /// A Lab double: queued poll results, a fixed status per tool, and a
    /// record of every call.
    #[derive(Default)]
    struct FakeLab {
        calls: Mutex<Vec<(String, Value)>>,
        polls: Mutex<VecDeque<Result<(u16, Value), String>>>,
        status: Mutex<Option<u16>>,
    }

    impl FakeLab {
        fn queue_commands(&self, commands: Value) {
            self.polls.lock().unwrap().push_back(Ok((
                200,
                json!({ "success": true, "result": commands.to_string() }),
            )));
        }
        fn count(&self, tool: &str) -> usize {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|(t, _)| t == tool)
                .count()
        }
        fn completions(&self) -> Vec<Value> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|(t, _)| t == "complete_ide_command")
                .map(|(_, b)| b.clone())
                .collect()
        }
    }

    impl MachineTransport for FakeLab {
        fn call(&self, tool: &str, body: &Value) -> Result<(u16, Value), String> {
            self.calls
                .lock()
                .unwrap()
                .push((tool.to_owned(), body.clone()));
            if let Some(code) = *self.status.lock().unwrap() {
                return Ok((code, json!({ "error": "x" })));
            }
            if tool == "poll_ide_commands" {
                if let Some(next) = self.polls.lock().unwrap().pop_front() {
                    return next;
                }
                return Ok((200, json!({ "success": true, "result": "[]" })));
            }
            Ok((200, json!({ "success": true, "result": "ok" })))
        }
    }

    struct Counting(AtomicUsize);
    impl Executor for Counting {
        fn run(&self, _c: &Command) -> Reply {
            self.0.fetch_add(1, Ordering::SeqCst);
            Reply {
                outcome: Outcome::Answered,
                response: "done".to_owned(),
            }
        }
    }

    fn wait_for(mut f: impl FnMut() -> bool) -> bool {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    fn command(id: &str) -> Value {
        json!({ "id": id, "command": "showNotification", "args": { "message": "hi" },
                "sender": { "kind": "oauth", "id": "client", "name": "Duet" } })
    }

    fn connect(lab: &Arc<FakeLab>, exec: Arc<dyn Executor>, finished: Finished) -> Arc<Connection> {
        let c = Connection::new(
            Lane::Lab,
            lab.clone(),
            exec,
            None,
            finished,
            fast(),
            None,
            None,
        );
        c.start();
        c
    }

    #[test]
    fn parses_the_stamped_sender_and_drops_unusable_entries() {
        let text = json!([
            command("c1"),
            { "id": "bad id!", "command": "showNotification" },
            { "id": "c3" },
            { "id": "c4", "command": "openTerminal", "args": { "path": "C:\\x" },
              "from": "Someone Else" }
        ])
        .to_string();
        let got = parse_commands(&text);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].sender_kind, "oauth");
        assert_eq!(got[0].sender_id, "client");
        assert_eq!(got[0].kind, CommandKind::ShowNotification);
        // A display name in the payload is never taken as the sender.
        assert_eq!(got[1].sender_kind, "unknown");
        assert_eq!(got[1].sender_id, "");
        assert_eq!(got[1].kind, CommandKind::OpenTerminal);
        assert!(parse_commands("not json").is_empty());
        assert!(parse_commands("{\"id\":\"c1\"}").is_empty());
    }

    /// Short polls every 10 ms, quiet polls every 2 s, quiet 300 ms after a
    /// command. No heartbeat after the first, so only polls are counted.
    fn quiet() -> Timing {
        Timing {
            poll_every: Duration::from_millis(10),
            quiet_poll_every: Duration::from_secs(2),
            quiet_after: Duration::from_millis(300),
            heartbeat_every: Duration::from_secs(600),
            ..fast()
        }
    }

    fn polls(lab: &FakeLab) -> usize {
        lab.count("poll_ide_commands")
    }

    #[test]
    fn the_default_quiet_poll_fits_the_labs_limits() {
        let t = Timing::default();
        assert_eq!(t.poll_every, Duration::from_secs(3));
        assert_eq!(t.quiet_poll_every, Duration::from_secs(10));
        assert_eq!(t.quiet_after, Duration::from_secs(300));
        // The Lab drops a command that nobody fetched in 2 minutes, and
        // calls a machine offline after 90 seconds (Project-626Labs
        // `COMMAND_TTL_MS`, `ONLINE_WINDOW_MS`). Stay far inside both, also
        // with one lost poll.
        assert!(t.quiet_poll_every * 3 <= Duration::from_secs(90));
    }

    #[test]
    fn a_quiet_machine_polls_slowly() {
        let lab = Arc::new(FakeLab::default());
        let c = Connection::new(
            Lane::Lab,
            lab.clone(),
            Arc::new(RefuseAll),
            None,
            Finished::in_memory(),
            quiet(),
            None,
            None,
        );
        c.start();
        assert!(wait_for(|| polls(&lab) == 1));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(
            polls(&lab),
            1,
            "the second poll waits for the long interval"
        );
        c.stop();
    }

    #[test]
    fn a_command_brings_the_short_interval_back_for_a_while() {
        let lab = Arc::new(FakeLab::default());
        lab.queue_commands(json!([command("c1")]));
        let c = Connection::new(
            Lane::Lab,
            lab.clone(),
            Arc::new(Counting(AtomicUsize::new(0))),
            None,
            Finished::in_memory(),
            quiet(),
            None,
            None,
        );
        c.start();
        // Many polls inside `quiet_after`: 300 ms at 10 ms each.
        assert!(wait_for(|| polls(&lab) >= 8));
        // Then the long interval again. A poll that had started when the
        // quiet time began can still land, so allow one more.
        assert!(wait_for(|| c.poll_interval() == Duration::from_secs(2)));
        std::thread::sleep(Duration::from_millis(50));
        let before = polls(&lab);
        std::thread::sleep(Duration::from_millis(400));
        assert!(polls(&lab) <= before + 1, "{} then {}", before, polls(&lab));
        c.stop();
    }

    #[test]
    fn a_running_command_keeps_the_short_interval() {
        struct Slow;
        impl Executor for Slow {
            fn run(&self, _c: &Command) -> Reply {
                std::thread::sleep(Duration::from_secs(2));
                Reply {
                    outcome: Outcome::Answered,
                    response: "done".to_owned(),
                }
            }
        }
        let lab = Arc::new(FakeLab::default());
        lab.queue_commands(json!([command("c1")]));
        let c = Connection::new(
            Lane::Lab,
            lab.clone(),
            Arc::new(Slow),
            None,
            Finished::in_memory(),
            quiet(),
            None,
            None,
        );
        c.start();
        assert!(wait_for(|| polls(&lab) >= 1));
        // Past `quiet_after` (300 ms), with the command still running.
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(c.poll_interval(), Duration::from_millis(10));
        let before = polls(&lab);
        assert!(wait_for(|| polls(&lab) >= before + 5));
        c.stop();
    }

    #[test]
    fn a_busy_machine_keeps_the_short_interval() {
        let lab = Arc::new(FakeLab::default());
        let c = Connection::new(
            Lane::Lab,
            lab.clone(),
            Arc::new(RefuseAll),
            None,
            Finished::in_memory(),
            quiet(),
            None,
            None,
        );
        let busy = Arc::new(AtomicBool::new(true));
        let seen = Arc::clone(&busy);
        c.set_is_busy(Box::new(move || seen.load(Ordering::SeqCst)));
        assert_eq!(c.poll_interval(), Duration::from_millis(10));
        c.start();
        assert!(wait_for(|| polls(&lab) >= 8));
        busy.store(false, Ordering::SeqCst);
        assert_eq!(c.poll_interval(), Duration::from_secs(2));
        c.stop();
    }

    #[test]
    fn the_quiet_interval_is_never_shorter_than_the_short_one() {
        let lab = Arc::new(FakeLab::default());
        let timing = Timing {
            quiet_poll_every: Duration::from_millis(1),
            ..quiet()
        };
        let c = Connection::new(
            Lane::Lab,
            lab,
            Arc::new(RefuseAll),
            None,
            Finished::in_memory(),
            timing,
            None,
            None,
        );
        assert_eq!(c.poll_interval(), Duration::from_millis(10));
    }

    #[test]
    fn backoff_doubles_to_the_cap_and_stays_in_its_upper_half() {
        let t = Timing::default();
        assert_eq!(backoff_delay(&t, 1, 0.0), Duration::from_millis(500));
        assert_eq!(backoff_delay(&t, 1, 1.0), Duration::from_secs(1));
        assert_eq!(backoff_delay(&t, 3, 1.0), Duration::from_secs(4));
        assert_eq!(backoff_delay(&t, 30, 1.0), Duration::from_secs(60));
        assert_eq!(backoff_delay(&t, 30, 0.0), Duration::from_secs(30));
        assert_eq!(backoff_delay(&t, 0, 1.0), Duration::from_secs(1));
    }

    #[test]
    fn keeps_the_last_500_finished_and_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = Finished::load(dir.path());
        for i in 0..(FINISHED_KEEP + 5) {
            f.record(&format!("c{i}"), "answered");
        }
        assert_eq!(f.len(), FINISHED_KEEP);
        assert_eq!(f.status_of("c0"), None);
        assert_eq!(f.status_of("c504"), Some("answered"));

        let text = fs::read_to_string(dir.path().join(FINISHED_FILE)).unwrap();
        assert!(text.contains("\"finished\""));
        let again = Finished::load(dir.path());
        assert_eq!(again.len(), FINISHED_KEEP);
        assert_eq!(again.status_of("c504"), Some("answered"));
    }

    #[test]
    fn a_damaged_finished_file_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FINISHED_FILE), "{ not json").unwrap();
        assert!(Finished::load(dir.path()).is_empty());
    }

    #[test]
    fn registers_first_then_polls_and_shows_connected() {
        let lab = Arc::new(FakeLab::default());
        let c = connect(&lab, Arc::new(RefuseAll), Finished::in_memory());
        assert!(wait_for(|| lab.count("poll_ide_commands") >= 3));
        assert_eq!(c.view(), ConnectionView::Connected);
        let first = lab.calls.lock().unwrap()[0].clone();
        assert_eq!(first.0, "register_ide_session");
        assert_eq!(first.1["capabilities"], json!(CAPABILITIES));
        // The loop never names the machine: the Lab sets it from the signature.
        assert!(first.1.get("machine").is_none());
        c.stop();
    }

    #[test]
    fn sends_a_heartbeat_on_its_interval() {
        let lab = Arc::new(FakeLab::default());
        let c = connect(&lab, Arc::new(RefuseAll), Finished::in_memory());
        assert!(wait_for(|| lab.count("register_ide_session") >= 2));
        // Many polls run between two heartbeats.
        assert!(lab.count("poll_ide_commands") > lab.count("register_ide_session"));
        c.stop();
    }

    #[test]
    fn the_heartbeat_hook_runs_with_each_heartbeat_and_not_with_each_poll() {
        let lab = Arc::new(FakeLab::default());
        let c = Connection::new(
            Lane::Lab,
            lab.clone(),
            Arc::new(RefuseAll),
            None,
            Finished::in_memory(),
            fast(),
            None,
            None,
        );
        c.set_on_heartbeat(Box::new(|line| {
            let _ = line.call("phone_status", &json!({}));
        }));
        c.start();
        assert!(wait_for(|| lab.count("phone_status") >= 2));
        c.stop();
        assert!(lab.count("phone_status") <= lab.count("register_ide_session"));
        assert!(lab.count("poll_ide_commands") > lab.count("phone_status"));
    }

    #[test]
    fn runs_a_command_once_and_reports_it() {
        let lab = Arc::new(FakeLab::default());
        let exec = Arc::new(Counting(AtomicUsize::new(0)));
        let c = connect(&lab, exec.clone(), Finished::in_memory());
        lab.queue_commands(json!([command("c1")]));
        assert!(wait_for(|| lab.completions().len() == 1));
        assert_eq!(exec.0.load(Ordering::SeqCst), 1);
        assert_eq!(
            lab.completions()[0],
            json!({ "commandId": "c1", "status": "answered", "response": "done" })
        );
        c.stop();
    }

    #[test]
    fn a_redelivered_finished_command_is_reported_again_not_run_again() {
        let lab = Arc::new(FakeLab::default());
        let exec = Arc::new(Counting(AtomicUsize::new(0)));
        let mut finished = Finished::in_memory();
        finished.record("c1", "answered");
        let c = connect(&lab, exec.clone(), finished);
        lab.queue_commands(json!([command("c1")]));
        assert!(wait_for(|| lab.completions().len() == 1));
        assert_eq!(exec.0.load(Ordering::SeqCst), 0);
        assert_eq!(lab.completions()[0]["status"], "answered");
        assert_eq!(lab.completions()[0]["response"], ALREADY_FINISHED);
        c.stop();
    }

    #[test]
    fn a_redelivery_while_the_report_is_on_the_way_sends_nothing() {
        let lab = Arc::new(FakeLab::default());
        let exec = Arc::new(Counting(AtomicUsize::new(0)));
        let mut finished = Finished::in_memory();
        finished.record("c1", "answered");
        let c = Connection::new(
            Lane::Lab,
            lab.clone(),
            exec.clone(),
            None,
            finished,
            fast(),
            None,
            None,
        );
        // The state between recording a finish and the report landing.
        c.in_flight.lock().unwrap().insert("c1".to_owned());
        c.start();
        lab.queue_commands(json!([command("c1")]));
        assert!(wait_for(|| lab.count("poll_ide_commands") >= 3));
        assert!(lab.completions().is_empty(), "no second report");
        assert_eq!(exec.0.load(Ordering::SeqCst), 0);
        c.stop();
    }

    /// A recipe's run that ends before the command itself is reported.
    struct Runs(Arc<RunResults>, Outcome);
    impl Executor for Runs {
        fn run(&self, c: &Command) -> Reply {
            self.0.expect(&c.id);
            self.0.finished(&c.id, 3, "out");
            Reply {
                outcome: self.1,
                response: "started".to_owned(),
            }
        }
    }

    #[test]
    fn a_result_goes_out_only_after_the_lab_accepted_an_answered_command() {
        for (outcome, code, sends) in [
            (Outcome::Answered, None, true),
            (Outcome::Failed, None, false),
            (Outcome::Answered, Some(400), false),
        ] {
            let lab = Arc::new(FakeLab::default());
            let results = Arc::new(RunResults::new(None));
            let c = Connection::new(
                Lane::Lab,
                lab.clone(),
                Arc::new(Runs(Arc::clone(&results), outcome)),
                None,
                Finished::in_memory(),
                fast(),
                None,
                Some(results),
            );
            *lab.status.lock().unwrap() = code;
            c.dispatch(parse_commands(&json!([command("c1")]).to_string()).remove(0));
            assert!(wait_for(|| lab.count("complete_ide_command") == 1));
            if sends {
                assert!(wait_for(|| lab.count("report_result") == 1));
            }
            std::thread::sleep(Duration::from_millis(50));
            let tools: Vec<String> = lab
                .calls
                .lock()
                .unwrap()
                .iter()
                .map(|(t, _)| t.clone())
                .collect();
            let want: &[&str] = if sends {
                &["complete_ide_command", "report_result"]
            } else {
                &["complete_ide_command"]
            };
            assert_eq!(tools, want, "{outcome:?} {code:?}");
        }
    }

    #[test]
    fn the_placeholder_executor_refuses_as_rejected() {
        let lab = Arc::new(FakeLab::default());
        let c = connect(&lab, Arc::new(RefuseAll), Finished::in_memory());
        lab.queue_commands(json!([command("c9")]));
        assert!(wait_for(|| lab.completions().len() == 1));
        assert_eq!(lab.completions()[0]["status"], "rejected");
        c.stop();
    }

    #[test]
    fn a_403_means_revoked_and_the_loop_stops_calling() {
        let lab = Arc::new(FakeLab::default());
        *lab.status.lock().unwrap() = Some(403);
        let c = connect(&lab, Arc::new(RefuseAll), Finished::in_memory());
        assert!(wait_for(|| c.view() == ConnectionView::Revoked));
        let calls = lab.calls.lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(lab.calls.lock().unwrap().len(), calls);
    }

    #[test]
    fn a_failure_reconnects_with_backoff_then_recovers() {
        let lab = Arc::new(FakeLab::default());
        lab.polls
            .lock()
            .unwrap()
            .push_back(Err("the Lab could not be reached".to_owned()));
        lab.polls.lock().unwrap().push_back(Ok((500, json!({}))));
        let views = Arc::new(Mutex::new(Vec::new()));
        let seen = views.clone();
        let c = Connection::new(
            Lane::Lab,
            lab.clone(),
            Arc::new(RefuseAll),
            None,
            Finished::in_memory(),
            fast(),
            Some(Box::new(move |v: &ConnectionView| {
                seen.lock().unwrap().push(v.clone())
            })),
            None,
        );
        c.start();
        assert!(wait_for(|| lab.count("poll_ide_commands") >= 4));
        assert_eq!(c.view(), ConnectionView::Connected);
        let views = views.lock().unwrap().clone();
        assert!(views.contains(&ConnectionView::Reconnecting { attempt: 1 }));
        assert!(views.contains(&ConnectionView::Reconnecting { attempt: 2 }));
        // After a failure the heartbeat goes first again.
        assert!(lab.count("register_ide_session") >= 3);
        c.stop();
    }

    #[test]
    fn stop_ends_the_loop() {
        let lab = Arc::new(FakeLab::default());
        let c = connect(&lab, Arc::new(RefuseAll), Finished::in_memory());
        assert!(wait_for(|| lab.count("poll_ide_commands") >= 1));
        c.stop();
        std::thread::sleep(Duration::from_millis(60));
        let calls = lab.calls.lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(lab.calls.lock().unwrap().len(), calls);
        assert_eq!(c.view(), ConnectionView::Stopped);
    }
}
