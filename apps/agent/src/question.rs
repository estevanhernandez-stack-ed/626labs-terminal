//! A question shown in the Agent's window.
//!
//! Two kinds come here: a free-text question (askUser with no options; a
//! toast cannot take typed text), and a question with buttons whose toast
//! body was clicked (Windows closes the toast then, so its buttons move to
//! the window). The window reads the question with `pending_question` and
//! answers with `answer_question` (text) or `choose_answer` (a button index).
//! One question at a time; a second waits its turn, or for a button question
//! keeps its toast. The token stops an answer meant for an earlier question
//! from landing on a later one.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long a free-text question can stay open once the person starts
/// typing, counted from when the Agent got it. With the time to fetch the
/// command (3 s) and to report the reply (5 s) it stays under the Lab's
/// 90 s lease, so the Lab never hands the same command out a second time.
/// The Lab pins the same sum in its tests (Project-626Labs PR #254).
pub const TYPING_HOLD: Duration = Duration::from_secs(75);
/// How often the wait looks at the question's deadline again.
const RECHECK: Duration = Duration::from_millis(200);

use serde::Serialize;

/// What the window shows. camelCase for the window. `options` is empty for
/// a free-text question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingQuestion {
    pub token: u64,
    pub title: String,
    pub question: String,
    pub options: Vec<String>,
    /// Milliseconds until a free-text question closes; none for a question
    /// with buttons, whose caller keeps its own time.
    pub closes_in_ms: Option<u64>,
}

/// An answer from the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowAnswer {
    Text(String),
    Choice(usize),
}

/// Hands a window answer to whoever asked. False when nobody is waiting.
pub type Deliver = Box<dyn Fn(WindowAnswer) -> bool + Send>;

/// The deadline of a free-text question, and the later one that typing
/// can move it to (once).
struct Clock {
    deadline: Instant,
    hold: Option<Instant>,
    /// What the person has typed so far, for the Missed entry.
    draft: Option<String>,
}

#[derive(Default)]
pub struct QuestionBox {
    turn: Mutex<()>,
    pending: Mutex<Option<(PendingQuestion, Deliver)>>,
    clock: Mutex<Option<(u64, Clock)>>,
    /// The draft of the last free-text question that ran out of time.
    missed_draft: Mutex<Option<String>>,
    next: AtomicU64,
}

/// A question open in the window. Dropping it takes the question out of the
/// window and frees the turn.
pub struct OpenQuestion<'a> {
    questions: &'a QuestionBox,
    token: u64,
    _turn: MutexGuard<'a, ()>,
}

impl Drop for OpenQuestion<'_> {
    fn drop(&mut self) {
        let mut pending = self.questions.pending.lock().unwrap();
        if pending.as_ref().is_some_and(|(q, _)| q.token == self.token) {
            *pending = None;
        }
    }
}

impl QuestionBox {
    fn open<'a>(
        &'a self,
        turn: MutexGuard<'a, ()>,
        title: &str,
        question: &str,
        options: Vec<String>,
        deliver: Deliver,
    ) -> OpenQuestion<'a> {
        let token = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        *self.pending.lock().unwrap() = Some((
            PendingQuestion {
                token,
                title: title.to_owned(),
                question: question.to_owned(),
                options,
                closes_in_ms: None,
            },
            deliver,
        ));
        OpenQuestion {
            questions: self,
            token,
            _turn: turn,
        }
    }

    /// Shows a free-text question (through `show`) and waits for an answer.
    /// `None` when the time runs out. The time is `timeout` from the start
    /// of the question; once the person types, it becomes `hold` from the
    /// moment this call began (see [`Self::typing`]).
    pub fn ask(
        &self,
        title: &str,
        question: &str,
        timeout: Duration,
        hold: Duration,
        show: impl FnOnce(),
    ) -> Option<String> {
        let received = Instant::now();
        let turn = self.turn.lock().unwrap();
        let (tx, rx) = channel();
        let deliver: Deliver = Box::new(move |a| match a {
            WindowAnswer::Text(t) => tx.send(t).is_ok(),
            WindowAnswer::Choice(_) => false,
        });
        let open = self.open(turn, title, question, Vec::new(), deliver);
        let deadline = Instant::now() + timeout;
        let hold = (received + hold).max(deadline);
        *self.clock.lock().unwrap() = Some((
            open.token,
            Clock {
                deadline,
                hold: Some(hold),
                draft: None,
            },
        ));
        show();
        let answer = loop {
            let deadline = self.deadline(open.token).unwrap_or_else(Instant::now);
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break None;
            }
            match rx.recv_timeout(left.min(RECHECK)) {
                Ok(text) => break Some(text),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break None,
            }
        };
        let clock = self.clock.lock().unwrap().take();
        *self.missed_draft.lock().unwrap() = match (&answer, clock) {
            (None, Some((_, c))) => c.draft,
            _ => None,
        };
        answer
    }

    /// Keeps what the person has typed for the open free-text question.
    /// False when that question is not open.
    pub fn draft(&self, token: u64, text: &str) -> bool {
        let mut clock = self.clock.lock().unwrap();
        match clock.as_mut() {
            Some((t, c)) if *t == token => {
                c.draft = Some(text.chars().take(crate::missed::DRAFT_MAX).collect());
                true
            }
            _ => false,
        }
    }

    /// The draft of the last free-text question that ran out of time,
    /// taken once.
    pub fn take_missed_draft(&self) -> Option<String> {
        self.missed_draft.lock().unwrap().take()
    }

    fn deadline(&self, token: u64) -> Option<Instant> {
        match self.clock.lock().unwrap().as_ref() {
            Some((t, c)) if *t == token => Some(c.deadline),
            _ => None,
        }
    }

    /// The person started typing an answer to the free-text question with
    /// this token: its deadline moves to the hold, once. False when it is
    /// not open, has buttons, or was already moved.
    pub fn typing(&self, token: u64) -> bool {
        let mut clock = self.clock.lock().unwrap();
        match clock.as_mut() {
            Some((t, c)) if *t == token => match c.hold.take() {
                Some(h) => {
                    c.deadline = c.deadline.max(h);
                    true
                }
                None => false,
            },
            _ => false,
        }
    }

    /// Puts a question with buttons in the window, unless another question
    /// holds it. The caller waits for `deliver` and drops the result when
    /// the question ends.
    pub fn try_open(
        &self,
        title: &str,
        question: &str,
        options: Vec<String>,
        deliver: Deliver,
    ) -> Option<OpenQuestion<'_>> {
        let turn = self.turn.try_lock().ok()?;
        Some(self.open(turn, title, question, options, deliver))
    }

    pub fn pending(&self) -> Option<PendingQuestion> {
        let mut q = self
            .pending
            .lock()
            .unwrap()
            .as_ref()
            .map(|(q, _)| q.clone())?;
        q.closes_in_ms = self
            .deadline(q.token)
            .map(|d| d.saturating_duration_since(Instant::now()).as_millis() as u64);
        Some(q)
    }

    /// Answers the free-text question with this token. False when it is no
    /// longer open or has buttons.
    pub fn answer(&self, token: u64, text: &str) -> bool {
        let pending = self.pending.lock().unwrap();
        match pending.as_ref() {
            Some((q, deliver)) if q.token == token && q.options.is_empty() => {
                deliver(WindowAnswer::Text(text.to_owned()))
            }
            _ => false,
        }
    }

    /// Answers the button question with this token by the button's index.
    /// False when it is no longer open or has no such button.
    pub fn choose(&self, token: u64, index: usize) -> bool {
        let pending = self.pending.lock().unwrap();
        match pending.as_ref() {
            Some((q, deliver)) if q.token == token && index < q.options.len() => {
                deliver(WindowAnswer::Choice(index))
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn wait_pending(b: &QuestionBox) -> PendingQuestion {
        for _ in 0..400 {
            if let Some(q) = b.pending() {
                return q;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no question appeared");
    }

    #[test]
    fn the_window_answers_the_open_question() {
        let b = Arc::new(QuestionBox::default());
        let asker = b.clone();
        let t = std::thread::spawn(move || {
            asker.ask(
                "From Duet",
                "Name?",
                Duration::from_secs(5),
                Duration::from_secs(5),
                || {},
            )
        });
        let q = wait_pending(&b);
        assert_eq!(q.question, "Name?");
        assert!(!b.answer(q.token + 1, "wrong token"));
        assert!(b.answer(q.token, "Neb"));
        assert_eq!(t.join().unwrap(), Some("Neb".to_owned()));
        assert_eq!(b.pending(), None);
        // A late answer for a closed question goes nowhere.
        assert!(!b.answer(q.token, "late"));
    }

    #[test]
    fn no_answer_in_time_is_none_and_clears_the_window() {
        let b = QuestionBox::default();
        let shown = std::cell::Cell::new(false);
        let got = b.ask(
            "t",
            "q",
            Duration::from_millis(30),
            Duration::from_millis(30),
            || shown.set(true),
        );
        assert!(shown.get());
        assert_eq!(got, None);
        assert_eq!(b.pending(), None);
    }

    #[test]
    fn a_button_question_is_answered_by_index_only() {
        let b = QuestionBox::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let deliver: Deliver = Box::new(move |a| tx.send(a).is_ok());
        let open = b
            .try_open(
                "From Duet",
                "Color?",
                vec!["Red".into(), "Green".into()],
                deliver,
            )
            .expect("the window is free");
        let q = b.pending().unwrap();
        assert_eq!(q.options, vec!["Red".to_owned(), "Green".to_owned()]);
        // Typed text is not an answer to a button question.
        assert!(!b.answer(q.token, "Blue"));
        assert!(!b.choose(q.token, 2));
        assert!(!b.choose(q.token + 1, 0));
        assert!(b.choose(q.token, 1));
        assert_eq!(rx.try_recv(), Ok(WindowAnswer::Choice(1)));
        assert_eq!(rx.try_recv().ok(), None);
        drop(open);
        assert_eq!(b.pending(), None);
        assert!(!b.choose(q.token, 1));
    }

    #[test]
    fn a_button_question_waits_while_the_window_is_busy() {
        let b = QuestionBox::default();
        let first = b.try_open("t", "q1", vec!["A".into()], Box::new(|_| true));
        assert!(first.is_some());
        assert!(b
            .try_open("t", "q2", vec!["B".into()], Box::new(|_| true))
            .is_none());
        assert_eq!(b.pending().unwrap().question, "q1");
        drop(first);
        assert!(b
            .try_open("t", "q2", vec!["B".into()], Box::new(|_| true))
            .is_some());
    }

    #[test]
    fn typing_holds_the_question_open_until_the_hold() {
        let b = Arc::new(QuestionBox::default());
        let asker = b.clone();
        let start = Instant::now();
        let t = std::thread::spawn(move || {
            asker.ask(
                "t",
                "Name?",
                Duration::from_millis(300),
                Duration::from_millis(900),
                || {},
            )
        });
        let q = wait_pending(&b);
        let first = q.closes_in_ms.expect("a free-text question has a clock");
        assert!(first <= 300, "{first}");
        assert!(b.typing(q.token));
        assert!(!b.typing(q.token), "the hold applies once");
        assert!(!b.typing(q.token + 1));
        let later = b.pending().unwrap().closes_in_ms.unwrap();
        assert!(later > 300, "{later}");
        std::thread::sleep(Duration::from_millis(450));
        assert!(b.pending().is_some(), "still open past the first limit");
        assert!(b.answer(q.token, "Neb"));
        assert_eq!(t.join().unwrap(), Some("Neb".to_owned()));
        assert!(start.elapsed() >= Duration::from_millis(450));
    }

    #[test]
    fn the_hold_also_ends() {
        let b = Arc::new(QuestionBox::default());
        let asker = b.clone();
        let start = Instant::now();
        let t = std::thread::spawn(move || {
            asker.ask(
                "t",
                "Name?",
                Duration::from_millis(100),
                Duration::from_millis(400),
                || {},
            )
        });
        let q = wait_pending(&b);
        assert!(b.typing(q.token));
        assert_eq!(t.join().unwrap(), None);
        let took = start.elapsed();
        assert!(
            took >= Duration::from_millis(380) && took < Duration::from_millis(1500),
            "{took:?}"
        );
        assert_eq!(b.pending(), None);
        assert!(!b.typing(q.token), "a closed question cannot be held");
    }

    #[test]
    fn a_button_question_has_no_clock_and_cannot_be_held() {
        let b = QuestionBox::default();
        let open = b.try_open("t", "q", vec!["A".into()], Box::new(|_| true));
        let q = b.pending().unwrap();
        assert_eq!(q.closes_in_ms, None);
        assert!(!b.typing(q.token));
        drop(open);
    }

    #[test]
    fn a_draft_is_handed_over_only_when_time_runs_out() {
        let b = Arc::new(QuestionBox::default());
        let asker = b.clone();
        let t = std::thread::spawn(move || {
            asker.ask(
                "t",
                "q",
                Duration::from_millis(200),
                Duration::from_millis(200),
                || {},
            )
        });
        let q = wait_pending(&b);
        assert!(b.draft(q.token, "half"));
        assert!(!b.draft(q.token + 1, "other"));
        assert_eq!(t.join().unwrap(), None);
        assert_eq!(b.take_missed_draft().as_deref(), Some("half"));
        assert_eq!(b.take_missed_draft(), None, "taken once");

        let asker = b.clone();
        let t = std::thread::spawn(move || {
            asker.ask(
                "t",
                "q",
                Duration::from_secs(5),
                Duration::from_secs(5),
                || {},
            )
        });
        let q = wait_pending(&b);
        assert!(b.draft(q.token, "full"));
        assert!(b.answer(q.token, "full"));
        assert_eq!(t.join().unwrap(), Some("full".to_owned()));
        assert_eq!(
            b.take_missed_draft(),
            None,
            "an answered question leaves no draft"
        );
    }

    #[test]
    fn the_hold_stays_inside_the_labs_lease() {
        let fetch = Duration::from_secs(3);
        let report = Duration::from_secs(5);
        assert!(fetch + TYPING_HOLD + report <= Duration::from_secs(83));
    }

    #[test]
    fn a_free_text_question_ignores_a_button_index() {
        let b = Arc::new(QuestionBox::default());
        let asker = b.clone();
        let t = std::thread::spawn(move || {
            asker.ask(
                "t",
                "Name?",
                Duration::from_millis(300),
                Duration::from_millis(300),
                || {},
            )
        });
        let q = wait_pending(&b);
        assert!(q.options.is_empty());
        assert!(!b.choose(q.token, 0));
        assert_eq!(t.join().unwrap(), None);
    }
}
