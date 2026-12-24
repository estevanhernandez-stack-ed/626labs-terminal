//! The "Open a Markdown file" dialog: the Windows file dialog, owned by the
//! Terminal's window.
//!
//! The dialog only gives a path. The file is opened by `doc::open`, with
//! every check, like a path from any other place: the filter in the dialog
//! is a help for the person, not a rule.

// The Windows dialog is the only caller until item 6 of the macOS port list
// adds the macOS open panel.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// The dialog's title.
pub const TITLE: &str = "Open a Markdown file";
/// The filter, as the dialog wants it: a name, then the patterns.
pub const FILTER: [&str; 2] = ["Markdown and Mermaid files", "*.md;*.markdown;*.mmd"];
/// Room for the path that comes back, in UTF-16 units.
const PATH_UNITS: usize = 4096;

/// One dialog at a time.
static OPEN: AtomicBool = AtomicBool::new(false);

struct Guard;

impl Guard {
    fn take() -> Option<Guard> {
        OPEN.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| Guard)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        OPEN.store(false, Ordering::SeqCst);
    }
}

/// Text as the dialog reads it: UTF-16 with a zero at the end. A zero
/// inside the text would end it early, so such text is refused.
fn wide(text: &str) -> Option<Vec<u16>> {
    if text.contains('\0') {
        return None;
    }
    Some(text.encode_utf16().chain(std::iter::once(0)).collect())
}

/// The filter: each part ends with a zero, and one more zero ends the list.
fn wide_filter() -> Vec<u16> {
    let mut out = Vec::new();
    for part in FILTER {
        out.extend(part.encode_utf16());
        out.push(0);
    }
    out.push(0);
    out
}

/// The path in the dialog's answer: the units before the first zero.
fn answer(units: &[u16]) -> Option<PathBuf> {
    let len = units.iter().position(|u| *u == 0)?;
    if len == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16(&units[..len]).ok()?))
}

/// Shows the dialog and waits. `owner` is the window handle (0 for none)
/// and `start` the folder the dialog opens in. Nothing when the person
/// cancels, when a dialog is open already, or when the dialog fails.
#[cfg(windows)]
pub fn ask(owner: isize, start: Option<&Path>) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_DONTADDTORECENT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY,
        OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let _one = Guard::take()?;
    let title = wide(TITLE)?;
    let filter = wide_filter();
    let start = start.and_then(|p| p.to_str()).and_then(wide);
    let mut file = vec![0u16; PATH_UNITS];

    // SAFETY: OPENFILENAMEW is plain data and all zero is its empty form.
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner as _;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = file.as_mut_ptr();
    ofn.nMaxFile = file.len() as u32;
    ofn.lpstrInitialDir = start.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
    ofn.lpstrTitle = title.as_ptr();
    // NOCHANGEDIR: the Terminal's own current folder stays as it is.
    ofn.Flags = OFN_EXPLORER
        | OFN_FILEMUSTEXIST
        | OFN_PATHMUSTEXIST
        | OFN_NOCHANGEDIR
        | OFN_HIDEREADONLY
        | OFN_DONTADDTORECENT;

    // SAFETY: every pointer in `ofn` is to a buffer that lives to the end
    // of this function, each text ends with a zero, and `nMaxFile` is the
    // length of `file`. The call returns when the dialog closes.
    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    answer(&file)
}

#[cfg(not(windows))]
pub fn ask(_owner: isize, _start: Option<&Path>) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // No test here calls `ask`: it opens a window and waits for a person.

    #[test]
    fn the_filter_shows_the_three_types_and_ends_as_the_dialog_wants() {
        let units = wide_filter();
        let text = String::from_utf16(&units).unwrap();
        assert_eq!(
            text,
            "Markdown and Mermaid files\0*.md;*.markdown;*.mmd\0\0"
        );
        let mut shown: Vec<String> = FILTER[1]
            .split(';')
            .map(|p| p.trim_start_matches('*').to_owned())
            .collect();
        let mut opened: Vec<String> = mdrender::FILE_TYPES.iter().map(|t| t.to_string()).collect();
        shown.sort();
        opened.sort();
        assert_eq!(shown, opened);
    }

    #[test]
    fn text_for_the_dialog_ends_with_a_zero_and_holds_none() {
        assert_eq!(wide("ab").unwrap(), [97, 98, 0]);
        assert_eq!(wide(TITLE).unwrap().iter().filter(|u| **u == 0).count(), 1);
        assert!(wide("a\0b").is_none());
    }

    #[test]
    fn the_answer_is_the_text_before_the_first_zero() {
        let mut units: Vec<u16> = "C:\\work\\pl\u{e4}n.md".encode_utf16().collect();
        units.extend([0, 120, 121, 0]);
        assert_eq!(
            answer(&units),
            Some(PathBuf::from("C:\\work\\pl\u{e4}n.md"))
        );
        // Nothing picked, no end, or text that is not UTF-16.
        assert_eq!(answer(&[0, 0, 0]), None);
        assert_eq!(answer(&[97, 98]), None);
        assert_eq!(answer(&[0xd800, 0]), None);
    }

    #[test]
    fn only_one_dialog_is_open_at_a_time() {
        let first = Guard::take();
        assert!(first.is_some());
        assert!(Guard::take().is_none());
        drop(first);
        assert!(Guard::take().is_some());
    }
}
