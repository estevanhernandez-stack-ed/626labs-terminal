//! The folder that a shell says it is in.
//!
//! A kept tab comes back in the folder where its shell was last
//! (`reopen.rs`). The operating system cannot say where that is: PowerShell's
//! `Set-Location` does not change the folder of its process. So the shell
//! says it, with a sequence in its output before each prompt:
//!
//! - `OSC 9 ; 9 ; folder ST`, the form that Windows Terminal reads. The
//!   Terminal's own PowerShell init sends it (`shell_report.ps1`), a Command
//!   Prompt tab sends it from its `PROMPT` (`pty.rs`), and so do prompt tools
//!   such as oh-my-posh and starship. The folder can be in double quotes.
//! - `OSC 7 ; file://host/folder ST`, the form of zsh and bash setups. The
//!   folder is percent-encoded. A host that is not this machine is a shell on
//!   another machine, and its folder is not taken.
//!
//! `ST` is `ESC \` or `BEL`. A sequence that ends in any other way is not
//! read, and neither is one longer than [`MAX_BODY`].
//!
//! Rust reads the sequence from the tab's output itself, before broadcast
//! mode's mask and before the page. The page never gives a folder, and it
//! gets none from here.
//!
//! The text comes from a program, so it is a hint and nothing more. Any
//! program in the tab can print it, and so can a file that is shown. What is
//! done with it is narrow: it is kept as text, it goes into `tabs.json`, and
//! at the next start it is one more folder that must pass every check of
//! `--dir` (`folder.rs`) before a shell starts in it. Here only the text is
//! checked, with `check_folder_text`. No disk is touched for a mark, so a
//! network path in a mark reaches no network.

use crate::folder::check_folder_text;

/// The longest body of a sequence that is read, in bytes.
const MAX_BODY: usize = 4096;

const ESC: char = '\x1b';
const BEL: char = '\x07';

/// The two bodies that tell a folder start with these.
const HERE: &str = "9;9;";
const URL: &str = "7;";

#[derive(Default)]
enum At {
    /// Outside a sequence.
    #[default]
    Text,
    /// After `ESC`.
    Esc,
    /// In the body of an OSC that can still tell a folder.
    Body,
    /// After `ESC` in such a body.
    BodyEsc,
    /// In the body of an OSC that tells none, or is too long.
    Skip,
    /// After `ESC` in such a body.
    SkipEsc,
}

/// Reads one tab's output for the folder of its shell. The state goes on
/// from one piece of text to the next, so a sequence cut by the edge of a
/// piece is read whole.
#[derive(Default)]
pub struct Reader {
    at: At,
    body: String,
    host: Option<String>,
}

impl Reader {
    /// `host` is the name of this machine, for the `file://` form.
    pub fn new(host: Option<String>) -> Self {
        Reader {
            host,
            ..Reader::default()
        }
    }

    /// The last folder that `text` tells, checked as text, or none.
    pub fn push(&mut self, text: &str) -> Option<String> {
        // Most output has no sequence at all.
        if matches!(self.at, At::Text) && !text.contains(ESC) {
            return None;
        }
        let mut last = None;
        for c in text.chars() {
            self.at = match (std::mem::take(&mut self.at), c) {
                (At::Text, ESC) => At::Esc,
                (At::Text, _) => At::Text,
                (At::Esc | At::BodyEsc | At::SkipEsc, ']') => {
                    self.body.clear();
                    At::Body
                }
                (At::BodyEsc, '\\') => {
                    last = folder(&self.body, self.host.as_deref()).or(last);
                    At::Text
                }
                (At::Esc | At::BodyEsc | At::SkipEsc, ESC) => At::Esc,
                (At::Esc | At::BodyEsc | At::SkipEsc, _) => At::Text,
                (At::Body, BEL) => {
                    last = folder(&self.body, self.host.as_deref()).or(last);
                    At::Text
                }
                (At::Body, ESC) => At::BodyEsc,
                (At::Skip, ESC) => At::SkipEsc,
                (At::Skip, BEL) => At::Text,
                (At::Skip, _) => At::Skip,
                (At::Body, c) => {
                    self.body.push(c);
                    if self.body.len() <= MAX_BODY && on_track(&self.body) {
                        At::Body
                    } else {
                        At::Skip
                    }
                }
            };
        }
        last
    }
}

/// True while a body can still be one of the two that tell a folder.
fn on_track(body: &str) -> bool {
    [HERE, URL]
        .iter()
        .any(|start| body.starts_with(start) || start.starts_with(body))
}

/// The folder that the body of one sequence tells, or none. Pure: the text
/// checks of `folder.rs`, and no disk.
pub fn folder(body: &str, host: Option<&str>) -> Option<String> {
    let path = if let Some(rest) = body.strip_prefix(HERE) {
        // Windows Terminal's own example puts the folder in quotes.
        rest.strip_prefix('"')
            .and_then(|r| r.strip_suffix('"'))
            .unwrap_or(rest)
            .to_owned()
    } else {
        from_url(body.strip_prefix(URL)?, host)?
    };
    let checked = check_folder_text(&path).ok()?;
    Some(checked.to_string_lossy().into_owned())
}

/// The folder of a `file://host/folder` address on this machine.
fn from_url(url: &str, host: Option<&str>) -> Option<String> {
    let rest = url.strip_prefix("file://")?;
    let (theirs, path) = rest.split_at(rest.find('/')?);
    if !same_host(theirs, host) {
        return None;
    }
    let path = unescaped(path)?;
    // On Windows the address of `C:\work` is `file://host/C:/work`.
    #[cfg(windows)]
    let path = {
        let b = path.as_bytes();
        if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
            path[1..].to_owned()
        } else {
            path
        }
    };
    Some(path)
}

/// True when the host of an address is this machine: no host, `localhost`,
/// or this machine's name. Names are compared up to their first dot and
/// without case, as one machine is `studio` to one tool and `studio.local`
/// to the next.
fn same_host(theirs: &str, ours: Option<&str>) -> bool {
    if theirs.is_empty() || theirs.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let short = |name: &str| name.split('.').next().unwrap_or("").to_ascii_lowercase();
    ours.is_some_and(|ours| !short(ours).is_empty() && short(ours) == short(theirs))
}

/// The text of a percent-encoded path. A `%` with no two hex digits after
/// it, or bytes that are not UTF-8, give nothing.
fn unescaped(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let pair = bytes.get(at + 1..at + 3)?;
            if !pair.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            out.push(u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The name of this machine, or none when the system does not say.
#[cfg(windows)]
pub fn this_host() -> Option<String> {
    std::env::var("COMPUTERNAME").ok().filter(|n| !n.is_empty())
}

/// The name of this machine, or none when the system does not say.
#[cfg(unix)]
pub fn this_host() -> Option<String> {
    let mut name = [0u8; 256];
    // SAFETY: `gethostname` writes at most `name.len()` bytes into `name`.
    // The last byte is kept out of its reach, so the text always ends.
    let ok = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) == 0 };
    let end = name.iter().position(|b| *b == 0)?;
    let text = std::str::from_utf8(&name[..end]).ok()?;
    (ok && !text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    const HOME: &str = "C:\\work\\show";
    #[cfg(unix)]
    const HOME: &str = "/work/show";
    #[cfg(windows)]
    const HOME_URL: &str = "/C:/work/show";
    #[cfg(unix)]
    const HOME_URL: &str = "/work/show";

    fn read(text: &str) -> Option<String> {
        Reader::new(Some("studio".to_owned())).push(text)
    }

    #[test]
    fn a_shell_tells_its_folder_in_the_form_of_windows_terminal() {
        let want = Some(HOME.to_owned());
        // Both ends of a sequence, and the folder with and without quotes.
        assert_eq!(read(&format!("\x1b]9;9;{HOME}\x1b\\")), want);
        assert_eq!(read(&format!("\x1b]9;9;{HOME}\x07")), want);
        assert_eq!(read(&format!("\x1b]9;9;\"{HOME}\"\x1b\\")), want);
        // In the middle of other output, colours and a title included.
        let busy = format!("row\r\n\x1b[32mok\x1b[m\x1b]0;a title\x07\x1b]9;9;{HOME}\x1b\\PS> ");
        assert_eq!(read(&busy), want);
        // One quote is part of the text, and no folder has one.
        #[cfg(windows)]
        assert_eq!(read(&format!("\x1b]9;9;\"{HOME}\x07")), None);
    }

    #[test]
    fn a_shell_tells_its_folder_as_a_file_address() {
        let want = Some(HOME.to_owned());
        for host in ["", "localhost", "LOCALHOST", "studio", "Studio.local"] {
            let text = format!("\x1b]7;file://{host}{HOME_URL}\x07");
            assert_eq!(read(&text), want, "{host:?}");
        }
        // A shell on another machine: its folder is not one of this machine.
        for host in ["build-box", "studio2", "evil.studio", ".local"] {
            let text = format!("\x1b]7;file://{host}{HOME_URL}\x07");
            assert_eq!(read(&text), None, "{host:?}");
        }
        // With no name for this machine, only an address with no host counts.
        let mut nameless = Reader::new(None);
        assert_eq!(
            nameless.push(&format!("\x1b]7;file://studio{HOME_URL}\x07")),
            None
        );
        assert_eq!(
            nameless.push(&format!("\x1b]7;file://{HOME_URL}\x07")),
            want
        );
        // A name that is nothing before its first dot is no name.
        let mut dotted = Reader::new(Some(".local".to_owned()));
        assert_eq!(
            dotted.push(&format!("\x1b]7;file://.local{HOME_URL}\x07")),
            None
        );
        // Not an address of a file, a bare path, and an address with no path.
        assert_eq!(read(&format!("\x1b]7;https://studio{HOME_URL}\x07")), None);
        assert_eq!(read(&format!("\x1b]7;{HOME_URL}\x07")), None);
        assert_eq!(read("\x1b]7;file://studio\x07"), None);
    }

    #[test]
    fn a_file_address_is_percent_decoded() {
        assert_eq!(unescaped("/a%20b/%C3%A9"), Some("/a b/\u{e9}".to_owned()));
        assert_eq!(unescaped("/plain"), Some("/plain".to_owned()));
        // A cut escape, one that is not hex, and bytes that are not UTF-8.
        for bad in ["/a%2", "/a%", "/a%zz", "/a%+1", "/a%FF"] {
            assert_eq!(unescaped(bad), None, "{bad}");
        }
        let spaced = format!("\x1b]7;file://{HOME_URL}%20two\x07");
        assert_eq!(read(&spaced), Some(format!("{HOME} two")));
        // A control character does not come in by an escape.
        assert_eq!(read(&format!("\x1b]7;file://{HOME_URL}%0Ax\x07")), None);
    }

    #[test]
    fn a_sequence_cut_by_the_edge_of_a_piece_is_read_whole() {
        let text = format!("before\x1b]9;9;{HOME}\x1b\\after");
        // Every place to cut it in two, and one character at a time.
        for cut in 0..=text.len() {
            let mut reader = Reader::new(None);
            let first = reader.push(&text[..cut]);
            let second = reader.push(&text[cut..]);
            assert_eq!(first.or(second), Some(HOME.to_owned()), "cut at {cut}");
        }
        let mut reader = Reader::new(None);
        let mut got = None;
        for c in text.chars() {
            got = reader.push(&c.to_string()).or(got);
        }
        assert_eq!(got, Some(HOME.to_owned()));
    }

    #[test]
    fn the_last_folder_of_a_piece_counts() {
        let other = format!("{HOME}2");
        let text = format!("\x1b]9;9;{HOME}\x07x\x1b]9;9;{other}\x07");
        assert_eq!(read(&text), Some(other));
        let text = format!("\x1b]9;9;{HOME}\x1b\\x\x1b]9;9;{HOME}2\x1b\\");
        assert_eq!(read(&text), Some(format!("{HOME}2")));
        // One that is not a folder after a good one does not take it away.
        let text = format!("\x1b]9;9;{HOME}\x07\x1b]9;9;not a folder\x07");
        assert_eq!(read(&text), Some(HOME.to_owned()));
        let text = format!("\x1b]9;9;{HOME}\x1b\\\x1b]9;9;not a folder\x1b\\");
        assert_eq!(read(&text), Some(HOME.to_owned()));
    }

    #[test]
    fn only_the_two_forms_tell_a_folder() {
        for body in [
            // Progress, a title, a notice, and near misses of the two forms.
            "9;4;1;50".to_owned(),
            format!("0;{HOME}"),
            format!("9;{HOME}"),
            format!("9;9{HOME}"),
            format!("99;9;{HOME}"),
            format!("9;9;9;{HOME}"),
            format!("77;file://{HOME_URL}"),
            format!("7{HOME}"),
            format!(" 9;9;{HOME}"),
            String::new(),
        ] {
            assert_eq!(read(&format!("\x1b]{body}\x07")), None, "{body:?}");
            assert_eq!(folder(&body, Some("studio")), None, "{body:?}");
        }
        // Not an OSC at all.
        assert_eq!(read(&format!("\x1b[9;9;{HOME}\x07")), None);
        assert_eq!(read(&format!("]9;9;{HOME}\x07")), None);
        assert_eq!(read(&format!("9;9;{HOME}\x07")), None);
        // A title ends with BEL or with ESC and a backslash. The output
        // after it is plain text again, so the quick way out of `push`
        // holds for it.
        for end in ["\x07", "\x1b\\"] {
            let mut reader = Reader::new(None);
            assert_eq!(reader.push(&format!("\x1b]0;a title{end}")), None);
            assert!(matches!(reader.at, At::Text), "{end:?}");
        }
    }

    #[test]
    fn a_sequence_that_does_not_end_as_one_is_not_read() {
        // No end yet.
        assert_eq!(read(&format!("\x1b]9;9;{HOME}")), None);
        // Broken off by another sequence, and with a control character in
        // it: no folder has one.
        for end in ["\x1b[m", "\x1bc", "\x1b", "\x18", "\x1a", "\r\n"] {
            let text = format!("\x1b]9;9;{HOME}{end}\x07\\");
            assert_eq!(read(&text), None, "{end:?}");
        }
        // A new OSC inside the first: only the new one counts.
        let other = format!("{HOME}2");
        let text = format!("\x1b]9;9;{HOME}\x1b]9;9;{other}\x07");
        assert_eq!(read(&text), Some(other));
        // After one that was skipped, the next is read as usual.
        let text = format!("\x1b]0;title\x1b\\\x1b]9;9;{HOME}\x1b\\");
        assert_eq!(read(&text), Some(HOME.to_owned()));
        let text = format!("\x1b]0;title\x1b]9;9;{HOME}\x07");
        assert_eq!(read(&text), Some(HOME.to_owned()));
    }

    #[test]
    fn a_body_over_the_limit_is_skipped() {
        #[cfg(windows)]
        let root = "C:\\";
        #[cfg(unix)]
        let root = "/";
        // The folder check has its own, lower limit of characters.
        let long = format!("{root}{}", "a".repeat(1100));
        assert_eq!(read(&format!("\x1b]9;9;{long}\x07")), None);
        let huge = format!("{root}{}", "a".repeat(MAX_BODY));
        let mut reader = Reader::new(None);
        assert_eq!(reader.push(&format!("\x1b]9;9;{huge}")), None);
        // It holds no more than the limit and one character.
        assert!(reader.body.len() <= MAX_BODY + 4, "{}", reader.body.len());
        // The end of the long one ends it, and the next is read.
        assert_eq!(
            reader.push(&format!("\x07\x1b]9;9;{HOME}\x07")),
            Some(HOME.to_owned())
        );
        // A title is not kept at all.
        let mut reader = Reader::new(None);
        reader.push(&format!("\x1b]0;{}", "t".repeat(500)));
        assert!(reader.body.len() <= 2, "{}", reader.body.len());
    }

    /// The mark is a hint from a program: each text that `--dir` refuses is
    /// refused here, with no disk touched.
    #[test]
    fn a_folder_that_the_checks_refuse_is_not_taken() {
        #[cfg(windows)]
        let bad = [
            "\\\\server\\share\\x",
            "//server/share/x",
            "\\\\?\\C:\\work",
            "\\\\.\\C:\\work",
            "\\??\\C:\\work",
            "C:\\work\\..\\Windows",
            "C:\\work\\file.txt:stream",
            "C:\\work\\NUL",
            "C:work",
            "work\\show",
            "\\work",
            "~\\work",
            "   ",
            "",
        ];
        #[cfg(unix)]
        let bad = [
            "//server/share/x",
            "/work/../etc",
            "/dev/null",
            "/proc/1",
            "/.vol/1/2",
            "work/show",
            "~/work",
            "   ",
            "",
        ];
        for path in bad {
            assert_eq!(folder(&format!("9;9;{path}"), None), None, "{path:?}");
            assert_eq!(read(&format!("\x1b]9;9;{path}\x07")), None, "{path:?}");
            assert!(check_folder_text(path).is_err(), "{path:?}");
        }
        // A control character in the folder.
        assert_eq!(folder(&format!("9;9;{HOME}\tx"), None), None);
        // On Windows the folder is kept with one kind of slash.
        #[cfg(windows)]
        assert_eq!(
            folder("9;9;C:/work/show", None),
            Some("C:\\work\\show".to_owned())
        );
    }

    #[test]
    fn this_machine_has_a_name_or_none() {
        // The call itself must not fail, whatever the answer is.
        if let Some(name) = this_host() {
            assert!(!name.is_empty() && !name.contains('\0'));
        }
    }

    /// No disk and no program: this file reads text only.
    #[test]
    fn a_mark_touches_no_disk() {
        let source = include_str!("folder_mark.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        for word in [
            "std::fs",
            "metadata",
            "check_folder(",
            "Command::",
            "exists(",
        ] {
            assert!(!code.contains(word), "{word}");
        }
        assert_eq!(code.matches("check_folder_text(").count(), 1);
    }
}
