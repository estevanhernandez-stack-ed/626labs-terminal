//! The smoke run of a debug build on macOS: proof that the Agent starts, with
//! no one to click. It exists with `debug_assertions` only.
//!
//! When `LABS_AGENT_SMOKE_OUT` names a full path in a real folder, the Agent
//! first reads its lane. Any lane but local writes `{"ok": false, "reason":
//! "lane"}` and exits before anything is built: no tray, no pipe, no store. In
//! a local lane it starts as a login start does, waits until the menu bar item
//! exists and the pipe is bound, writes one JSON result to a file that was not
//! there and exits. The variable gives the output path and nothing else.
//! `scripts/smoke-agent-mac.sh` is the one caller.
//!
//! With `LABS_AGENT_SMOKE_SECOND` exactly `1` it also writes `<out>.waiting`
//! and waits for a second start to hand over (the single instance).

use std::ffi::OsStr;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::menu::{Menu, MenuItemKind};
use tauri::{AppHandle, Manager, Wry};

use crate::lane::{self, Lane};
use crate::mac_desktop::Permission;
use crate::sessions::Sessions;
use crate::{enrollment, files, mac_desktop, paths, sessions_unix, startup, updater};

const OUT_VAR: &str = "LABS_AGENT_SMOKE_OUT";
const SECOND_VAR: &str = "LABS_AGENT_SMOKE_SECOND";
const MAX_PATH_CHARS: usize = 1024;
/// A run that is not done after this long is taken for dead.
const WAIT: Duration = Duration::from_secs(25);
/// Time for the web view to load, and for the caller to see which app is in
/// front.
const SETTLE: Duration = Duration::from_secs(2);
/// The most one step waits.
const STEP: Duration = Duration::from_secs(10);

struct Run {
    out: PathBuf,
    home: PathBuf,
    lane: Lane,
    second: bool,
}

static RUN: OnceLock<Run> = OnceLock::new();
static MENU: Mutex<Vec<String>> = Mutex::new(Vec::new());
static SECOND_SEEN: AtomicBool = AtomicBool::new(false);
static EXIT: OnceLock<i32> = OnceLock::new();

#[derive(Serialize)]
struct Stopped {
    ok: bool,
    reason: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Socket {
    /// From the home folder, so the result names no one.
    path: String,
    mode: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    version: u32,
    ok: bool,
    lane: &'static str,
    activation_policy: &'static str,
    menu: Vec<String>,
    icon_template: bool,
    socket: Option<Socket>,
    home_mode: String,
    launch_agent_written: bool,
    hosts: Vec<String>,
    /// Whether this program updates itself, in fixed words. A release build in
    /// an installed bundle asks the release feed, whatever the lane.
    updater: &'static str,
    /// Whether it runs as an app bundle, and which.
    bundled: bool,
    bundle_identifier: Option<String>,
    /// Where the layout puts the Terminal: from the outer bundle, or the file
    /// name beside this program.
    terminal: String,
    terminal_there: bool,
    second_launch: bool,
    /// Seconds since the last input, as the approval wait reads it.
    idle_seconds: Option<u64>,
    /// Whether the search for `claude` found one. No path, and nothing runs.
    claude_found: bool,
    /// Sessions running.
    sessions: Option<usize>,
    notifications: Notifications,
    errors: Vec<&'static str>,
}

/// What this run asked of the notification center. It asks nothing of the
/// person and posts nothing.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Notifications {
    delegate: bool,
    /// Categories registered after start-up.
    categories: usize,
    asked: bool,
    posted: u64,
    /// What the person allowed, read and not asked. In a bundle only.
    #[serde(skip_serializing_if = "Option::is_none")]
    permission: Option<&'static str>,
}

fn notifications(errors: &mut Vec<&'static str>) -> Notifications {
    let (asked, posted) = mac_desktop::asked_and_posted();
    let state = mac_desktop::center_state();
    if asked {
        errors.push("the person was asked about notifications");
    }
    if posted > 0 {
        errors.push("a notification was posted");
    }
    let mut out = Notifications {
        delegate: false,
        categories: 0,
        asked,
        posted,
        permission: None,
    };
    if let Some((delegate, categories, permission)) = state {
        if !delegate {
            errors.push("no notification delegate");
        }
        if categories.is_none() {
            errors.push("the categories could not be read");
        }
        out.delegate = delegate;
        out.categories = categories.unwrap_or_default();
        out.permission = Some(match permission {
            Some(Permission::NotAsked) => "not determined",
            Some(Permission::Allowed) => "allowed",
            Some(Permission::Denied) => "denied",
            None => "no answer",
        });
    }
    out
}

/// Only a local lane goes on. Undecided and unknown are refused too.
fn gate(lane: Option<Lane>) -> Result<Lane, &'static str> {
    match lane {
        Some(Lane::Local) => Ok(Lane::Local),
        _ => Err("lane"),
    }
}

/// The output path: the text first, then the disk, where its folder must be a
/// folder and not a link to one, and nothing may have its name: no file is
/// ever replaced.
fn check(raw: &str) -> Option<PathBuf> {
    let text_ok = !raw.is_empty()
        && raw.chars().count() <= MAX_PATH_CHARS
        && !raw.chars().any(char::is_control)
        && !raw.starts_with("//")
        && !raw.split('/').any(|part| part == "..");
    let path = PathBuf::from(raw);
    if !text_ok || !path.is_absolute() || path.file_name().is_none() {
        return None;
    }
    let folder = std::fs::symlink_metadata(path.parent()?).ok()?;
    let free =
        std::fs::symlink_metadata(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    (folder.is_dir() && free).then_some(path)
}

/// `check` saw that nothing had the name, and no link is written through.
fn write<T: Serialize>(out: &Path, what: &T) {
    let written = serde_json::to_vec_pretty(what)
        .map_err(std::io::Error::from)
        .and_then(|mut text| {
            text.push(b'\n');
            files::write(out, text)
        });
    if written.is_err() {
        eprintln!("smoke: the result was not written");
    }
}

/// Ends the process with the result of a run that could not go on.
fn stop(out: &Path, reason: &'static str) -> ! {
    write(out, &Stopped { ok: false, reason });
    std::process::exit(1);
}

/// Reads the variable. False when no smoke run is asked for. A path that is
/// not used, or a lane that is not local, ends the process here: a run that
/// was asked for never becomes a normal start.
pub fn begin() -> bool {
    let Some(value) = std::env::var_os(OUT_VAR) else {
        return false;
    };
    let Some(out) = value.to_str().and_then(check) else {
        eprintln!("smoke: the output path was refused");
        std::process::exit(2);
    };
    let home = paths::agent_home_dir_from_env();
    let lane = match gate(home.as_deref().map(lane::at_start)) {
        Ok(lane) => lane,
        Err(reason) => stop(&out, reason),
    };
    let Some(home) = home else {
        stop(&out, "home");
    };
    let second = std::env::var_os(SECOND_VAR).as_deref() == Some(OsStr::new("1"));
    let late = out.clone();
    std::thread::spawn(move || {
        std::thread::sleep(WAIT);
        stop(&late, "timeout");
    });
    RUN.set(Run {
        out,
        home,
        lane,
        second,
    })
    .is_ok()
}

/// The ids of the menu the menu bar item was given, in order. A separator has
/// an id of no meaning, so it is named for what it is.
pub fn built_menu(menu: &Menu<Wry>) -> tauri::Result<()> {
    let ids = menu
        .items()?
        .iter()
        .map(|item| match item {
            MenuItemKind::Predefined(_) => "separator".to_owned(),
            other => other.id().0.clone(),
        })
        .collect();
    *MENU.lock().unwrap_or_else(|e| e.into_inner()) = ids;
    Ok(())
}

/// A second start handed over. True in a smoke run, which shows no window.
pub fn second_launch() -> bool {
    if RUN.get().is_none() {
        return false;
    }
    SECOND_SEEN.store(true, Ordering::SeqCst);
    true
}

pub fn exit_code() -> Option<i32> {
    EXIT.get().copied()
}

fn until(done: impl Fn() -> bool) -> bool {
    let end = Instant::now() + STEP;
    while Instant::now() < end {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    done()
}

fn mode(path: &Path) -> Option<u32> {
    std::fs::symlink_metadata(path)
        .ok()
        .map(|m| m.permissions().mode() & 0o7777)
}

fn words(mode: Option<u32>) -> String {
    mode.map(|m| format!("{m:04o}")).unwrap_or_default()
}

/// The Terminal's path as the layout gives it, and whether the file is there.
/// The path is cut at the bundle, or at this program's folder, so the result
/// names no one.
fn terminal() -> Option<(String, bool)> {
    let own = std::fs::canonicalize(std::env::current_exe().ok()?).ok()?;
    let found = pipe::transport::sibling_exe("terminal.exe").ok()?;
    let from = pipe::transport::outer_bundle(&own).unwrap_or(own.parent()?.to_owned());
    let path = found.strip_prefix(from).ok()?.display().to_string();
    Some((path, found.is_file()))
}

/// The hosts the lane lets this Agent contact.
fn hosts(lane: Lane) -> Vec<String> {
    if !lane.may_call_lab() {
        return Vec::new();
    }
    let rest = enrollment::LAB_BASE_URL.split("//").nth(1).unwrap_or("");
    vec![rest.split('/').next().unwrap_or("").to_owned()]
}

fn report(app: &AppHandle, run: &Run) -> Report {
    let mut errors = Vec::new();
    if app.tray_by_id("main").is_none() {
        errors.push("no menu bar item");
    }
    let menu = MENU.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if menu.is_empty() {
        errors.push("no menu");
    }
    let socket_file = pipe_socket(&run.home);
    let bound = std::fs::symlink_metadata(&socket_file).is_ok_and(|m| m.file_type().is_socket());
    if !bound {
        errors.push("the pipe is not bound");
    }
    let profile = run.home.parent().and_then(Path::parent);
    let socket = bound.then(|| Socket {
        path: profile
            .and_then(|p| socket_file.strip_prefix(p).ok())
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        mode: words(mode(&socket_file)),
    });
    let home_mode = mode(&run.home);
    if home_mode != Some(0o700) {
        errors.push("the Agent home is not 0700");
    }
    let launch_agent_written = profile.is_some_and(|p| {
        let file = startup::launch_agent::folder_in(p).join(startup::launch_agent::FILE_NAME);
        std::fs::symlink_metadata(file).is_ok()
    });
    if launch_agent_written {
        errors.push("a debug build wrote a LaunchAgent");
    }
    let hosts = hosts(run.lane);
    if !hosts.is_empty() {
        errors.push("a host could be contacted");
    }
    let second_launch = SECOND_SEEN.load(Ordering::SeqCst);
    if run.second && !second_launch {
        errors.push("the second launch did not hand over");
    }
    let idle_seconds = mac_desktop::system_idle().map(|d| d.as_secs_f64().round() as u64);
    if idle_seconds.is_none() {
        errors.push("the idle time is not a number");
    }
    let sessions = app
        .try_state::<std::sync::Arc<Sessions>>()
        .map(|s| s.running());
    if sessions != Some(0) {
        errors.push("there is no session manager with no session");
    }
    let claude_found =
        sessions_unix::find_claude_on_disk(profile, std::env::var_os("PATH").as_deref(), None)
            .is_some();
    let bundle_identifier = mac_desktop::running_identifier();
    let (terminal, terminal_there) = terminal().unwrap_or_default();
    if terminal.is_empty() {
        errors.push("the layout names no Terminal");
    }
    let notifications = notifications(&mut errors);
    let updater = updater::state_here();
    if updater != updater::State::DevBuild {
        errors.push("a smoke run could update");
    }
    Report {
        version: 1,
        ok: errors.is_empty(),
        lane: "local",
        // What set-up asked for; the script asks the system what it got.
        activation_policy: "accessory",
        menu,
        // `tray.rs` sets the icon and the flag in one place on macOS.
        icon_template: true,
        socket,
        home_mode: words(home_mode),
        launch_agent_written,
        hosts,
        updater: updater.word(),
        bundled: bundle_identifier.is_some(),
        bundle_identifier,
        terminal,
        terminal_there,
        second_launch,
        idle_seconds,
        claude_found,
        sessions,
        notifications,
        errors,
    }
}

fn pipe_socket(home: &Path) -> PathBuf {
    home.join("pipe.sock")
}

/// Called at the end of set-up. Waits, writes the result and exits.
pub fn watch(app: AppHandle) {
    let Some(run) = RUN.get() else {
        return;
    };
    std::thread::spawn(move || {
        until(|| app.tray_by_id("main").is_some() && pipe_socket(&run.home).exists());
        std::thread::sleep(SETTLE);
        if run.second {
            let mut waiting = run.out.clone().into_os_string();
            waiting.push(".waiting");
            let _ = files::write(Path::new(&waiting), "");
            until(|| SECOND_SEEN.load(Ordering::SeqCst));
        }
        let report = report(&app, run);
        let code = i32::from(!report.ok);
        write(&run.out, &report);
        let _ = EXIT.set(code);
        app.exit(code);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_local_lane_goes_on() {
        assert_eq!(gate(Some(Lane::Local)), Ok(Lane::Local));
        for lane in [Some(Lane::Lab), Some(Lane::Undecided), None] {
            assert_eq!(gate(lane), Err("lane"), "{lane:?}");
        }
    }

    /// An empty home has no lane yet, so the run is refused there.
    #[test]
    fn a_home_with_no_lane_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(".626labs").join("agent");
        assert_eq!(gate(Some(lane::at_start(&home))), Err("lane"));
        assert!(!home.exists());
    }

    #[test]
    fn a_local_lane_names_no_host() {
        assert!(hosts(Lane::Local).is_empty());
        assert!(hosts(Lane::Undecided).is_empty());
        // The update check is the other thing that reaches a network, and the
        // smoke run's build never makes it.
        assert_eq!(updater::state_here().word(), "off: dev build");
    }

    #[test]
    fn the_output_path_is_a_full_path_in_a_real_folder() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out.json");
        assert_eq!(check(out.to_str().unwrap()), Some(out.clone()));
        std::fs::write(&out, "keep").unwrap();
        assert_eq!(check(out.to_str().unwrap()), None);
        let up = format!("{}/../out.json", dir.path().display());
        let missing = format!("{}/none/out.json", dir.path().display());
        for bad in ["", "out.json", "//host/out.json", "/a\n", &up, &missing] {
            assert_eq!(check(bad), None, "{bad:?}");
        }
        std::os::unix::fs::symlink(dir.path(), dir.path().join("link")).unwrap();
        assert_eq!(
            check(dir.path().join("link/out.json").to_str().unwrap()),
            None
        );
    }
}
