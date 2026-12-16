//! The Agent's end of the local pipe to the Terminal (crates/pipe).
//!
//! The hub holds the connected Terminal clients and a queue of the decisions
//! they send back. Behaviour on messages comes later: now it only answers the
//! hello (inside the pipe crate), keeps the clients, and queues Decisions.

use pipe::Message;
use std::io::Write;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// A choice the Terminal sent for a proposal. The choice is already one of
/// the five valid words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub id: String,
    pub choice: String,
}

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
    tx: Sender<Decision>,
    rx: Mutex<Receiver<Decision>>,
}

impl Default for PipeHub {
    fn default() -> Self {
        Self::new()
    }
}

impl PipeHub {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            clients: Mutex::new(Clients::default()),
            changed: Condvar::new(),
            tx,
            rx: Mutex::new(rx),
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

    /// Queues a Decision from the Terminal. A choice outside the five words
    /// is dropped.
    pub fn push_decision(&self, id: String, choice: String) -> bool {
        if !pipe::is_valid_choice(&choice) {
            return false;
        }
        self.tx.send(Decision { id, choice }).is_ok()
    }

    /// The next Decision, waiting up to `wait`. For the items that act on them.
    pub fn next_decision(&self, wait: Duration) -> Option<Decision> {
        self.rx.lock().unwrap().recv_timeout(wait).ok()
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
                let exe = pipe::win::sibling_exe("terminal.exe")?;
                std::process::Command::new(exe).spawn().map(|_| ())
            },
            timeout,
        )
    }
}

/// Binds the pipe and serves it on a background thread. A failed bind (the
/// name is taken) is logged as a refusal and the Agent runs on without a pipe.
#[cfg(windows)]
pub fn start_server(hub: Arc<PipeHub>, log: Option<Arc<crate::activity_log::ActivityLog>>) {
    use crate::activity_log::Event;
    use pipe::win::{pipe_name, sibling_exe, Server};
    use pipe::{read_frame, FrameError};

    struct Shared(Arc<pipe::win::PipeStream>);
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
    let on_connected: pipe::win::OnConnected = Arc::new(move |stream| {
        if let Some(l) = &log_ok {
            l.record(&Event::TerminalConnected);
        }
        let id = hub.add_client(Box::new(Shared(Arc::clone(&stream))));
        let hub = Arc::clone(&hub);
        // This runs on the client's own thread: read until it drops.
        loop {
            match read_frame(&mut &*stream) {
                Ok(Message::Decision { id, choice }) => {
                    hub.push_decision(id, choice);
                }
                // Other messages carry no behaviour yet.
                Ok(_) => {}
                Err(FrameError::BadJson) => {}
                Err(_) => break,
            }
        }
        hub.remove_client(id);
    });
    let on_refused: pipe::win::OnRefused = Arc::new(move |why| {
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
    fn decisions_are_queued_and_bad_choices_dropped() {
        let hub = PipeHub::new();
        assert!(!hub.push_decision("p".into(), "forever".into()));
        assert!(hub.push_decision("p".into(), "7d".into()));
        assert_eq!(
            hub.next_decision(Duration::from_millis(10)),
            Some(Decision {
                id: "p".into(),
                choice: "7d".into()
            })
        );
        assert_eq!(hub.next_decision(Duration::from_millis(10)), None);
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
