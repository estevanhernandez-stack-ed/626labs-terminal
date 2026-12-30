//! Updates from the signed GitHub release, through Velopack.
//!
//! The Agent checks 2 minutes after start, then every 6 hours. It only
//! downloads: Velopack checks the package's SHA-256 against the release
//! feed, and VelopackApp (main.rs) installs a downloaded update at the next
//! start. The tray item "Restart to install" applies it at once.
//!
//! While the Terminal is on a live stream (`on_air.rs`) no update installs by
//! itself: none at start, and the tray item reads "Update waits: on air". A
//! click on it asks first, in the Status view, as the lane switch does
//! (`wall.rs`); a yes installs.
//!
//! A dev build is not installed, so no update manager is made and nothing
//! here runs. On Windows `UpdateManager::new` fails there. On macOS
//! [`state`] is asked first: only a release build in an installed bundle
//! makes a manager, with the channel `osx`. The bundle is the Terminal's,
//! with this Agent in its helper app: Velopack takes the first `.app/` of the
//! program's path, which is that outer bundle.
//!
//! The policy ([`watch`], [`check_once`]) sees the manager through
//! [`Manager`], so the tests use a fake one and none reaches the network.

#[cfg(any(windows, target_os = "macos"))]
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(any(windows, target_os = "macos"))]
use std::sync::Mutex;
#[cfg(any(windows, target_os = "macos"))]
use std::time::Duration;

use tauri::menu::MenuItem;
use tauri::Manager as _;
use tauri::{AppHandle, Wry};
#[cfg(any(windows, target_os = "macos"))]
use velopack::sources::GithubSource;
#[cfg(any(windows, target_os = "macos"))]
use velopack::{UpdateCheck, UpdateInfo, UpdateManager, VelopackAsset};

#[cfg(any(windows, target_os = "macos"))]
use crate::activity_log::{ActivityLog, Event};
use crate::on_air;
#[cfg(any(windows, target_os = "macos"))]
use crate::startup::AUTOSTART_ARG;
use crate::tray::{self, View};

/// The public repo whose releases carry the signed packages.
pub const REPO_URL: &str = "https://github.com/estevanhernandez-stack-ed/626labs-terminal";
/// The tray item id.
pub const UPDATE_ID: &str = "update";
/// The tray item text while nothing is waiting.
pub const UP_TO_DATE: &str = "Up to date";
/// The tray item text of a copy that cannot update itself: a dev build, or a
/// bundle with no update helper. "Up to date" would be a guess there.
pub const NO_UPDATES: &str = "Updates: off for this copy";
/// The tray item text of a downloaded update while the Terminal is on air.
pub const WAITS_ON_AIR: &str = "Update waits: on air";
/// What a click on that item asks.
pub const ON_AIR_QUESTION: &str =
    "Terminal 626 is on air. Install now? The install closes its window.";
/// The release feed's channel on macOS.
#[cfg(target_os = "macos")]
pub const CHANNEL: &str = "osx";
#[cfg(any(windows, target_os = "macos"))]
const FIRST_CHECK: Duration = Duration::from_secs(120);
#[cfg(any(windows, target_os = "macos"))]
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// The tray item, managed so the update thread can change it.
pub struct UpdateItem(pub MenuItem<Wry>);

/// The downloaded update, waiting for a restart.
#[cfg(any(windows, target_os = "macos"))]
#[derive(Default)]
pub struct Pending(pub Mutex<Option<VelopackAsset>>);

/// Elsewhere no update is ever waiting.
#[cfg(not(any(windows, target_os = "macos")))]
#[derive(Default)]
pub struct Pending {}

/// Whether this program updates itself, on macOS.
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    On,
    DevBuild,
    NotInstalled,
}

#[cfg(target_os = "macos")]
impl State {
    /// The words of the smoke run's result.
    pub fn word(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::DevBuild => "off: dev build",
            Self::NotInstalled => "off: not installed",
        }
    }
}

/// A debug build never updates. A release build does only from an installed
/// bundle (`pipe::transport::installed_bundle`).
#[cfg(target_os = "macos")]
pub fn state(release: bool, installed: bool) -> State {
    match (release, installed) {
        (false, _) => State::DevBuild,
        (true, false) => State::NotInstalled,
        (true, true) => State::On,
    }
}

/// [`state`] of the running program.
#[cfg(target_os = "macos")]
pub fn state_here() -> State {
    let installed = pipe::transport::running_installed().is_some();
    state(!cfg!(debug_assertions), installed)
}

/// Whether a start with these arguments may install a waiting update. A
/// session's watcher, its Stop hook and the uninstall step must not: an
/// update stops every program of the install. On Windows that is the Agent,
/// every Terminal window and, with the Agent, every session; and Velopack
/// then starts the program again with the helper's arguments, so no Agent
/// comes back. Nor does the restart of a lane switch (`wall.rs`): the person
/// asked for a lane, not for an update. Nor does any start while the
/// Terminal under `profile` is on air (`on_air.rs`): the install would close
/// the window on the stream.
#[cfg(any(windows, target_os = "macos"))]
pub fn may_apply_at_start(args: &[String], profile: Option<&Path>) -> bool {
    !args
        .first()
        .is_some_and(|first| HELPER_STARTS.contains(&first.as_str()))
        && !profile.is_some_and(on_air::on_air)
}

/// The first argument of each start that is not a person's start of the app.
#[cfg(any(windows, target_os = "macos"))]
const HELPER_STARTS: &[&str] = &[
    #[cfg(unix)]
    crate::sessions_unix::SUPERVISE_FLAG,
    crate::session_inbox::FLAG,
    #[cfg(target_os = "macos")]
    crate::startup::CLEANUP_ARG,
    crate::wall::AFTER_RESTART_ARG,
];

/// The arguments for the restart after an update at start. Velopack opens the
/// bundle, so the Terminal gets them: `--autostart` tells it to start the
/// Agent and show no window (`apps/terminal/src/agent_start.rs`).
#[cfg(target_os = "macos")]
pub fn restart_args(mut args: Vec<String>) -> Vec<String> {
    if !args.iter().any(|a| a == AUTOSTART_ARG) {
        args.push(AUTOSTART_ARG.to_owned());
    }
    args
}

/// A version from the feed, cut to digits and dots, so it is safe in the
/// tray and the log.
pub fn clean_version(raw: &str) -> String {
    raw.chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .take(20)
        .collect()
}

/// The tray item text at the start: whether this copy checks at all.
pub fn idle_text(updates: bool) -> &'static str {
    if updates {
        UP_TO_DATE
    } else {
        NO_UPDATES
    }
}

/// [`idle_text`] of the running program. Making a manager reads the bundle
/// and asks no one.
#[cfg(any(windows, target_os = "macos"))]
pub fn idle_label() -> &'static str {
    idle_text(manager().is_some())
}

/// Elsewhere there is no updater.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn idle_label() -> &'static str {
    idle_text(false)
}

/// The tray text for a waiting update.
pub fn restart_label(version: &str) -> String {
    format!("Restart to install {version}")
}

/// The tray item text: the downloaded update's version, when one waits.
pub fn item_label(updates: bool, ready: Option<&str>, on_air: bool) -> String {
    match ready {
        None => idle_text(updates).to_owned(),
        Some(_) if on_air => WAITS_ON_AIR.to_owned(),
        Some(version) => restart_label(version),
    }
}

/// Whether the question of an install on air is up. Managed by the app.
#[derive(Default)]
pub struct Gate(AtomicBool);

impl Gate {
    /// A click on the tray item. True installs now; on air it asks first.
    fn on_click(&self, on_air: bool) -> bool {
        self.0.store(on_air, Ordering::SeqCst);
        !on_air
    }

    /// The question, while it is up. A stream that ended takes it down.
    fn question(&self, on_air: impl FnOnce() -> bool) -> Option<&'static str> {
        if !self.0.load(Ordering::SeqCst) {
            return None;
        }
        if !on_air() {
            self.0.store(false, Ordering::SeqCst);
            return None;
        }
        Some(ON_AIR_QUESTION)
    }

    /// An answer. True installs: a yes to a question that was up.
    fn on_answer(&self, yes: bool) -> bool {
        self.0.swap(false, Ordering::SeqCst) && yes
    }
}

/// The question the Status view shows.
pub fn question(app: &AppHandle) -> Option<&'static str> {
    app.try_state::<Gate>()?.question(on_air::on_air_here)
}

/// A person's answer to it, from the Status view (`lib.rs`).
pub fn answer(app: &AppHandle, yes: bool) {
    if app.try_state::<Gate>().is_some_and(|g| g.on_answer(yes)) {
        install(app);
    }
}

/// What the policy needs of an update manager.
#[cfg(any(windows, target_os = "macos"))]
trait Manager {
    type Asset;
    type Found;
    /// A downloaded update that is not installed yet.
    fn pending(&self) -> Option<Self::Asset>;
    /// Asks the feed. None when it failed or holds nothing newer.
    fn find(&self) -> Option<Self::Found>;
    fn download(&self, found: Self::Found) -> Option<Self::Asset>;
    /// Starts the installer, which waits for this process to exit.
    fn install_after_exit(&self, asset: &Self::Asset) -> bool;
}

#[cfg(any(windows, target_os = "macos"))]
impl Manager for UpdateManager {
    type Asset = VelopackAsset;
    type Found = Box<UpdateInfo>;

    fn pending(&self) -> Option<VelopackAsset> {
        self.get_update_pending_restart()
    }

    fn find(&self) -> Option<Box<UpdateInfo>> {
        match self.check_for_updates() {
            Ok(UpdateCheck::UpdateAvailable(info)) => Some(info),
            _ => None,
        }
    }

    fn download(&self, found: Box<UpdateInfo>) -> Option<VelopackAsset> {
        self.download_updates(&found, None)
            .ok()
            .map(|_| found.TargetFullRelease.clone())
    }

    fn install_after_exit(&self, asset: &VelopackAsset) -> bool {
        // Velopack waits for this process to exit, swaps the files with no
        // window, and starts the new version in the tray.
        self.wait_exit_then_apply_updates(asset, true, true, [AUTOSTART_ARG])
            .is_ok()
    }
}

/// The one place that makes the manager the policy uses.
#[cfg(windows)]
fn manager() -> Option<UpdateManager> {
    let source = GithubSource::new(REPO_URL, None, false);
    UpdateManager::new(source, None, None).ok()
}

/// The same on macOS, and none unless [`state_here`] is on. A bundle with no
/// update helper (`scripts/build-mac.sh` alone) gives none either.
#[cfg(target_os = "macos")]
fn manager() -> Option<UpdateManager> {
    if state_here() != State::On {
        return None;
    }
    let source = GithubSource::new(REPO_URL, None, false);
    let options = velopack::UpdateOptions {
        ExplicitChannel: Some(CHANNEL.to_owned()),
        ..Default::default()
    };
    UpdateManager::new(source, Some(options), None).ok()
}

/// One check: a waiting update, or a new one once it is downloaded. One
/// update waits at a time; a later check finds the newer one after the
/// restart.
#[cfg(any(windows, target_os = "macos"))]
fn check_once<M: Manager>(manager: &M) -> Option<M::Asset> {
    if let Some(asset) = manager.pending() {
        return Some(asset);
    }
    let found = manager.find()?;
    manager.download(found)
}

/// Checks for as long as `wait` says to go on.
#[cfg(any(windows, target_os = "macos"))]
fn watch<M: Manager>(
    manager: &M,
    mut wait: impl FnMut(Duration) -> bool,
    mut ready: impl FnMut(M::Asset),
) {
    let mut next = FIRST_CHECK;
    while wait(next) {
        if let Some(asset) = check_once(manager) {
            ready(asset);
        }
        next = EVERY;
    }
}

/// Starts the update thread. Returns at once; does nothing on a dev build.
#[cfg(any(windows, target_os = "macos"))]
pub fn spawn(app: &AppHandle) {
    let Some(manager) = manager() else {
        return;
    };
    let app = app.clone();
    std::thread::spawn(move || {
        let wait = |time| {
            std::thread::sleep(time);
            true
        };
        watch(&manager, wait, |asset| ready(&app, asset));
    });
}

#[cfg(any(windows, target_os = "macos"))]
fn ready(app: &AppHandle, asset: VelopackAsset) {
    let version = clean_version(&asset.Version);
    if let Some(log) = app.try_state::<std::sync::Arc<ActivityLog>>() {
        log.record(&Event::UpdateReady(version.clone()));
    }
    if let Some(pending) = app.try_state::<Pending>() {
        *pending.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(asset);
    }
    relabel(app);
    if let Some(item) = app.try_state::<UpdateItem>() {
        let _ = item.0.set_enabled(true);
    }
}

/// The downloaded update, if one waits.
#[cfg(any(windows, target_os = "macos"))]
fn waiting(app: &AppHandle) -> Option<VelopackAsset> {
    app.try_state::<Pending>()
        .and_then(|p| p.0.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

/// Sets the text of a waiting update's item: a stream may have started or
/// ended. With no update waiting it reads nothing and changes nothing.
#[cfg(any(windows, target_os = "macos"))]
pub fn relabel(app: &AppHandle) {
    let Some(asset) = waiting(app) else {
        return;
    };
    if let Some(item) = app.try_state::<UpdateItem>() {
        let version = clean_version(&asset.Version);
        let text = item_label(true, Some(&version), on_air::on_air_here());
        let _ = item.0.set_text(text);
    }
}

/// Does nothing elsewhere.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn spawn(_app: &AppHandle) {}

/// Does nothing elsewhere.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn relabel(_app: &AppHandle) {}

/// Does nothing elsewhere.
#[cfg(not(any(windows, target_os = "macos")))]
fn install(_app: &AppHandle) {}

/// The tray click: installs, or on air shows the question first.
pub fn restart_to_install(app: &AppHandle) {
    let Some(gate) = app.try_state::<Gate>() else {
        return;
    };
    if gate.on_click(on_air::on_air_here()) {
        install(app);
    } else {
        tray::show_view(app, View::Status);
    }
}

/// Applies the waiting update and restarts into the tray.
#[cfg(any(windows, target_os = "macos"))]
fn install(app: &AppHandle) {
    let Some(asset) = waiting(app) else {
        return;
    };
    if let Some(manager) = manager() {
        if let Some(log) = app.try_state::<std::sync::Arc<ActivityLog>>() {
            log.record(&Event::Stopped);
        }
        if manager.install_after_exit(&asset) {
            app.exit(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_that_cannot_update_does_not_say_up_to_date() {
        assert_eq!(idle_text(true), "Up to date");
        assert_eq!(idle_text(false), "Updates: off for this copy");
    }

    #[test]
    fn a_feed_version_is_cut_to_digits_and_dots() {
        assert_eq!(clean_version("0.1.2"), "0.1.2");
        assert_eq!(clean_version("0.1.2-beta<b>"), "0.1.2");
        assert_eq!(clean_version("1.2.3\nstarted"), "1.2.3");
        assert_eq!(clean_version("x1.0"), "");
        assert_eq!(clean_version(&"9".repeat(50)).len(), 20);
    }

    #[test]
    fn the_tray_text_names_the_version() {
        assert_eq!(restart_label("0.1.2"), "Restart to install 0.1.2");
    }

    #[test]
    fn the_tray_item_says_nothing_ready_ready_or_waiting_on_air() {
        // No update ready, on air or not.
        for on_air in [false, true] {
            assert_eq!(item_label(true, None, on_air), "Up to date");
            assert_eq!(item_label(false, None, on_air), NO_UPDATES);
        }
        assert_eq!(
            item_label(true, Some("0.1.2"), false),
            "Restart to install 0.1.2"
        );
        assert_eq!(
            item_label(true, Some("0.1.2"), true),
            "Update waits: on air"
        );
    }

    #[test]
    fn a_click_on_air_asks_first_and_a_yes_installs() {
        let gate = Gate::default();
        // Off air the click installs, and there is no question.
        assert!(gate.on_click(false));
        assert_eq!(gate.question(|| false), None);
        assert!(!gate.on_answer(true), "a yes that nothing asked for");
        // On air it asks, and installs nothing until the answer.
        assert!(!gate.on_click(true));
        assert_eq!(
            gate.question(|| true),
            Some("Terminal 626 is on air. Install now? The install closes its window.")
        );
        assert!(gate.on_answer(true));
        assert!(!gate.on_answer(true), "one question, one install");
        // A no takes the question down.
        assert!(!gate.on_click(true));
        assert!(!gate.on_answer(false));
        assert_eq!(gate.question(|| true), None);
        assert!(!gate.on_answer(true));
        // So does the end of the stream.
        assert!(!gate.on_click(true));
        assert_eq!(gate.question(|| false), None);
        assert!(!gate.on_answer(true));
        // With no question up the file is not read.
        assert_eq!(gate.question(|| unreachable!()), None);
    }

    /// The install has two ways in, both through the gate, and the page takes
    /// a person's click only.
    #[test]
    fn nothing_installs_from_the_menu_or_the_page_past_the_gate() {
        let src = include_str!("updater.rs").replace("\r\n", "\n");
        let code = &src[..src.find("\nmod tests {").unwrap()];
        let flat: String = code.split_whitespace().collect();
        assert!(flat.contains(
            "ifgate.on_click(on_air::on_air_here()){install(app);}else{tray::show_view(app,View::Status);}"
        ));
        assert!(flat.contains("is_some_and(|g|g.on_answer(yes)){install(app);}"));
        // The two calls and the two definitions.
        assert_eq!(flat.matches("install(app)").count(), 2);
        assert_eq!(flat.matches("fninstall(").count(), 2);
        assert_eq!(flat.matches(".install_after_exit(").count(), 1);

        let lib = include_str!("lib.rs").replace("\r\n", "\n");
        let lib: String = lib[..lib.find("\nmod tests {").unwrap()]
            .split_whitespace()
            .collect();
        assert_eq!(lib.matches("updater::answer(&app,yes);").count(), 1);
        assert!(lib.contains(
            "ifwindow.label()!=\"main\"{returnErr(\"OnlytheStatusviewcaninstallanupdate."
        ));

        let page = include_str!("../ui/index.html").replace("\r\n", "\n");
        for part in [
            "<div id=\"update-ask\" class=\"card\" hidden>",
            "<p id=\"update-question\" role=\"status\"></p>",
            "<button id=\"update-no\" type=\"button\" class=\"quiet\">Not now</button>",
            "<button id=\"update-yes\" type=\"button\" class=\"quiet\">Install now</button>",
            "<script src=\"update.js\"></script>",
        ] {
            assert!(page.contains(part), "{part}");
        }
        let script = include_str!("../ui/update.js").replace("\r\n", "\n");
        for never in ["focus(", ".click(", "keydown", "keyup", "innerHTML"] {
            assert!(!script.contains(never), "{never}");
        }
        assert_eq!(script.matches("addEventListener(").count(), 2);
        assert!(script.contains("'click', answer(true)"));
        assert!(script.contains("'click', answer(false)"));
        assert_eq!(script.matches("invoke('answer_update'").count(), 1);
        assert!(script.contains(
            "  function answer(yes) {\n    return function (event) {\n      if (!event.isTrusted) return;\n      invoke('answer_update', { yes: yes })"
        ));
    }

    /// The start rule reads the Terminal's file under the profile it is given.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_start_on_air_installs_nothing_and_a_bad_file_never_blocks() {
        let profile = |contents: Option<&[u8]>| {
            let dir = tempfile::tempdir().unwrap();
            if let Some(contents) = contents {
                let folder = dir.path().join(".626labs").join("terminal");
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::write(folder.join("broadcast.json"), contents).unwrap();
            }
            dir
        };
        let may = |contents: Option<&[u8]>| {
            let dir = profile(contents);
            may_apply_at_start(&[], Some(dir.path()))
        };
        let mut big = br#"{"on": true}"#.to_vec();
        big.resize(64 * 1024 + 1, b' ');
        assert!(!may(Some(br#"{"on": true}"#)));
        assert!(may(Some(br#"{"on": false}"#)));
        assert!(may(None));
        assert!(may(Some(b"{ broken")));
        assert!(may(Some(&big)));
        // A helper's start installs nothing, off air too.
        let off = profile(None);
        let helper = ["--session-report".to_owned()];
        assert!(!may_apply_at_start(&helper, Some(off.path())));
        // With no profile folder there is no file to hold it.
        assert!(may_apply_at_start(&[], None));
    }

    #[cfg(any(windows, target_os = "macos"))]
    mod policy {
        use crate::updater::*;
        use std::cell::RefCell;

        /// A manager with no feed: it answers from what it was given.
        #[derive(Default)]
        struct Fake {
            waiting: Option<&'static str>,
            newer: Option<&'static str>,
            download_fails: bool,
            calls: RefCell<Vec<&'static str>>,
        }

        impl Manager for Fake {
            type Asset = &'static str;
            type Found = &'static str;
            fn pending(&self) -> Option<&'static str> {
                self.calls.borrow_mut().push("pending");
                self.waiting
            }
            fn find(&self) -> Option<&'static str> {
                self.calls.borrow_mut().push("find");
                self.newer
            }
            fn download(&self, found: &'static str) -> Option<&'static str> {
                self.calls.borrow_mut().push("download");
                (!self.download_fails).then_some(found)
            }
            fn install_after_exit(&self, _: &&'static str) -> bool {
                self.calls.borrow_mut().push("install");
                true
            }
        }

        #[test]
        fn a_waiting_update_is_given_with_no_look_at_the_feed() {
            let fake = Fake {
                waiting: Some("1.0.1"),
                newer: Some("1.0.2"),
                ..Default::default()
            };
            assert_eq!(check_once(&fake), Some("1.0.1"));
            assert_eq!(*fake.calls.borrow(), ["pending"]);
        }

        #[test]
        fn a_check_downloads_a_newer_one_and_never_installs() {
            let fake = Fake {
                newer: Some("1.0.2"),
                ..Default::default()
            };
            assert_eq!(check_once(&fake), Some("1.0.2"));
            assert_eq!(*fake.calls.borrow(), ["pending", "find", "download"]);
            let none = Fake::default();
            assert_eq!(check_once(&none), None);
            assert_eq!(*none.calls.borrow(), ["pending", "find"]);
            let broken = Fake {
                newer: Some("1.0.2"),
                download_fails: true,
                ..Default::default()
            };
            assert_eq!(check_once(&broken), None);
        }

        #[test]
        fn the_first_check_is_after_two_minutes_and_then_every_six_hours() {
            let fake = Fake {
                newer: Some("1.0.2"),
                ..Default::default()
            };
            let mut waits = Vec::new();
            let mut ready = Vec::new();
            watch(
                &fake,
                |time| {
                    waits.push(time.as_secs());
                    waits.len() < 4
                },
                |asset| ready.push(asset),
            );
            assert_eq!(waits, [120, 21_600, 21_600, 21_600]);
            assert_eq!(ready.len(), 3);
        }
    }

    /// The tests are a debug build: here no manager is ever made.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_dev_build_and_a_program_not_installed_make_no_manager() {
        assert_eq!(state(false, false), State::DevBuild);
        assert_eq!(state(false, true), State::DevBuild);
        assert_eq!(state(true, false), State::NotInstalled);
        assert_eq!(state(true, true), State::On);
        assert_eq!(state_here(), State::DevBuild);
        assert!(manager().is_none());
        assert_eq!(State::DevBuild.word(), "off: dev build");
    }

    /// A Stop hook that installed an update would end the Agent, every
    /// Terminal window and every session, in the middle of the work.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_helper_start_installs_nothing() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert!(!may_apply_at_start(&args(&["--session-report", "7"]), None));
        // The restart of a lane switch installs nothing.
        assert!(!may_apply_at_start(
            &args(&["--after-restart", "--autostart", "--show-status"]),
            None
        ));
        // A person's start, and the start at login, may.
        assert!(may_apply_at_start(&args(&[]), None));
        assert!(may_apply_at_start(&args(&["--autostart"]), None));
        assert!(may_apply_at_start(
            &args(&["--autostart", "--show-status"]),
            None
        ));
        // Only the first argument names a helper.
        assert!(may_apply_at_start(
            &args(&["--autostart", "--session-report"]),
            None
        ));
        // The flags are the ones that the helpers are started with.
        assert_eq!(crate::session_inbox::FLAG, "--session-report");
        assert_eq!(crate::wall::AFTER_RESTART_ARG, "--after-restart");
    }

    /// The entry point asks this question on each system, before Velopack
    /// looks for a waiting update.
    #[test]
    fn each_start_asks_before_velopack_may_install() {
        let main = include_str!("main.rs").replace("\r\n", "\n");
        let ask = ".set_auto_apply_on_startup(agent_lib::updater::may_apply_at_start(\
                   &args,profile.as_deref(),))";
        let builds: Vec<usize> = main
            .match_indices("VelopackApp::build()")
            .map(|(at, _)| at)
            .collect();
        assert_eq!(builds.len(), 2, "one for Windows, one for macOS");
        for at in builds {
            let chain = &main[at..at + main[at..].find(".run();").unwrap()];
            let chain: String = chain.split_whitespace().collect();
            assert!(chain.contains(ask), "{chain}");
        }
        assert_eq!(
            main.matches("let profile = agent_lib::paths::profile_dir_from_env();")
                .count(),
            2
        );
        assert!(main.find("VelopackApp::build()") < main.find("hook_main"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_helper_start_installs_nothing_and_a_restart_asks_for_no_window() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        for helper in ["--session-supervisor", "--uninstall-cleanup"] {
            assert!(!may_apply_at_start(&args(&[helper, "x"]), None), "{helper}");
        }
        assert_eq!(restart_args(args(&[])), args(&["--autostart"]));
        let same = args(&["--autostart"]);
        assert_eq!(restart_args(same.clone()), same);
    }

    /// The manager is made in `manager()` alone, and on macOS it asks first.
    #[test]
    fn one_place_makes_the_manager() {
        let src = include_str!("updater.rs").replace("\r\n", "\n");
        let code = &src[..src.find("\nmod tests {").unwrap()];
        assert_eq!(code.matches("UpdateManager::new(").count(), 2);
        let mac = "#[cfg(target_os = \"macos\")]\nfn manager() -> Option<UpdateManager> {\n    \
                   if state_here() != State::On {\n        return None;";
        assert!(code.contains(mac));
    }
}
