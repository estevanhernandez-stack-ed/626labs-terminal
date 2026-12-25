//! The hook side of session reports.
//!
//! A Remote Control session started with "Send replies as reports" runs a
//! Claude Code `Stop` hook: `agent.exe --session-report <id>`, in exec form
//! (no shell). That process never builds a window. It reads the hook's JSON
//! on stdin, takes `last_assistant_message`, and drops one file in the
//! inbox under the Agent home with the session id, the session's token
//! (from [`TOKEN_ENV`]) and the text. The running Agent checks the token
//! and shows the text as that session's report.
//!
//! Nothing from the hook input is used as a path: the file name is built
//! from the numeric id and the time. The hook always exits 0 and prints
//! nothing, so Claude never sees it and never keeps working because of it.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The argument that starts the hook mode.
pub const FLAG: &str = "--session-report";
/// The environment variable that carries the session's token to the hook.
pub const TOKEN_ENV: &str = "AGENT_REPORT_TOKEN";
/// The inbox folder under the Agent home.
pub const INBOX_DIR: &str = "inbox";
/// The most stdin the hook reads. A larger input is dropped whole.
pub const MAX_STDIN: u64 = 1 << 20;

/// One reply, as the hook writes it and the Agent reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drop {
    pub id: u64,
    pub token: String,
    pub text: String,
}

#[derive(Deserialize)]
struct HookInput {
    #[serde(default)]
    stop_hook_active: bool,
    #[serde(default)]
    last_assistant_message: Option<String>,
}

/// The reply text from a `Stop` hook's input, or `None` when there is
/// nothing to send: bad JSON, no text, blank text, or a stop that another
/// hook forced to continue.
pub fn reply_text(input: &[u8]) -> Option<String> {
    let parsed: HookInput = serde_json::from_slice(input).ok()?;
    if parsed.stop_hook_active {
        return None;
    }
    parsed
        .last_assistant_message
        .filter(|t| !t.trim().is_empty())
}

/// The session id from the argument after [`FLAG`]: digits only.
pub fn parse_id(raw: &str) -> Option<u64> {
    if raw.is_empty() || raw.len() > 20 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}

/// Writes the drop as `<id>-<ms>.json` in `inbox`. It writes a temp file
/// first and renames it, so the Agent never reads half a file.
pub fn write_drop(inbox: &Path, drop: &Drop, now_ms: u128) -> std::io::Result<PathBuf> {
    #[cfg(unix)]
    if is_link(inbox) {
        return Err(std::io::Error::other("the inbox is a link"));
    }
    crate::files::make_dir(inbox)?;
    let stem = format!("{}-{}", drop.id, now_ms);
    let tmp = inbox.join(format!("{stem}.tmp"));
    let done = inbox.join(format!("{stem}.json"));
    crate::files::write(&tmp, serde_json::to_vec(drop)?)?;
    if let Err(e) = std::fs::rename(&tmp, &done) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(done)
}

/// The most inbox files read in one pass. The rest wait for the next.
pub const MAX_PER_PASS: usize = 50;
/// An inbox file larger than this is deleted unread.
pub const MAX_FILE: u64 = 2 * MAX_STDIN;
/// The most toasts per session in a minute. Reports still update.
pub const TOASTS_PER_MINUTE: usize = 6;

/// Why an inbox file was not shown. Fixed words for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Too large, unreadable or not a drop.
    BadFile,
    /// No running session with that id and that token.
    Token,
}

impl Refusal {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BadFile => "bad-file",
            Self::Token => "token",
        }
    }
}

/// Takes up to [`MAX_PER_PASS`] finished files from the inbox, oldest name
/// first, and deletes each one it reads, good or bad. Temp files are left
/// for the hook to finish.
pub fn take(inbox: &Path) -> Vec<Result<Drop, Refusal>> {
    // A link would have this read and delete files somewhere else.
    #[cfg(unix)]
    if is_link(inbox) {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(inbox) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    files.truncate(MAX_PER_PASS);
    files
        .into_iter()
        .map(|p| {
            let small =
                std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE);
            let read = small.then(|| std::fs::read(&p).ok()).flatten();
            let _ = std::fs::remove_file(&p);
            read.and_then(|b| serde_json::from_slice::<Drop>(&b).ok())
                .ok_or(Refusal::BadFile)
        })
        .collect()
}

#[cfg(unix)]
fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// The reply as report Markdown: cut to the report limit at a character
/// edge, with a line that says so.
pub fn report_markdown(text: &str) -> String {
    let max = crate::report::MARKDOWN_MAX_BYTES;
    if text.len() <= max {
        return text.to_owned();
    }
    let note = "\n\n*Cut to 256 KB.*";
    let mut end = max - note.len();
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{note}", &text[..end])
}

/// At most [`TOASTS_PER_MINUTE`] toasts per session.
#[derive(Default)]
pub struct ToastGate(std::sync::Mutex<std::collections::HashMap<u64, Vec<u128>>>);

impl ToastGate {
    pub fn allow(&self, id: u64, now_ms: u128) -> bool {
        let mut map = self.0.lock().unwrap();
        let times = map.entry(id).or_default();
        times.retain(|t| now_ms.saturating_sub(*t) < 60_000);
        if times.len() >= TOASTS_PER_MINUTE {
            return false;
        }
        times.push(now_ms);
        true
    }
}

/// Reads at most [`MAX_STDIN`] bytes. `None` when the input is larger.
fn read_capped(mut input: impl Read) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    input
        .by_ref()
        .take(MAX_STDIN + 1)
        .read_to_end(&mut buf)
        .ok()?;
    (buf.len() as u64 <= MAX_STDIN).then_some(buf)
}

/// One hook run with its inputs passed in, for tests.
pub fn handle(
    id_arg: Option<&str>,
    token: Option<String>,
    stdin: impl Read,
    home: &Path,
    now_ms: u128,
) -> Option<PathBuf> {
    let id = parse_id(id_arg?)?;
    let token = token.filter(|t| !t.is_empty())?;
    let text = reply_text(&read_capped(stdin)?)?;
    write_drop(&home.join(INBOX_DIR), &Drop { id, token, text }, now_ms).ok()
}

/// Returns `Some(exit code)` when the process was started as the hook. Then
/// the caller exits at once and the app never starts.
pub fn hook_main(args: impl IntoIterator<Item = String>) -> Option<i32> {
    let mut args = args.into_iter().skip(1);
    if args.next().as_deref() != Some(FLAG) {
        return None;
    }
    let id = args.next();
    if let Some(home) = crate::paths::agent_home_dir_from_env() {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let _ = handle(
            id.as_deref(),
            std::env::var(TOKEN_ENV).ok(),
            std::io::stdin().lock(),
            &home,
            now_ms,
        );
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(active: bool, text: Option<&str>) -> Vec<u8> {
        serde_json::json!({
            "session_id": "abc",
            "cwd": "C:\\elsewhere",
            "hook_event_name": "Stop",
            "stop_hook_active": active,
            "last_assistant_message": text,
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn takes_the_reply_text() {
        assert_eq!(
            reply_text(&input(false, Some("Done. **3** files."))).as_deref(),
            Some("Done. **3** files.")
        );
    }

    #[test]
    fn sends_nothing_for_a_forced_continue_blank_text_or_bad_json() {
        assert_eq!(reply_text(&input(true, Some("text"))), None);
        assert_eq!(reply_text(&input(false, Some("  \n"))), None);
        assert_eq!(reply_text(&input(false, None)), None);
        assert_eq!(reply_text(b"not json"), None);
        assert_eq!(reply_text(b"{}"), None);
    }

    #[test]
    fn the_id_is_digits_only() {
        assert_eq!(parse_id("7"), Some(7));
        for bad in ["", "-1", "7a", "..\\x", "1 2", "123456789012345678901"] {
            assert_eq!(parse_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn writes_one_finished_file_named_from_the_id_and_time() {
        let home = tempfile::tempdir().unwrap();
        let out = handle(
            Some("4"),
            Some("tok".into()),
            &input(false, Some("hi"))[..],
            home.path(),
            1234,
        )
        .unwrap();
        assert_eq!(out, home.path().join("inbox").join("4-1234.json"));
        let names: Vec<_> = std::fs::read_dir(home.path().join("inbox"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "no temp file is left");
        let drop: Drop = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
        assert_eq!(
            drop,
            Drop {
                id: 4,
                token: "tok".into(),
                text: "hi".into()
            }
        );
        let raw = std::fs::read_to_string(&out).unwrap();
        assert!(!raw.contains("elsewhere"), "the hook's cwd is not kept");
    }

    #[test]
    fn writes_nothing_without_a_token_an_id_or_text() {
        let home = tempfile::tempdir().unwrap();
        assert!(handle(
            Some("4"),
            None,
            &input(false, Some("hi"))[..],
            home.path(),
            1
        )
        .is_none());
        assert!(handle(
            Some("4"),
            Some(String::new()),
            &input(false, Some("hi"))[..],
            home.path(),
            1
        )
        .is_none());
        assert!(handle(
            None,
            Some("t".into()),
            &input(false, Some("hi"))[..],
            home.path(),
            1
        )
        .is_none());
        assert!(handle(
            Some("x"),
            Some("t".into()),
            &input(false, Some("hi"))[..],
            home.path(),
            1
        )
        .is_none());
        assert!(handle(
            Some("4"),
            Some("t".into()),
            &input(true, Some("hi"))[..],
            home.path(),
            1
        )
        .is_none());
        assert!(!home.path().join("inbox").exists());
    }

    #[test]
    fn drops_an_input_over_the_cap() {
        let home = tempfile::tempdir().unwrap();
        let big = "x".repeat(MAX_STDIN as usize);
        assert!(handle(
            Some("4"),
            Some("t".into()),
            &input(false, Some(&big))[..],
            home.path(),
            1
        )
        .is_none());
        let fits = "x".repeat(1000);
        assert!(handle(
            Some("4"),
            Some("t".into()),
            &input(false, Some(&fits))[..],
            home.path(),
            1
        )
        .is_some());
    }

    #[test]
    fn only_the_flag_starts_the_hook_mode() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(hook_main(args(&["agent.exe"])), None);
        assert_eq!(hook_main(args(&["agent.exe", "--autostart"])), None);
        assert_eq!(hook_main(args(&["agent.exe", "x", FLAG])), None);
    }

    #[test]
    fn take_reads_and_deletes_every_finished_file() {
        let home = tempfile::tempdir().unwrap();
        let inbox = home.path().join("inbox");
        let d = Drop {
            id: 1,
            token: "t".into(),
            text: "a".into(),
        };
        write_drop(&inbox, &d, 5).unwrap();
        std::fs::write(inbox.join("2-6.json"), b"not a drop").unwrap();
        std::fs::write(inbox.join("3-7.tmp"), b"half").unwrap();
        let got = take(&inbox);
        assert_eq!(got, vec![Ok(d), Err(Refusal::BadFile)]);
        let left: Vec<_> = std::fs::read_dir(&inbox)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["3-7.tmp"], "the unfinished temp file waits");
        assert!(take(&home.path().join("none")).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_neither_written_into_nor_read_through() {
        use std::os::unix::fs::symlink;
        let home = tempfile::tempdir().unwrap();
        let elsewhere = home.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let drop = Drop {
            id: 1,
            token: "t".into(),
            text: "a".into(),
        };
        let file = write_drop(&elsewhere, &drop, 5).unwrap();

        // The inbox itself.
        let inbox = home.path().join("inbox");
        symlink(&elsewhere, &inbox).unwrap();
        assert!(write_drop(&inbox, &drop, 6).is_err());
        assert!(take(&inbox).is_empty());
        assert!(file.exists());

        // A drop in the inbox: the link goes, its target stays unread.
        std::fs::remove_file(&inbox).unwrap();
        std::fs::create_dir(&inbox).unwrap();
        symlink(&file, inbox.join("1-7.json")).unwrap();
        assert_eq!(take(&inbox), vec![Err(Refusal::BadFile)]);
        assert!(file.exists());
        assert_eq!(std::fs::read_dir(&inbox).unwrap().count(), 0);
    }

    #[test]
    fn a_large_file_is_deleted_unread() {
        let home = tempfile::tempdir().unwrap();
        let inbox = home.path().join("inbox");
        std::fs::create_dir_all(&inbox).unwrap();
        std::fs::write(inbox.join("1-1.json"), vec![b' '; MAX_FILE as usize + 1]).unwrap();
        assert_eq!(take(&inbox), vec![Err(Refusal::BadFile)]);
        assert_eq!(std::fs::read_dir(&inbox).unwrap().count(), 0);
    }

    #[test]
    fn a_flood_is_read_in_passes_of_fifty() {
        let home = tempfile::tempdir().unwrap();
        let inbox = home.path().join("inbox");
        for i in 0..200u128 {
            write_drop(
                &inbox,
                &Drop {
                    id: 1,
                    token: "t".into(),
                    text: "x".into(),
                },
                1000 + i,
            )
            .unwrap();
        }
        assert_eq!(take(&inbox).len(), MAX_PER_PASS);
        assert_eq!(std::fs::read_dir(&inbox).unwrap().count(), 150);
    }

    #[test]
    fn a_long_reply_is_cut_with_a_note() {
        let short = "hello";
        assert_eq!(report_markdown(short), short);
        let long = "é".repeat(crate::report::MARKDOWN_MAX_BYTES);
        let cut = report_markdown(&long);
        assert!(cut.len() <= crate::report::MARKDOWN_MAX_BYTES);
        assert!(cut.ends_with("*Cut to 256 KB.*"));
        assert!(crate::report::check("t", &cut).is_ok());
    }

    #[test]
    fn toasts_are_capped_per_session_per_minute() {
        let gate = ToastGate::default();
        for i in 0..TOASTS_PER_MINUTE as u128 {
            assert!(gate.allow(1, i));
        }
        assert!(!gate.allow(1, 100));
        assert!(gate.allow(2, 100), "another session has its own count");
        assert!(gate.allow(1, 60_001), "a minute later it shows again");
    }

    #[test]
    fn main_exits_in_hook_mode_before_the_app_starts() {
        let main = include_str!("main.rs").replace("\r\n", "\n");
        let hook = main
            .find("session_inbox::hook_main")
            .expect("main calls hook_main");
        let run = main.find("agent_lib::run()").expect("main runs the app");
        assert!(hook < run, "the hook check comes before the app");
        assert!(main.contains("std::process::exit(code)"));
    }
}
