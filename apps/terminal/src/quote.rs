//! "Quote to tab": pieces of a file from the Markdown panel, put into the
//! prompt of the tab's shell for the person to send.
//!
//! The text comes from a file, and a file can hold anything. So this
//! module makes every byte that goes to the shell, and the window sends
//! only the pieces:
//!
//! - **No control character from a quote, a comment or a path reaches the
//!   shell.** A line end splits the text into lines; a tab becomes spaces;
//!   every other control character is left out, and so are the characters
//!   that change the order in which a line shows.
//! - **Nothing here presses Enter.** A program that asked for pastes
//!   (bracketed paste, as Claude Code does) gets the quote with its lines,
//!   inside the two paste marks, where a line end is text. Any other
//!   program gets one line with no line end in it.
//! - **Every line starts with a bar.** A shell refuses a line that starts
//!   with `|`. So if a program left paste mode on when it went away, and
//!   the lines reach a shell prompt after all, the shell runs none of
//!   them. That holds for zsh and bash too (`quote/unix_tests.rs`).
//! - **On macOS the first line of a paste starts with two bars, `| | `.**
//!   bash 3.2, the bash of macOS, has no bracketed paste: the start mark
//!   leaves `00~` in front of the first line. One bar would then make a
//!   pipe, and the shell would run the first word of the file's path. Two
//!   bars with a space are refused with anything in front of them.
//!
//! The person reads the text in the prompt and presses Enter, or not.

use serde::{Deserialize, Serialize};

pub const MAX_QUOTES: usize = 20;
/// The most characters in one quote.
pub const MAX_TEXT: usize = 2000;
/// The most characters in one comment.
pub const MAX_COMMENT: usize = 500;
/// The most characters in one path.
pub const MAX_PATH: usize = 1024;

/// What starts and ends a paste for a program that asked for pastes.
pub const PASTE_START: &str = "\x1b[200~";
pub const PASTE_END: &str = "\x1b[201~";
/// A line end inside a paste, as a terminal sends it.
const LINE_END: char = '\r';

/// One piece from the window.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Quote {
    pub path: String,
    /// The line where the first block of the piece starts, when known.
    pub first: Option<u32>,
    /// The line where its last block starts, when known.
    pub last: Option<u32>,
    pub text: String,
    #[serde(default)]
    pub comment: Option<String>,
}

/// How the text went in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Form {
    /// With its lines, as a paste.
    Lines,
    /// As one line: the program did not ask for pastes.
    Line,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Made {
    pub text: String,
    pub form: Form,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Nothing,
    TooMany,
    TextTooLong,
    CommentTooLong,
    NoText,
    NoPath,
}

impl Refusal {
    pub fn message(self) -> &'static str {
        match self {
            Refusal::Nothing => "There is nothing to quote.",
            Refusal::TooMany => "That is too many quotes (20 at most).",
            Refusal::TextTooLong => "A quote is too long (2,000 characters at most).",
            Refusal::CommentTooLong => "A comment is too long (500 characters at most).",
            Refusal::NoText => "A quote has no text.",
            Refusal::NoPath => "A quote has no file path.",
        }
    }
}

/// True for a character that ends a line.
fn ends_line(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{0b}' | '\u{0c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// True for a character that must not go to a shell: a control character,
/// or one that has no shape and changes how the line reads (the marks that
/// turn the direction of text, the joiners with no width, the tag block).
fn left_out(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{61c}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}'
        )
}

/// The text as clean lines: no control character in any of them, no blank
/// line at the start or the end, and one blank line at most between two
/// others.
pub fn lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut chars = text.chars().peekable();
    let push = |line: &mut String, out: &mut Vec<String>| {
        let done = line.trim_end().to_owned();
        line.clear();
        let blank = done.is_empty();
        // No blank line first, and no second blank line in a row.
        if blank && out.last().is_none_or(|l| l.is_empty()) {
            return;
        }
        out.push(done);
    };
    while let Some(c) = chars.next() {
        if ends_line(c) {
            // CR LF is one line end.
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            push(&mut line, &mut out);
        } else if c == '\t' {
            line.push_str("    ");
        } else if c == '\u{a0}' {
            line.push(' ');
        } else if !left_out(c) {
            line.push(c);
        }
    }
    push(&mut line, &mut out);
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out
}

/// The text as one clean line: its lines with one space between them.
fn one_line(text: &str) -> String {
    lines(text)
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The path as the prompt shows it: from the tab's folder when the file is
/// under it, with `/` between the parts, and whole when it is not.
fn shown_path(folder: Option<&str>, path: &str) -> String {
    let path = one_line(path);
    let Some(folder) = folder.map(one_line).filter(|f| !f.is_empty()) else {
        return path;
    };
    let folder = folder.trim_end_matches(['\\', '/']);
    let under = path.len() > folder.len() + 1
        && path.is_char_boundary(folder.len())
        && path[..folder.len()].eq_ignore_ascii_case(folder)
        && matches!(path.as_bytes()[folder.len()], b'\\' | b'/');
    if under {
        path[folder.len() + 1..].replace('\\', "/")
    } else {
        path
    }
}

/// Where a piece came from: the path, and the lines when they are known.
fn place(folder: Option<&str>, quote: &Quote) -> String {
    let path = shown_path(folder, &quote.path);
    match (quote.first, quote.last) {
        (Some(a), Some(b)) if a >= 1 && b > a => format!("{path}, lines {a} to {b}"),
        (Some(a), _) if a >= 1 => format!("{path}, line {a}"),
        _ => path,
    }
}

/// Makes the text for the shell. `bracketed` says that the program in the
/// tab asked for pastes; only then does the text hold a line end, and only
/// between the two paste marks.
pub fn build(folder: Option<&str>, quotes: &[Quote], bracketed: bool) -> Result<Made, Refusal> {
    if quotes.is_empty() {
        return Err(Refusal::Nothing);
    }
    if quotes.len() > MAX_QUOTES {
        return Err(Refusal::TooMany);
    }
    // The sizes first, before any work on the text.
    for q in quotes {
        if q.text.chars().count() > MAX_TEXT {
            return Err(Refusal::TextTooLong);
        }
        if q.comment.as_deref().unwrap_or("").chars().count() > MAX_COMMENT {
            return Err(Refusal::CommentTooLong);
        }
        if q.path.chars().count() > MAX_PATH {
            return Err(Refusal::NoPath);
        }
    }
    let mut rows: Vec<String> = Vec::new();
    let mut flat: Vec<String> = Vec::new();
    for q in quotes {
        let text = lines(&q.text);
        if text.is_empty() {
            return Err(Refusal::NoText);
        }
        if one_line(&q.path).is_empty() {
            return Err(Refusal::NoPath);
        }
        let place = place(folder, q);
        let comment = one_line(q.comment.as_deref().unwrap_or(""));
        if bracketed {
            if !rows.is_empty() {
                rows.push("|".to_owned());
            }
            rows.push(format!("| {place}:"));
            for line in &text {
                rows.push(if line.is_empty() {
                    "| >".to_owned()
                } else {
                    format!("| > {line}")
                });
            }
            if !comment.is_empty() {
                rows.push(format!("| {comment}"));
            }
        } else {
            let words = one_line(&q.text);
            flat.push(if comment.is_empty() {
                format!("| {place}: \"{words}\"")
            } else {
                format!("| {place}: \"{words}\" {comment}")
            });
        }
    }
    if bracketed {
        if cfg!(unix) {
            rows[0].insert_str(0, "| ");
        }
        let mut text = String::from(PASTE_START);
        for row in &rows {
            text.push_str(row);
            text.push(LINE_END);
        }
        text.push_str(PASTE_END);
        Ok(Made {
            text,
            form: Form::Lines,
        })
    } else {
        let mut text = flat.join(" ");
        text.push(' ');
        Ok(Made {
            text,
            form: Form::Line,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quote(
        path: &str,
        first: Option<u32>,
        last: Option<u32>,
        text: &str,
        comment: &str,
    ) -> Quote {
        Quote {
            path: path.to_owned(),
            first,
            last,
            text: text.to_owned(),
            comment: if comment.is_empty() {
                None
            } else {
                Some(comment.to_owned())
            },
        }
    }

    /// The rows of a paste: the text between the two marks, cut at the line
    /// ends. Fails when the marks are not at the two ends, or are there
    /// more than once.
    fn rows(made: &Made) -> Vec<String> {
        assert_eq!(made.form, Form::Lines);
        let inner = made
            .text
            .strip_prefix(PASTE_START)
            .and_then(|t| t.strip_suffix(PASTE_END))
            .expect("the marks are at the two ends");
        assert!(!inner.contains('\x1b'), "no mark inside the paste");
        assert!(
            inner.ends_with('\r'),
            "the last row ends, so the cursor is on a new line"
        );
        inner[..inner.len() - 1]
            .split('\r')
            .map(str::to_owned)
            .collect()
    }

    #[cfg(windows)]
    #[test]
    fn a_paste_holds_the_place_the_lines_and_the_comment() {
        let made = build(
            Some(r"C:\work"),
            &[quote(
                r"C:\work\docs\plan.md",
                Some(12),
                Some(14),
                "The first line.\r\nThe second line.",
                "Make this shorter.",
            )],
            true,
        )
        .unwrap();
        assert_eq!(
            made.text,
            "\x1b[200~| docs/plan.md, lines 12 to 14:\r| > The first line.\r| > The second line.\r| Make this shorter.\r\x1b[201~"
        );
    }

    #[cfg(windows)]
    #[test]
    fn several_quotes_make_one_paste_with_a_bar_between_them() {
        let made = build(
            Some(r"C:\work"),
            &[
                quote(r"C:\work\a.md", Some(3), Some(3), "one", "first"),
                quote(r"C:\work\b.md", None, None, "two", ""),
                quote(r"C:\work\a.md", Some(9), None, "three\n\nfour", "last"),
            ],
            true,
        )
        .unwrap();
        assert_eq!(
            rows(&made),
            [
                "| a.md, line 3:",
                "| > one",
                "| first",
                "|",
                "| b.md:",
                "| > two",
                "|",
                "| a.md, line 9:",
                "| > three",
                "| >",
                "| > four",
                "| last",
            ]
        );
    }

    #[test]
    fn without_paste_mode_the_text_is_one_line_with_no_line_end() {
        let made = build(
            Some(r"C:\work"),
            &[
                quote(
                    r"C:\work\a.md",
                    Some(3),
                    Some(5),
                    "one\r\ntwo\n\n  three",
                    "why",
                ),
                quote(r"C:\work\b.md", Some(8), Some(8), "four", ""),
            ],
            false,
        )
        .unwrap();
        assert_eq!(made.form, Form::Line);
        assert_eq!(
            made.text,
            "| a.md, lines 3 to 5: \"one two three\" why | b.md, line 8: \"four\" "
        );
        assert!(!made.text.chars().any(char::is_control));
    }

    /// The rule that matters most. Every control character there is, and
    /// every character this module leaves out, in the text, the comment
    /// and the path at once.
    #[test]
    fn no_control_character_from_a_file_reaches_the_shell() {
        // The test's own list, so it does not lean on the code it checks:
        // every control character, and each mark with no shape.
        let planted: Vec<char> = (0u32..=0x1f)
            .chain(0x7f..=0x9f)
            .chain([
                0xad, 0x61c, 0x180e, 0x200b, 0x200c, 0x200d, 0x200e, 0x200f, 0x202a, 0x202b,
                0x202c, 0x202d, 0x202e, 0x2028, 0x2029, 0x2060, 0x2066, 0x2067, 0x2068, 0x2069,
                0x206f, 0xfeff, 0xfff9, 0xfffa, 0xfffb, 0xe0001, 0xe0020, 0xe007f,
            ])
            .map(|c| char::from_u32(c).unwrap())
            .collect();
        let mut hostile = String::new();
        for c in &planted {
            hostile.push('a');
            hostile.push(*c);
        }
        // What a file would hold to end the paste early and run a line.
        hostile.push_str("\n\x1b[201~\rcalc.exe\r\x1b[200~");
        let q = quote(
            &format!("C:\\x{hostile}.md"),
            Some(1),
            Some(2),
            &hostile,
            &hostile,
        );

        let plain = build(None, std::slice::from_ref(&q), false).unwrap();
        assert!(
            !plain.text.chars().any(char::is_control),
            "one line: no control character at all"
        );
        assert!(!plain.text.chars().any(|c| planted.contains(&c)));

        let paste = build(None, std::slice::from_ref(&q), true).unwrap();
        // The two marks are the Terminal's own, once each, at the two ends.
        assert_eq!(paste.text.matches('\x1b').count(), 2);
        for row in rows(&paste) {
            assert!(!row.chars().any(char::is_control), "{row:?}");
            assert!(!row.chars().any(|c| planted.contains(&c)), "{row:?}");
            // And each row is one that a shell refuses.
            assert!(row == "|" || row.starts_with("| "), "{row:?}");
        }
        // The words of the attack are still there, as words.
        assert!(paste.text.contains("| > [201~"));
        assert!(paste.text.contains("| > calc.exe"));
    }

    #[test]
    fn the_only_line_ends_are_inside_a_paste_the_program_asked_for() {
        let q = quote(
            r"C:\a.md",
            Some(1),
            Some(1),
            "one\ntwo\rthree\u{2028}four\u{85}five\u{0b}six\u{0c}seven",
            "",
        );
        let plain = build(None, std::slice::from_ref(&q), false).unwrap();
        assert!(!plain.text.contains(['\r', '\n']));
        assert_eq!(
            plain.text,
            "| C:\\a.md, line 1: \"one two three four five six seven\" "
        );
        let paste = build(None, std::slice::from_ref(&q), true).unwrap();
        assert!(!paste.text.contains('\n'));
        assert_eq!(rows(&paste).len(), 8);
    }

    #[test]
    fn lines_are_cleaned_and_blank_ones_are_few() {
        assert_eq!(
            lines("\n\n  a\t b  \r\n\r\n\r\n\r\nc\u{a0}d\n\n"),
            ["  a     b", "", "c d"]
        );
        assert_eq!(lines("x\u{202e}y\u{200b}z"), ["xyz"]);
        assert!(lines(" \n\t\n\u{200b}").is_empty());
        // A tab is spaces, so it cannot ask a shell to complete a word.
        assert!(!lines("a\tb").concat().contains('\t'));
    }

    #[test]
    fn the_path_is_short_under_the_tab_folder_and_whole_outside_it() {
        assert_eq!(
            shown_path(Some(r"C:\work"), r"C:\work\docs\plan.md"),
            "docs/plan.md"
        );
        assert_eq!(shown_path(Some(r"c:\WORK\"), r"C:\work\plan.md"), "plan.md");
        assert_eq!(
            shown_path(Some(r"C:\work"), r"C:\workshop\plan.md"),
            r"C:\workshop\plan.md"
        );
        assert_eq!(
            shown_path(Some(r"C:\work"), r"D:\other\plan.md"),
            r"D:\other\plan.md"
        );
        assert_eq!(shown_path(None, r"C:\work\plan.md"), r"C:\work\plan.md");
        assert_eq!(shown_path(Some(""), r"C:\work\plan.md"), r"C:\work\plan.md");
        assert_eq!(shown_path(Some(r"C:\work"), r"C:\work"), r"C:\work");
        // A folder name with a letter of more than one byte.
        assert_eq!(
            shown_path(Some("C:\\caf\u{e9}"), "C:\\caf\u{e9}\\a.md"),
            "a.md"
        );
        assert_eq!(
            shown_path(Some("C:\\caf\u{e9}"), "C:\\cafe\u{301}x\\a.md"),
            "C:\\cafe\u{301}x\\a.md"
        );
    }

    #[test]
    fn the_place_names_lines_only_when_they_make_sense() {
        let at = |first, last| place(None, &quote("a.md", first, last, "x", ""));
        assert_eq!(at(Some(4), Some(9)), "a.md, lines 4 to 9");
        assert_eq!(at(Some(4), Some(4)), "a.md, line 4");
        assert_eq!(at(Some(4), None), "a.md, line 4");
        assert_eq!(at(Some(9), Some(4)), "a.md, line 9");
        assert_eq!(at(Some(0), Some(4)), "a.md");
        assert_eq!(at(None, Some(4)), "a.md");
        assert_eq!(at(None, None), "a.md");
    }

    #[test]
    fn what_is_too_much_or_empty_is_refused_with_a_sentence() {
        let ok = quote("a.md", None, None, "x", "");
        assert_eq!(build(None, &[], true), Err(Refusal::Nothing));
        assert_eq!(
            build(None, &vec![ok.clone(); MAX_QUOTES + 1], true),
            Err(Refusal::TooMany)
        );
        assert!(build(None, &vec![ok.clone(); MAX_QUOTES], true).is_ok());
        let long = "x".repeat(MAX_TEXT + 1);
        assert_eq!(
            build(None, &[quote("a.md", None, None, &long, "")], true),
            Err(Refusal::TextTooLong)
        );
        assert!(build(None, &[quote("a.md", None, None, &long[1..], "")], true).is_ok());
        let long = "x".repeat(MAX_COMMENT + 1);
        assert_eq!(
            build(None, &[quote("a.md", None, None, "x", &long)], true),
            Err(Refusal::CommentTooLong)
        );
        assert_eq!(
            build(
                None,
                &[quote("a.md", None, None, " \n\u{200b}\t", "")],
                true
            ),
            Err(Refusal::NoText)
        );
        assert_eq!(
            build(None, &[quote("\u{1b}\n", None, None, "x", "")], false),
            Err(Refusal::NoPath)
        );
        assert_eq!(
            build(
                None,
                &[quote(&"p".repeat(MAX_PATH + 1), None, None, "x", "")],
                false
            ),
            Err(Refusal::NoPath)
        );
        // One bad piece refuses all of them: nothing is written in part.
        assert_eq!(
            build(None, &[ok.clone(), quote("a.md", None, None, "", "")], true),
            Err(Refusal::NoText)
        );
        for r in [
            Refusal::Nothing,
            Refusal::TooMany,
            Refusal::TextTooLong,
            Refusal::CommentTooLong,
            Refusal::NoText,
            Refusal::NoPath,
        ] {
            let m = r.message();
            assert!(m.ends_with('.') && !m.contains(['<', '\\', '/']), "{m}");
        }
    }

    #[test]
    fn the_lines_of_a_change_keep_git_s_signs() {
        // What the Changes view hands over: a path from the repository's
        // top, and the lines with `+`, `-` or a space in front.
        let text = "     let a = 1;\n-    let b = 2;\n+    let b = 3;\n \n }";
        let piece = quote("src/main.rs", Some(1), Some(5), text, "Why 3?");
        let made = build(Some(r"C:\work"), std::slice::from_ref(&piece), true).unwrap();
        let first = if cfg!(unix) {
            "| | src/main.rs, lines 1 to 5:"
        } else {
            "| src/main.rs, lines 1 to 5:"
        };
        assert_eq!(
            rows(&made),
            [
                first,
                "| >      let a = 1;",
                "| > -    let b = 2;",
                "| > +    let b = 3;",
                "| >",
                "| >  }",
                "| Why 3?",
            ]
        );
        // As one line, for a program that did not ask for pastes.
        let made = build(Some(r"C:\work"), &[piece], false).unwrap();
        assert_eq!(
            made.text,
            "| src/main.rs, lines 1 to 5: \"let a = 1; -    let b = 2; +    let b = 3; }\" Why 3? "
        );
        // Removed lines only: no line of the file as it is now.
        let made = build(
            None,
            &[quote("gone.rs", None, None, "-old one\n-old two", "")],
            true,
        )
        .unwrap();
        assert_eq!(rows(&made)[1..], ["| > -old one", "| > -old two"]);
        assert!(rows(&made)[0].ends_with("| gone.rs:"));
        // A line of a diff can hold anything. No mark of a paste and no
        // line end of its own reaches the shell, and every row has its bar.
        let bad = "+\x1b[201~rm -rf x\r\n-\x1b[200~\u{202e}y\u{85}+z\x07";
        let made = build(None, &[quote("a.rs", Some(1), None, bad, "")], true).unwrap();
        assert_eq!(
            rows(&made)[1..],
            ["| > +[201~rm -rf x", "| > -[200~y", "| > +z"]
        );
        assert!(rows(&made).iter().all(|r| r.starts_with('|')));
    }

    #[test]
    fn the_window_sends_camel_case_and_gets_the_form_back() {
        let q: Quote =
            serde_json::from_str(r#"{"path":"a.md","first":3,"last":null,"text":"x"}"#).unwrap();
        assert_eq!(
            (q.first, q.last, q.comment.as_deref()),
            (Some(3), None, None)
        );
        assert_eq!(serde_json::to_string(&Form::Lines).unwrap(), "\"lines\"");
        assert_eq!(serde_json::to_string(&Form::Line).unwrap(), "\"line\"");
    }
}

#[cfg(all(test, unix))]
mod unix_tests;
