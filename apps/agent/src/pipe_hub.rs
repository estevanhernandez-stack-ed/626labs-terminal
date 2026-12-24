//! The Agent's end of the local pipe to the Terminal (crates/pipe).
//!
//! The hub holds the connected Terminal clients and the decisions they send
//! back. A Decision is kept only for a proposal that is waiting for it
//! (`expect`), under that proposal's id, and the first one wins. A Decision
//! for an id nobody waits for (an unknown id, or a proposal whose deadline
//! has passed) is dropped. A RunFinished goes to `run_result.rs`, which
//! knows which commands may report one.

use pipe::Message;
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::run_result::RunResults;

/// At most this many proposals wait for a decision at once.
const MAX_WAITING: usize = 16;

/// What the command flow needs from the Terminal link. `PipeHub` is the real
/// one; tests use a fake.
pub trait Terminal: Send + Sync {
    /// A Terminal is connected, starting it when needed, within `wait`.
    fn ensure(&self, wait: Duration) -> bool;
    /// Sends one message. False when no Terminal took it.
    fn send(&self, msg: &Message) -> bool;
    /// Starts waiting for the decision on `id`. Call before sending the
    /// Propose, so a fast answer is not lost.
    fn expect(&self, id: &str);
    /// The choice for `id`, waiting until `deadline`. Ends the wait: a
    /// Decision that arrives later is dropped. `None` when none came.
    fn wait_decision(&self, id: &str, deadline: Instant) -> Option<String>;
    /// Answers `id` for a paired phone, in the same slot as the bar: the first
    /// answer wins. `wait_decision` then gives [`PHONE_ONCE`] or
    /// [`PHONE_DENY`]. True when this answer was first.
    fn phone_decision(&self, id: &str, once: bool) -> bool;
}

/// A phone's answer, as `wait_decision` gives it. No Terminal can send these
/// words: `push_decision` takes the five choices only.
pub const PHONE_ONCE: &str = "phone:once";
pub const PHONE_DENY: &str = "phone:deny";

type Writer = Arc<Mutex<Box<dyn Write + Send>>>;

#[derive(Default)]
struct Clients {
    next_id: u64,
    /// Oldest first; `send` goes to the last one.
    list: Vec<(u64, Writer)>,
}

pub struct PipeHub {
    clients: Mutex<Clients>,
    changed: Condvar,
    /// Proposal id to its choice, once it came. Present means "waiting".
    decisions: Mutex<HashMap<String, Option<String>>>,
    arrived: Condvar,
}

impl Default for PipeHub {
    fn default() -> Self {
        Self::new()
    }
}

impl PipeHub {
    pub fn new() -> Self {
        Self {
            clients: Mutex::new(Clients::default()),
            changed: Condvar::new(),
            decisions: Mutex::new(HashMap::new()),
            arrived: Condvar::new(),
        }
    }

    /// Adds a connected Terminal. Returns its id for `remove_client`.
    pub fn add_client(&self, writer: Box<dyn Write + Send>) -> u64 {
        let mut c = self.clients.lock().unwrap();
        c.next_id += 1;
        let id = c.next_id;
        c.list.push((id, Arc::new(Mutex::new(writer))));
        self.changed.notify_all();
        id
    }

    pub fn remove_client(&self, id: u64) {
        let mut c = self.clients.lock().unwrap();
        c.list.retain(|(i, _)| *i != id);
        self.changed.notify_all();
    }

    pub fn connected(&self) -> bool {
        !self.clients.lock().unwrap().list.is_empty()
    }

    /// Sends one message to the newest client. A client whose write fails is
    /// dropped, and the next newest gets the message. False when none took it.
    pub fn send(&self, msg: &Message) -> bool {
        let Ok(frame) = pipe::protocol::encode(msg) else {
            return false;
        };
        loop {
            let newest = self.clients.lock().unwrap().list.last().cloned();
            let Some((id, writer)) = newest else {
                return false;
            };
            let sent = {
                let mut w = writer.lock().unwrap();
                w.write_all(&frame).and_then(|()| w.flush()).is_ok()
            };
            if sent {
                return true;
            }
            self.remove_client(id);
        }
    }

    /// Starts waiting for the decision on `id`. False when too many wait.
    pub fn expect_decision(&self, id: &str) -> bool {
        let mut d = self.decisions.lock().unwrap();
        if d.len() >= MAX_WAITING && !d.contains_key(id) {
            return false;
        }
        d.insert(id.to_owned(), None);
        true
    }

    /// Keeps a Decision from the Terminal for the proposal waiting on `id`.
    /// A choice outside the five words, an id nobody waits for, and a second
    /// Decision for the same id are dropped.
    pub fn push_decision(&self, id: String, choice: String) -> bool {
        pipe::is_valid_choice(&choice) && self.fill(&id, choice)
    }

    /// Fills the slot of a proposal that waits and has no answer yet.
    fn fill(&self, id: &str, choice: String) -> bool {
        let mut d = self.decisions.lock().unwrap();
        match d.get_mut(id) {
            Some(slot @ None) => {
                *slot = Some(choice);
                self.arrived.notify_all();
                true
            }
            _ => false,
        }
    }

    /// The choice for `id`, waiting until `deadline`. The wait ends here
    /// either way: later Decisions for `id` are dropped.
    pub fn take_decision(&self, id: &str, deadline: Instant) -> Option<String> {
        let mut d = self.decisions.lock().unwrap();
        loop {
            match d.get(id) {
                None => return None,
                Some(Some(_)) => return d.remove(id).flatten(),
                Some(None) => {}
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                d.remove(id);
                return None;
            }
            d = self.arrived.wait_timeout(d, left).unwrap().0;
        }
    }

    /// Waits up to `wait` for a client. True when one is connected.
    pub fn wait_for_client(&self, wait: Duration) -> bool {
        let deadline = Instant::now() + wait;
        let mut c = self.clients.lock().unwrap();
        while c.list.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            c = self.changed.wait_timeout(c, left).unwrap().0;
        }
        true
    }

    /// Makes sure a Terminal is connected: when none is, runs `start` once and
    /// waits up to `timeout` for its hello.
    pub fn ensure_with(
        &self,
        start: impl FnOnce() -> std::io::Result<()>,
        timeout: Duration,
    ) -> bool {
        if self.connected() {
            return true;
        }
        if start().is_err() {
            return false;
        }
        self.wait_for_client(timeout)
    }

    /// `ensure_with` that starts `terminal.exe` beside this exe, no arguments.
    #[cfg(windows)]
    pub fn ensure_terminal(&self, timeout: Duration) -> bool {
        self.ensure_with(
            || {
                let exe = pipe::transport::sibling_exe("terminal.exe")?;
                std::process::Command::new(exe).spawn().map(|_| ())
            },
            timeout,
        )
    }

    /// The same on macOS: the `terminal` that this Agent's layout names,
    /// started directly, with no arguments and no shell. A thread waits for
    /// it, so a Terminal that was closed leaves no dead process behind.
    #[cfg(unix)]
    pub fn ensure_terminal(&self, timeout: Duration) -> bool {
        self.ensure_with(
            || {
                let exe = pipe::transport::sibling_exe("terminal.exe")?;
                let mut child = std::process::Command::new(exe).spawn()?;
                std::thread::spawn(move || child.wait());
                Ok(())
            },
            timeout,
        )
    }
}

/// True when `terminal.exe` sits beside the running `agent.exe`. On macOS,
/// when the `terminal` of this Agent's layout is there.
pub fn terminal_exe_beside() -> bool {
    pipe::transport::sibling_exe("terminal.exe")
        .map(|p| p.is_file())
        .unwrap_or(false)
}

impl Terminal for PipeHub {
    fn ensure(&self, wait: Duration) -> bool {
        self.ensure_terminal(wait)
    }
    fn send(&self, msg: &Message) -> bool {
        PipeHub::send(self, msg)
    }
    fn expect(&self, id: &str) {
        self.expect_decision(id);
    }
    fn wait_decision(&self, id: &str, deadline: Instant) -> Option<String> {
        self.take_decision(id, deadline)
    }
    fn phone_decision(&self, id: &str, once: bool) -> bool {
        self.fill(id, if once { PHONE_ONCE } else { PHONE_DENY }.to_owned())
    }
}

/// One message from a Terminal.
fn on_message(hub: &PipeHub, results: &Arc<RunResults>, msg: Message) {
    match msg {
        Message::Decision { id, choice } => {
            hub.push_decision(id, choice);
        }
        Message::RunFinished {
            id,
            exit_code,
            tail,
        } => results.finished(&id, exit_code, &tail),
        // Other messages carry no behaviour yet.
        _ => {}
    }
}

/// Binds the pipe and serves it on a background thread. A failed bind (the
/// name is taken) is logged as a refusal and the Agent runs on without a pipe.
pub fn start_server(
    hub: Arc<PipeHub>,
    results: Arc<RunResults>,
    log: Option<Arc<crate::activity_log::ActivityLog>>,
) {
    use crate::activity_log::Event;
    use pipe::transport::{pipe_name, sibling_exe, Server};
    use pipe::{read_frame, FrameError};

    struct Shared(Arc<pipe::transport::PipeStream>);
    impl Write for Shared {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            (&*self.0).write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let (Ok(name), Ok(expected)) = (pipe_name(), sibling_exe("terminal.exe")) else {
        return;
    };
    let server = match Server::bind(&name, &expected) {
        Ok(s) => s,
        Err(_) => {
            if let Some(l) = &log {
                l.record(&Event::TerminalRefused("bind"));
            }
            return;
        }
    };
    let (log_ok, log_no) = (log.clone(), log);
    let on_connected: pipe::transport::OnConnected = Arc::new(move |stream| {
        if let Some(l) = &log_ok {
            l.record(&Event::TerminalConnected);
        }
        let id = hub.add_client(Box::new(Shared(Arc::clone(&stream))));
        let hub = Arc::clone(&hub);
        // This runs on the client's own thread: read until it drops.
        loop {
            match read_frame(&mut &*stream) {
                Ok(msg) => on_message(&hub, &results, msg),
                Err(FrameError::BadJson) => {}
                Err(_) => break,
            }
        }
        hub.remove_client(id);
    });
    let on_refused: pipe::transport::OnRefused = Arc::new(move |why| {
        if let Some(l) = &log_no {
            l.record(&Event::TerminalRefused(why));
        }
    });
    std::thread::spawn(move || server.serve(on_connected, on_refused));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_finish_reaches_the_results_and_a_decision_the_wait() {
        struct Lab(Mutex<Vec<serde_json::Value>>);
        impl crate::machine_call::MachineTransport for Lab {
            fn call(
                &self,
                _: &str,
                body: &serde_json::Value,
            ) -> Result<(u16, serde_json::Value), String> {
                self.0.lock().unwrap().push(body.clone());
                Ok((200, serde_json::Value::Null))
            }
        }
        let (hub, results) = (PipeHub::new(), Arc::new(RunResults::new(None)));
        hub.expect_decision("a");
        on_message(
            &hub,
            &results,
            Message::Decision {
                id: "a".into(),
                choice: "once".into(),
            },
        );
        assert_eq!(
            hub.take_decision("a", Instant::now()).as_deref(),
            Some("once")
        );
        let lab = Arc::new(Lab(Mutex::new(Vec::new())));
        let as_lab = Arc::clone(&lab) as Arc<dyn crate::machine_call::MachineTransport>;
        results.expect("a");
        for id in ["a", "unknown"] {
            results.accepted(id, &as_lab);
            on_message(
                &hub,
                &results,
                Message::RunFinished {
                    id: id.into(),
                    exit_code: 3,
                    tail: "x".into(),
                },
            );
        }
        std::thread::sleep(Duration::from_millis(100));
        let sent = lab.0.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["commandId"], "a");
    }

    #[test]
    fn send_goes_to_the_newest_client_and_skips_a_dead_one() {
        let hub = PipeHub::new();
        assert!(!hub.send(&Message::Withdraw { id: "a".into() }));
        let old = Sink::default();
        let new = Sink::default();
        hub.add_client(Box::new(old.clone()));
        let broken = hub.add_client(Box::new(Broken));
        assert!(hub.send(&Message::Withdraw { id: "a".into() }));
        // The broken newest client was dropped; the older one got the frame.
        assert!(!old.0.lock().unwrap().is_empty());
        assert!(hub.connected());
        hub.add_client(Box::new(new.clone()));
        assert!(hub.send(&Message::Withdraw { id: "b".into() }));
        assert!(!new.0.lock().unwrap().is_empty());
        hub.remove_client(broken);
    }

    #[test]
    fn a_decision_is_routed_by_id_and_the_first_wins() {
        let hub = PipeHub::new();
        // Nobody waits yet: dropped.
        assert!(!hub.push_decision("p".into(), "once".into()));
        assert!(hub.expect_decision("p"));
        assert!(hub.expect_decision("q"));
        assert!(!hub.push_decision("p".into(), "forever".into()));
        // The words for a phone's answer cannot come from a Terminal.
        assert!(!hub.push_decision("p".into(), PHONE_ONCE.into()));
        assert!(!hub.phone_decision("nobody", true));
        assert!(hub.push_decision("p".into(), "7d".into()));
        assert!(!hub.push_decision("p".into(), "deny".into()));
        assert!(!hub.phone_decision("p", false));
        let soon = Instant::now() + Duration::from_millis(50);
        // q's waiter is not handed p's decision.
        assert_eq!(hub.take_decision("q", soon), None);
        assert_eq!(hub.take_decision("p", soon), Some("7d".into()));
        // Taken once only.
        assert_eq!(hub.take_decision("p", soon), None);
    }

    #[test]
    fn a_decision_after_the_deadline_is_dropped() {
        let hub = PipeHub::new();
        assert!(hub.expect_decision("p"));
        assert_eq!(hub.take_decision("p", Instant::now()), None);
        assert!(!hub.push_decision("p".into(), "once".into()));
        // And the waiter, if it asks again, finds nothing.
        assert_eq!(
            hub.take_decision("p", Instant::now() + Duration::from_millis(10)),
            None
        );
    }

    #[test]
    fn a_waiting_proposal_wakes_on_its_decision() {
        let hub = Arc::new(PipeHub::new());
        assert!(hub.expect_decision("p"));
        let h2 = Arc::clone(&hub);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            h2.push_decision("p".into(), "once".into());
        });
        let got = hub.take_decision("p", Instant::now() + Duration::from_secs(5));
        assert_eq!(got, Some("once".into()));
    }

    #[test]
    fn ensure_starts_once_and_waits_for_the_hello() {
        let hub = Arc::new(PipeHub::new());
        let h2 = Arc::clone(&hub);
        let ok = hub.ensure_with(
            move || {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(50));
                    h2.add_client(Box::new(Sink::default()));
                });
                Ok(())
            },
            Duration::from_secs(5),
        );
        assert!(ok);
        // Already connected: the starter is not run.
        assert!(hub.ensure_with(|| panic!("started twice"), Duration::from_millis(10)));
    }

    #[test]
    fn ensure_gives_up_after_the_timeout_or_a_failed_start() {
        let hub = PipeHub::new();
        assert!(!hub.ensure_with(|| Ok(()), Duration::from_millis(50)));
        assert!(!hub.ensure_with(
            || Err(std::io::ErrorKind::NotFound.into()),
            Duration::from_secs(5)
        ));
    }
}
