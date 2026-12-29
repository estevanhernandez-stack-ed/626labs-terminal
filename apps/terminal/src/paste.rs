//! Paste in a tab.
//!
//! On Windows the key is Ctrl+V.
//!
//! Text. When the clipboard holds text, the Terminal reads it and sends it
//! to the program in the tab, as Windows Terminal does, in two cases:
//!
//! - The program asked for pastes (bracketed paste, as Claude Code does).
//!   The text goes between the two paste marks, with its line ends.
//! - The text is one line. It goes as it is, with no line end, as if the
//!   person typed it.
//!
//! No control character of the clipboard passes but a tab and a line end,
//! so a text cannot end its own paste early. No line end reaches a program
//! outside a paste that it asked for, so a paste never presses Enter at a
//! shell prompt.
//!
//! Text of more lines, for a program that did not ask for pastes, goes on
//! as the Ctrl+V key. PowerShell reads the clipboard itself then and puts
//! the lines in as one block; sent as typing, each line would run.
//!
//! Before, every Ctrl+V was the key alone, and a program that does not
//! read the clipboard got nothing: the sign-in prompt of Claude Code took
//! no code.
//!
//! Image. Claude Code takes an image from the clipboard on another key on
//! Windows, Alt+V, which nobody finds by chance. So when the clipboard
//! holds an image and no text, Ctrl+V goes on as Alt+V. The program reads
//! the clipboard itself; the Terminal never reads the image, keeps no copy
//! of it and writes no file. With nothing on the clipboard, Ctrl+V goes on
//! as the key.
//!
//! On macOS the key is Cmd+V, which is the system's paste and not a byte
//! for the shell. So the choice is another one: text is pasted by the
//! window as xterm.js pastes it, an image alone sends the shell Ctrl+V
//! (Claude Code's key for a clipboard image on macOS), and with neither
//! nothing happens. The Terminal asks the general pasteboard which types
//! are there and never reads an image's bytes.

use crate::quote::{PASTE_END, PASTE_START};

/// The Ctrl+V key.
pub const CTRL_V: &str = "\x16";
/// The Alt+V key, as xterm.js sends it: Escape, then `v`. Claude Code's
/// key for "paste image from clipboard" on Windows.
pub const IMAGE_KEY: &str = "\x1bv";

/// Clipboard formats, by their Windows numbers.
const CF_TEXT: u32 = 1;
const CF_BITMAP: u32 = 2;
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
/// A screenshot has one of these. Windows makes each from the other.
pub const IMAGE_FORMATS: [u32; 2] = [CF_BITMAP, CF_DIB];
pub const TEXT_FORMATS: [u32; 2] = [CF_TEXT, CF_UNICODETEXT];

/// What kinds of content the clipboard holds now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub image: bool,
    pub text: bool,
}

/// The key to send for Ctrl+V. The image key only for an image alone: a
/// copy from a document can hold a picture beside its text, and the text is
/// what the person means then.
pub fn key_for(held: Held) -> &'static str {
    if held.image && !held.text {
        IMAGE_KEY
    } else {
        CTRL_V
    }
}

/// The longest clipboard text that the Terminal pastes, in UTF-16 units.
/// A longer one goes on as the key.
#[cfg_attr(not(windows), allow(dead_code))]
pub const MAX_UNITS: usize = 1_000_000;

/// What goes to the shell for a clipboard text, or nothing when the key
/// must go in its place. `bracketed` is true when the program in the tab
/// asked for pastes.
pub fn text_for(text: &str, bracketed: bool) -> Option<String> {
    let lines = text.replace("\r\n", "\r").replace('\n', "\r");
    // An escape would end the paste early, and the rest would be typing.
    let keep = |c: &char| !c.is_control() || *c == '\t' || *c == '\r';
    if bracketed {
        let clean: String = lines.chars().filter(keep).collect();
        return (!clean.is_empty()).then(|| format!("{PASTE_START}{clean}{PASTE_END}"));
    }
    // One line, with no line end: a paste never presses Enter. A tab
    // would ask a shell to complete the word.
    let line = lines.trim_end_matches('\r');
    if line.contains('\r') {
        return None;
    }
    let clean = line
        .chars()
        .filter(keep)
        .collect::<String>()
        .replace('\t', "    ");
    (!clean.is_empty()).then_some(clean)
}

/// What Ctrl+V sends to the shell. `read` gives the clipboard's text, and
/// is asked only when the clipboard holds text.
pub fn sent(held: Held, bracketed: bool, read: impl FnOnce() -> Option<String>) -> String {
    if held.text {
        if let Some(text) = read().and_then(|text| text_for(&text, bracketed)) {
            return text;
        }
    }
    key_for(held).to_owned()
}

/// The text of a clipboard block: up to its first zero. Nothing for a
/// block that is too long.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn units_text(block: &[u16]) -> Option<String> {
    let end = block.iter().position(|u| *u == 0).unwrap_or(block.len());
    (end <= MAX_UNITS).then(|| String::from_utf16_lossy(&block[..end]))
}

/// What the clipboard holds, from a question that `has` answers for each
/// format.
// The numbers are Windows clipboard formats: macOS asks by type name.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn held_with(has: impl Fn(u32) -> bool) -> Held {
    Held {
        image: IMAGE_FORMATS.iter().any(|f| has(*f)),
        text: TEXT_FORMATS.iter().any(|f| has(*f)),
    }
}

/// What the clipboard holds now. It asks Windows which formats are there
/// and never opens the clipboard or reads its content.
#[cfg(windows)]
pub fn held() -> Held {
    #[link(name = "user32")]
    extern "system" {
        fn IsClipboardFormatAvailable(format: u32) -> i32;
    }
    // SAFETY: the call takes a number and gives a number back.
    held_with(|format| unsafe { IsClipboardFormatAvailable(format) } != 0)
}

/// The clipboard's text, read for a paste by the person and for nothing
/// else: `pty_paste_key` is its one caller. Nothing when the clipboard
/// holds no text, when another program keeps it closed, or when the text
/// is too long.
#[cfg(windows)]
pub fn text() -> Option<String> {
    use std::ffi::c_void;
    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(owner: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalLock(block: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(block: *mut c_void) -> i32;
        fn GlobalSize(block: *mut c_void) -> usize;
    }
    /// The open clipboard: closed when this goes.
    struct Open;
    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: this thread opened the clipboard and closes it once.
            unsafe { CloseClipboard() };
        }
    }
    // Another program can hold the clipboard for a moment.
    let mut open = None;
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // SAFETY: no owner window is needed to read; the result says
        // whether the clipboard opened.
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            open = Some(Open);
            break;
        }
    }
    let _open = open?;
    // SAFETY: the clipboard is open. The block stays the clipboard's: it
    // is read here and never freed.
    let block = unsafe { GetClipboardData(CF_UNICODETEXT) };
    if block.is_null() {
        return None;
    }
    // SAFETY: `block` is a global memory block of the open clipboard.
    let start = unsafe { GlobalLock(block) }.cast::<u16>();
    if start.is_null() {
        return None;
    }
    // SAFETY: the block is locked, so its size is that of the memory at
    // `start`, which Windows aligned for any type. It is read only, and
    // only up to that size.
    let text = unsafe {
        let units = GlobalSize(block) / 2;
        units_text(std::slice::from_raw_parts(start, units))
    };
    // SAFETY: the lock above is given back once.
    unsafe { GlobalUnlock(block) };
    text
}

/// Only Windows pastes text from Rust: on macOS the window holds the text
/// of the paste event.
#[cfg(not(windows))]
pub fn text() -> Option<String> {
    None
}

/// The pasteboard types of macOS that count as text and as an image.
#[cfg(target_os = "macos")]
const MAC_TEXT: [&str; 1] = ["public.utf8-plain-text"];
#[cfg(target_os = "macos")]
const MAC_IMAGES: [&str; 3] = ["public.png", "public.tiff", "public.jpeg"];

/// What a paste does on macOS.
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacPaste {
    /// The window pastes the text.
    Text,
    /// The shell gets Ctrl+V.
    Image,
    Nothing,
}

#[cfg(target_os = "macos")]
impl MacPaste {
    /// The word the window gets.
    pub fn word(self) -> &'static str {
        match self {
            MacPaste::Text => "text",
            MacPaste::Image => "image",
            MacPaste::Nothing => "nothing",
        }
    }
}

/// What a pasteboard with these types leads to. Text wins over an image, as
/// on Windows.
#[cfg(target_os = "macos")]
pub fn mac_choice(types: &[String]) -> MacPaste {
    let has = |names: &[&str]| types.iter().any(|t| names.contains(&t.as_str()));
    if has(&MAC_TEXT) {
        MacPaste::Text
    } else if has(&MAC_IMAGES) {
        MacPaste::Image
    } else {
        MacPaste::Nothing
    }
}

/// The types on the general pasteboard now. It asks for their names only.
#[cfg(target_os = "macos")]
pub fn mac_types() -> Vec<String> {
    objc2_app_kit::NSPasteboard::generalPasteboard()
        .types()
        .map(|types| types.iter().map(|t| t.to_string()).collect())
        .unwrap_or_default()
}

#[cfg(target_os = "macos")]
pub fn held() -> Held {
    let types = mac_types();
    let has = |names: &[&str]| types.iter().any(|t| names.contains(&t.as_str()));
    Held {
        image: has(&MAC_IMAGES),
        text: has(&MAC_TEXT),
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn held() -> Held {
    Held {
        image: false,
        text: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_image_alone_gets_the_image_key() {
        let key = |image, text| key_for(Held { image, text });
        assert_eq!(key(true, false), IMAGE_KEY);
        assert_eq!(key(true, true), CTRL_V);
        assert_eq!(key(false, true), CTRL_V);
        assert_eq!(key(false, false), CTRL_V);
    }

    fn none() -> Option<String> {
        None
    }
    const TEXT: Held = Held {
        image: false,
        text: true,
    };

    /// The sign-in prompt of Claude Code takes a code that way: a program
    /// that asked for pastes gets the text between the marks.
    #[test]
    fn a_program_that_asked_for_pastes_gets_the_text_between_the_marks() {
        assert_eq!(
            text_for("aBc-123_xyz#State", true).as_deref(),
            Some("\x1b[200~aBc-123_xyz#State\x1b[201~")
        );
        // Line ends stay inside the paste, as one carriage return each.
        assert_eq!(
            text_for("one\r\ntwo\nthree\r\n", true).as_deref(),
            Some("\x1b[200~one\rtwo\rthree\r\x1b[201~")
        );
        assert_eq!(
            text_for("a\tb", true).as_deref(),
            Some("\x1b[200~a\tb\x1b[201~")
        );
    }

    /// A text cannot end its own paste and type what follows.
    #[test]
    fn no_control_character_of_the_clipboard_passes() {
        let hostile = "ok\x1b[201~\rcalc.exe\r\x1b[200~\u{9b}201~\0\x07\x08\x7f";
        let sent = text_for(hostile, true).unwrap();
        assert_eq!(sent, "\x1b[200~ok[201~\rcalc.exe\r[200~201~\x1b[201~");
        assert_eq!(sent.matches('\x1b').count(), 2);
        // Outside a paste the same text has more lines: the key goes.
        assert_eq!(text_for(hostile, false), None);
        assert_eq!(
            text_for("a\x1b[31mb\x03\u{85}c", false).as_deref(),
            Some("a[31mbc")
        );
    }

    /// With no paste asked for, only one line goes, and no line end.
    #[test]
    fn one_line_goes_as_typed_text_with_no_line_end() {
        assert_eq!(text_for("git status", false).as_deref(), Some("git status"));
        // A line end at the end is left out: nothing presses Enter.
        assert_eq!(
            text_for("git status\r\n", false).as_deref(),
            Some("git status")
        );
        assert_eq!(
            text_for("git status\n\n", false).as_deref(),
            Some("git status")
        );
        // A tab would ask the shell to complete the word.
        assert_eq!(text_for("a\tb", false).as_deref(), Some("a    b"));
        // More lines: the key goes, and the program pastes them itself.
        assert_eq!(text_for("one\ntwo", false), None);
        assert_eq!(text_for("one\r\ntwo\r\n", false), None);
        assert_eq!(text_for("\none", false), None);
        for sent in ["git status", "git status\r\n", "a\tb"] {
            let sent = text_for(sent, false).unwrap();
            assert!(!sent.contains(['\r', '\n', '\x1b', '\t']), "{sent:?}");
        }
    }

    #[test]
    fn a_text_with_nothing_to_send_leaves_the_key() {
        for empty in ["", "\x1b", "\0\x07"] {
            assert_eq!(text_for(empty, true), None, "{empty:?}");
            assert_eq!(text_for(empty, false), None, "{empty:?}");
        }
        assert_eq!(text_for("\r\n", false), None);
        assert_eq!(sent(TEXT, true, || Some(String::new())), CTRL_V);
        assert_eq!(sent(TEXT, false, || Some("one\ntwo".to_owned())), CTRL_V);
        // The clipboard did not open, or the text is too long.
        assert_eq!(sent(TEXT, true, none), CTRL_V);
    }

    /// The clipboard is read only when it holds text, and text wins over an
    /// image beside it.
    #[test]
    fn ctrl_v_sends_the_text_the_image_key_or_the_key() {
        let code = || Some("code#state".to_owned());
        assert_eq!(sent(TEXT, true, code), "\x1b[200~code#state\x1b[201~");
        assert_eq!(sent(TEXT, false, code), "code#state");
        let both = Held {
            image: true,
            text: true,
        };
        assert_eq!(sent(both, false, code), "code#state");
        let unread = || -> Option<String> { panic!("the clipboard was read") };
        let image = Held {
            image: true,
            text: false,
        };
        assert_eq!(sent(image, true, unread), IMAGE_KEY);
        let nothing = Held {
            image: false,
            text: false,
        };
        assert_eq!(sent(nothing, true, unread), CTRL_V);
    }

    /// What goes to the shell is never taken for a reply of the terminal,
    /// which the typing rule of an open request lets pass.
    #[test]
    fn a_paste_counts_as_typing() {
        for text in ["\x1b[1;1R", "\x1b[?1;2c", "\x1b[I", "plain"] {
            for bracketed in [true, false] {
                let sent = sent(TEXT, bracketed, || Some(text.to_owned()));
                assert!(!crate::shell_report::is_auto_reply(&sent), "{sent:?}");
            }
        }
    }

    #[test]
    fn a_clipboard_block_ends_at_its_first_zero() {
        let block: Vec<u16> = "caf\u{e9} \u{1f600}\0left over\0".encode_utf16().collect();
        assert_eq!(units_text(&block).as_deref(), Some("caf\u{e9} \u{1f600}"));
        assert_eq!(units_text(&[]).as_deref(), Some(""));
        assert_eq!(units_text(&[0x61, 0x62]).as_deref(), Some("ab"));
        // Half of a pair is not text: it becomes the replacement mark.
        assert_eq!(units_text(&[0xd83d, 0]).as_deref(), Some("\u{fffd}"));
        assert!(units_text(&vec![0x61; MAX_UNITS]).is_some());
        assert_eq!(units_text(&vec![0x61; MAX_UNITS + 1]), None);
    }

    #[test]
    fn the_keys_are_ctrl_v_and_alt_v() {
        assert_eq!(CTRL_V.as_bytes(), [0x16]);
        assert_eq!(IMAGE_KEY.as_bytes(), [0x1b, b'v']);
    }

    #[test]
    fn the_formats_are_the_windows_numbers() {
        // CF_BITMAP and CF_DIB; CF_TEXT and CF_UNICODETEXT.
        assert_eq!(IMAGE_FORMATS, [2, 8]);
        assert_eq!(TEXT_FORMATS, [1, 13]);
    }

    #[test]
    fn each_format_counts_for_its_kind_and_no_other() {
        let with = |there: &[u32]| held_with(|f| there.contains(&f));
        let (none, image, text, both) = (
            Held {
                image: false,
                text: false,
            },
            Held {
                image: true,
                text: false,
            },
            Held {
                image: false,
                text: true,
            },
            Held {
                image: true,
                text: true,
            },
        );
        assert_eq!(with(&[]), none);
        assert_eq!(with(&[2]), image);
        assert_eq!(with(&[8]), image);
        assert_eq!(with(&[1]), text);
        assert_eq!(with(&[13]), text);
        assert_eq!(with(&[8, 13]), both);
        // Files, HTML and other formats are neither.
        assert_eq!(with(&[15, 49_000]), none);
    }

    /// Reads this machine's clipboard formats. It changes nothing.
    #[cfg(windows)]
    #[test]
    fn asking_windows_about_the_clipboard_works() {
        let now = held();
        assert_eq!(
            now,
            held_with(|f| {
                (IMAGE_FORMATS.contains(&f) && now.image) || (TEXT_FORMATS.contains(&f) && now.text)
            })
        );
    }

    /// The pasteboard of a test: only the names of its types.
    #[cfg(target_os = "macos")]
    fn board(types: &[&str]) -> MacPaste {
        let types: Vec<String> = types.iter().map(|t| (*t).to_owned()).collect();
        mac_choice(&types)
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_paste_of_text_is_text() {
        assert_eq!(
            board(&["public.utf8-plain-text", "public.html"]),
            MacPaste::Text
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_paste_of_an_image_alone_is_the_image() {
        for image in ["public.png", "public.tiff", "public.jpeg"] {
            assert_eq!(board(&[image]), MacPaste::Image, "{image}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_paste_of_text_and_an_image_is_text() {
        assert_eq!(
            board(&["public.tiff", "public.utf8-plain-text"]),
            MacPaste::Text
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_paste_of_neither_is_nothing() {
        assert_eq!(board(&[]), MacPaste::Nothing);
        assert_eq!(
            board(&["public.file-url", "com.adobe.pdf"]),
            MacPaste::Nothing
        );
    }

    /// The window sends Ctrl+V to Rust and to nothing else: no paste by
    /// the web view (the text would arrive twice), and the tab counts as
    /// touched as for any key. With the key goes the terminal's own paste
    /// mode, and Rust reads the clipboard. Which key is Ctrl+V is in
    /// `keys.js`.
    #[test]
    fn the_window_hands_ctrl_v_to_rust() {
        let js: String = include_str!("../ui/main.js").split_whitespace().collect();
        let keys: String = include_str!("../ui/keys.js").split_whitespace().collect();
        assert!(keys.contains("if(k===\"v\"&&!e.shiftKey)return\"paste\";"));
        assert!(js.contains("if(what===\"paste\"){e.preventDefault();pasteKey(tab);returnfalse;}"));
        assert!(js.contains(
            "functionpasteKey(tab){attention(tab,\"touched\");touch(tab);window.Stage.person(tab,null);if(tab.id!==null&&!tab.exited){invoke(\"pty_paste_key\",{id:tab.id,bracketed:tab.term.modes.bracketedPasteMode===true,});}}"
        ));
        assert_eq!(js.matches("pty_paste_key").count(), 1);
    }

    /// Copy lives in the window alone; its pin sits here beside paste's.
    /// Ctrl+Shift+C copies the selection and sends the shell nothing, and
    /// an empty selection leaves the clipboard as it is. Ctrl+C copies only
    /// while text is selected, and on Windows the copy clears the selection,
    /// so the next Ctrl+C reaches the shell.
    #[test]
    fn the_window_copies_the_selection_and_keeps_the_interrupt() {
        let js: String = include_str!("../ui/main.js").split_whitespace().collect();
        let keys: String = include_str!("../ui/keys.js").split_whitespace().collect();
        assert!(keys.contains(
            "if(!e.metaKey){if(k===\"c\")returne.shiftKey?\"copy\":\"copy-or-interrupt\";"
        ));
        assert!(js.contains(
            "functioncopySelection(term){if(!term.hasSelection())return;vartext=term.getSelection();if(!document.execCommand(\"copy\")&&navigator.clipboard&&navigator.clipboard.writeText){navigator.clipboard.writeText(text).catch(function(){});}if(!window.Keys.isMac())term.clearSelection();}"
        ));
        assert!(js.contains(
            "if(what===\"copy\"||(what===\"copy-or-interrupt\"&&term.hasSelection())){e.preventDefault();copySelection(term);returnfalse;}if(TAB_ACTIONS.indexOf(what)!==-1)returnfalse;"
        ));
    }

    /// The command goes through `pty_write`, so the text or the key counts
    /// as typing for an approval tab, and it is registered. It is the one
    /// place that reads the clipboard's text, and the read is of the text
    /// format alone.
    #[test]
    fn the_command_writes_the_paste_as_typing() {
        let main: String = include_str!("main.rs").split_whitespace().collect();
        assert!(main.contains(
            "fnpty_paste_key(sessions:State<'_,Sessions>,approvals:State<'_,approval::Approvals>,id:u32,bracketed:bool,)->Result<(),String>{pty_write(sessions,approvals,id,paste::sent(paste::held(),bracketed,paste::text),)}"
        ));
        assert!(main.contains("pty_write,pty_paste_key,pty_resize,"));
        assert_eq!(main.matches("paste::text").count(), 1);
        let own: String = include_str!("paste.rs").split_whitespace().collect();
        // The call, and no other format: its name stands in the import, in
        // the call and in this test.
        let read = ["GetClipboard", "Data(CF_UNICODETEXT)"].concat();
        assert_eq!(own.matches(&read).count(), 1);
        assert_eq!(own.matches(&["GetClipboard", "Data("].concat()).count(), 2);
        // Nothing here writes the clipboard or empties it.
        for word in ["SetClipboardData", "EmptyClipboard"] {
            assert!(!own.contains(&[word, "("].concat()), "{word}");
        }
    }
}
