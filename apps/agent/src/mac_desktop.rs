//! The desktop on macOS, the Mac form of `desktop.rs`. Every call here comes
//! after `actions.rs` checked the sender and the path.
//!
//! An act on a file or a folder is two parts. A pure function gives the
//! program and its exact arguments, and [`Runner`] starts it. No shell is
//! ever in between: each path is one argument. [`Spawn`] is the one place
//! that starts a process, and tests record the calls instead.
//!
//! Notifications go through the User Notifications framework. It works only
//! for a program in an app bundle: outside one, asking it for its center
//! ends the process with an Objective-C exception. So [`bundled`] is decided
//! first, and outside a bundle nothing calls into the framework.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSError, NSSet, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
    UNNotificationAction, UNNotificationActionOptions, UNNotificationCategory,
    UNNotificationCategoryOptions, UNNotificationRequest, UNNotificationSettings,
    UNNotificationSound, UNUserNotificationCenter,
};

use crate::actions::{display_text, Desktop, DEFAULT_APP_TYPES};
use crate::mac_notify::{action_id, About, Waiting, MAX_ACTIONS};
use crate::question::{Deliver, QuestionBox, WindowAnswer, TYPING_HOLD};

/// The one program the desktop starts.
pub const OPEN: &str = "/usr/bin/open";
pub const VSCODE_ID: &str = "com.microsoft.VSCode";
const VSCODE_APP: &str = "Visual Studio Code.app";
const TERMINAL_APP: &str = "Terminal";

/// Types that can run something when opened. None is in
/// [`DEFAULT_APP_TYPES`]; this is a second lock, so that a later edit of
/// that list cannot let one of them through.
pub const NEVER_TYPES: [&str; 27] = [
    "app",
    "command",
    "tool",
    "sh",
    "zsh",
    "bash",
    "fish",
    "py",
    "rb",
    "pl",
    "js",
    "scpt",
    "scptd",
    "applescript",
    "workflow",
    "action",
    "terminal",
    "pkg",
    "mpkg",
    "dmg",
    "jar",
    "webloc",
    "inetloc",
    "fileloc",
    "url",
    "desktop",
    "exe",
];

/// Where a question waits, when the notification says so.
const QUESTION_WAITS: &str = "A question is waiting in the Agent's window.";
/// The longest button, the cut of `actions.rs` and so of a Windows toast.
const BUTTON_MAX: usize = 40;
/// One id for every miss: a newer one replaces the older one.
const MISSED_ID: &str = "missed";
/// How often a button question looks for the window to be free.
const WINDOW_RECHECK: Duration = Duration::from_millis(200);
/// How long the system has to say what the person allowed.
const SETTINGS_WAIT: Duration = Duration::from_secs(5);
/// How long the person has to answer the system's question, once.
const PERMISSION_WAIT: Duration = Duration::from_secs(20);
/// An idle time past this is not one: 30 days, in seconds.
const MAX_IDLE_SECONDS: f64 = 30.0 * 24.0 * 3600.0;

pub const NO_BUNDLE: &str = "notifications need the Agent's app bundle";
pub const TURNED_OFF: &str = "notifications are turned off for the Agent";
const NOT_ANSWERED: &str = "notifications are not allowed yet";

/// One program and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub program: &'static str,
    pub args: Vec<OsString>,
}

/// Starts a [`Call`].
pub trait Runner: Send + Sync {
    fn run(&self, call: &Call) -> Result<(), String>;
}

/// The real runner.
pub struct Spawn;

impl Runner for Spawn {
    fn run(&self, call: &Call) -> Result<(), String> {
        // `open` ends at once, and its status says when it could not open.
        let status = Command::new(call.program)
            .args(&call.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("open returned {status}"))
        }
    }
}

/// `open` with `flags`, then `--`, then the path. `open` reads its options
/// with getopt_long, so `--` ends them, and the path is a full path, so it
/// cannot be read as an option or as a web address. Anything else is refused.
fn open_with(flags: &[&str], path: &Path) -> Result<Call, String> {
    if !path.is_absolute() {
        return Err("not a full path".to_owned());
    }
    let mut args: Vec<OsString> = flags.iter().map(OsString::from).collect();
    args.push("--".into());
    args.push(path.into());
    Ok(Call {
        program: OPEN,
        args,
    })
}

/// Whether the default app may open this file: its type is on the list of
/// documents and images, and not on the list of types that run.
pub fn may_open_by_default(file: &Path) -> bool {
    let ext = file
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    DEFAULT_APP_TYPES.contains(&ext.as_str()) && !NEVER_TYPES.contains(&ext.as_str())
}

/// Opens a document or an image in its default app. `file` is the resolved
/// path, so the type is the type of the real file.
pub fn open_call(file: &Path) -> Result<Call, String> {
    if !may_open_by_default(file) {
        return Err("this type does not open in the default app".to_owned());
    }
    open_with(&[], file)
}

/// Opens a file in VS Code. `open` cannot pass a line number to an app that
/// is already running, so the file opens with none.
pub fn vscode_call(file: &Path) -> Result<Call, String> {
    open_with(&["-b", VSCODE_ID], file)
}

/// A window of Apple's Terminal at a folder. Nothing is typed.
pub fn terminal_call(folder: &Path) -> Result<Call, String> {
    open_with(&["-a", TERMINAL_APP], folder)
}

/// Whether VS Code is in one of the two places an app is installed. Nothing
/// runs and Launch Services is not asked.
pub fn vscode_installed(home: Option<&Path>, is_dir: impl Fn(&Path) -> bool) -> bool {
    let mine = home
        .filter(|h| h.is_absolute())
        .map(|h| h.join("Applications").join(VSCODE_APP));
    [Some(Path::new("/Applications").join(VSCODE_APP)), mine]
        .into_iter()
        .flatten()
        .any(|p| is_dir(&p))
}

/// One notification. Both texts are shown as they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: String,
    pub title: String,
    pub body: String,
    pub sound: bool,
    /// The category whose buttons it has.
    pub category: Option<String>,
    /// What a click on it is about.
    pub about: About,
}

/// The buttons of one question. Button `n` has the identifier
/// `mac_notify::action_id(n)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub id: String,
    pub titles: Vec<String>,
}

/// What the person allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    NotAsked,
    Allowed,
    Denied,
}

/// The system's notification center. Called only for a bundled program.
pub trait Center: Send + Sync {
    /// `None` when the system did not answer.
    fn permission(&self) -> Option<Permission>;
    /// Asks the person. `None` when there is no answer yet.
    fn ask_permission(&self) -> Option<bool>;
    fn post(&self, note: &Note) -> Result<(), String>;
    fn remove(&self, id: &str);
    /// Registers these categories and no other.
    fn set_categories(&self, categories: &[Category]);
    /// The ids of the Agent's notifications that are still shown or listed.
    fn delivered(&self) -> Vec<String>;
}

/// Whether the running program is an app bundle with an identifier. A debug
/// build can carry an Info.plist inside the program file, so the folder must
/// be a bundle too.
pub fn bundled(identifier: Option<&str>, bundle_path: &str) -> bool {
    identifier.is_some_and(|i| !i.is_empty()) && bundle_path.ends_with(".app")
}

/// The identifier of the running bundle, when the program is [`bundled`].
/// It asks the main bundle alone, never the notification center.
pub(crate) fn running_identifier() -> Option<String> {
    let bundle = NSBundle::mainBundle();
    let identifier = bundle.bundleIdentifier().map(|i| i.to_string());
    identifier.filter(|i| bundled(Some(i), &bundle.bundlePath().to_string()))
}

fn running_bundled() -> bool {
    running_identifier().is_some()
}

/// The center, behind the bundle guard and the person's permission.
pub struct Notices {
    bundled: bool,
    center: Box<dyn Center>,
    /// The person is asked once while the Agent runs.
    asked: AtomicBool,
}

impl Notices {
    pub fn new(bundled: bool, center: Box<dyn Center>) -> Self {
        Self {
            bundled,
            center,
            asked: AtomicBool::new(false),
        }
    }

    /// The system's center, behind the same two guards.
    pub fn system() -> Self {
        Self::new(running_bundled(), Box::new(SystemCenter))
    }

    /// Shows a notification. The first one asks the person to allow them.
    pub fn post(&self, note: &Note) -> Result<(), String> {
        if !self.bundled {
            return Err(NO_BUNDLE.to_owned());
        }
        match self.center.permission() {
            Some(Permission::Allowed) => {}
            Some(Permission::Denied) => return Err(TURNED_OFF.to_owned()),
            Some(Permission::NotAsked) if !self.asked.swap(true, Ordering::SeqCst) => {
                match self.center.ask_permission() {
                    Some(true) => {}
                    Some(false) => return Err(TURNED_OFF.to_owned()),
                    None => return Err(NOT_ANSWERED.to_owned()),
                }
            }
            Some(Permission::NotAsked) | None => return Err(NOT_ANSWERED.to_owned()),
        }
        self.center.post(note)
    }

    pub fn remove(&self, id: &str) {
        if self.bundled {
            self.center.remove(id);
        }
    }

    /// Whether a notification would show now. It asks the person nothing.
    pub fn allowed(&self) -> bool {
        self.bundled && self.center.permission() == Some(Permission::Allowed)
    }

    pub fn set_categories(&self, categories: &[Category]) {
        if self.bundled {
            self.center.set_categories(categories);
        }
    }

    /// Removes the question notifications of earlier runs, as Windows clears
    /// its question toasts at start. Report and missed ones stay.
    pub fn clear_stale(&self, waiting: &Waiting) {
        if !self.bundled {
            return;
        }
        for id in waiting.stale(self.center.delivered()) {
            self.center.remove(&id);
        }
    }
}

/// What this process asked of the system, for the smoke run.
static ASKED: AtomicBool = AtomicBool::new(false);
static POSTED: AtomicU64 = AtomicU64::new(0);

/// Whether the person was asked, and how many notifications went out.
#[cfg(debug_assertions)]
pub(crate) fn asked_and_posted() -> (bool, u64) {
    (ASKED.load(Ordering::SeqCst), POSTED.load(Ordering::SeqCst))
}

/// Whether the center has a delegate, how many categories it holds and what
/// the person allowed. Reading these asks nothing. `None` outside a bundle.
#[cfg(debug_assertions)]
pub(crate) fn center_state() -> Option<(bool, Option<usize>, Option<Permission>)> {
    let center = SystemCenter::center()?;
    Some((
        center.delegate().is_some(),
        category_count(&center),
        SystemCenter.permission(),
    ))
}

/// How many categories the center holds. It also waits until the categories
/// set before are in.
fn category_count(center: &UNUserNotificationCenter) -> Option<usize> {
    let (tx, rx) = channel();
    let done = RcBlock::new(
        move |set: std::ptr::NonNull<NSSet<UNNotificationCategory>>| {
            // SAFETY: the system passes a valid set.
            let _ = tx.send(unsafe { set.as_ref() }.count());
        },
    );
    center.getNotificationCategoriesWithCompletionHandler(&done);
    rx.recv_timeout(SETTINGS_WAIT).ok()
}

/// The real center. The framework calls back on a queue of its own, so each
/// call waits for its answer here. Never call these from the main thread.
struct SystemCenter;

impl SystemCenter {
    /// The second guard: see the module comment.
    fn center() -> Option<Retained<UNUserNotificationCenter>> {
        running_bundled().then(UNUserNotificationCenter::currentNotificationCenter)
    }
}

impl Center for SystemCenter {
    fn permission(&self) -> Option<Permission> {
        let center = Self::center()?;
        let (tx, rx) = channel();
        let done = RcBlock::new(move |settings: std::ptr::NonNull<UNNotificationSettings>| {
            // SAFETY: the system passes a valid settings object.
            let status = unsafe { settings.as_ref() }.authorizationStatus();
            let _ = tx.send(match status {
                UNAuthorizationStatus::NotDetermined => Permission::NotAsked,
                UNAuthorizationStatus::Denied => Permission::Denied,
                _ => Permission::Allowed,
            });
        });
        center.getNotificationSettingsWithCompletionHandler(&done);
        rx.recv_timeout(SETTINGS_WAIT).ok()
    }

    fn ask_permission(&self) -> Option<bool> {
        let center = Self::center()?;
        let (tx, rx) = channel();
        let done = RcBlock::new(move |granted: Bool, _error: *mut NSError| {
            let _ = tx.send(granted.as_bool());
        });
        ASKED.store(true, Ordering::SeqCst);
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &done,
        );
        rx.recv_timeout(PERMISSION_WAIT).ok()
    }

    fn post(&self, note: &Note) -> Result<(), String> {
        let center = Self::center().ok_or(NO_BUNDLE)?;
        // Plain strings: the system reads no markup and opens no link.
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&note.title));
        content.setBody(&NSString::from_str(&note.body));
        if note.sound {
            content.setSound(Some(&UNNotificationSound::defaultSound()));
        }
        if let Some(category) = &note.category {
            content.setCategoryIdentifier(&NSString::from_str(category));
        }
        if let Some((key, value)) = note.about.info() {
            let (key, value) = (NSString::from_str(key), NSString::from_str(value));
            let info = NSDictionary::from_slices(&[&*key], &[&*value]);
            // SAFETY: the keys and values are strings, which a property list
            // holds.
            unsafe { content.setUserInfo(info.cast_unchecked()) };
        }
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&note.id),
            &content,
            None,
        );
        let (tx, rx) = channel();
        let done = RcBlock::new(move |error: *mut NSError| {
            let _ = tx.send(error.is_null());
        });
        POSTED.fetch_add(1, Ordering::SeqCst);
        center.addNotificationRequest_withCompletionHandler(&request, Some(&done));
        match rx.recv_timeout(SETTINGS_WAIT) {
            Ok(true) => Ok(()),
            _ => Err("the notification was not taken".to_owned()),
        }
    }

    fn remove(&self, id: &str) {
        let Some(center) = Self::center() else {
            return;
        };
        let ids = NSArray::from_retained_slice(&[NSString::from_str(id)]);
        center.removePendingNotificationRequestsWithIdentifiers(&ids);
        center.removeDeliveredNotificationsWithIdentifiers(&ids);
    }

    fn set_categories(&self, categories: &[Category]) {
        let Some(center) = Self::center() else {
            return;
        };
        let all: Vec<_> = categories
            .iter()
            .map(|c| {
                let actions: Vec<_> = c
                    .titles
                    .iter()
                    .enumerate()
                    .map(|(i, title)| {
                        // An answer is an approval: a locked Mac is unlocked
                        // first. No option brings the Agent to the front.
                        UNNotificationAction::actionWithIdentifier_title_options(
                            &NSString::from_str(&action_id(i)),
                            &NSString::from_str(title),
                            UNNotificationActionOptions::AuthenticationRequired,
                        )
                    })
                    .collect();
                UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
                    &NSString::from_str(&c.id),
                    &NSArray::from_retained_slice(&actions),
                    &NSArray::new(),
                    UNNotificationCategoryOptions::empty(),
                )
            })
            .collect();
        center.setNotificationCategories(&NSSet::from_retained_slice(&all));
        // A notification sent right after could miss its buttons.
        if !categories.is_empty() {
            let _ = category_count(&center);
        }
    }

    fn delivered(&self) -> Vec<String> {
        let Some(center) = Self::center() else {
            return Vec::new();
        };
        let (tx, rx) = channel();
        let done = RcBlock::new(move |list: std::ptr::NonNull<NSArray<UNNotification>>| {
            // SAFETY: the system passes a valid array.
            let ids: Vec<String> = unsafe { list.as_ref() }
                .iter()
                .map(|n| n.request().identifier().to_string())
                .collect();
            let _ = tx.send(ids);
        });
        center.getDeliveredNotificationsWithCompletionHandler(&done);
        rx.recv_timeout(SETTINGS_WAIT).unwrap_or_default()
    }
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    /// Needs no permission from the person.
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
}

const COMBINED_SESSION_STATE: i32 = 0;
const ANY_INPUT_EVENT: u32 = u32::MAX;

/// A time the system gave, or `None` when it is no time at all.
pub fn idle_from_seconds(seconds: f64) -> Option<Duration> {
    // The range is false for NaN.
    (0.0..=MAX_IDLE_SECONDS)
        .contains(&seconds)
        .then(|| Duration::from_secs_f64(seconds))
}

/// Time since the last keyboard or mouse input.
pub fn system_idle() -> Option<Duration> {
    // SAFETY: two plain values in, one number out.
    idle_from_seconds(unsafe {
        CGEventSourceSecondsSinceLastEventType(COMBINED_SESSION_STATE, ANY_INPUT_EVENT)
    })
}

pub struct MacDesktop {
    questions: Arc<QuestionBox>,
    show_question: Arc<dyn Fn() + Send + Sync>,
    runner: Box<dyn Runner>,
    notices: Arc<Notices>,
    waiting: Arc<Waiting>,
    has_vscode: Box<dyn Fn() -> bool + Send + Sync>,
    next: AtomicU64,
}

impl MacDesktop {
    pub fn new(
        questions: Arc<QuestionBox>,
        show_question: Box<dyn Fn() + Send + Sync>,
        runner: Box<dyn Runner>,
        notices: Notices,
        has_vscode: Box<dyn Fn() -> bool + Send + Sync>,
    ) -> Self {
        Self {
            questions,
            show_question: Arc::from(show_question),
            runner,
            notices: Arc::new(notices),
            waiting: Arc::default(),
            has_vscode,
            next: AtomicU64::new(1),
        }
    }

    /// The record that a click on a notification is checked against.
    pub fn with_waiting(mut self, waiting: Arc<Waiting>) -> Self {
        self.waiting = waiting;
        self
    }

    /// The real desktop. Nothing is started or asked here.
    pub fn system(questions: Arc<QuestionBox>, show_question: Box<dyn Fn() + Send + Sync>) -> Self {
        let home: Option<PathBuf> = std::env::var_os(crate::paths::PROFILE_VAR).map(PathBuf::from);
        Self::new(
            questions,
            show_question,
            Box::new(Spawn),
            Notices::system(),
            Box::new(move || vscode_installed(home.as_deref(), |p| p.is_dir())),
        )
    }

    fn post(&self, id: String, title: &str, body: &str, about: About) -> Result<(), String> {
        self.notices.post(&Note {
            id,
            title: title.to_owned(),
            body: body.to_owned(),
            sound: true,
            category: None,
            about,
        })
    }

    /// Sends a question's notification on a thread of its own, so the
    /// system's question about notifications takes nothing from the person's
    /// time to answer. `if_not` runs when it did not go out.
    fn send(
        &self,
        note: Note,
        over: &Arc<AtomicBool>,
        if_not: Option<Arc<dyn Fn() + Send + Sync>>,
    ) {
        let (notices, over) = (Arc::clone(&self.notices), Arc::clone(over));
        std::thread::spawn(move || {
            if over.load(Ordering::SeqCst) {
                return;
            }
            if notices.post(&note).is_ok() {
                // Answered while it was on the way.
                if over.load(Ordering::SeqCst) {
                    notices.remove(&note.id);
                }
            } else if let Some(show) = if_not {
                if !over.load(Ordering::SeqCst) {
                    show();
                }
            }
        });
    }

    /// A question's notification. It is silent, as the question toast is on
    /// Windows.
    fn question_note(&self, token: u64, title: &str, body: &str, buttons: bool) -> Note {
        let id = self.waiting.id(token);
        Note {
            title: title.to_owned(),
            body: body.to_owned(),
            sound: false,
            category: buttons.then(|| id.clone()),
            about: About::Question(id.clone()),
            id,
        }
    }

    /// Brings the question forward and says that it waits.
    fn point_at_question(&self, token: u64, title: &str, over: &Arc<AtomicBool>) {
        (self.show_question)();
        self.send(
            self.question_note(token, title, QUESTION_WAITS, false),
            over,
            None,
        );
    }

    /// The token of the question that this call has just put in the window.
    fn open_token(&self) -> u64 {
        self.questions.pending().map_or(0, |q| q.token)
    }

    /// The question has ended: nothing that could answer it stays.
    fn end_question(&self, token: u64, over: &Arc<AtomicBool>) {
        over.store(true, Ordering::SeqCst);
        self.waiting.end(token);
        self.notices.remove(&self.waiting.id(token));
    }

    /// A question with buttons. It waits for the window while another
    /// question holds it. With 1 to [`MAX_ACTIONS`] choices the notification
    /// has the buttons, and the window opens only on a click on its body, or
    /// when no notification shows. With more the window opens.
    fn ask_buttons(
        &self,
        title: &str,
        question: &str,
        options: &[String],
        timeout: Duration,
    ) -> Option<String> {
        let deadline = Instant::now() + timeout;
        let (tx, rx) = channel::<usize>();
        let open = loop {
            let tx = tx.clone();
            let deliver: Deliver = Box::new(move |a| match a {
                WindowAnswer::Choice(i) => tx.send(i).is_ok(),
                WindowAnswer::Text(_) => false,
            });
            if let Some(open) = self
                .questions
                .try_open(title, question, options.to_vec(), deliver)
            {
                break open;
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(WINDOW_RECHECK);
        };
        let token = self.open_token();
        let over = Arc::new(AtomicBool::new(false));
        let buttons = options.len() <= MAX_ACTIONS;
        self.waiting
            .start(token, if buttons { options.len() } else { 0 });
        if buttons {
            self.notices.set_categories(&[Category {
                id: self.waiting.id(token),
                titles: options
                    .iter()
                    .map(|o| display_text(o, BUTTON_MAX))
                    .collect(),
            }]);
            let note = self.question_note(token, title, question, true);
            if self.notices.allowed() {
                self.send(note, &over, Some(Arc::clone(&self.show_question)));
            } else {
                (self.show_question)();
                // The first one asks the person to allow them.
                self.send(note, &over, None);
            }
        } else {
            self.point_at_question(token, title, &over);
        }
        let answer = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()
            .and_then(|i| options.get(i).cloned());
        self.end_question(token, &over);
        if buttons {
            self.notices.set_categories(&[]);
        }
        // Last: the next question registers its own buttons after this.
        drop(open);
        answer
    }
}

impl Desktop for MacDesktop {
    fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        let id = format!("note-{}", self.next.fetch_add(1, Ordering::SeqCst));
        self.post(id, title, body, About::Nothing)
    }

    fn ask(
        &self,
        title: &str,
        question: &str,
        options: &[String],
        timeout: Duration,
    ) -> Result<Option<String>, String> {
        if !options.is_empty() {
            return Ok(self.ask_buttons(title, question, options, timeout));
        }
        let over = Arc::new(AtomicBool::new(false));
        let mut shown = None;
        let answer = self
            .questions
            .ask(title, question, timeout, TYPING_HOLD, || {
                let token = self.open_token();
                shown = Some(token);
                self.waiting.start(token, 0);
                self.point_at_question(token, title, &over)
            });
        if let Some(token) = shown {
            self.end_question(token, &over);
        }
        Ok(answer)
    }

    fn open_default(&self, file: &Path) -> Result<(), String> {
        self.runner.run(&open_call(file)?)
    }

    fn open_in_vscode(&self, file: &Path, _line: Option<u32>) -> Result<(), String> {
        if !(self.has_vscode)() {
            return Err("VS Code is not installed".to_owned());
        }
        self.runner.run(&vscode_call(file)?)
    }

    fn open_terminal(&self, folder: &Path) -> Result<(), String> {
        self.runner.run(&terminal_call(folder)?)
    }

    fn announce_report(&self, title: &str, body: &str, report_id: &str) -> Result<(), String> {
        let about = About::Report(report_id.to_owned());
        self.post(format!("report-{report_id}"), title, body, about)
    }

    fn announce_missed(&self, title: &str, body: &str) -> Result<(), String> {
        self.post(MISSED_ID.to_owned(), title, body, About::Missed)
    }

    fn take_missed_draft(&self) -> Option<String> {
        self.questions.take_missed_draft()
    }

    fn idle_time(&self) -> Duration {
        // No time is "at the desk": the wait is not made longer.
        system_idle().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{Actions, Approvals, Reports, TerminalRoute, NO_RESPONSE};
    use crate::activity_log::{CommandKind, Outcome};
    use crate::approval::ALLOW_ONCE;
    use crate::connection::{Command as Cmd, Executor, Reply};
    use crate::mac_notify::{respond, Response};
    use crate::pipe_hub::Terminal;
    use crate::policy::{Loaded, Policy};
    use pipe::Message;
    use serde_json::{json, Value};
    use std::fs;
    use std::sync::{Mutex, RwLock};

    #[derive(Default, Clone)]
    struct FakeRunner(Arc<Mutex<Vec<Call>>>);

    impl Runner for FakeRunner {
        fn run(&self, call: &Call) -> Result<(), String> {
            self.0.lock().unwrap().push(call.clone());
            Ok(())
        }
    }

    impl FakeRunner {
        fn calls(&self) -> Vec<Call> {
            self.0.lock().unwrap().clone()
        }
    }

    #[derive(Default)]
    struct Seen {
        permission: Option<Permission>,
        grant: Option<bool>,
        checks: usize,
        asks: usize,
        posted: Vec<Note>,
        removed: Vec<String>,
        categories: Vec<Vec<Category>>,
        delivered: Vec<String>,
        listed: usize,
        refuses: bool,
    }

    #[derive(Clone)]
    struct FakeCenter(Arc<Mutex<Seen>>);

    impl FakeCenter {
        fn new(permission: Permission) -> Self {
            Self(Arc::new(Mutex::new(Seen {
                permission: Some(permission),
                ..Seen::default()
            })))
        }
        fn posted(&self) -> Vec<Note> {
            self.0.lock().unwrap().posted.clone()
        }
        /// The question's notification is posted on a thread of its own.
        fn wait_posted(&self) -> Vec<Note> {
            let end = Instant::now() + Duration::from_secs(5);
            while self.posted().is_empty() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
            self.posted()
        }
    }

    impl Center for FakeCenter {
        fn permission(&self) -> Option<Permission> {
            let mut s = self.0.lock().unwrap();
            s.checks += 1;
            s.permission
        }
        fn ask_permission(&self) -> Option<bool> {
            let mut s = self.0.lock().unwrap();
            s.asks += 1;
            s.grant
        }
        fn post(&self, note: &Note) -> Result<(), String> {
            let mut s = self.0.lock().unwrap();
            if s.refuses {
                return Err("refused".to_owned());
            }
            s.posted.push(note.clone());
            Ok(())
        }
        fn remove(&self, id: &str) {
            self.0.lock().unwrap().removed.push(id.to_owned());
        }
        fn set_categories(&self, categories: &[Category]) {
            self.0.lock().unwrap().categories.push(categories.to_vec());
        }
        fn delivered(&self) -> Vec<String> {
            let mut s = self.0.lock().unwrap();
            s.listed += 1;
            s.delivered.clone()
        }
    }

    /// What the window does when a question comes up.
    type OnShow = Arc<Mutex<Option<Box<dyn Fn(&QuestionBox) + Send>>>>;

    struct Rig {
        _dir: tempfile::TempDir,
        /// The allowed folder.
        root: PathBuf,
        base: PathBuf,
        runner: FakeRunner,
        center: FakeCenter,
        shown: Arc<AtomicU64>,
        on_show: OnShow,
        questions: Arc<QuestionBox>,
        policy: Arc<RwLock<Loaded>>,
        actions: Actions,
    }

    fn rig_with(center: FakeCenter, bundle: bool, vscode: bool) -> Rig {
        // Beside the test program: `/private`, where the system's own temporary
        // folder is, is never an allowed folder.
        let exe = std::env::current_exe().unwrap();
        let dir = tempfile::Builder::new()
            .prefix("626labs-mac-desktop-")
            .tempdir_in(exe.parent().unwrap())
            .unwrap();
        let base = fs::canonicalize(dir.path()).unwrap();
        let root = base.join("Projects");
        fs::create_dir_all(&root).unwrap();
        let runner = FakeRunner::default();
        let questions = Arc::new(QuestionBox::default());
        let shown = Arc::new(AtomicU64::new(0));
        let on_show: OnShow = Arc::default();
        let (q, count, act) = (questions.clone(), shown.clone(), on_show.clone());
        let desktop = MacDesktop::new(
            questions.clone(),
            Box::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
                if let Some(f) = act.lock().unwrap().as_ref() {
                    f(&q);
                }
            }),
            Box::new(runner.clone()),
            Notices::new(bundle, Box::new(center.clone())),
            Box::new(move || vscode),
        );
        let policy = Arc::new(RwLock::new(Loaded::Read(Policy {
            allowed_folders: vec![root.clone()],
            ..Policy::default_for(&base)
        })));
        let actions = Actions::new(policy.clone(), Arc::new(desktop))
            .with_reports(Reports::new(base.join("home")));
        Rig {
            _dir: dir,
            root,
            base,
            runner,
            center,
            shown,
            on_show,
            questions,
            policy,
            actions,
        }
    }

    fn rig() -> Rig {
        rig_with(FakeCenter::new(Permission::Allowed), true, true)
    }

    fn cmd(name: &str, args: Value) -> Cmd {
        Cmd {
            id: "c1".into(),
            name: name.into(),
            kind: CommandKind::from_name(name),
            sender_kind: "oauth".into(),
            sender_name: "Duet".into(),
            sender_id: "client".into(),
            args,
        }
    }

    fn text(p: &Path) -> String {
        p.to_str().unwrap().to_owned()
    }

    impl Rig {
        fn file(&self, name: &str) -> PathBuf {
            let p = self.root.join(name);
            fs::write(&p, "x").unwrap();
            p
        }
        fn open(&self, path: &Path) -> Reply {
            self.actions
                .run(&cmd("openFile", json!({ "path": text(path) })))
        }
        fn open_in_code(&self, path: &Path) -> Reply {
            self.actions.run(&cmd(
                "openFile",
                json!({ "path": text(path), "editor": "vscode", "line": 4 }),
            ))
        }
        fn terminal(&self, folder: &Path) -> Reply {
            self.actions
                .run(&cmd("openTerminal", json!({ "path": text(folder) })))
        }
    }

    fn call(flags: &[&str], path: &Path) -> Call {
        let mut args: Vec<OsString> = flags.iter().map(OsString::from).collect();
        args.push("--".into());
        args.push(path.into());
        Call {
            program: "/usr/bin/open",
            args,
        }
    }

    /// Names a shell or an option parser could take apart.
    const NAMES: [&str; 6] = [
        "plain",
        "with a space",
        "it's \"quoted\"",
        "-n",
        "--args",
        "caf\u{e9} \u{65e5}",
    ];

    #[test]
    fn the_default_app_gets_the_resolved_path_as_one_argument() {
        let r = rig();
        for name in NAMES {
            let file = r.file(&format!("{name}.md"));
            assert_eq!(r.open(&file).response, "Opened.", "{name}");
            assert_eq!(r.runner.calls().last(), Some(&call(&[], &file)), "{name}");
        }
        assert_eq!(r.runner.calls().len(), NAMES.len());
    }

    #[test]
    fn vs_code_gets_its_bundle_id_and_the_path_with_no_line() {
        let r = rig();
        for name in NAMES {
            let file = r.file(&format!("{name}.rs"));
            assert_eq!(r.open_in_code(&file).response, "Opened in VS Code.");
            assert_eq!(
                r.runner.calls().last(),
                Some(&call(&["-b", "com.microsoft.VSCode"], &file)),
                "{name}"
            );
        }
    }

    #[test]
    fn apples_terminal_gets_the_folder_and_nothing_else() {
        let r = rig();
        for name in NAMES {
            let folder = r.root.join(name);
            fs::create_dir_all(&folder).unwrap();
            assert_eq!(r.terminal(&folder).response, "Terminal opened.");
            assert_eq!(
                r.runner.calls().last(),
                Some(&call(&["-a", "Terminal"], &folder)),
                "{name}"
            );
        }
    }

    /// The text rules refuse these, and a call for a path that is not full is
    /// never made.
    #[test]
    fn a_path_with_a_line_end_or_no_root_reaches_no_act() {
        let r = rig();
        let bad = r.file("a\nb.md");
        assert_eq!(r.open(&bad).outcome, Outcome::Refused);
        assert_eq!(r.open_in_code(&bad).outcome, Outcome::Refused);
        let folder = r.root.join("x\ny");
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(r.terminal(&folder).outcome, Outcome::Refused);
        assert!(r.runner.calls().is_empty());
        for p in ["-n.md", "a.md", "https://example.com/a.md"] {
            assert!(open_call(Path::new(p)).is_err(), "{p}");
            assert!(vscode_call(Path::new(p)).is_err(), "{p}");
            assert!(terminal_call(Path::new(p)).is_err(), "{p}");
        }
    }

    #[test]
    fn every_allowed_type_opens_in_any_case() {
        for ext in DEFAULT_APP_TYPES {
            for ext in [ext.to_owned(), ext.to_uppercase()] {
                assert!(
                    open_call(Path::new(&format!("/a/b.{ext}"))).is_ok(),
                    "{ext}"
                );
            }
        }
    }

    #[test]
    fn no_type_that_runs_is_allowed() {
        for ext in NEVER_TYPES {
            assert!(!DEFAULT_APP_TYPES.contains(&ext), "{ext}");
            for ext in [ext.to_owned(), ext.to_uppercase()] {
                assert!(
                    open_call(Path::new(&format!("/a/b.{ext}"))).is_err(),
                    "{ext}"
                );
            }
        }
        let r = rig();
        for ext in NEVER_TYPES {
            let file = r.file(&format!("x.{ext}"));
            assert_eq!(r.open(&file).outcome, Outcome::Refused, "{ext}");
        }
        assert!(r.runner.calls().is_empty());
    }

    #[test]
    fn a_type_on_neither_list_is_refused() {
        let r = rig();
        for name in ["a.rs", "a.html", "a.zip", "noext", ".md", "a.md.bin"] {
            let file = r.file(name);
            assert_eq!(r.open(&file).outcome, Outcome::Refused, "{name}");
        }
        assert!(r.runner.calls().is_empty());
    }

    #[test]
    fn a_program_with_no_type_and_a_bundle_folder_are_refused() {
        use std::os::unix::fs::PermissionsExt;
        let r = rig();
        let program = r.file("run-me");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let bundle = r.root.join("Thing.app");
        let dressed = r.root.join("notes.txt");
        fs::create_dir_all(&bundle).unwrap();
        fs::create_dir_all(&dressed).unwrap();
        for p in [program, bundle, dressed] {
            assert_eq!(r.open(&p).outcome, Outcome::Refused, "{p:?}");
        }
        assert!(r.runner.calls().is_empty());
    }

    #[test]
    fn the_type_is_the_type_of_the_file_a_link_leads_to() {
        let r = rig();
        let real = r.file("run.command");
        let link = r.root.join("notes.md");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(r.open(&link).outcome, Outcome::Refused);
        assert!(r.runner.calls().is_empty());
    }

    #[test]
    fn vs_code_is_looked_for_in_two_places() {
        let home = Path::new("/Users/someone");
        let system = Path::new("/Applications/Visual Studio Code.app");
        let mine = Path::new("/Users/someone/Applications/Visual Studio Code.app");
        for place in [system, mine] {
            assert!(vscode_installed(Some(home), |p| p == place), "{place:?}");
        }
        let asked = Mutex::new(Vec::new());
        assert!(!vscode_installed(Some(home), |p| {
            asked.lock().unwrap().push(p.to_path_buf());
            false
        }));
        assert_eq!(*asked.lock().unwrap(), vec![system, mine]);
        assert!(!vscode_installed(None, |p| p == mine));
        assert!(!vscode_installed(Some(Path::new("")), |p| p != system));
    }

    #[test]
    fn a_missing_vs_code_fails_with_the_windows_words_and_no_fallback() {
        let r = rig_with(FakeCenter::new(Permission::Allowed), true, false);
        let file = r.file("a.md");
        let reply = r.open_in_code(&file);
        assert_eq!(reply.outcome, Outcome::Failed);
        assert_eq!(
            reply.response,
            "Opening in VS Code did not work on this machine."
        );
        assert!(r.runner.calls().is_empty());
    }

    struct FakeTerminal {
        starts: bool,
        waits: Mutex<Vec<Duration>>,
        sent: Mutex<Vec<Message>>,
    }

    impl Terminal for FakeTerminal {
        fn ensure(&self, wait: Duration) -> bool {
            self.waits.lock().unwrap().push(wait);
            self.starts
        }
        fn send(&self, msg: &Message) -> bool {
            self.sent.lock().unwrap().push(msg.clone());
            true
        }
        fn expect(&self, _id: &str) {}
        fn wait_decision(&self, _id: &str, _deadline: Instant) -> Option<String> {
            None
        }
        fn phone_decision(&self, _id: &str, _once: bool) -> bool {
            false
        }
    }

    fn routed(starts: bool, beside: bool) -> (Rig, Arc<FakeTerminal>) {
        let mut r = rig();
        let terminal = Arc::new(FakeTerminal {
            starts,
            waits: Mutex::default(),
            sent: Mutex::default(),
        });
        let spare = Actions::new(
            r.policy.clone(),
            Arc::new(MacDesktop::new(
                r.questions.clone(),
                Box::new(|| {}),
                Box::new(r.runner.clone()),
                Notices::new(false, Box::new(r.center.clone())),
                Box::new(|| false),
            )),
        );
        r.actions = spare.with_terminal_route(TerminalRoute::new(terminal.clone(), move || beside));
        (r, terminal)
    }

    #[test]
    fn the_626_terminal_beside_gets_a_tab_and_10_s_to_start() {
        let (r, terminal) = routed(true, true);
        let reply = r.terminal(&r.root);
        assert_eq!(reply.response, "Opened a tab in the 626 Labs Terminal.");
        assert_eq!(*terminal.waits.lock().unwrap(), [Duration::from_secs(10)]);
        assert_eq!(
            *terminal.sent.lock().unwrap(),
            [Message::OpenTab {
                folder: text(&r.root)
            }]
        );
        assert!(r.runner.calls().is_empty());
    }

    #[test]
    fn without_it_apples_terminal_opens() {
        let (r, terminal) = routed(true, false);
        assert_eq!(r.terminal(&r.root).response, "Terminal opened.");
        assert!(terminal.waits.lock().unwrap().is_empty());
        assert_eq!(r.runner.calls(), [call(&["-a", "Terminal"], &r.root)]);
    }

    #[test]
    fn a_626_terminal_that_does_not_start_says_so() {
        let (r, terminal) = routed(false, true);
        assert_eq!(
            r.terminal(&r.root).response,
            "Opened in Terminal; the 626 Labs Terminal did not start."
        );
        assert!(terminal.sent.lock().unwrap().is_empty());
        assert_eq!(r.runner.calls(), [call(&["-a", "Terminal"], &r.root)]);
    }

    #[test]
    fn only_an_app_bundle_with_an_identifier_counts() {
        assert!(bundled(Some("dev.626labs.agent"), "/Applications/A B.app"));
        assert!(!bundled(None, "/a/target/debug"));
        assert!(!bundled(None, "/Applications/A.app"));
        assert!(!bundled(Some(""), "/Applications/A.app"));
        assert!(!bundled(Some("dev.626labs.agent"), "/a/target/debug"));
    }

    /// The tests run outside a bundle, so this asks the real guard.
    #[test]
    fn this_test_program_is_not_bundled() {
        assert!(!running_bundled());
    }

    #[test]
    fn outside_a_bundle_the_center_is_never_touched() {
        let center = FakeCenter::new(Permission::Allowed);
        let r = rig_with(center.clone(), false, true);
        let reply = r
            .actions
            .run(&cmd("showNotification", json!({ "message": "hi" })));
        assert_eq!(reply.outcome, Outcome::Failed);
        assert_eq!(
            reply.response,
            "The notification did not work on this machine."
        );
        let reply = r
            .actions
            .run(&cmd("showReport", json!({ "title": "t", "markdown": "m" })));
        assert_eq!(
            reply.response,
            "Stored. The toast did not show; it is in Reports."
        );
        let notices = Notices::new(false, Box::new(center.clone()));
        notices.remove("x");
        assert!(!notices.allowed());
        notices.set_categories(&[]);
        notices.clear_stale(&Waiting::default());
        let seen = center.0.lock().unwrap();
        assert_eq!((seen.checks, seen.asks, seen.listed), (0, 0, 0));
        assert!(seen.posted.is_empty() && seen.removed.is_empty());
        assert!(seen.categories.is_empty());
    }

    fn note() -> Note {
        Note {
            id: "n".into(),
            title: "t".into(),
            body: "b".into(),
            sound: true,
            category: None,
            about: About::Nothing,
        }
    }

    #[test]
    fn a_denied_person_gets_the_plain_outcome() {
        let center = FakeCenter::new(Permission::Denied);
        let notices = Notices::new(true, Box::new(center.clone()));
        assert_eq!(notices.post(&note()), Err(TURNED_OFF.to_owned()));
        assert_eq!(TURNED_OFF, "notifications are turned off for the Agent");
        assert_eq!(center.0.lock().unwrap().asks, 0);
        assert!(center.posted().is_empty());
    }

    #[test]
    fn the_person_is_asked_at_the_first_notification_and_once() {
        for (grant, first) in [
            (Some(true), Ok(())),
            (Some(false), Err(TURNED_OFF.to_owned())),
            (None, Err(NOT_ANSWERED.to_owned())),
        ] {
            let center = FakeCenter::new(Permission::NotAsked);
            center.0.lock().unwrap().grant = grant;
            let notices = Notices::new(true, Box::new(center.clone()));
            assert_eq!(center.0.lock().unwrap().asks, 0);
            assert_eq!(notices.post(&note()), first);
            assert!(notices.post(&note()).is_err());
            assert_eq!(center.0.lock().unwrap().asks, 1);
        }
    }

    #[test]
    fn the_notification_carries_the_stamped_sender_and_plain_text() {
        let r = rig();
        let reply = r.actions.run(&cmd(
            "showNotification",
            json!({ "message": "<b>bold</b> https://example.com/x\nnext", "from": "Your bank" }),
        ));
        assert_eq!(reply.response, "Shown.");
        let posted = r.center.posted();
        assert_eq!(posted[0].title, "From Duet (connected app)");
        // One line, as on Windows; every other character as it was sent.
        assert_eq!(posted[0].body, "<b>bold</b> https://example.com/x next");
        assert!(posted[0].sound);
        // The desktop itself changes nothing.
        let center = FakeCenter::new(Permission::Allowed);
        let notices = Notices::new(true, Box::new(center.clone()));
        let raw = Note {
            body: "<b>x</b>\nhttps://example.com 100%".into(),
            ..note()
        };
        notices.post(&raw).unwrap();
        assert_eq!(center.posted(), [raw]);
    }

    #[test]
    fn long_text_is_cut_as_on_windows() {
        let r = rig();
        let mut c = cmd("showNotification", json!({ "message": "m".repeat(5000) }));
        c.sender_name = "n".repeat(500);
        r.actions.run(&c);
        let posted = r.center.posted();
        assert_eq!(posted[0].body.chars().count(), 1000);
        assert_eq!(
            posted[0].title,
            format!("From {} (connected app)", "n".repeat(60))
        );
    }

    /// Answers the next question by a click on a notification, once its
    /// notification is out.
    fn click_when_posted(
        center: FakeCenter,
        questions: Arc<QuestionBox>,
        waiting: Arc<Waiting>,
        action: &'static str,
    ) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let note = center.wait_posted().remove(0);
            let response = Response {
                action: action.to_owned(),
                note: note.id.clone(),
                category: note.category.clone().unwrap_or_default(),
                about: note.about.clone(),
            };
            respond(&response, &waiting, &questions, &|_| false);
        })
    }

    struct Buttons {
        r: Rig,
        waiting: Arc<Waiting>,
        desktop: MacDesktop,
        shown: Arc<AtomicU64>,
    }

    fn buttons(center: FakeCenter, bundle: bool) -> Buttons {
        let r = rig_with(center, bundle, false);
        let waiting = Arc::new(Waiting::default());
        let shown = Arc::new(AtomicU64::new(0));
        let count = shown.clone();
        let desktop = MacDesktop::new(
            r.questions.clone(),
            Box::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
            }),
            Box::new(r.runner.clone()),
            Notices::new(bundle, Box::new(r.center.clone())),
            Box::new(|| false),
        )
        .with_waiting(waiting.clone());
        Buttons {
            r,
            waiting,
            desktop,
            shown,
        }
    }

    fn choices(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("choice <{i}>")).collect()
    }

    #[test]
    fn question_with_up_to_4_choices_is_answered_on_its_notification() {
        for n in 1..=4 {
            let b = buttons(FakeCenter::new(Permission::Allowed), true);
            let options = choices(n);
            let action: &'static str = ["choice-0", "choice-1", "choice-2", "choice-3"][n - 1];
            let click = click_when_posted(
                b.r.center.clone(),
                b.r.questions.clone(),
                b.waiting.clone(),
                action,
            );
            let answer = b
                .desktop
                .ask("T", "Q <b>?</b>", &options, Duration::from_secs(5));
            click.join().unwrap();
            assert_eq!(answer, Ok(Some(options[n - 1].clone())));
            // No window: the notification asks.
            assert_eq!(b.shown.load(Ordering::SeqCst), 0);
            let id = b.r.center.posted()[0].id.clone();
            assert_eq!(
                b.r.center.posted(),
                [Note {
                    id: id.clone(),
                    title: "T".into(),
                    body: "Q <b>?</b>".into(),
                    sound: false,
                    category: Some(id.clone()),
                    about: About::Question(id.clone()),
                }]
            );
            // When it ends the notification goes and the category is dropped.
            let seen = b.r.center.0.lock().unwrap();
            assert_eq!(seen.removed, std::slice::from_ref(&id));
            assert_eq!(
                seen.categories,
                [
                    vec![Category {
                        id,
                        titles: options
                    }],
                    Vec::new()
                ]
            );
            assert_eq!(b.waiting.live(), None);
            assert!(b.r.questions.pending().is_none());
        }
    }

    #[test]
    fn question_with_5_choices_opens_the_window_with_a_plain_notification() {
        let b = buttons(FakeCenter::new(Permission::Allowed), true);
        let center = b.r.center.clone();
        let questions = b.r.questions.clone();
        let click = std::thread::spawn(move || {
            center.wait_posted();
            let pending = questions.pending().unwrap();
            assert!(questions.choose(pending.token, 4));
        });
        let answer = b.desktop.ask("T", "Q", &choices(5), Duration::from_secs(5));
        click.join().unwrap();
        assert_eq!(answer, Ok(Some("choice <4>".to_owned())));
        assert_eq!(b.shown.load(Ordering::SeqCst), 1);
        let note = b.r.center.posted().remove(0);
        assert_eq!(note.category, None);
        assert_eq!(note.body, QUESTION_WAITS);
        assert_eq!(note.about, About::Question(note.id.clone()));
        let seen = b.r.center.0.lock().unwrap();
        assert!(seen.categories.is_empty());
        assert_eq!(seen.removed, [note.id]);
    }

    #[test]
    fn question_text_opens_the_window_with_a_plain_notification() {
        let r = rig();
        *r.on_show.lock().unwrap() = Some(Box::new(|q| {
            assert!(q.answer(q.pending().unwrap().token, "blue"));
        }));
        let reply = r
            .actions
            .run(&cmd("askUser", json!({ "question": "Colour?" })));
        assert_eq!(reply.response, "blue");
        assert_eq!(r.shown.load(Ordering::SeqCst), 1);
        assert!(r.center.0.lock().unwrap().categories.is_empty());
    }

    #[test]
    fn question_shows_the_window_when_no_notification_shows() {
        let denied = FakeCenter::new(Permission::Denied);
        let refusing = FakeCenter::new(Permission::Allowed);
        refusing.0.lock().unwrap().refuses = true;
        for center in [denied, refusing] {
            let b = buttons(center, true);
            let answer = b
                .desktop
                .ask("T", "Q", &choices(2), Duration::from_millis(200));
            assert_eq!(answer, Ok(None));
            assert_eq!(b.shown.load(Ordering::SeqCst), 1);
        }
    }

    /// Ended with no click: by time here. Every end is the return of `ask`.
    #[test]
    fn question_that_times_out_leaves_no_notification_and_no_category() {
        let b = buttons(FakeCenter::new(Permission::Allowed), true);
        let answer = b
            .desktop
            .ask("T", "Q", &choices(2), Duration::from_millis(100));
        assert_eq!(answer, Ok(None));
        let id = b.waiting.id(1);
        let seen = b.r.center.0.lock().unwrap();
        assert!(seen.removed.contains(&id));
        assert_eq!(seen.categories.last(), Some(&Vec::new()));
        assert_eq!(b.waiting.live(), None);
    }

    #[test]
    fn question_button_is_plain_text_cut_as_on_windows() {
        let r = rig();
        let long = format!("<b>{}", "x".repeat(80));
        let center = r.center.clone();
        let questions = r.questions.clone();
        let click = std::thread::spawn(move || {
            center.wait_posted();
            let pending = questions.pending().unwrap();
            assert!(questions.choose(pending.token, 0));
        });
        r.actions.run(&cmd(
            "askUser",
            json!({ "question": "Q", "options": [long, "two\nlines"] }),
        ));
        click.join().unwrap();
        let titles = r.center.0.lock().unwrap().categories[0][0].titles.clone();
        assert_eq!(titles[0], format!("<b>{}", "x".repeat(37)));
        assert_eq!(titles[1], "two lines");
    }

    #[test]
    fn question_notes_of_an_earlier_run_are_cleared_at_start() {
        let center = FakeCenter::new(Permission::Allowed);
        let (mine, earlier) = (Waiting::default(), Waiting::default());
        center.0.lock().unwrap().delivered = vec![
            earlier.id(2),
            mine.id(1),
            "missed".into(),
            "report-c1".into(),
        ];
        Notices::new(true, Box::new(center.clone())).clear_stale(&mine);
        let seen = center.0.lock().unwrap();
        assert_eq!(seen.removed, [earlier.id(2)]);
        assert_eq!((seen.checks, seen.asks), (0, 0));
    }

    #[test]
    fn a_text_question_is_answered_in_the_window_with_no_bundle() {
        let r = rig_with(FakeCenter::new(Permission::Allowed), false, true);
        *r.on_show.lock().unwrap() = Some(Box::new(|q| {
            let pending = q.pending().unwrap();
            assert!(q.answer(pending.token, "blue"));
        }));
        let reply = r
            .actions
            .run(&cmd("askUser", json!({ "question": "Colour?" })));
        assert_eq!(reply.response, "blue");
        assert_eq!(r.shown.load(Ordering::SeqCst), 1);
        assert!(r.center.posted().is_empty());
    }

    #[test]
    fn a_button_question_nobody_answers_ends_and_waits_for_a_busy_window() {
        let r = rig();
        let desktop = MacDesktop::new(
            r.questions.clone(),
            Box::new(|| {}),
            Box::new(r.runner.clone()),
            Notices::new(false, Box::new(r.center.clone())),
            Box::new(|| false),
        );
        let options = [ALLOW_ONCE.to_owned()];
        let short = Duration::from_millis(50);
        assert_eq!(desktop.ask("t", "q", &options, short), Ok(None));
        assert!(r.questions.pending().is_none());
        // Another question holds the window for the whole time.
        let held = r
            .questions
            .try_open("other", "q", Vec::new(), Box::new(|_| false))
            .unwrap();
        assert_eq!(desktop.ask("t", "q", &options, short), Ok(None));
        assert_eq!(r.questions.pending().unwrap().title, "other");
        drop(held);
    }

    /// The approval bar: a path outside opens nothing until the person picks a
    /// button in the window.
    #[test]
    fn an_outside_file_runs_only_after_the_button() {
        let r = rig();
        let outside = r.base.join("Secret");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("n.md"), "x").unwrap();
        let actions = Actions::new(
            r.policy.clone(),
            Arc::new(MacDesktop::new(
                r.questions.clone(),
                {
                    let (q, runner) = (r.questions.clone(), r.runner.clone());
                    Box::new(move || {
                        assert!(runner.calls().is_empty());
                        assert!(q.choose(q.pending().unwrap().token, 0));
                    })
                },
                Box::new(r.runner.clone()),
                Notices::new(false, Box::new(r.center.clone())),
                Box::new(|| false),
            )),
        )
        .with_approvals(Approvals::new(
            r.base.join("home"),
            PathBuf::from("/Users/nobody-626"),
            None,
        ));
        let reply = actions.run(&cmd(
            "openFile",
            json!({ "path": text(&outside.join("n.md")) }),
        ));
        assert_eq!(reply.response, "Opened.");
        assert_ne!(reply.response, NO_RESPONSE);
        assert_eq!(r.runner.calls(), [call(&[], &outside.join("n.md"))]);
    }

    #[test]
    fn a_report_and_a_miss_are_announced_with_their_own_ids() {
        let r = rig();
        r.actions.run(&cmd(
            "showReport",
            json!({ "title": "Week", "markdown": "m" }),
        ));
        let posted = r.center.posted();
        assert_eq!(posted[0].id, "report-c1");
        assert_eq!(posted[0].about, About::Report("c1".into()));
        assert_eq!(posted[0].title, "New report: Week");
        let center = FakeCenter::new(Permission::Allowed);
        let desktop = MacDesktop::new(
            r.questions.clone(),
            Box::new(|| {}),
            Box::new(r.runner.clone()),
            Notices::new(true, Box::new(center.clone())),
            Box::new(|| false),
        );
        desktop.announce_missed("a", "b").unwrap();
        assert_eq!(center.posted()[0].id, "missed");
        assert_eq!(center.posted()[0].about, About::Missed);
    }

    #[test]
    fn an_idle_time_that_is_no_time_is_not_idle() {
        for bad in [f64::NAN, f64::INFINITY, -1.0, 1e12, f64::MAX] {
            assert_eq!(idle_from_seconds(bad), None, "{bad}");
        }
        assert_eq!(idle_from_seconds(0.0), Some(Duration::ZERO));
        assert_eq!(
            idle_from_seconds(600.5),
            Some(Duration::from_millis(600_500))
        );
    }
}
