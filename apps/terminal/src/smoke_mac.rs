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
//! The person's clipboard text is kept and put back. With anything on it
//! that is more than text nothing is touched. What the person copies during
//! the run stays: the old text goes back only over what the run put there.

use crate::smoke;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSPasteboard, NSPasteboardTypePNG,
    NSPasteboardTypeString, NSWindow,
};
use objc2_foundation::{NSBundle, NSData, NSPoint, NSString};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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
    bundle_words(identifier.as_deref(), version.as_deref(), tauri::is_dev())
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
