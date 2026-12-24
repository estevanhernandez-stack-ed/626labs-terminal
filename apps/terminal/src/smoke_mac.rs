//! What the smoke run needs on macOS (`smoke.rs`): a real key press, so a
//! Cmd key takes the same way through the web view and the menu as a
//! person's, and the clipboard. Debug builds only, and each command refuses
//! outside a smoke run.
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
use objc2_foundation::{NSData, NSPoint, NSString};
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

/// `keep`, `read`, `text` (with `value`), `image` or `restore`. All but
/// `keep` need a kept clipboard.
#[tauri::command]
pub fn smoke_clipboard(op: String, value: Option<String>) -> Result<Option<String>, String> {
    if !smoke::running() {
        return Err("This is not a smoke run.".to_owned());
    }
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
    if !smoke::running() {
        return Err("This is not a smoke run.".to_owned());
    }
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
