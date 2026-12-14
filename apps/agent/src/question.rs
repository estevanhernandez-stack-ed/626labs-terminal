//! A free-text question shown in the Agent's window (askUser with no options).
//!
//! A toast cannot take typed text, so the question goes to the window: the
//! window reads it with `pending_question` and sends the answer with
//! `answer_question`. One question at a time; a second waits its turn. The
//! token stops an answer typed for an earlier question from landing on a
//! later one.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;

/// What the window shows. camelCase for the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingQuestion {
    pub token: u64,
    pub title: String,
    pub question: String,
}

#[derive(Default)]
pub struct QuestionBox {
    turn: Mutex<()>,
    pending: Mutex<Option<(PendingQuestion, Sender<String>)>>,
    next: AtomicU64,
}

impl QuestionBox {
    /// Shows the question (through `show`) and waits for an answer. `None`
    /// when the time runs out.
    pub fn ask(
        &self,
        title: &str,
        question: &str,
        timeout: Duration,
        show: impl FnOnce(),
    ) -> Option<String> {
        let _turn = self.turn.lock().unwrap();
        let (tx, rx) = channel();
        let token = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        *self.pending.lock().unwrap() = Some((
            PendingQuestion {
                token,
                title: title.to_owned(),
                question: question.to_owned(),
            },
            tx,
        ));
        show();
        let answer = rx.recv_timeout(timeout).ok();
        *self.pending.lock().unwrap() = None;
        answer
    }

    pub fn pending(&self) -> Option<PendingQuestion> {
        self.pending
            .lock()
            .unwrap()
            .as_ref()
            .map(|(q, _)| q.clone())
    }

    /// Answers the question with this token. False when it is no longer open.
    pub fn answer(&self, token: u64, text: &str) -> bool {
        let pending = self.pending.lock().unwrap();
        match pending.as_ref() {
            Some((q, tx)) if q.token == token => tx.send(text.to_owned()).is_ok(),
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
}
