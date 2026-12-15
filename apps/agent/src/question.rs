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
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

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
}

/// An answer from the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowAnswer {
    Text(String),
    Choice(usize),
}

/// Hands a window answer to whoever asked. False when nobody is waiting.
pub type Deliver = Box<dyn Fn(WindowAnswer) -> bool + Send>;

#[derive(Default)]
pub struct QuestionBox {
    turn: Mutex<()>,
    pending: Mutex<Option<(PendingQuestion, Deliver)>>,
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
    /// `None` when the time runs out.
    pub fn ask(
        &self,
        title: &str,
        question: &str,
        timeout: Duration,
        show: impl FnOnce(),
    ) -> Option<String> {
        let turn = self.turn.lock().unwrap();
        let (tx, rx) = channel();
        let deliver: Deliver = Box::new(move |a| match a {
            WindowAnswer::Text(t) => tx.send(t).is_ok(),
            WindowAnswer::Choice(_) => false,
        });
        let _open = self.open(turn, title, question, Vec::new(), deliver);
        show();
        rx.recv_timeout(timeout).ok()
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
        self.pending
            .lock()
            .unwrap()
            .as_ref()
            .map(|(q, _)| q.clone())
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
            asker.ask("From Duet", "Name?", Duration::from_secs(5), || {})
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
        let got = b.ask("t", "q", Duration::from_millis(30), || shown.set(true));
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
    fn a_free_text_question_ignores_a_button_index() {
        let b = Arc::new(QuestionBox::default());
        let asker = b.clone();
        let t =
            std::thread::spawn(move || asker.ask("t", "Name?", Duration::from_millis(300), || {}));
        let q = wait_pending(&b);
        assert!(q.options.is_empty());
        assert!(!b.choose(q.token, 0));
        assert_eq!(t.join().unwrap(), None);
    }
}
