//! What the smoke run needs on macOS (`smoke.rs`): a real key press, so a
//! Cmd key takes the same way through the web view and the menu as a
//! person's, the clipboard, and the bundle that the program runs as. Debug
//! builds only. The commands for a key and the clipboard refuse outside a
//! full smoke run (`LABS_SMOKE_FULL`, see `smoke.rs`): both take something
//! from the person at the Mac. The bundle's name is only read.
//!
//! It also stands in for an open from Finder: a fixed address goes to the
//! function that an open event calls, and the window says when it waits for
//! a real one.
//!
//! It stands in for the Agent too: one request to run a fixed harmless line
//! goes to the handler of the pipe's messages (`agent_link.rs`), and so does
//! its end. There is no command that approves a request, on purpose: a way to
//! approve with no person, also in a debug build, would be a way around the
//! gate that the run is to look at. The tests on a real pty prove what an
//! approval writes (`pty/unix_tests.rs`).
//!
//! The person's clipboard text is kept and put back. With anything on it
//! that is more than text nothing is touched. What the person copies during
//! the run stays: the old text goes back only over what the run put there.

use crate::approval::{self, Approvals};
use crate::pty::Sessions;
use crate::{agent_link, smoke};
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSPasteboard, NSPasteboardTypePNG,
    NSPasteboardTypeString, NSWindow,
};
use objc2_foundation::{NSBundle, NSData, NSPoint, NSString};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Manager;

/// The types that a copy of plain text leaves.
const PLAIN: [&str; 5] = [
    "public.utf8-plain-text",
    "public.utf16-plain-text",
    "public.utf16-external-plain-text",
    "NSStringPboardType",
    "com.apple.traditional-mac-plain-text",
];

/// Types that are no content of their own: the system's generated names and
/// notes on where a text was copied from.
const NOTES: [&str; 3] = ["dyn.", "org.chromium.", "org.nspasteboard."];

/// Every text that the scenario puts on the clipboard, or copies, starts so.
const OURS: &str = "smoke-";

/// A one pixel image.
const PIXEL: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

/// What was on the clipboard before the run: `Some(None)` for nothing.
static KEPT: Mutex<Option<Option<String>>> = Mutex::new(None);

fn text() -> Option<String> {
    // SAFETY: a constant string of AppKit.
    let kind = unsafe { NSPasteboardTypeString };
    NSPasteboard::generalPasteboard()
        .stringForType(kind)
        .map(|s| s.to_string())
}

fn put_text(value: &str) {
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    // SAFETY: a constant string of AppKit.
    let kind = unsafe { NSPasteboardTypeString };
    board.setString_forType(&NSString::from_str(value), kind);
}

/// Keeps the clipboard. False when it holds something that cannot be put
/// back as it was.
fn keep() -> bool {
    let types = crate::paste::mac_types();
    if !types
        .iter()
        .all(|t| PLAIN.contains(&t.as_str()) || NOTES.iter().any(|n| t.starts_with(n)))
    {
        return false;
    }
    let Ok(mut kept) = KEPT.lock() else {
        return false;
    };
    if kept.is_none() {
        *kept = Some(text());
    }
    true
}

fn is_kept() -> bool {
    KEPT.lock().map(|k| k.is_some()).unwrap_or(false)
}

/// Puts the clipboard back, once.
pub fn restore() {
    let Some(before) = KEPT.lock().ok().and_then(|mut k| k.take()) else {
        return;
    };
    // No text is the run's image; other text is the person's.
    if text().is_some_and(|now| !now.starts_with(OURS)) {
        return;
    }
    match before {
        Some(value) => put_text(&value),
        None => {
            NSPasteboard::generalPasteboard().clearContents();
        }
    }
}

/// What the bundle step says. A program outside a bundle has no identifier.
fn bundle_words(identifier: Option<&str>, version: Option<&str>, dev: bool) -> String {
    let Some(identifier) = identifier else {
        return "no bundle".to_owned();
    };
    let version = version.unwrap_or("with no version");
    let form = if dev { "development" } else { "production" };
    format!("bundle {identifier} {version}, {form} form")
}

/// What the bundle step says of the Agent's helper app, from its
/// `Info.plist` as `scripts/build-mac.sh` writes it.
fn helper_words(plist: Option<&str>) -> String {
    let Some(plist) = plist else {
        return "no helper".to_owned();
    };
    let plist: String = plist.split_whitespace().collect();
    let identifier = plist
        .split_once("<key>CFBundleIdentifier</key><string>")
        .and_then(|(_, rest)| rest.split_once("</string>"))
        .map_or("with no identifier", |(value, _)| value);
    let menu_bar = plist.contains("<key>LSUIElement</key><true/>");
    format!("helper {identifier}, LSUIElement {menu_bar}")
}

/// Where this program's layout puts the Agent, and in a bundle whether it is
/// there. The path is cut at the bundle, so it names no one.
#[tauri::command]
pub fn smoke_agent_path() -> Result<String, String> {
    let own = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|_| "this program's path is not known")?;
    let agent = pipe::transport::sibling_exe("agent.exe").map_err(|e| e.to_string())?;
    let Some(app) = pipe::transport::outer_bundle(&own) else {
        return Ok("agent beside this program".to_owned());
    };
    let inside = agent
        .strip_prefix(&app)
        .map_err(|_| "the Agent is outside the bundle")?;
    let there = if agent.is_file() { "there" } else { "missing" };
    Ok(format!("agent {}, {there}", inside.display()))
}

/// The main bundle as macOS sees it in this process, and whether Tauri was
/// built in its development form.
#[tauri::command]
pub fn smoke_bundle() -> String {
    let bundle = NSBundle::mainBundle();
    let identifier = bundle.bundleIdentifier().map(|s| s.to_string());
    let version = bundle
        .objectForInfoDictionaryKey(&NSString::from_str("CFBundleShortVersionString"))
        .and_then(|v| v.downcast::<NSString>().ok())
        .map(|s| s.to_string());
    let words = bundle_words(identifier.as_deref(), version.as_deref(), tauri::is_dev());
    if identifier.is_none() {
        return words;
    }
    let plist = Path::new(&bundle.bundlePath().to_string())
        .join("Contents/Helpers/626 Labs Agent.app/Contents/Info.plist");
    let plist = std::fs::read_to_string(plist).ok();
    format!("{words}; {}", helper_words(plist.as_deref()))
}

/// A folder that the script made beside the first tab's folder, or none
/// when it is not there.
fn beside(first: &Path, name: &str) -> Option<PathBuf> {
    let folder = first.parent()?.join(name);
    folder.is_dir().then_some(folder)
}

/// Feeds a fixed address to the function that an open event calls
/// (`main.rs`): `folder` is the script's `opened-626`, `md` is `second.md`
/// in the first tab's folder. The answer is the folder that a tab is to
/// open in, or none when the script made no such thing.
#[tauri::command]
pub fn smoke_open(
    app: tauri::AppHandle,
    startup: tauri::State<'_, crate::Startup>,
    which: String,
) -> Result<Option<String>, String> {
    let first = smoke::first_folder(&startup)?;
    let (target, folder) = match which.as_str() {
        "folder" => match beside(&first, "opened-626") {
            Some(folder) => (folder.clone(), folder),
            None => return Ok(None),
        },
        "md" => {
            let file = first.join("second.md");
            if !file.is_file() {
                return Ok(None);
            }
            (file, first)
        }
        _ => return Err("No such step.".to_owned()),
    };
    let address = tauri::Url::from_file_path(&target).map_err(|()| "No address.".to_owned())?;
    crate::open_addresses(&app, &[address.as_str()]);
    Ok(Some(folder.to_string_lossy().into_owned()))
}

/// Says that the window waits for a real open event of `event-626`: false
/// when the script sends none (`LABS_SMOKE_EVENT`). Only the script can
/// send it, when it sees the file that this makes beside the result.
#[tauri::command]
pub fn smoke_event(startup: tauri::State<'_, crate::Startup>) -> Result<bool, String> {
    let first = smoke::first_folder(&startup)?;
    if std::env::var_os("LABS_SMOKE_EVENT").as_deref() != Some("1".as_ref())
        || beside(&first, "event-626").is_none()
    {
        return Ok(false);
    }
    let mut mark = smoke::out_path()
        .ok_or("This is not a smoke run.")?
        .into_os_string();
    mark.push(".event");
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(mark)
        .map_err(|e| e.kind().to_string())?;
    Ok(true)
}

/// WebKit stops a page that nobody sees after some seconds, and its timers
/// with it. A default run keeps its window out of sight, and the bar closes
/// its tab 8 s after the request ends. A script that does nothing, sent once
/// a second for half a minute, keeps the run's page awake.
fn keep_page_running(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    std::thread::spawn(move || {
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            if window.eval("void 0").is_err() {
                break;
            }
        }
    });
}

/// The id of the run's one request, and the line it asks to run.
const REQUEST: &str = "smoke-approval";
const REQUEST_LINE: &str = "printf 'approve-%s\\n' 626";

/// The Agent's Propose for the fixed line in the first tab's folder, which is
/// the answer. No Decision can leave: no Agent is connected.
#[tauri::command(async)]
pub fn smoke_propose(
    app: tauri::AppHandle,
    startup: tauri::State<'_, crate::Startup>,
) -> Result<String, String> {
    let folder = smoke::first_folder(&startup)?
        .to_string_lossy()
        .into_owned();
    keep_page_running(&app);
    agent_link::smoke_deliver(
        &app,
        pipe::Message::Propose {
            id: REQUEST.to_owned(),
            sender_name: "Smoke run".to_owned(),
            sender_kind: "agent".to_owned(),
            folder: folder.clone(),
            command: REQUEST_LINE.to_owned(),
            recipe: None,
            choices: vec!["once".to_owned()],
            expires_at_ms: approval::now_ms() + 60_000,
            return_result: false,
        },
    );
    Ok(folder)
}

/// The Agent's Withdraw of that request.
#[tauri::command(async)]
pub fn smoke_withdraw(
    app: tauri::AppHandle,
    startup: tauri::State<'_, crate::Startup>,
) -> Result<(), String> {
    smoke::first_folder(&startup)?;
    agent_link::smoke_deliver(
        &app,
        pipe::Message::Withdraw {
            id: REQUEST.to_owned(),
        },
    );
    Ok(())
}

/// How the request stands, and the program of its tab's shell.
#[derive(serde::Serialize)]
pub struct Request {
    state: String,
    shell: String,
}

/// The program of a process, as the system names it.
fn program_of(pid: u32) -> Option<String> {
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the call writes at most the length it is given into `buf`.
    let n = unsafe {
        libc::proc_pidpath(
            i32::try_from(pid).ok()?,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
        )
    };
    let n = usize::try_from(n).ok().filter(|n| *n > 0)?;
    let path = std::str::from_utf8(buf.get(..n)?).ok()?;
    Path::new(path)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
}

/// A shell that starts as a result tab's does, with a nonce of its own.
#[derive(serde::Serialize)]
pub struct ResultTab {
    #[serde(flatten)]
    spawned: crate::pty::Spawned,
    nonce: String,
}

/// Opens a result tab's shell in the first tab's folder, for the page to
/// adopt. No request is behind it, so what the page reports for it goes
/// nowhere, and nothing is written to it here.
#[tauri::command(async)]
pub fn smoke_result_tab(
    app: tauri::AppHandle,
    startup: tauri::State<'_, crate::Startup>,
) -> Result<ResultTab, String> {
    let folder = smoke::first_folder(&startup)?;
    let shell = crate::pty::approval_shell_here().ok_or("No shell.")?;
    let nonce = crate::shell_report::new_nonce().ok_or("No randomness.")?;
    let zdotdir = std::env::var_os("ZDOTDIR");
    let init = crate::shell_report::unix::start(shell, &nonce, &std::env::temp_dir(), zdotdir)
        .map_err(|e| e.kind().to_string())?;
    let args = init.args.clone();
    keep_page_running(&app);
    let spawned = app.state::<Sessions>().spawn_with(
        app.clone(),
        None,
        Some(folder.to_string_lossy().into_owned()),
        Some(shell.to_owned()),
        &args,
        Some(init),
        80,
        24,
    )?;
    Ok(ResultTab { spawned, nonce })
}

/// The id of the run's one closed session.
const CLOSED_ID: &str = "00000000-0000-4000-8000-000000000626";

/// Puts one closed Claude session in the list, in memory, for the first
/// tab's folder, and answers with that folder. It goes in as an approved
/// line does, under a tab number that no tab has. Nothing is written to a
/// file or to a shell.
#[tauri::command]
pub fn smoke_closed_session(
    startup: tauri::State<'_, crate::Startup>,
    resumes: tauri::State<'_, crate::resume::Resumes>,
) -> Result<String, String> {
    let folder = smoke::first_folder(&startup)?
        .to_string_lossy()
        .into_owned();
    let line =
        format!("claude --session-id {CLOSED_ID} --permission-mode plan 'it'\\''s the smoke task'");
    let kept = resumes.with(|s| {
        let kept = s.on_started(u32::MAX, &folder, &line, approval::now_ms());
        s.on_named(u32::MAX, "Smoke session");
        (kept, false)
    });
    match kept {
        Some(true) => Ok(folder),
        _ => Err("The session was not kept.".to_owned()),
    }
}

/// Reads the request. It changes nothing.
#[tauri::command]
pub fn smoke_request(app: tauri::AppHandle) -> Result<Request, String> {
    let view = app
        .state::<Approvals>()
        .0
        .lock()
        .map_err(|_| "approvals are unavailable")?
        .view(REQUEST)
        .ok_or("There is no request.")?;
    let shell = view
        .tab
        .and_then(|tab| app.state::<Sessions>().smoke_pid(tab))
        .and_then(program_of)
        .unwrap_or_default();
    Ok(Request {
        state: view.state,
        shell,
    })
}

/// `keep`, `read`, `text` (with `value`), `image` or `restore`. All but
/// `keep` need a kept clipboard.
#[tauri::command]
pub fn smoke_clipboard(op: String, value: Option<String>) -> Result<Option<String>, String> {
    smoke::full_only()?;
    if op == "keep" {
        return Ok(keep().then(String::new));
    }
    if !is_kept() {
        return Err("The clipboard was not kept.".to_owned());
    }
    match op.as_str() {
        "read" => return Ok(text()),
        "text" => put_text(&value.unwrap_or_default()),
        "image" => {
            let board = NSPasteboard::generalPasteboard();
            board.clearContents();
            // SAFETY: a constant string of AppKit.
            let kind = unsafe { NSPasteboardTypePNG };
            board.setData_forType(Some(&NSData::with_bytes(PIXEL)), kind);
        }
        "restore" => restore(),
        _ => return Err("No such step.".to_owned()),
    }
    Ok(None)
}

/// Presses a key with Cmd in the window. `key` is one of the letters the
/// scenario uses.
#[tauri::command]
pub fn smoke_key(window: tauri::WebviewWindow, key: String) -> Result<(), String> {
    smoke::full_only()?;
    // The key codes of a US keyboard.
    let code: u16 = match key.as_str() {
        "c" => 8,
        "v" => 9,
        "w" => 13,
        "k" => 40,
        "t" => 17,
        _ => return Err("No such key.".to_owned()),
    };
    let main = MainThreadMarker::new().ok_or("Not on the main thread.")?;
    let handle = window.ns_window().map_err(|e| e.to_string())?;
    // SAFETY: Tauri gives the NSWindow of this window, which is alive while
    // the command for it runs, and this is the main thread.
    let native: &NSWindow = unsafe { &*handle.cast::<NSWindow>() };
    let app = NSApplication::sharedApplication(main);
    app.activate();
    native.makeKeyAndOrderFront(None);
    let characters = NSString::from_str(&key);
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown,
        NSPoint::new(0.0, 0.0),
        NSEventModifierFlags::Command,
        0.0,
        native.windowNumber(),
        None,
        &characters,
        &characters,
        false,
        code,
    )
    .ok_or("No key event.")?;
    app.postEvent_atStart(&event, false);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundle_step_names_the_bundle_or_says_there_is_none() {
        assert_eq!(bundle_words(None, Some("1.2.3"), true), "no bundle");
        let plist = include_str!("../../../packaging/mac/Agent.Info.plist");
        assert_eq!(
            helper_words(Some(plist)),
            "helper dev.626labs.agent, LSUIElement true"
        );
        assert_eq!(helper_words(None), "no helper");
        assert_eq!(
            bundle_words(Some("com.example.app"), Some("1.2.3"), false),
            "bundle com.example.app 1.2.3, production form"
        );
        assert_eq!(
            bundle_words(Some("com.example.app"), None, true),
            "bundle com.example.app with no version, development form"
        );
    }
}
