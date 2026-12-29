//! The smoke run of a debug build. No tool can drive a WKWebView from
//! outside, so the window proves itself: when `LABS_SMOKE_OUT` names a file
//! in a real folder, `ui/smoke.js` runs one fixed scenario after the first
//! tab is ready and sends its steps here. They are written once, as JSON,
//! to that file, and the program exits: 0 when every step passed, 1 when one
//! failed or the file could not be written, 2 when the window never sent a
//! result. The variable gives the output path and nothing else.
//!
//! There are two runs. The default one leaves the person at the Mac alone:
//! it never brings itself to the front, never touches the clipboard and
//! never posts a key, and the steps that need one of those are reported as
//! skipped. The full run does every step, and takes the keyboard focus and
//! the clipboard for a few seconds. It is on only when `LABS_SMOKE_FULL` is
//! exactly `1`. Run the default for every change, and the full one for a
//! change to keys, paste, copy or the menu.
//!
//! When `LABS_SMOKE_SECOND` is exactly `1`, the run also waits for the tab
//! that a second launch with `--dir` opens. Only the script can start that
//! launch, so the window says when it waits: an empty file beside the result,
//! its name with `.waiting` at the end. With no such variable the step is
//! skipped, and a run with the output path alone needs no script.
//!
//! This module is compiled with `debug_assertions` only. A release build has
//! no result command, no read of the variable and no write of a file; the
//! command `smoke_scenario` in `main.rs` is always there and answers null in
//! a release build.

use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;
use tauri::AppHandle;

const VARIABLE: &str = "LABS_SMOKE_OUT";
const FULL_VARIABLE: &str = "LABS_SMOKE_FULL";
const SECOND_VARIABLE: &str = "LABS_SMOKE_SECOND";
const WAITING_END: &str = ".waiting";
/// The name of the one scenario. `ui/smoke.js` runs nothing else.
const SCENARIO: &str = "v1";
/// The window has 45 s for the scenario. After this long it is taken for dead.
const WAIT: Duration = Duration::from_secs(60);

const MAX_PATH_CHARS: usize = 1024;
const MAX_STEPS: usize = 40;
const MAX_ERRORS: usize = 20;
const MAX_NAME_CHARS: usize = 40;
const MAX_DETAIL_CHARS: usize = 1000;
const MAX_ERROR_CHARS: usize = 300;

/// Why an output path is not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    TooLong,
    ControlCharacters,
    NetworkPath,
    ParentReference,
    NotAbsolute,
    NoFolder,
}

/// One step of the scenario, as the window saw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    name: String,
    ok: bool,
    /// Not run, and why is in `detail`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    skipped: bool,
    detail: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    version: u32,
    ok: bool,
    full: bool,
    platform: &'static str,
    steps: Vec<Step>,
    errors: Vec<String>,
}

/// The text checks of the output path. No disk access.
fn check_text(raw: &str) -> Result<PathBuf, Refusal> {
    if raw.is_empty() {
        return Err(Refusal::Empty);
    }
    if raw.chars().count() > MAX_PATH_CHARS {
        return Err(Refusal::TooLong);
    }
    if raw.chars().any(char::is_control) {
        return Err(Refusal::ControlCharacters);
    }
    // Both slashes, so a Windows share or device path is caught on each.
    let unified = raw.replace('\\', "/");
    if unified.starts_with("//") || unified.starts_with("/??/") {
        return Err(Refusal::NetworkPath);
    }
    if unified.split('/').any(|part| part == "..") {
        return Err(Refusal::ParentReference);
    }
    let path = PathBuf::from(raw);
    if !path.is_absolute() || path.file_name().is_none() {
        return Err(Refusal::NotAbsolute);
    }
    Ok(path)
}

/// The text first, then the disk: the folder of the file is there and is a
/// folder, not a link to one.
fn check(raw: &str) -> Result<PathBuf, Refusal> {
    let path = check_text(raw)?;
    let folder = path.parent().ok_or(Refusal::NoFolder)?;
    match std::fs::symlink_metadata(folder) {
        Ok(found) if found.is_dir() => Ok(path),
        _ => Err(Refusal::NoFolder),
    }
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// The result file's content. Rust decides `ok`, not the window: a run
/// with no step is not a passed run.
fn report(steps: Vec<Step>, errors: Vec<String>, full: bool) -> Report {
    let ok = !steps.is_empty() && steps.iter().all(|s| s.ok);
    Report {
        version: 1,
        ok,
        full,
        platform: std::env::consts::OS,
        steps: steps
            .into_iter()
            .take(MAX_STEPS)
            .map(|s| Step {
                name: cut(&s.name, MAX_NAME_CHARS),
                ok: s.ok,
                skipped: s.skipped,
                detail: cut(&s.detail, MAX_DETAIL_CHARS),
            })
            .collect(),
        errors: errors
            .iter()
            .take(MAX_ERRORS)
            .map(|e| cut(e, MAX_ERROR_CHARS))
            .collect(),
    }
}

/// A new file only: a file that is there is never replaced.
fn write_new(path: &Path, report: &Report) -> std::io::Result<()> {
    let mut text = serde_json::to_vec_pretty(report)?;
    text.push(b'\n');
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(&text)
}

/// A launch that asked for a smoke run.
struct Run {
    out: PathBuf,
    full: bool,
    /// The script will start a second launch.
    second: bool,
    taken: AtomicBool,
}

impl Run {
    /// The run that the two variables' values ask for, or none.
    fn from_value(value: Option<&OsStr>, full: Option<&OsStr>) -> Option<Run> {
        let value = value?;
        match value.to_str().map(check) {
            Some(Ok(out)) => Some(Run {
                out,
                full: full == Some(OsStr::new("1")),
                second: false,
                taken: AtomicBool::new(false),
            }),
            Some(Err(why)) => {
                eprintln!("smoke: the output path was refused: {why:?}");
                None
            }
            None => {
                eprintln!("smoke: the output path is not text");
                None
            }
        }
    }

    fn with_second(mut self, value: Option<&OsStr>) -> Run {
        self.second = value == Some(OsStr::new("1"));
        self
    }

    /// Says that the window waits for the second launch's tab: false in a
    /// run that has none. The file is new, as the result is.
    fn waiting(&self) -> std::io::Result<bool> {
        if !self.second {
            return Ok(false);
        }
        let mut name = self.out.clone().into_os_string();
        name.push(WAITING_END);
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(name)?;
        Ok(true)
    }

    /// Writes the result and gives the exit code, the first time only.
    fn take(&self, steps: Vec<Step>, errors: Vec<String>) -> Option<i32> {
        if self.taken.swap(true, Ordering::SeqCst) {
            return None;
        }
        let report = report(steps, errors, self.full);
        match write_new(&self.out, &report) {
            Ok(()) => Some(if report.ok { 0 } else { 1 }),
            Err(e) => {
                eprintln!("smoke: the result was not written: {}", e.kind());
                Some(1)
            }
        }
    }

    /// The window never sent a result: the file says so, and the code is 2.
    /// Nothing when a result was taken before.
    fn give_up(&self) -> Option<i32> {
        let step = Step {
            name: "report".to_owned(),
            ok: false,
            skipped: false,
            detail: "The page never reported.".to_owned(),
        };
        self.take(vec![step], Vec::new()).map(|_| 2)
    }
}

/// The run of this process. The variables are read once.
fn run() -> Option<&'static Run> {
    static RUN: OnceLock<Option<Run>> = OnceLock::new();
    RUN.get_or_init(|| {
        Run::from_value(
            std::env::var_os(VARIABLE).as_deref(),
            std::env::var_os(FULL_VARIABLE).as_deref(),
        )
        .map(|run| run.with_second(std::env::var_os(SECOND_VARIABLE).as_deref()))
    })
    .as_ref()
}

/// The scenario the window is to run, or none.
pub fn scenario() -> Option<&'static str> {
    run().map(|_| SCENARIO)
}

static CODE: OnceLock<i32> = OnceLock::new();

/// The code a smoke run ends with. `App::run` drops the code that
/// `AppHandle::exit` was given and ends with 0, so the code is kept here and
/// `main` leaves with it at the last event.
pub fn exit_code() -> Option<i32> {
    CODE.get().copied()
}

/// Refuses everything but a full run.
fn full_run(run: Option<&Run>) -> Result<(), String> {
    match run {
        Some(run) if run.full => Ok(()),
        _ => Err("This is not a full smoke run.".to_owned()),
    }
}

/// The gate of the commands that take the focus or the clipboard
/// (`smoke_mac.rs`).
#[cfg(target_os = "macos")]
pub fn full_only() -> Result<(), String> {
    full_run(run())
}

/// True in a default smoke run: the app must not take the keyboard from the
/// person at the Mac (`main.rs`).
#[cfg(target_os = "macos")]
pub fn quiet() -> bool {
    run().is_some_and(|run| !run.full)
}

/// The result file of this run, or none. `smoke_mac.rs` marks beside it
/// that the window waits for an open event.
#[cfg(target_os = "macos")]
pub fn out_path() -> Option<PathBuf> {
    run().map(|run| run.out.clone())
}

/// Whether the window is to run the full scenario.
#[tauri::command]
pub fn smoke_full() -> bool {
    full_run(run()).is_ok()
}

/// Whether the window is to wait for a second launch's tab. Asked once, when
/// it starts to wait.
#[tauri::command]
pub fn smoke_second() -> Result<bool, String> {
    let run = run().ok_or("This is not a smoke run.")?;
    run.waiting().map_err(|e| e.kind().to_string())
}

fn end(app: &AppHandle, code: i32) {
    // The person's clipboard comes back, however the run ended.
    #[cfg(target_os = "macos")]
    {
        let _ = app.run_on_main_thread(crate::smoke_mac::restore);
    }
    let _ = CODE.set(code);
    app.exit(code);
}

/// The folder that the first tab opened in: the one `--dir` gave. The three
/// commands below take no path from the window.
#[cfg(unix)]
pub(crate) fn first_folder(startup: &crate::Startup) -> Result<PathBuf, String> {
    run().ok_or("This is not a smoke run.")?;
    let folder = startup.folder.as_ref().ok_or("The run has no folder.")?;
    Ok(PathBuf::from(folder))
}

/// The text of `smoke.md` in that folder, as it is on disk now.
#[cfg(unix)]
#[tauri::command]
pub fn smoke_disk(startup: tauri::State<'_, crate::Startup>) -> Result<String, String> {
    std::fs::read_to_string(first_folder(&startup)?.join("smoke.md"))
        .map_err(|e| e.kind().to_string())
}

/// Whether the file that a quoted line would make, if it ran, is there.
#[cfg(unix)]
#[tauri::command]
pub fn smoke_marker(startup: tauri::State<'_, crate::Startup>) -> Result<bool, String> {
    Ok(first_folder(&startup)?.join("quote-ran").exists())
}

/// Closes the window by the call that Quit and Close Window of the menu make
/// (`menu.rs`), so the run proves that unsaved text holds it.
#[cfg(unix)]
#[tauri::command]
pub fn smoke_close(window: tauri::WebviewWindow) -> Result<(), String> {
    run().ok_or("This is not a smoke run.")?;
    window.close().map_err(|e| e.to_string())
}

/// Whether `.626labs/agent` is in this run's home folder. The script gives
/// the run a temporary home, and only the Agent makes that folder.
#[cfg(unix)]
#[tauri::command]
pub fn smoke_agent_folder() -> Result<bool, String> {
    run().ok_or("This is not a smoke run.")?;
    let home = std::env::var_os("HOME").ok_or("The run has no home folder.")?;
    let folder = pipe::transport::folder_in(Path::new(&home));
    Ok(std::fs::symlink_metadata(folder).is_ok())
}

/// Ends a smoke run whose window never sends a result.
pub fn watch(app: AppHandle) {
    let Some(run) = run() else {
        return;
    };
    std::thread::spawn(move || {
        std::thread::sleep(WAIT);
        if let Some(code) = run.give_up() {
            end(&app, code);
        }
    });
}

/// The window's result. Taken once, and only in a smoke run; then the
/// program exits.
#[tauri::command]
pub fn smoke_report(app: AppHandle, steps: Vec<Step>, errors: Vec<String>) -> Result<(), String> {
    let run = run().ok_or("This is not a smoke run.")?;
    let code = run
        .take(steps, errors)
        .ok_or("The result was taken before.")?;
    end(&app, code);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty folder for one test.
    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("smoke-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn step(name: &str, ok: bool) -> Step {
        Step {
            name: name.to_owned(),
            ok,
            skipped: false,
            detail: "d".to_owned(),
        }
    }

    fn run_to(path: &Path) -> Run {
        Run::from_value(Some(path.as_os_str()), None).expect("a run")
    }

    #[test]
    fn only_1_asks_for_the_full_run() {
        let dir = folder("full");
        let out = dir.join("smoke.json");
        for (value, full) in [
            (None, false),
            (Some(""), false),
            (Some("0"), false),
            (Some("1"), true),
            (Some("true"), false),
            (Some("11"), false),
            (Some("1 "), false),
        ] {
            let run = Run::from_value(Some(out.as_os_str()), value.map(OsStr::new)).unwrap();
            assert_eq!(run.full, full, "{value:?}");
        }
        // With no output path there is no run, full or not.
        assert!(Run::from_value(None, Some(OsStr::new("1"))).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_1_asks_for_a_second_launch() {
        let dir = folder("second");
        let out = dir.join("smoke.json");
        let marker = dir.join("smoke.json.waiting");
        for value in [None, Some(""), Some("0"), Some("true")] {
            let run = run_to(&out).with_second(value.map(OsStr::new));
            assert!(!run.waiting().unwrap(), "{value:?}");
            assert!(!marker.exists(), "{value:?}");
        }
        let run = run_to(&out).with_second(Some(OsStr::new("1")));
        assert!(run.waiting().unwrap());
        assert!(marker.exists());
        // A file that is there is not replaced.
        assert!(run.waiting().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_key_and_clipboard_commands_refuse_outside_a_full_run() {
        let dir = folder("gate");
        let out = dir.join("smoke.json");
        assert!(full_run(None).is_err());
        assert!(full_run(Some(&run_to(&out))).is_err());
        let full = Run::from_value(Some(out.as_os_str()), Some(OsStr::new("1"))).unwrap();
        assert_eq!(full_run(Some(&full)), Ok(()));
        // Both commands ask first, before they do anything.
        let mac: String = include_str!("smoke_mac.rs").split_whitespace().collect();
        assert!(mac.contains(
            "pubfnsmoke_clipboard(op:String,value:Option<String>)->Result<Option<String>,String>{smoke::full_only()?;"
        ));
        assert!(mac.contains(
            "pubfnsmoke_key(window:tauri::WebviewWindow,key:String)->Result<(),String>{smoke::full_only()?;"
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The run puts a request in a bar and takes it back. It has no way to
    /// approve one, to run one or to write to a shell.
    #[test]
    fn no_smoke_command_approves_a_request() {
        let mac: String = include_str!("smoke_mac.rs").split_whitespace().collect();
        let code = &mac[..mac.find("modtests{").expect("the tests")];
        for word in [
            "approval_decide",
            ".decide(",
            "decide_and_send",
            "on_run_approved",
            "on_phone_decision",
            "Message::RunApproved",
            "Message::PhoneDecision",
            "Message::Decision",
            "send_line",
            "sessions.write",
            "Sessions>().write",
            "pty_write",
        ] {
            assert!(!code.contains(word), "{word}");
        }
        // The two uses of the tabs: one reads a process number, one opens a
        // result tab's shell and writes nothing to it.
        assert_eq!(code.matches("Sessions>()").count(), 2);
        assert!(code.contains("app.state::<Sessions>().smoke_pid(tab)"));
        assert!(code.contains(
            "letspawned=app.state::<Sessions>().spawn_with(app.clone(),None,\
             Some(folder.to_string_lossy().into_owned()),Some(shell.to_owned()),&args,\
             Some(init),80,24,)?;Ok(ResultTab{spawned,nonce})}"
        ));
        // The two messages it stands in with.
        assert_eq!(code.matches("agent_link::smoke_deliver(").count(), 2);
        assert_eq!(code.matches("pipe::Message::").count(), 2);
        assert!(code.contains("pipe::Message::Propose{"));
        assert!(code.contains("pipe::Message::Withdraw{"));
        assert!(!include_str!("../ui/smoke.js").contains("approval_decide"));
    }

    #[test]
    fn a_full_path_in_a_real_folder_is_used() {
        let dir = folder("accept");
        let out = dir.join("smoke.json");
        assert_eq!(check(out.to_str().unwrap()), Ok(out.clone()));
        assert_eq!(run_to(&out).out, out);
        // The text alone needs no disk.
        assert!(check_text(dir.join("none").join("x.json").to_str().unwrap()).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_other_path_is_refused() {
        let dir = folder("refuse");
        let base = dir.to_str().unwrap();
        let file = dir.join("file");
        std::fs::write(&file, "x").unwrap();
        let above = dir.join("a").join("..").join("smoke.json");
        for (raw, why) in [
            (String::new(), Refusal::Empty),
            (format!("{base}/{}", "a".repeat(1100)), Refusal::TooLong),
            (format!("{base}/a\nb"), Refusal::ControlCharacters),
            (format!("{base}/a\0b"), Refusal::ControlCharacters),
            ("//host/share/x.json".to_owned(), Refusal::NetworkPath),
            (r"\\host\share\x.json".to_owned(), Refusal::NetworkPath),
            (r"\\?\C:\x.json".to_owned(), Refusal::NetworkPath),
            (r"\??\C:\x.json".to_owned(), Refusal::NetworkPath),
            (above.to_str().unwrap().to_owned(), Refusal::ParentReference),
            ("smoke.json".to_owned(), Refusal::NotAbsolute),
            ("./smoke.json".to_owned(), Refusal::NotAbsolute),
            ("~/smoke.json".to_owned(), Refusal::NotAbsolute),
            (
                dir.join("none").join("x.json").to_str().unwrap().to_owned(),
                Refusal::NoFolder,
            ),
            (
                file.join("x.json").to_str().unwrap().to_owned(),
                Refusal::NoFolder,
            ),
        ] {
            assert_eq!(check(&raw), Err(why), "{raw:?}");
            let value = Some(OsStr::new(&raw));
            assert!(Run::from_value(value, None).is_none(), "{raw:?}");
        }
        assert!(Run::from_value(None, None).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_is_a_link_is_refused() {
        let dir = folder("link");
        let real = dir.join("real");
        std::fs::create_dir(&real).unwrap();
        let link = dir.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let through = link.join("x.json");
        assert_eq!(check(through.to_str().unwrap()), Err(Refusal::NoFolder));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_file_holds_one_json_object() {
        let dir = folder("shape");
        let out = dir.join("smoke.json");
        let code = run_to(&out).take(
            vec![step("faces", true), step("echo", true)],
            vec!["e".repeat(400)],
        );
        assert_eq!(code, Some(0));
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.ends_with('\n'));
        // The script looks for this line.
        assert!(text.contains("\n  \"ok\": true,\n"), "{text}");
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "version": 1,
                "ok": true,
                "full": false,
                "platform": std::env::consts::OS,
                "steps": [
                    { "name": "faces", "ok": true, "detail": "d" },
                    { "name": "echo", "ok": true, "detail": "d" },
                ],
                "errors": ["e".repeat(300)],
            })
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_step_or_no_step_is_not_ok() {
        assert!(!report(vec![step("a", true), step("b", false)], Vec::new(), false).ok);
        assert!(!report(Vec::new(), Vec::new(), false).ok);
        let dir = folder("failed");
        let out = dir.join("smoke.json");
        assert_eq!(
            run_to(&out).take(vec![step("a", false)], Vec::new()),
            Some(1)
        );
        let long = report(
            (0..50).map(|_| step(&"n".repeat(90), true)).collect(),
            (0..50).map(|i| i.to_string()).collect(),
            false,
        );
        assert_eq!((long.steps.len(), long.errors.len()), (40, 20));
        assert_eq!(long.steps[0].name.len(), 40);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_result_is_taken_once() {
        let dir = folder("once");
        let out = dir.join("smoke.json");
        let run = run_to(&out);
        assert_eq!(run.take(vec![step("a", true)], Vec::new()), Some(0));
        let first = std::fs::read(&out).unwrap();
        assert_eq!(run.take(vec![step("b", false)], Vec::new()), None);
        assert_eq!(run.give_up(), None);
        assert_eq!(std::fs::read(&out).unwrap(), first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_is_there_is_not_replaced() {
        let dir = folder("there");
        let out = dir.join("smoke.json");
        std::fs::write(&out, "mine").unwrap();
        assert_eq!(
            run_to(&out).take(vec![step("a", true)], Vec::new()),
            Some(1)
        );
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "mine");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_window_that_never_reports_ends_with_2() {
        let dir = folder("never");
        let out = dir.join("smoke.json");
        let run = run_to(&out);
        assert_eq!(run.give_up(), Some(2));
        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
        assert_eq!(json["ok"], false);
        assert_eq!(json["steps"][0]["detail"], "The page never reported.");
        assert_eq!(run.take(vec![step("a", true)], Vec::new()), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `smoke.js` is the first script, so it hears an error in any other.
    /// It goes no further unless Rust names the scenario.
    #[test]
    fn the_page_loads_the_smoke_script_first_and_it_waits_for_rust() {
        let page = include_str!("../ui/index.html");
        assert_eq!(
            page.matches("<script src=\"smoke.js\"></script>").count(),
            1
        );
        assert_eq!(page.find("<script"), page.find("<script src=\"smoke.js\">"));
        let js: String = include_str!("../ui/smoke.js").split_whitespace().collect();
        assert!(js.contains(&format!("varSCENARIO=\"{SCENARIO}\";")));
        assert!(js.contains("if(answer!==SCENARIO){listen(false);errors=[];return;}"));
        assert_eq!(js.matches("run();").count(), 1);
        assert!(!js.contains("innerHTML") && !js.contains("eval("));
    }
}
