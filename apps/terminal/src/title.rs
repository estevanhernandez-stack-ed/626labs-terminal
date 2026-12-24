//! What a tab shows as its name. A program in a tab can set the terminal
//! title (OSC 0 or 2), and xterm hands that text to the window. Claude Code
//! sets it to a state glyph and a short name for the session:
//!
//! - `◐ Fix the build` or `◑ Fix the build` while the session works
//! - `✳ Fix the build` when the turn ended
//! - `✳ Claude Code` before the session has a name
//!
//! The title is text from a program, so it is treated as untrusted: one
//! line of plain text with a length limit. A tab always keeps a name that
//! the person can place: with no usable title, it shows the folder's name.

use serde::Serialize;

/// The longest title a tab shows, in characters. The tab bar cuts the rest
/// with an ellipsis anyway; this keeps the tooltip short too.
pub const MAX_TITLE_CHARS: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TabTitle {
    /// The text for the tab.
    pub text: String,
    /// The program in the tab says that it is at work.
    pub working: bool,
    /// `text` came from the program, not from the folder.
    pub named: bool,
}

/// Glyphs that Claude Code puts first while a session works.
fn is_working_glyph(c: char) -> bool {
    matches!(c, '\u{25D0}'..='\u{25D3}' | '\u{2800}'..='\u{28FF}')
}

/// Glyphs that Claude Code puts first when a session does not work.
fn is_idle_glyph(c: char) -> bool {
    matches!(
        c,
        '\u{2733}' | '\u{2731}' | '\u{2736}' | '\u{273B}' | '\u{273D}' | '\u{2722}'
    )
}

/// The last part of a folder path, as the tab's fallback name.
pub fn folder_name(folder: &str) -> String {
    #[cfg(windows)]
    let mut parts = folder.split(['\\', '/']);
    // On Unix a backslash is a plain character of a name.
    #[cfg(not(windows))]
    let mut parts = folder.split('/');
    parts.rfind(|p| !p.is_empty()).unwrap_or(folder).to_owned()
}

/// A title that names a program and not a piece of work: a shell sets its
/// own path, and Claude Code sets its product name before the session has
/// a name.
fn is_program_name(text: &str) -> bool {
    let lower = text.to_lowercase();
    let b = text.as_bytes();
    let drive_path = b.len() >= 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    drive_path
        || text.starts_with('\\')
        || text.starts_with('/')
        || lower.ends_with(".exe")
        || matches!(
            lower.as_str(),
            "claude" | "claude code" | "pwsh" | "powershell" | "cmd" | "windows powershell"
        )
}

/// One line of plain text: no control, invisible or text-direction
/// character, single spaces, at most [`MAX_TITLE_CHARS`] characters.
fn plain(raw: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in raw.chars() {
        if c.is_control() || pipe::text::is_hidden(c) {
            continue;
        }
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    if out.chars().count() > MAX_TITLE_CHARS {
        let mut cut: String = out.chars().take(MAX_TITLE_CHARS - 1).collect();
        cut.truncate(cut.trim_end().len());
        cut.push('\u{2026}');
        return cut;
    }
    out
}

/// The tab's name for the title `raw` that the program in it set, in the
/// folder `folder`.
pub fn tab_title(raw: &str, folder: &str) -> TabTitle {
    let cleaned = plain(raw);
    let mut chars = cleaned.chars();
    let first = chars.next();
    let (working, rest) = match first {
        Some(c) if is_working_glyph(c) => (true, chars.as_str()),
        Some(c) if is_idle_glyph(c) => (false, chars.as_str()),
        _ => (false, cleaned.as_str()),
    };
    let name = rest.trim();
    if name.is_empty() || is_program_name(name) {
        return TabTitle {
            text: folder_name(folder),
            working,
            named: false,
        };
    }
    TabTitle {
        text: name.to_owned(),
        working,
        named: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    const FOLDER: &str = r"C:\Users\me\Projects\my-app";
    #[cfg(not(windows))]
    const FOLDER: &str = "/Users/someone/Projects/my-app";

    fn t(raw: &str) -> TabTitle {
        tab_title(raw, FOLDER)
    }

    #[test]
    fn a_session_title_gives_the_name_and_the_state() {
        // The three shapes seen from Claude Code 2.1.353.
        for (raw, text, working) in [
            ("\u{25D0} Fix the build", "Fix the build", true),
            ("\u{25D1} Fix the build", "Fix the build", true),
            ("\u{2733} Fix the build", "Fix the build", false),
            ("\u{280B} Fix the build", "Fix the build", true),
            ("Fix the build", "Fix the build", false),
        ] {
            assert_eq!(
                t(raw),
                TabTitle {
                    text: text.to_owned(),
                    working,
                    named: true
                },
                "{raw:?}"
            );
        }
    }

    #[test]
    fn a_program_name_falls_back_to_the_folder() {
        for raw in [
            "",
            "   ",
            "\u{2733}",
            "\u{2733} Claude Code",
            "Claude Code",
            "claude",
            r"C:\Program Files\PowerShell\7\pwsh.EXE",
            r"C:\WINDOWS\system32\cmd.exe",
            "pwsh.exe",
            "/usr/bin/bash",
            r"\\server\share\tool",
            "D:/tools/thing",
            "Windows PowerShell",
        ] {
            let got = t(raw);
            assert_eq!(got.text, "my-app", "{raw:?}");
            assert!(!got.named, "{raw:?}");
            assert!(!got.working, "{raw:?}");
        }
    }

    #[test]
    fn a_session_with_no_name_yet_keeps_the_folder_and_shows_the_state() {
        assert_eq!(
            t("\u{25D0} Claude Code"),
            TabTitle {
                text: "my-app".to_owned(),
                working: true,
                named: false
            }
        );
    }

    #[test]
    fn two_tabs_in_one_folder_can_differ() {
        assert_ne!(
            t("\u{25D0} Fix the build").text,
            t("\u{25D0} Write the guide").text
        );
    }

    #[test]
    fn a_title_is_one_line_of_plain_text() {
        for (raw, text) in [
            ("a\nb", "ab"),
            ("a\r\nb", "ab"),
            ("a\tb", "ab"),
            ("a   b", "a b"),
            ("  a b  ", "a b"),
            ("a\u{1b}[31mb", "a[31mb"),
            ("a\u{7}b", "ab"),
            ("a\u{202E}b", "ab"),
            ("a\u{200B}b", "ab"),
            ("\u{FEFF}name", "name"),
            ("<b>bold</b>", "<b>bold</b>"),
            ("Fix the I/O bug", "Fix the I/O bug"),
            (r"Rename a\b to c", r"Rename a\b to c"),
        ] {
            assert_eq!(t(raw).text, text, "{raw:?}");
        }
    }

    #[test]
    fn a_hidden_character_cannot_hide_a_state_glyph_or_a_program_name() {
        assert!(t("\u{200B}\u{25D0} Fix").working);
        assert!(!t("Claude\u{200B} Code").named);
    }

    #[test]
    fn a_long_title_is_cut() {
        let long = "word ".repeat(40);
        let got = t(&long).text;
        assert!(got.chars().count() <= MAX_TITLE_CHARS);
        assert!(got.starts_with("word word"));
        assert!(got.ends_with('\u{2026}'));
        assert!(!got.contains(" \u{2026}"));
        let exact = "a".repeat(MAX_TITLE_CHARS);
        assert_eq!(t(&exact).text, exact);
        let over = "a".repeat(MAX_TITLE_CHARS + 1);
        assert_eq!(t(&over).text.chars().count(), MAX_TITLE_CHARS);
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_name_is_the_last_part_of_a_unix_path() {
        for (folder, name) in [
            ("/Users/you/Projects/app", "app"),
            ("/Users/you/Projects/app/", "app"),
            ("/Users/you//app//", "app"),
            (r"/Users/you/a\b", r"a\b"),
            ("solo", "solo"),
            ("/", "/"),
            ("", ""),
        ] {
            assert_eq!(folder_name(folder), name, "{folder:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_folder_name_is_the_last_part() {
        for (folder, name) in [
            (r"C:\Users\me\Projects\my-app", "my-app"),
            (r"C:\Users\me\Projects\my-app\", "my-app"),
            ("C:/a/b", "b"),
            ("solo", "solo"),
            (r"C:\", "C:"),
            ("", ""),
        ] {
            assert_eq!(folder_name(folder), name, "{folder:?}");
        }
    }
}
