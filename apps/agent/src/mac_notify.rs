//! What a click on a macOS notification does: the Mac form of the tagged
//! toasts of `question_toast.rs`, `report_toast.rs` and `missed.rs`.
//!
//! The rules are in [`on_response`], a plain function over ids with no system
//! type in it. A title or a body that comes back is never read.
//!
//! A button question with 1 to [`MAX_ACTIONS`] choices has a category of its
//! own, so its buttons carry the real choices: macOS takes a button's words
//! from the category, not from the notification. One question is in the
//! window at a time, so at most one category is registered. An action answers
//! by index through [`QuestionBox::choose`], as a click in the window does.
//!
//! [`start`] sets the system side up, and only for a program in an app
//! bundle. It registers no category, removes the question notifications of
//! earlier runs and asks the person nothing.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_foundation::{NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNNotification, UNNotificationPresentationOptions, UNNotificationResponse,
    UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

use crate::mac_desktop::{running_identifier, Notices};
use crate::question::QuestionBox;
use crate::report;

/// The most buttons macOS shows for one notification. A question with more
/// choices is answered in the window.
pub const MAX_ACTIONS: usize = 4;
/// The system's words for a click on the body and for a dismissal.
pub const DEFAULT_ACTION: &str = "com.apple.UNNotificationDefaultActionIdentifier";
pub const DISMISS_ACTION: &str = "com.apple.UNNotificationDismissActionIdentifier";
/// Every question notification's id starts with this.
const QUESTION_PREFIX: &str = "question-";

/// The keys of a notification's user info.
pub const QUESTION_KEY: &str = "question";
pub const REPORT_KEY: &str = "report";
pub const MISSED_KEY: &str = "missed";

/// The identifier of the button for the choice at `index`.
pub fn action_id(index: usize) -> String {
    format!("choice-{index}")
}

/// What a notification is about: its user info.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum About {
    /// Nothing to click.
    #[default]
    Nothing,
    /// The question with this id.
    Question(String),
    /// The report with this id.
    Report(String),
    Missed,
}

impl About {
    /// The one pair of the user info, if there is one.
    pub fn info(&self) -> Option<(&'static str, &str)> {
        match self {
            Self::Nothing => None,
            Self::Question(id) => Some((QUESTION_KEY, id)),
            Self::Report(id) => Some((REPORT_KEY, id)),
            Self::Missed => Some((MISSED_KEY, "1")),
        }
    }
}

/// What the system hands back for a click: ids only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub action: String,
    /// The notification's id.
    pub note: String,
    pub category: String,
    pub about: About,
}

/// The question in the window, as its notification knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    /// The notification's id, the category's id and the user info.
    pub id: String,
    /// Its token in the [`QuestionBox`].
    pub token: u64,
    /// How many buttons its category has. 0 when it has no category.
    pub actions: usize,
    pub answered: bool,
}

/// The one question a notification may answer.
pub struct Waiting {
    /// New for each run, so an id of an earlier run matches nothing.
    run: u64,
    live: Mutex<Option<Live>>,
}

impl Default for Waiting {
    fn default() -> Self {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let mut bytes = [0u8; 8];
        // With no random source the time still tells runs apart.
        let run = match getrandom::getrandom(&mut bytes) {
            Ok(()) => u64::from_le_bytes(bytes),
            Err(_) => crate::missed::now_ms(),
        };
        Self {
            run: run.wrapping_add(COUNT.fetch_add(1, Ordering::SeqCst)),
            live: Mutex::default(),
        }
    }
}

impl Waiting {
    fn run_prefix(&self) -> String {
        format!("{QUESTION_PREFIX}{:016x}-", self.run)
    }

    /// The id of the question with this token.
    pub fn id(&self, token: u64) -> String {
        format!("{}{token}", self.run_prefix())
    }

    pub fn start(&self, token: u64, actions: usize) {
        *self.live.lock().unwrap() = Some(Live {
            id: self.id(token),
            token,
            actions,
            answered: false,
        });
    }

    /// The question with this token has ended.
    pub fn end(&self, token: u64) {
        let mut live = self.live.lock().unwrap();
        if live.as_ref().is_some_and(|l| l.token == token) {
            *live = None;
        }
    }

    pub fn live(&self) -> Option<Live> {
        self.live.lock().unwrap().clone()
    }

    /// Of the delivered notifications, the questions that no one can answer:
    /// all of them but this run's.
    pub fn stale(&self, delivered: Vec<String>) -> Vec<String> {
        let mine = self.run_prefix();
        delivered
            .into_iter()
            .filter(|id| id.starts_with(QUESTION_PREFIX) && !id.starts_with(&mine))
            .collect()
    }
}

/// What a click asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Nothing,
    Answer { token: u64, index: usize },
    ShowQuestion,
    ShowReport(String),
    ShowMissed,
}

/// What [`on_response`] looks at.
pub struct State<'a> {
    pub live: Option<Live>,
    /// The token of the question in the window.
    pub open_token: Option<u64>,
    pub report_exists: &'a dyn Fn(&str) -> bool,
}

/// The route of a click. Anything that does not fit is [`Route::Nothing`].
pub fn on_response(response: &Response, state: &State) -> Route {
    let body = response.action == DEFAULT_ACTION;
    match &response.about {
        About::Question(id) => {
            let Some(live) = &state.live else {
                return Route::Nothing;
            };
            if *id != live.id
                || response.note != live.id
                || live.answered
                || state.open_token != Some(live.token)
            {
                return Route::Nothing;
            }
            if body {
                return Route::ShowQuestion;
            }
            // Only a button of the category that was registered for it.
            if response.category != live.id {
                return Route::Nothing;
            }
            (0..live.actions)
                .find(|i| response.action == action_id(*i))
                .map_or(Route::Nothing, |index| Route::Answer {
                    token: live.token,
                    index,
                })
        }
        About::Report(id) if body && report::valid_id(id) && (state.report_exists)(id) => {
            Route::ShowReport(id.clone())
        }
        About::Missed if body => Route::ShowMissed,
        _ => Route::Nothing,
    }
}

/// Does the answer of a click, if it is one, and gives back what is left to
/// do: a view to show, or nothing.
pub fn respond(
    response: &Response,
    waiting: &Waiting,
    questions: &QuestionBox,
    report_exists: &dyn Fn(&str) -> bool,
) -> Route {
    // Held to the end, so two clicks cannot both answer.
    let mut live = waiting.live.lock().unwrap();
    let route = on_response(
        response,
        &State {
            live: live.clone(),
            open_token: questions.pending().map(|q| q.token),
            report_exists,
        },
    );
    let Route::Answer { token, index } = route else {
        return route;
    };
    if questions.choose(token, index) {
        if let Some(l) = live.as_mut() {
            l.answered = true;
        }
    }
    Route::Nothing
}

/// How a notification shows while the Agent is in front. A sound plays only
/// when the notification has one.
fn present() -> UNNotificationPresentationOptions {
    UNNotificationPresentationOptions::Banner
        | UNNotificationPresentationOptions::List
        | UNNotificationPresentationOptions::Sound
}

/// Takes a click. It is called on a system queue and must not wait.
pub type Handler = Box<dyn Fn(Response) + Send + Sync>;

fn read(response: &UNNotificationResponse) -> Response {
    let request = response.notification().request();
    let content = request.content();
    let info = content.userInfo();
    let value = |key: &str| {
        info.objectForKey(&NSString::from_str(key))
            .and_then(|v| v.downcast::<NSString>().ok())
            .map(|v| v.to_string())
    };
    let about = if let Some(id) = value(QUESTION_KEY) {
        About::Question(id)
    } else if let Some(id) = value(REPORT_KEY) {
        About::Report(id)
    } else if value(MISSED_KEY).is_some() {
        About::Missed
    } else {
        About::Nothing
    };
    Response {
        action: response.actionIdentifier().to_string(),
        note: request.identifier().to_string(),
        category: content.categoryIdentifier().to_string(),
        about,
    }
}

define_class!(
    // SAFETY: NSObject has no rule for subclasses, and there is no Drop.
    #[unsafe(super(NSObject))]
    #[name = "LabsAgentNotificationDelegate"]
    #[ivars = Handler]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            // The block is named in full: a plain method call reads as a call
            // to the Lab in the pin of `lane.rs`.
            DynBlock::call(done, (present(),));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            let response = read(response);
            DynBlock::call(done, ());
            (self.ivars())(response);
        }
    }
);

impl Delegate {
    fn new(handler: Handler) -> Retained<Self> {
        let this = Self::alloc().set_ivars(handler);
        // SAFETY: the plain init of NSObject.
        unsafe { msg_send![super(this), init] }
    }
}

/// Sets the delegate, registers no category and removes the question
/// notifications of earlier runs. Outside a bundle it does nothing. It asks
/// the person nothing and shows nothing.
pub fn start(waiting: Arc<Waiting>, handler: Handler) {
    if running_identifier().is_none() {
        return;
    }
    let delegate = Delegate::new(handler);
    UNUserNotificationCenter::currentNotificationCenter()
        .setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // The center holds its delegate weakly. It lives as long as the process,
    // so it is never freed.
    std::mem::forget(delegate);
    let notices = Notices::system();
    notices.set_categories(&[]);
    // The system answers on a queue of its own: not waited for in set-up.
    std::thread::spawn(move || notices.clear_stale(&waiting));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::question::{Deliver, WindowAnswer};
    use std::sync::mpsc::{channel, Receiver};

    /// The test program is in no bundle, so this asks the real guard.
    #[test]
    fn question_start_outside_a_bundle_touches_nothing() {
        // The framework would end the process here if it were asked.
        start(Arc::default(), Box::new(|_| panic!("no click")));
    }

    #[test]
    fn question_click_words_are_the_systems() {
        // SAFETY: two constant strings of the framework. No center is made.
        let (body, dismiss) = unsafe {
            (
                objc2_user_notifications::UNNotificationDefaultActionIdentifier,
                objc2_user_notifications::UNNotificationDismissActionIdentifier,
            )
        };
        assert_eq!(body.to_string(), DEFAULT_ACTION);
        assert_eq!(dismiss.to_string(), DISMISS_ACTION);
        let shown = present();
        assert!(shown.contains(UNNotificationPresentationOptions::Banner));
        assert!(shown.contains(UNNotificationPresentationOptions::List));
    }

    struct Open<'a> {
        waiting: &'a Waiting,
        questions: &'a QuestionBox,
        got: Receiver<WindowAnswer>,
        _open: crate::question::OpenQuestion<'a>,
    }

    fn open<'a>(waiting: &'a Waiting, questions: &'a QuestionBox, actions: usize) -> Open<'a> {
        let (tx, got) = channel();
        let deliver: Deliver = Box::new(move |a| tx.send(a).is_ok());
        let options = ["Yes", "No", "Later"].map(String::from).to_vec();
        let held = questions.try_open("t", "q", options, deliver).unwrap();
        waiting.start(questions.pending().unwrap().token, actions);
        Open {
            waiting,
            questions,
            got,
            _open: held,
        }
    }

    impl Open<'_> {
        fn click(&self, action: &str) -> Response {
            let id = self.waiting.live().unwrap().id;
            Response {
                action: action.to_owned(),
                note: id.clone(),
                category: id.clone(),
                about: About::Question(id),
            }
        }
        fn respond(&self, r: &Response) -> Route {
            respond(r, self.waiting, self.questions, &|_| true)
        }
    }

    #[test]
    fn question_action_answers_with_its_index() {
        for i in 0..3 {
            let (w, q) = (Waiting::default(), QuestionBox::default());
            let o = open(&w, &q, 3);
            assert_eq!(o.respond(&o.click(&action_id(i))), Route::Nothing);
            assert_eq!(o.got.try_recv(), Ok(WindowAnswer::Choice(i)));
        }
    }

    #[test]
    fn question_action_that_is_stale_or_malformed_does_nothing() {
        let (w, q) = (Waiting::default(), QuestionBox::default());
        let o = open(&w, &q, 3);
        let good = o.click("choice-0");
        let other = Waiting::default().id(1);
        let mut bad = vec![
            // Out of range, then identifiers that are not ours.
            o.click("choice-3"),
            o.click("choice-4"),
            o.click("choice--1"),
            o.click("choice-00"),
            o.click("choice-+0"),
            o.click("choice- 0"),
            o.click("Yes"),
            o.click(""),
            o.click(DISMISS_ACTION),
        ];
        // An id that does not match, of the info or of the notification.
        let mut r = good.clone();
        r.about = About::Question(other.clone());
        bad.push(r);
        let mut r = good.clone();
        r.note = other.clone();
        bad.push(r);
        // A category that was not registered.
        for category in ["", "question-1", other.as_str()] {
            let mut r = good.clone();
            r.category = category.to_owned();
            bad.push(r);
        }
        let mut r = good.clone();
        r.about = About::Nothing;
        bad.push(r);
        for r in bad {
            assert_eq!(o.respond(&r), Route::Nothing, "{r:?}");
        }
        assert!(o.got.try_recv().is_err());
    }

    #[test]
    fn question_action_for_an_ended_question_does_nothing() {
        let (w, q) = (Waiting::default(), QuestionBox::default());
        let (good, token) = {
            let o = open(&w, &q, 3);
            (o.click("choice-0"), w.live().unwrap().token)
        };
        // Gone from the window, and the record not yet cleared.
        assert_eq!(respond(&good, &w, &q, &|_| true), Route::Nothing);
        w.end(token);
        assert_eq!(respond(&good, &w, &q, &|_| true), Route::Nothing);
        // The next question does not take the old click.
        let o = open(&w, &q, 3);
        assert_eq!(o.respond(&good), Route::Nothing);
        assert!(o.got.try_recv().is_err());
    }

    #[test]
    fn question_action_first_response_wins() {
        let (w, q) = (Waiting::default(), QuestionBox::default());
        let o = open(&w, &q, 3);
        o.respond(&o.click("choice-1"));
        o.respond(&o.click("choice-2"));
        assert_eq!(o.got.try_recv(), Ok(WindowAnswer::Choice(1)));
        assert!(o.got.try_recv().is_err());
        assert_eq!(o.respond(&o.click(DEFAULT_ACTION)), Route::Nothing);
    }

    #[test]
    fn question_note_body_click_shows_the_question() {
        for actions in [0, 3] {
            let (w, q) = (Waiting::default(), QuestionBox::default());
            let o = open(&w, &q, actions);
            assert_eq!(o.respond(&o.click(DEFAULT_ACTION)), Route::ShowQuestion);
            // With no category there is no button to answer with.
            if actions == 0 {
                assert_eq!(o.respond(&o.click("choice-0")), Route::Nothing);
            }
            assert!(o.got.try_recv().is_err());
        }
    }

    fn click(action: &str, about: About) -> Response {
        Response {
            action: action.to_owned(),
            note: "n".into(),
            category: String::new(),
            about,
        }
    }

    fn route(r: &Response, exists: bool) -> Route {
        on_response(
            r,
            &State {
                live: None,
                open_token: None,
                report_exists: &|_| exists,
            },
        )
    }

    #[test]
    fn report_toast_click_opens_that_report() {
        let r = click(DEFAULT_ACTION, About::Report("c1".into()));
        assert_eq!(route(&r, true), Route::ShowReport("c1".into()));
        assert_eq!(route(&r, false), Route::Nothing, "a deleted report");
        for bad in ["", "../x", "a b", "a/b", &"a".repeat(65)] {
            let r = click(DEFAULT_ACTION, About::Report(bad.into()));
            assert_eq!(route(&r, true), Route::Nothing, "{bad:?}");
        }
        for action in [DISMISS_ACTION, "choice-0", ""] {
            let r = click(action, About::Report("c1".into()));
            assert_eq!(route(&r, true), Route::Nothing, "{action}");
        }
    }

    #[test]
    fn missed_note_click_opens_missed() {
        let r = click(DEFAULT_ACTION, About::Missed);
        assert_eq!(route(&r, false), Route::ShowMissed);
        for action in [DISMISS_ACTION, "choice-0"] {
            assert_eq!(route(&click(action, About::Missed), true), Route::Nothing);
        }
        assert_eq!(
            route(&click(DEFAULT_ACTION, About::Nothing), true),
            Route::Nothing
        );
    }

    #[test]
    fn question_notes_of_earlier_runs_are_the_stale_ones() {
        let (w, earlier) = (Waiting::default(), Waiting::default());
        let delivered = vec![
            earlier.id(1),
            w.id(1),
            "missed".into(),
            "report-c1".into(),
            "session-3".into(),
            "note-1".into(),
        ];
        assert_eq!(w.stale(delivered), [earlier.id(1)]);
    }

    /// The person is asked at the first notification and nowhere else.
    #[test]
    fn question_permission_has_one_call_site_and_start_up_is_not_one() {
        let code = |src: &str| {
            let src = src.replace("\r\n", "\n");
            src[..src.find("\n#[cfg(test)]\n").unwrap_or(src.len())]
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let desktop = code(include_str!("mac_desktop.rs"));
        let notify = code(include_str!("mac_notify.rs"));
        let lib = code(include_str!("lib.rs"));
        let smoke = code(include_str!("smoke.rs"));
        let all = [&desktop, &notify, &lib, &smoke];
        let count = |word: &str| all.iter().map(|s| s.matches(word).count()).sum::<usize>();
        assert_eq!(count("requestAuthorization"), 1);
        // The one call, in `Notices::post`.
        assert_eq!(count(".ask_permission()"), 1);
        let post = &desktop[desktop.find("pub fn post(&self, note: &Note)").unwrap()..];
        assert!(post[..post.find("\n    }\n").unwrap()].contains(".ask_permission()"));
        let start = &notify[notify.find("pub fn start(").unwrap()..];
        let start = &start[..start.find("\n}\n").unwrap()];
        for word in [".post(", "ask_permission", "allowed"] {
            assert!(!start.contains(word), "{word}");
        }
    }
}
