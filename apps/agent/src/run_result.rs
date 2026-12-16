//! The exit code and the last lines of a recipe's output, on their way from
//! the Terminal to the Lab (`report_result`).
//!
//! Only a recipe with "Send the result back" on gets a slot here, made just
//! before its RunApproved goes out (`propose.rs`). A RunFinished for any
//! other id is dropped. Two things must both happen, in either order: the
//! Terminal says how the command ended, and the Lab accepts the command's
//! own report as `answered` (the Lab refuses a result before that). Then
//! the result is scrubbed and capped again and sent once, on its own thread.
//!
//! A network failure or a 5xx is tried again a few times. Any other answer
//! is final. A 404 means that the Lab does not know the tool yet, and is
//! dropped without a word. After 1 hour nothing is sent: the Lab would
//! refuse it.
//!
//! All of it is in memory only. The log gets the id and a fixed word, never
//! the exit code or the text.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::activity_log::{ActivityLog, CommandId, Event};
use crate::machine_call::MachineTransport;

pub const TOOL: &str = "report_result";
/// No result is sent later than this, counted from just before the run.
pub const MAX_AGE: Duration = Duration::from_secs(60 * 60);
/// The waits between tries. One more try than waits.
const RETRY_WAITS: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(10),
    Duration::from_secs(60),
];
/// Runs waited for at once. Past it the oldest is dropped.
const MAX_SLOTS: usize = 32;

struct Slot {
    since: Instant,
    /// Set when the Lab accepted the command's own report.
    lab: Option<Arc<dyn MachineTransport>>,
    /// Set when the Terminal said how the command ended. Scrubbed, capped.
    result: Option<(i64, String)>,
}

pub struct RunResults {
    slots: Mutex<HashMap<String, Slot>>,
    /// Goes up on [`RunResults::clear`], so a send that waits for its next
    /// try sees that it must stop.
    epoch: AtomicU64,
    log: Option<Arc<ActivityLog>>,
    max_age: Duration,
    waits: Vec<Duration>,
}

impl RunResults {
    pub fn new(log: Option<Arc<ActivityLog>>) -> Self {
        Self {
            slots: Mutex::new(HashMap::new()),
            epoch: AtomicU64::new(0),
            log,
            max_age: MAX_AGE,
            waits: RETRY_WAITS.to_vec(),
        }
    }

    /// Other times, for tests.
    pub fn with_times(mut self, max_age: Duration, waits: &[Duration]) -> Self {
        self.max_age = max_age;
        self.waits = waits.to_vec();
        self
    }

    /// A recipe that returns its result is about to run as command `id`.
    pub fn expect(&self, id: &str) {
        let mut slots = self.slots.lock().unwrap();
        slots.retain(|_, s| s.since.elapsed() < self.max_age);
        if slots.len() >= MAX_SLOTS {
            let oldest = slots
                .iter()
                .min_by_key(|(_, s)| s.since)
                .map(|(id, _)| id.clone());
            if let Some(id) = oldest {
                slots.remove(&id);
            }
        }
        slots.insert(
            id.to_owned(),
            Slot {
                since: Instant::now(),
                lab: None,
                result: None,
            },
        );
    }

    /// It did not run after all.
    pub fn forget(&self, id: &str) {
        self.slots.lock().unwrap().remove(id);
    }

    /// The connection stopped or the machine is enrolled anew: send nothing
    /// that is still waiting.
    pub fn clear(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.slots.lock().unwrap().clear();
    }

    /// The Terminal says that `id` ended. The first one counts.
    pub fn finished(self: &Arc<Self>, id: &str, exit_code: i64, tail: &str) {
        if !pipe::exit_code_ok(exit_code) {
            return;
        }
        let tail = pipe::clean_tail(tail);
        self.update(id, |slot| {
            if slot.result.is_none() {
                slot.result = Some((exit_code, tail));
            }
        });
    }

    /// The Lab accepted the report of `id` as answered.
    pub fn accepted(self: &Arc<Self>, id: &str, lab: &Arc<dyn MachineTransport>) {
        self.update(id, |slot| slot.lab = Some(Arc::clone(lab)));
    }

    /// Changes a known slot. When both halves are in, the slot is taken, so
    /// a result goes out at most once.
    fn update(self: &Arc<Self>, id: &str, f: impl FnOnce(&mut Slot)) {
        let mut slots = self.slots.lock().unwrap();
        let Some(slot) = slots.get_mut(id) else {
            return;
        };
        if slot.since.elapsed() >= self.max_age {
            slots.remove(id);
            return;
        }
        f(slot);
        if slot.lab.is_none() || slot.result.is_none() {
            return;
        }
        let epoch = self.epoch.load(Ordering::SeqCst);
        if let Some(Slot {
            since,
            lab: Some(lab),
            result: Some((exit_code, tail)),
        }) = slots.remove(id)
        {
            let (me, id) = (Arc::clone(self), id.to_owned());
            std::thread::spawn(move || {
                let word = me.send(&id, exit_code, &tail, since, epoch, lab.as_ref());
                if let (Some(word), Some(log)) = (word, &me.log) {
                    log.record(&Event::RunResult(CommandId::new(&id), word));
                }
            });
        }
    }

    /// Sends one result. Returns the word for the log, if any.
    fn send(
        &self,
        id: &str,
        exit_code: i64,
        tail: &str,
        since: Instant,
        epoch: u64,
        lab: &dyn MachineTransport,
    ) -> Option<&'static str> {
        let body = json!({ "commandId": id, "exitCode": exit_code, "tail": tail });
        let mut waits = self.waits.iter();
        loop {
            if since.elapsed() >= self.max_age || self.epoch.load(Ordering::SeqCst) != epoch {
                return Some("dropped");
            }
            match lab.call(TOOL, &body) {
                Ok((200, _)) => return Some("sent"),
                Ok((404, _)) => return None,
                Ok((code, _)) if code < 500 => return Some("refused"),
                _ => {}
            }
            let Some(wait) = waits.next() else {
                return Some("failed");
            };
            std::thread::sleep(*wait);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::collections::VecDeque;

    /// A Lab double: queued answers, then 200, and a record of each body.
    #[derive(Default)]
    struct Lab {
        calls: Mutex<Vec<Value>>,
        answers: Mutex<VecDeque<Result<u16, ()>>>,
    }

    impl Lab {
        fn with(answers: &[Result<u16, ()>]) -> Arc<Self> {
            let lab = Self::default();
            lab.answers.lock().unwrap().extend(answers.iter().copied());
            Arc::new(lab)
        }
        fn calls(&self) -> Vec<Value> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl MachineTransport for Lab {
        fn call(&self, tool: &str, body: &Value) -> Result<(u16, Value), String> {
            assert_eq!(tool, "report_result");
            self.calls.lock().unwrap().push(body.clone());
            match self.answers.lock().unwrap().pop_front() {
                Some(Err(())) => Err("down".into()),
                Some(Ok(code)) => Ok((code, Value::Null)),
                None => Ok((200, Value::Null)),
            }
        }
    }

    const MS: Duration = Duration::from_millis(1);

    fn results() -> Arc<RunResults> {
        Arc::new(RunResults::new(None).with_times(MAX_AGE, &[MS, MS, MS]))
    }

    fn as_transport(lab: &Arc<Lab>) -> Arc<dyn MachineTransport> {
        Arc::clone(lab) as Arc<dyn MachineTransport>
    }

    /// The calls once they are `n`, then a moment more to see no extra one.
    fn settled(lab: &Lab, n: usize) -> Vec<Value> {
        let until = Instant::now() + Duration::from_secs(5);
        while lab.calls().len() < n && Instant::now() < until {
            std::thread::sleep(MS);
        }
        std::thread::sleep(Duration::from_millis(60));
        lab.calls()
    }

    #[test]
    fn a_result_waits_for_the_lab_to_accept_the_command() {
        let (r, lab) = (results(), Lab::with(&[]));
        r.expect("c1");
        r.finished("c1", 3, "a\nb");
        assert!(settled(&lab, 0).is_empty(), "sent before the Lab accepted");
        r.accepted("c1", &as_transport(&lab));
        assert_eq!(
            settled(&lab, 1),
            [json!({ "commandId": "c1", "exitCode": 3, "tail": "a\nb" })]
        );
    }

    #[test]
    fn a_result_after_the_accept_goes_at_once_and_only_once() {
        let (r, lab) = (results(), Lab::with(&[]));
        r.expect("c1");
        r.accepted("c1", &as_transport(&lab));
        assert!(settled(&lab, 0).is_empty());
        r.finished("c1", 0, "");
        r.finished("c1", 1, "again");
        r.accepted("c1", &as_transport(&lab));
        assert_eq!(
            settled(&lab, 1),
            [json!({ "commandId": "c1", "exitCode": 0, "tail": "" })]
        );
    }

    #[test]
    fn the_first_of_two_finishes_counts() {
        let (r, lab) = (results(), Lab::with(&[]));
        r.expect("c1");
        r.finished("c1", 0, "first");
        r.finished("c1", 1, "second");
        r.accepted("c1", &as_transport(&lab));
        let calls = settled(&lab, 1);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0]["tail"], "first");
    }

    #[test]
    fn an_unknown_or_forgotten_id_is_dropped() {
        let (r, lab) = (results(), Lab::with(&[]));
        r.expect("gone");
        r.forget("gone");
        for id in ["never", "gone"] {
            r.finished(id, 0, "x");
            r.accepted(id, &as_transport(&lab));
        }
        assert!(settled(&lab, 0).is_empty());
    }

    #[test]
    fn the_agent_scrubs_and_caps_again() {
        let (r, lab) = (results(), Lab::with(&[]));
        r.expect("c1");
        let text = format!("{}password=hunter2\n\u{7}bell", "line\n".repeat(50));
        r.finished("c1", 0, &text);
        r.accepted("c1", &as_transport(&lab));
        let calls = settled(&lab, 1);
        let tail = calls[0]["tail"].as_str().unwrap();
        assert_eq!(tail.lines().count(), 20);
        assert!(tail.ends_with("password=[hidden]"), "{tail}");
        // An exit code the Lab would refuse is dropped.
        r.expect("c2");
        r.finished("c2", 1 << 40, "x");
        r.accepted("c2", &as_transport(&lab));
        assert_eq!(settled(&lab, 1).len(), 1);
    }

    #[test]
    fn nothing_is_sent_after_the_limit() {
        assert_eq!(MAX_AGE, Duration::from_secs(3600));
        let r = Arc::new(RunResults::new(None).with_times(30 * MS, &[MS]));
        let lab = Lab::with(&[]);
        r.expect("c1");
        r.accepted("c1", &as_transport(&lab));
        std::thread::sleep(40 * MS);
        r.finished("c1", 0, "x");
        assert!(settled(&lab, 0).is_empty());
        // A retry that comes due after the limit is not made.
        let r = Arc::new(RunResults::new(None).with_times(500 * MS, &[600 * MS]));
        let lab = Lab::with(&[Err(())]);
        r.expect("c1");
        r.finished("c1", 0, "x");
        r.accepted("c1", &as_transport(&lab));
        std::thread::sleep(700 * MS);
        assert_eq!(settled(&lab, 1).len(), 1);
    }

    #[test]
    fn a_network_failure_is_tried_again_and_a_refusal_is_not() {
        for (answers, calls) in [
            // Down, then a 5xx, then good.
            (vec![Err(()), Ok(503)], 3),
            // Never good: 4 tries in all.
            (vec![Err(()); 9], 4),
            (vec![Ok(400)], 1),
            (vec![Ok(403)], 1),
            (vec![Ok(409)], 1),
            // The Lab does not know the tool yet.
            (vec![Ok(404)], 1),
        ] {
            let (r, lab) = (results(), Lab::with(&answers));
            r.expect("c1");
            r.finished("c1", 0, "x");
            r.accepted("c1", &as_transport(&lab));
            assert_eq!(settled(&lab, calls).len(), calls, "{answers:?}");
        }
    }

    #[test]
    fn clear_drops_what_waits_and_stops_the_tries() {
        let r = Arc::new(RunResults::new(None).with_times(MAX_AGE, &[400 * MS]));
        let lab = Lab::with(&[Err(())]);
        r.expect("c1");
        r.expect("c2");
        r.finished("c1", 0, "x");
        r.accepted("c1", &as_transport(&lab));
        assert_eq!(settled(&lab, 1).len(), 1);
        r.clear();
        std::thread::sleep(450 * MS);
        r.finished("c2", 0, "x");
        r.accepted("c2", &as_transport(&lab));
        assert_eq!(settled(&lab, 1).len(), 1);
    }

    #[test]
    fn the_oldest_wait_is_dropped_when_too_many_wait() {
        let (r, lab) = (results(), Lab::with(&[]));
        for i in 0..=MAX_SLOTS {
            r.expect(&format!("c{i}"));
            std::thread::sleep(MS);
        }
        r.finished("c0", 0, "x");
        r.accepted("c0", &as_transport(&lab));
        assert!(settled(&lab, 0).is_empty());
        r.finished("c1", 0, "x");
        r.accepted("c1", &as_transport(&lab));
        assert_eq!(settled(&lab, 1).len(), 1);
    }

    #[test]
    fn the_log_holds_the_id_and_a_word_only() {
        let dir = tempfile::tempdir().unwrap();
        let log = Arc::new(ActivityLog::new(dir.path(), 1 << 20, 1));
        let r = Arc::new(RunResults::new(Some(log)).with_times(MAX_AGE, &[MS]));
        let lab = Lab::with(&[Ok(200), Ok(404), Ok(400)]);
        for (n, id) in ["c1", "c2", "c3"].into_iter().enumerate() {
            r.expect(id);
            r.finished(id, 77, "words from the output");
            r.accepted(id, &as_transport(&lab));
            settled(&lab, n + 1);
        }
        let text = std::fs::read_to_string(dir.path().join("agent.log")).unwrap();
        // Without the time in front. A 404 is quiet.
        let lines: Vec<&str> = text
            .lines()
            .filter_map(|l| l.split_once(' '))
            .map(|(_, rest)| rest)
            .collect();
        assert_eq!(lines, ["run result c1 sent", "run result c3 refused"]);
        // Nothing else is on disk.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
