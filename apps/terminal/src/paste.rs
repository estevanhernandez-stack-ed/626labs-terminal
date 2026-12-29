//! Paste in a tab, with a screenshot on the clipboard.
//!
//! On Windows the key is Ctrl+V.
//!
//! The Terminal has no paste of its own: Ctrl+V goes to the program in the
//! tab as the Ctrl+V key, and the program pastes (PowerShell reads the
//! clipboard itself). Claude Code takes an image from the clipboard on
//! another key on Windows, Alt+V, which nobody finds by chance.
//!
//! So when the clipboard holds an image and no text, Ctrl+V goes on as
//! Alt+V. The program reads the clipboard itself; the Terminal never reads
//! the image, keeps no copy of it and writes no file. With text on the
//! clipboard, or with nothing, Ctrl+V goes on as before.
//!
//! On macOS the key is Cmd+V, which is the system's paste and not a byte
//! for the shell. So the choice is another one: text is pasted by the
//! window as xterm.js pastes it, an image alone sends the shell Ctrl+V
//! (Claude Code's key for a clipboard image on macOS), and with neither
//! nothing happens. The Terminal asks the general pasteboard which types
//! are there and never reads an image's bytes.

/// What Ctrl+V has always sent: the Ctrl+V key.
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
    /// touched as for any key. Which key is Ctrl+V is in `keys.js`.
    #[test]
    fn the_window_hands_ctrl_v_to_rust() {
        let js: String = include_str!("../ui/main.js").split_whitespace().collect();
        let keys: String = include_str!("../ui/keys.js").split_whitespace().collect();
        assert!(keys.contains("if(k===\"v\"&&!e.shiftKey)return\"paste\";"));
        assert!(js.contains("if(what===\"paste\"){e.preventDefault();pasteKey(tab);returnfalse;}"));
        assert!(js.contains(
            "functionpasteKey(tab){attention(tab,\"touched\");touch(tab);window.Stage.person(tab,null);if(tab.id!==null&&!tab.exited){invoke(\"pty_paste_key\",{id:tab.id});}}"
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

    /// The command goes through `pty_write`, so the key counts as typing
    /// for an approval tab, and it is registered.
    #[test]
    fn the_command_writes_the_key_as_typing() {
        let main: String = include_str!("main.rs").split_whitespace().collect();
        assert!(main.contains(
            "fnpty_paste_key(sessions:State<'_,Sessions>,approvals:State<'_,approval::Approvals>,id:u32,)->Result<(),String>{pty_write(sessions,approvals,id,paste::key_for(paste::held()).to_owned(),)}"
        ));
        assert!(main.contains("pty_write,pty_paste_key,pty_resize,"));
    }
}
