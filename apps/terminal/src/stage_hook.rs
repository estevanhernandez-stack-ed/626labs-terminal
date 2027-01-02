//! The hook side of the Stage: `terminal.exe --stage-hook`, which Claude Code
//! runs with the settings file of `stage.rs`. No window, no tray and no Tauri
//! code. It reads the hook's JSON on stdin and writes one drop file in
//! `.626labs\terminal\stage\inbox\`.
//!
//! It writes that drop only while the stored broadcast mode is on. A
//! message's text is masked before it reaches the disk. A tool's raw name is
//! never written, only its kind. Nothing from stdin is part of a path. It
//! always exits 0 and prints nothing, so Claude Code goes on as before; any
//! failure means no drop.
//!
//! On air and off air it also writes the tab's state, for an event that
//! tells one: one of three fixed words in `.626labs\terminal\stage\state\`
//! (`tab_state.rs`). That drop holds no text of the session, so off air no
//! agent text reaches the disk.
//!
//! A drop also holds the session's id, when it has the shape that `claude`
//! takes. It is for the tab's own next start (`reopen.rs`), and no card
//! holds it.

use crate::broadcast::mask::{mask_text, Aliases};
use crate::broadcast::{file, stage_dir};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The argument that starts the hook mode. It is the first one.
pub const FLAG: &str = "--stage-hook";
/// The parts of the inbox under the profile folder.
pub(crate) const INBOX: [&str; 4] = [".626labs", "terminal", "stage", "inbox"];
/// The most stdin the hook reads. A larger input gives no drop.
const MAX_STDIN: u64 = 256 * 1024;
/// The longest text of a message's drop, in bytes.
const MAX_TEXT: usize = 16 * 1024;
/// The highest batch number of a message.
pub(crate) const MAX_INDEX: u32 = 10_000;
/// The longest duration of a tool: one day, in ms.
pub(crate) const MAX_DURATION_MS: u64 = 86_400_000;
/// The longest tool use id.
const MAX_ID: usize = 80;
/// With this many files in the inbox, no more are written.
const MAX_FILES: usize = 500;

/// The fields of the hook's input that are read. All others are skipped by
/// the parser and never held.
#[derive(Deserialize)]
struct Input {
    hook_event_name: Option<String>,
    message_id: Option<String>,
    index: Option<u32>,
    r#final: Option<bool>,
    delta: Option<String>,
    tool_name: Option<String>,
    tool_use_id: Option<String>,
    duration_ms: Option<f64>,
    session_id: Option<String>,
}

/// What a tool does: the only words a drop holds for a tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolKind {
    Read,
    Write,
    Run,
    Web,
    Agent,
    Other,
}

pub fn kind_of(tool_name: &str) -> ToolKind {
    match tool_name {
        "Read" | "Glob" | "Grep" | "LS" | "NotebookRead" => ToolKind::Read,
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => ToolKind::Write,
        "Bash" | "PowerShell" | "BashOutput" | "KillShell" => ToolKind::Run,
        "WebFetch" | "WebSearch" => ToolKind::Web,
        "Task" | "Agent" => ToolKind::Agent,
        _ => ToolKind::Other,
    }
}

/// What happened, as the drop says it. The reader of the inbox
/// (`stage_inbox.rs`) parses it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "event",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    /// A batch of new whole lines of one assistant message, masked.
    Message {
        message_id: String,
        index: u32,
        r#final: bool,
        text: String,
    },
    ToolStart {
        kind: ToolKind,
        #[serde(skip_serializing_if = "Option::is_none")]
        tool_use_id: Option<String>,
    },
    ToolEnd {
        kind: ToolKind,
        #[serde(skip_serializing_if = "Option::is_none")]
        tool_use_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
    },
    ToolFailed {
        kind: ToolKind,
        #[serde(skip_serializing_if = "Option::is_none")]
        tool_use_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
    },
    Stop,
}

/// One drop file.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drop {
    pub v: u8,
    pub tab: u32,
    pub token: String,
    /// The id of the Claude session, in the shape that `claude` takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(flatten)]
    pub event: Event,
}

/// The tab's number from its variable: digits only.
pub(crate) fn parse_tab(raw: &str) -> Option<u32> {
    if !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}

/// Exactly 64 lower-case hex characters.
pub(crate) fn token_shape(token: &str) -> bool {
    token.len() == 64
        && token
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The shape of a UUID: 8-4-4-4-12 hex.
pub(crate) fn uuid_shape(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

pub(crate) fn tool_id(id: Option<String>) -> Option<String> {
    id.filter(|id| {
        (1..=MAX_ID).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

/// A message's text for the disk: masked, then cut to [`MAX_TEXT`] at a
/// character boundary. The mask runs on the whole text first: a cut before it
/// could leave the start of a secret or a name, too short to be seen as one.
pub(crate) fn masked(delta: &str, aliases: &Aliases) -> String {
    let mut text = mask_text(delta, aliases);
    let mut end = text.len().min(MAX_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text
}

/// The drop for one hook input, or none: bad JSON, an event that is not read,
/// or a message with a bad id or batch number.
pub fn drop_for(input: &[u8], tab: u32, token: &str, aliases: &Aliases) -> Option<Drop> {
    let input: Input = serde_json::from_slice(input).ok()?;
    let kind = input.tool_name.as_deref().map_or(ToolKind::Other, kind_of);
    let tool_use_id = tool_id(input.tool_use_id);
    let session = input
        .session_id
        .filter(|id| crate::resume::session_id_ok(id));
    let duration_ms = input
        .duration_ms
        .filter(|d| *d >= 0.0)
        .map(|d| (d as u64).min(MAX_DURATION_MS));
    let event = match input.hook_event_name.as_deref()? {
        "MessageDisplay" => Event::Message {
            message_id: input.message_id.filter(|id| uuid_shape(id))?,
            index: input.index.filter(|i| *i <= MAX_INDEX)?,
            r#final: input.r#final.unwrap_or(false),
            text: masked(input.delta.as_deref().unwrap_or(""), aliases),
        },
        "PreToolUse" => Event::ToolStart { kind, tool_use_id },
        "PostToolUse" => Event::ToolEnd {
            kind,
            tool_use_id,
            duration_ms,
        },
        "PostToolUseFailure" => Event::ToolFailed {
            kind,
            tool_use_id,
            duration_ms,
        },
        "Stop" => Event::Stop,
        _ => return None,
    };
    Some(Drop {
        v: 1,
        tab,
        token: token.to_owned(),
        session,
        event,
    })
}

/// `<tab>-<unix ms>-<8 random hex>`.
pub(crate) fn file_stem(tab: u32, now_ms: u128, random: [u8; 4]) -> String {
    format!("{tab}-{now_ms}-{:08x}", u32::from_be_bytes(random))
}

/// Writes the drop as `<stem>.json` in `inbox`: a `.626tmp` file first, then
/// one rename, so a reader never sees half a file.
pub fn write_drop(
    inbox: &Path,
    drop: &Drop,
    now_ms: u128,
    random: [u8; 4],
) -> std::io::Result<PathBuf> {
    if std::fs::read_dir(inbox)?.take(MAX_FILES).count() >= MAX_FILES {
        return Err(std::io::Error::other("the inbox is full"));
    }
    let stem = file_stem(drop.tab, now_ms, random);
    let temp = inbox.join(format!("{stem}.626tmp"));
    let done = inbox.join(format!("{stem}.json"));
    stage_dir::put(&done, &temp, &serde_json::to_vec(drop)?)?;
    Ok(done)
}

/// Reads at most [`MAX_STDIN`] bytes. `None` when the input is larger. It
/// reads to the end in both cases and keeps nothing past the cap: Claude
/// Code writes the whole input, and a pipe that closes early is an error on
/// its side.
pub(crate) fn read_capped(mut input: impl Read) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    let read = (&mut input).take(MAX_STDIN + 1).read_to_end(&mut buf);
    let _ = std::io::copy(&mut input, &mut std::io::sink());
    read.ok()?;
    (buf.len() as u64 <= MAX_STDIN).then_some(buf)
}

/// One hook run with its inputs passed in. The order: stdin (read to its end
/// in every case), the tab and the token, the profile folder, the tab's
/// state, the stored mode, the drop, the write. A step that fails ends it
/// with nothing more written. The answer is the Stage's drop.
fn handle(
    tab: Option<&str>,
    token: Option<&str>,
    profile: Option<&Path>,
    stdin: impl Read,
    now_ms: u128,
    random: [u8; 4],
) -> Option<PathBuf> {
    let input = read_capped(stdin);
    let tab = parse_tab(tab?)?;
    let token = token.filter(|t| token_shape(t))?;
    let profile = profile?;
    let input = input?;
    // The tab's state, on air and off air: one fixed word, and no text of
    // the session (`tab_state.rs`).
    if let Some(state) = crate::tab_state::from_input(&input) {
        let told = crate::tab_state::Drop {
            v: 1,
            tab,
            token: token.to_owned(),
            state,
        };
        let _ = crate::tab_state::write(profile, &told, &file_stem(tab, now_ms, random));
    }
    // A session that ended: its numbers go from the tab (`tab_meter.rs`).
    // The drop holds no value and no text.
    if crate::tab_meter::ended(&input) {
        let gone = crate::tab_meter::Drop::of(tab, token, crate::tab_meter::Meter::default());
        let _ = crate::tab_meter::write(profile, &gone, &file_stem(tab, now_ms, random));
    }
    let stored = file::read(profile);
    // Off air no agent text reaches the disk.
    if !stored.on() {
        return None;
    }
    let drop = drop_for(&input, tab, token, &Aliases::new(stored.aliases()))?;
    let inbox = stage_dir::make(profile, &INBOX).ok()?;
    write_drop(&inbox, &drop, now_ms, random).ok()
}

/// The hook mode of the program. It returns and the program exits 0.
pub fn run() {
    // A panic must print nothing either.
    std::panic::set_hook(Box::new(|_| {}));
    let _ = std::panic::catch_unwind(|| {
        let mut random = [0u8; 4];
        getrandom::getrandom(&mut random).ok()?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_millis();
        handle(
            std::env::var(crate::mdv::TAB_VAR).ok().as_deref(),
            std::env::var(crate::stage::TOKEN_VAR).ok().as_deref(),
            crate::profile_folder().as_deref(),
            std::io::stdin().lock(),
            now,
            random,
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broadcast::mask::{dots, Alias};

    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
    const RANDOM: [u8; 4] = [0x00, 0x1a, 0xbc, 0xff];

    fn token() -> String {
        "0123456789abcdef".repeat(4)
    }

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("626-hook-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A profile folder with `broadcast.json` as given.
    fn profile(tag: &str, stored: &str) -> PathBuf {
        let dir = temp(tag);
        let path = file::path_in(&dir);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, stored).unwrap();
        dir
    }

    fn inbox_of(profile: &Path) -> PathBuf {
        INBOX
            .iter()
            .fold(profile.to_path_buf(), |p, part| p.join(part))
    }

    fn names(folder: &Path) -> Vec<String> {
        std::fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    /// The fields that every hook input has, with made-up values, then the
    /// event's own.
    fn input(event: &str, more: serde_json::Value) -> Vec<u8> {
        let mut all = serde_json::json!({
            "session_id": "made-up-session",
            "transcript_path": r"C:\Users\example\transcript.jsonl",
            "cwd": r"C:\Users\example\work",
            "hook_event_name": event,
        });
        for (name, value) in more.as_object().unwrap() {
            all[name] = value.clone();
        }
        serde_json::to_vec(&all).unwrap()
    }

    fn message(delta: &str) -> Vec<u8> {
        input(
            "MessageDisplay",
            serde_json::json!({
                "turn_id": "made-up-turn",
                "message_id": ID,
                "index": 0,
                "final": false,
                "delta": delta,
            }),
        )
    }

    fn json(input: &[u8]) -> Option<String> {
        drop_for(input, 7, &token(), &Aliases::none()).map(|d| serde_json::to_string(&d).unwrap())
    }

    /// The drop's JSON after the fields that every drop has.
    fn want(rest: &str) -> Option<String> {
        Some(format!(r#"{{"v":1,"tab":7,"token":"{}",{rest}}}"#, token()))
    }

    fn text_of(input: &[u8], aliases: &Aliases) -> String {
        match drop_for(input, 7, &token(), aliases).unwrap().event {
            Event::Message { text, .. } => text,
            other => panic!("{other:?}"),
        }
    }

    /// A Stop input whose session has this id.
    fn stop_of(session: serde_json::Value) -> Vec<u8> {
        input("Stop", serde_json::json!({ "session_id": session }))
    }

    #[test]
    fn a_drop_holds_the_sessions_id_only_in_the_shape_that_claude_takes() {
        const SESSION: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
        // The id stands after the token, before the event.
        assert_eq!(
            json(&stop_of(SESSION.into())),
            want(&format!(r#""session":"{SESSION}","event":"stop""#))
        );
        // Every event that gives a drop holds it.
        let more = serde_json::json!({ "session_id": SESSION, "message_id": ID, "index": 0, "delta": "Hi.\n" });
        let drop = drop_for(
            &input("MessageDisplay", more),
            7,
            &token(),
            &Aliases::none(),
        );
        assert_eq!(drop.unwrap().session.as_deref(), Some(SESSION));
        // Any other value: the drop is as before, with no id.
        for bad in [
            serde_json::json!("made-up-session"),
            serde_json::json!(""),
            serde_json::json!("7C9E6679-7425-40DE-944B-E07FC1F90AE7"),
            serde_json::json!("7c9e6679-7425-40de-944b-e07fc1f90ae7; calc"),
            serde_json::json!("7c9e6679-7425-40de-944b-e07fc1f90ae"),
            serde_json::json!("..\\..\\7425-40de-944b-e07fc1f90ae7xx"),
            serde_json::Value::Null,
        ] {
            assert_eq!(
                json(&stop_of(bad.clone())),
                want(r#""event":"stop""#),
                "{bad}"
            );
        }
        // An id that is no text is no input of the hook: no drop.
        assert_eq!(json(&stop_of(serde_json::json!(7))), None);
        // The id is no part of a drop's name or folder.
        let hook = code(include_str!("stage_hook.rs"));
        assert_eq!(hook.matches("session").count(), 6);
        assert_eq!(hook.matches("drop.session").count(), 0);
        assert!(hook.contains("pubtoken:String,#[serde(default,skip_serializing_if=\"Option::is_none\")]pubsession:Option<String>,#[serde(flatten)]pubevent:Event,}"));
    }

    #[test]
    fn a_message_is_dropped_with_its_batch() {
        assert_eq!(
            json(&message("Hello.\n")),
            want(&format!(
                r#""event":"message","messageId":"{ID}","index":0,"final":false,"text":"Hello.\n""#
            ))
        );
        // The last batch can be empty, and `final` absent is false.
        let last = input(
            "MessageDisplay",
            serde_json::json!({"message_id": ID, "index": 10_000, "final": true, "delta": ""}),
        );
        assert_eq!(
            json(&last),
            want(&format!(
                r#""event":"message","messageId":"{ID}","index":10000,"final":true,"text":"""#
            ))
        );
        let bare = input(
            "MessageDisplay",
            serde_json::json!({"message_id": ID, "index": 1}),
        );
        assert_eq!(
            json(&bare),
            want(&format!(
                r#""event":"message","messageId":"{ID}","index":1,"final":false,"text":"""#
            ))
        );
    }

    #[test]
    fn a_tool_is_dropped_as_its_kind_only() {
        let tool = serde_json::json!({
            "tool_name": "Bash",
            "tool_input": {"command": "made-up-command"},
            "tool_use_id": "toolu_01-AbC",
        });
        assert_eq!(
            json(&input("PreToolUse", tool.clone())),
            want(r#""event":"toolStart","kind":"run","toolUseId":"toolu_01-AbC""#)
        );
        let mut done = tool.clone();
        done["tool_response"] = serde_json::json!({"stdout": "made-up-output"});
        done["duration_ms"] = 12.into();
        assert_eq!(
            json(&input("PostToolUse", done.clone())),
            want(r#""event":"toolEnd","kind":"run","toolUseId":"toolu_01-AbC","durationMs":12"#)
        );
        let mut failed = tool.clone();
        failed["error"] = "made-up-error".into();
        assert_eq!(
            json(&input("PostToolUseFailure", failed)),
            want(r#""event":"toolFailed","kind":"run","toolUseId":"toolu_01-AbC""#)
        );
        // A start has no duration.
        assert_eq!(
            json(&input("PreToolUse", done)),
            want(r#""event":"toolStart","kind":"run","toolUseId":"toolu_01-AbC""#)
        );
    }

    #[test]
    fn a_stop_holds_nothing_and_another_event_gives_no_drop() {
        let stop = input(
            "Stop",
            serde_json::json!({"last_assistant_message": "made-up"}),
        );
        assert_eq!(json(&stop), want(r#""event":"stop""#));
        for event in ["SessionStart", "UserPromptSubmit", "stop", ""] {
            assert_eq!(json(&input(event, serde_json::json!({}))), None, "{event}");
        }
        for bad in [&b""[..], b"{", b"not json", b"{}", b"3", b"null"] {
            assert_eq!(json(bad), None);
        }
    }

    #[test]
    fn each_tool_has_its_kind_and_an_unknown_one_is_other() {
        for (kind, word, tools) in [
            (
                ToolKind::Read,
                "read",
                &["Read", "Glob", "Grep", "LS", "NotebookRead"][..],
            ),
            (
                ToolKind::Write,
                "write",
                &["Write", "Edit", "MultiEdit", "NotebookEdit"],
            ),
            (
                ToolKind::Run,
                "run",
                &["Bash", "PowerShell", "BashOutput", "KillShell"],
            ),
            (ToolKind::Web, "web", &["WebFetch", "WebSearch"]),
            (ToolKind::Agent, "agent", &["Task", "Agent"]),
            (
                ToolKind::Other,
                "other",
                &["mcp__server__Read", "bash", "TodoWrite", ""],
            ),
        ] {
            for name in tools {
                assert_eq!(kind_of(name), kind, "{name}");
            }
            assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{word}\""));
        }
        // The raw name is not in the drop.
        let mcp = input(
            "PreToolUse",
            serde_json::json!({"tool_name": "mcp__made_up__lookup"}),
        );
        assert_eq!(json(&mcp), want(r#""event":"toolStart","kind":"other""#));
    }

    #[test]
    fn a_bad_tool_use_id_is_left_out() {
        for good in ["a", &"x".repeat(MAX_ID)] {
            assert_eq!(tool_id(Some(good.to_owned())).as_deref(), Some(good));
        }
        for bad in [
            "",
            &"x".repeat(MAX_ID + 1),
            "a b",
            "a/b",
            "a\\b",
            "..",
            "a.b",
            "\u{e9}",
        ] {
            assert_eq!(tool_id(Some(bad.to_owned())), None, "{bad}");
            let pre = input(
                "PreToolUse",
                serde_json::json!({"tool_name": "Read", "tool_use_id": bad}),
            );
            assert_eq!(json(&pre), want(r#""event":"toolStart","kind":"read""#));
        }
    }

    #[test]
    fn a_duration_is_a_whole_number_of_at_most_a_day() {
        for (given, shown) in [
            (
                serde_json::json!(86_400_001_u64),
                r#","durationMs":86400000"#,
            ),
            (serde_json::json!(u64::MAX), r#","durationMs":86400000"#),
            (serde_json::json!(12.9), r#","durationMs":12"#),
            (serde_json::json!(0), r#","durationMs":0"#),
            (serde_json::json!(-5), ""),
            (serde_json::Value::Null, ""),
        ] {
            let post = input(
                "PostToolUse",
                serde_json::json!({"tool_name": "Read", "duration_ms": given}),
            );
            assert_eq!(
                json(&post),
                want(&format!(r#""event":"toolEnd","kind":"read"{shown}"#)),
                "{given}"
            );
        }
    }

    #[test]
    fn a_bad_message_id_or_batch_number_gives_no_drop() {
        assert!(uuid_shape(ID));
        assert!(uuid_shape(&ID.to_uppercase()));
        let with = |id: serde_json::Value, index: serde_json::Value| {
            json(&input(
                "MessageDisplay",
                serde_json::json!({"message_id": id, "index": index, "delta": "x"}),
            ))
        };
        assert!(with(ID.into(), 0.into()).is_some());
        for bad in [
            "",
            "0f8fad5bd9cb469fa16570867728950e",
            "0f8fad5b-d9cb-469f-a165-70867728950",
            "0f8fad5b-d9cb-469f-a165-70867728950g",
            "0f8fad5b-d9cb-469f-a165070867728950e",
            "../../../../../../../../etc/passwd01",
        ] {
            assert_eq!(with(bad.into(), 0.into()), None, "{bad}");
        }
        assert_eq!(with(serde_json::Value::Null, 0.into()), None);
        assert_eq!(with(ID.into(), serde_json::Value::Null), None);
        assert_eq!(with(ID.into(), 10_001.into()), None);
        assert_eq!(with(ID.into(), (-1).into()), None);
        assert_eq!(with(ID.into(), "0".into()), None);
    }

    #[test]
    fn a_message_s_text_has_no_path_and_no_alias() {
        let aliases = Aliases::new(vec![Alias {
            name: "Example Person".to_owned(),
            show: Some("Host".to_owned()),
        }]);
        let delta = "Example Person, see C:\\Users\\example\\notes.txt\nand /home/example/x\n";
        let text = text_of(&message(delta), &aliases);
        assert!(!text.contains("Example") && !text.contains("Person"));
        assert!(!text.contains("Users") && !text.contains("notes"));
        assert!(!text.contains("home"));
        assert_eq!(text, mask_text(delta, &aliases));
        assert!(text.starts_with("Host"));
    }

    #[test]
    fn a_long_text_is_cut_at_a_character_boundary() {
        // A character of three bytes lies over the cut.
        let delta = format!("{}{}", "a ".repeat(MAX_TEXT / 2 - 1), "\u{20ac}\u{20ac}");
        assert_eq!(delta.len(), MAX_TEXT + 4);
        let text = text_of(&message(&delta), &Aliases::none());
        assert_eq!(text.len(), MAX_TEXT - 2);
        assert!(delta.starts_with(&text));
        let exact = "a ".repeat(MAX_TEXT / 2);
        assert_eq!(text_of(&message(&exact), &Aliases::none()), exact);
    }

    /// The mask sees the whole text, so the cut cannot leave the start of a
    /// secret or of a name in the drop.
    #[test]
    fn a_secret_or_a_name_over_the_cut_is_masked_first() {
        // Built at run time, so the secret scan finds nothing here.
        let token = format!("{}{}", "ghp_", "a1".repeat(18));
        let aliases = Aliases::new(vec![Alias {
            name: "Somebody".to_owned(),
            show: None,
        }]);
        for secret in [token.as_str(), "Somebody"] {
            let before = "a ".repeat((MAX_TEXT - 6) / 2);
            let text = text_of(&message(&format!("{before}{secret} end")), &aliases);
            assert!(text.len() <= MAX_TEXT);
            let after = &text[before.len()..];
            assert!(!after.is_empty());
            assert_eq!(after, dots(after.chars().count()));
        }
    }

    #[test]
    fn stdin_over_the_cap_is_dropped_whole() {
        let at = vec![b'x'; MAX_STDIN as usize];
        assert_eq!(read_capped(&at[..]).map(|b| b.len()), Some(at.len()));
        let over = vec![b'x'; MAX_STDIN as usize + 1];
        assert_eq!(read_capped(&over[..]), None);
    }

    /// Claude Code writes the whole input. The hook takes all of it in every
    /// case, so the writer never meets a closed pipe: over the cap, off air,
    /// and with no tab or token.
    #[test]
    fn stdin_is_read_to_its_end_in_every_case() {
        let big = vec![b'x'; 3 * MAX_STDIN as usize];
        let mut left = &big[..];
        assert_eq!(read_capped(&mut left), None);
        assert!(left.is_empty());

        let token = "0".repeat(64);
        let dir = temp("drain");
        // No broadcast.json: the mode is off.
        for (tab, token) in [(Some("7"), Some(&token[..])), (None, None)] {
            let mut left = &big[..];
            let wrote = handle(tab, token, Some(&dir), &mut left, 1, [0; 4]);
            assert_eq!(wrote, None);
            assert!(left.is_empty());
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_file_name_is_the_tab_the_time_and_the_random_bytes() {
        assert_eq!(
            file_stem(7, 1_767_000_000_000, RANDOM),
            "7-1767000000000-001abcff"
        );
    }

    fn stop_drop() -> Drop {
        drop_for(
            &input("Stop", serde_json::json!({})),
            7,
            &token(),
            &Aliases::none(),
        )
        .unwrap()
    }

    #[test]
    fn a_drop_is_written_whole_and_no_temp_file_is_left() {
        let inbox = temp("write");
        let path = write_drop(&inbox, &stop_drop(), 5, RANDOM).unwrap();
        assert_eq!(path, inbox.join("7-5-001abcff.json"));
        assert_eq!(
            Some(std::fs::read_to_string(&path).unwrap()),
            want(r#""event":"stop""#)
        );
        assert_eq!(names(&inbox), ["7-5-001abcff.json"]);
        let _ = std::fs::remove_dir_all(&inbox);
    }

    #[test]
    fn a_folder_in_the_files_place_is_refused() {
        let inbox = temp("in-the-way");
        let at = inbox.join("7-5-001abcff.json");
        std::fs::create_dir(&at).unwrap();
        assert!(write_drop(&inbox, &stop_drop(), 5, RANDOM).is_err());
        assert!(at.is_dir());
        assert_eq!(names(&inbox), ["7-5-001abcff.json"]);
        let _ = std::fs::remove_dir_all(&inbox);
    }

    #[test]
    fn a_full_inbox_takes_no_more() {
        let inbox = temp("full");
        for i in 0..MAX_FILES - 1 {
            std::fs::write(inbox.join(format!("{i}.json")), b"").unwrap();
        }
        assert!(write_drop(&inbox, &stop_drop(), 5, RANDOM).is_ok());
        assert_eq!(names(&inbox).len(), MAX_FILES);
        assert!(write_drop(&inbox, &stop_drop(), 6, RANDOM).is_err());
        assert_eq!(names(&inbox).len(), MAX_FILES);
        let _ = std::fs::remove_dir_all(&inbox);
    }

    fn run_in(profile: &Path, tab: Option<&str>, token: Option<&str>) -> Option<PathBuf> {
        let input = message("Hello.\n");
        handle(tab, token, Some(profile), &input[..], 5, RANDOM)
    }

    #[test]
    fn on_air_one_drop_lands_in_the_inbox() {
        let profile = profile(
            "on",
            r#"{"on": true, "aliases": [{"name": "Hello", "show": "Hi"}]}"#,
        );
        let path = run_in(&profile, Some("7"), Some(&token())).unwrap();
        assert_eq!(path, inbox_of(&profile).join("7-5-001abcff.json"));
        assert_eq!(
            Some(std::fs::read_to_string(&path).unwrap()),
            want(&format!(
                r#""event":"message","messageId":"{ID}","index":0,"final":false,"text":"Hi   .\n""#
            ))
        );
        let _ = std::fs::remove_dir_all(&profile);
    }

    /// Not even the folder is made.
    fn wrote_nothing(profile: &Path) -> bool {
        !profile
            .join(INBOX[0])
            .join(INBOX[1])
            .join(INBOX[2])
            .exists()
    }

    #[test]
    fn off_air_nothing_is_written() {
        for (tag, stored) in [
            ("off", r#"{"on": false, "aliases": []}"#),
            ("no-on", r#"{"aliases": []}"#),
            ("broken", "{ broken"),
        ] {
            let profile = profile(tag, stored);
            assert_eq!(run_in(&profile, Some("7"), Some(&token())), None, "{tag}");
            assert!(wrote_nothing(&profile), "{tag}");
            let _ = std::fs::remove_dir_all(&profile);
        }
        // No broadcast.json at all.
        let profile = temp("missing");
        assert_eq!(run_in(&profile, Some("7"), Some(&token())), None);
        assert!(!profile.join(INBOX[0]).exists());
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_bad_token_or_no_tab_writes_nothing() {
        let profile = profile("bad-env", r#"{"on": true}"#);
        let good = token();
        let upper = good.to_uppercase();
        let long = format!("{good}0");
        for bad in [
            None,
            Some(""),
            Some(&good[..63]),
            Some(long.as_str()),
            Some(upper.as_str()),
        ] {
            assert_eq!(run_in(&profile, Some("7"), bad), None);
        }
        for tab in [
            None,
            Some(""),
            Some("-1"),
            Some("+7"),
            Some("7a"),
            Some("..\\7"),
            Some("4294967296"),
        ] {
            assert_eq!(run_in(&profile, tab, Some(&good)), None, "{tab:?}");
        }
        assert_eq!(
            handle(Some("7"), Some(&good), None, &message("x")[..], 5, RANDOM),
            None
        );
        assert!(wrote_nothing(&profile));
        let _ = std::fs::remove_dir_all(&profile);
    }

    /// Whether a file or a folder stands in the way, the run ends quietly.
    #[test]
    fn a_folder_that_cannot_be_made_writes_nothing() {
        let profile = profile("blocked", r#"{"on": true}"#);
        let stage = profile.join(INBOX[0]).join(INBOX[1]).join(INBOX[2]);
        std::fs::write(&stage, b"x").unwrap();
        assert_eq!(run_in(&profile, Some("7"), Some(&token())), None);
        assert_eq!(std::fs::read(&stage).unwrap(), b"x");
        let _ = std::fs::remove_dir_all(&profile);
    }

    fn state_of(profile: &Path) -> PathBuf {
        crate::tab_state::INBOX
            .iter()
            .fold(profile.to_path_buf(), |p, part| p.join(part))
    }

    /// The tab's word as its drop holds it.
    fn word(state: &str) -> String {
        format!(
            r#"{{"v":1,"tab":7,"token":"{}","state":"{state}"}}"#,
            token()
        )
    }

    /// A turn's end, with text in every field that can hold some.
    fn stop() -> Vec<u8> {
        input(
            "Stop",
            serde_json::json!({
                "stop_hook_active": false,
                "last_assistant_message": r"SECRET-MESSAGE in C:\Users\example\work",
                "background_tasks": ["SECRET-TASK"],
            }),
        )
    }

    fn run_with(profile: &Path, input: &[u8]) -> Option<PathBuf> {
        handle(Some("7"), Some(&token()), Some(profile), input, 5, RANDOM)
    }

    #[test]
    fn off_air_a_turn_s_end_writes_one_word_and_no_text() {
        for (tag, stored) in [
            ("w-off", Some(r#"{"on": false, "aliases": []}"#)),
            ("w-broken", Some("{ broken")),
            ("w-missing", None),
        ] {
            let profile = stored.map_or_else(|| temp(tag), |s| profile(tag, s));
            assert_eq!(run_with(&profile, &stop()), None, "{tag}");
            let folder = state_of(&profile);
            assert_eq!(names(&folder), ["7-5-001abcff.json"], "{tag}");
            assert_eq!(
                std::fs::read_to_string(folder.join("7-5-001abcff.json")).unwrap(),
                word("done"),
                "{tag}"
            );
            // The Stage's inbox is not even made: the word's folder is alone.
            assert!(!inbox_of(&profile).exists(), "{tag}");
            assert_eq!(names(folder.parent().unwrap()), ["state"], "{tag}");
            let _ = std::fs::remove_dir_all(&profile);
        }
    }

    #[test]
    fn off_air_each_event_writes_its_word_or_nothing_and_never_its_text() {
        let events = [
            (
                "UserPromptSubmit",
                serde_json::json!({"prompt": "SECRET-PROMPT"}),
                Some("working"),
            ),
            (
                "PreToolUse",
                serde_json::json!({"tool_name": "Bash", "tool_use_id": "toolu_01", "tool_input": {"command": "SECRET-COMMAND"}}),
                Some("working"),
            ),
            (
                "PreToolUse",
                serde_json::json!({"tool_name": "AskUserQuestion", "tool_input": {"questions": ["SECRET-QUESTION"]}}),
                Some("asks"),
            ),
            (
                "PostToolUse",
                serde_json::json!({"tool_name": "Bash", "tool_response": "SECRET-OUTPUT", "duration_ms": 12}),
                Some("working"),
            ),
            (
                "PostToolUseFailure",
                serde_json::json!({"tool_name": "Bash", "error": "SECRET-ERROR"}),
                Some("working"),
            ),
            (
                "PermissionRequest",
                serde_json::json!({"tool_name": "Bash", "tool_input": {"command": "SECRET-COMMAND"}}),
                Some("asks"),
            ),
            (
                "Notification",
                serde_json::json!({"message": "SECRET-NOTE", "title": "SECRET-TITLE", "notification_type": "permission_prompt"}),
                Some("asks"),
            ),
            (
                "Notification",
                serde_json::json!({"message": "SECRET-NOTE", "notification_type": "idle_prompt"}),
                Some("done"),
            ),
            (
                "Notification",
                serde_json::json!({"message": "SECRET-NOTE", "notification_type": "auth_success"}),
                None,
            ),
            (
                "MessageDisplay",
                serde_json::json!({"message_id": ID, "index": 0, "final": true, "delta": "SECRET-TEXT\n"}),
                None,
            ),
            (
                "SessionStart",
                serde_json::json!({"source": "startup"}),
                None,
            ),
            ("SubagentStop", serde_json::json!({}), None),
        ];
        for (n, (event, more, state)) in events.into_iter().enumerate() {
            let profile = profile(&format!("each-{n}"), r#"{"on": false}"#);
            assert_eq!(run_with(&profile, &input(event, more)), None, "{event}");
            match state {
                Some(state) => {
                    let folder = state_of(&profile);
                    assert_eq!(names(&folder), ["7-5-001abcff.json"], "{event}");
                    let text = std::fs::read_to_string(folder.join("7-5-001abcff.json")).unwrap();
                    assert_eq!(text, word(state), "{event}");
                    for no in ["SECRET", "made-up", "example", "Bash", "toolu"] {
                        assert!(!text.contains(no), "{event}: {no}");
                    }
                }
                None => assert!(wrote_nothing(&profile), "{event}"),
            }
            let _ = std::fs::remove_dir_all(&profile);
        }
    }

    #[test]
    fn on_air_a_tool_s_start_writes_the_stage_s_drop_and_the_tab_s_word() {
        let profile = profile("both", r#"{"on": true}"#);
        let tool = input(
            "PreToolUse",
            serde_json::json!({"tool_name": "Bash", "tool_input": {"command": "SECRET-COMMAND"}}),
        );
        let path = run_with(&profile, &tool).unwrap();
        assert_eq!(path, inbox_of(&profile).join("7-5-001abcff.json"));
        assert_eq!(
            Some(std::fs::read_to_string(&path).unwrap()),
            want(r#""event":"toolStart","kind":"run""#)
        );
        let state = state_of(&profile);
        assert_eq!(names(&state), ["7-5-001abcff.json"]);
        assert_eq!(
            std::fs::read_to_string(state.join("7-5-001abcff.json")).unwrap(),
            word("working")
        );
        let _ = std::fs::remove_dir_all(&profile);
        // A message on air makes its card and tells no state.
        let profile = self::profile("card-only", r#"{"on": true}"#);
        assert!(run_in(&profile, Some("7"), Some(&token())).is_some());
        assert!(!state_of(&profile).exists());
        let _ = std::fs::remove_dir_all(&profile);
        // A word on air with no card: the event is not the Stage's.
        let profile = self::profile("word-only", r#"{"on": true}"#);
        let asked = input(
            "PermissionRequest",
            serde_json::json!({"tool_name": "Bash"}),
        );
        assert_eq!(run_with(&profile, &asked), None);
        assert_eq!(
            std::fs::read_to_string(state_of(&profile).join("7-5-001abcff.json")).unwrap(),
            word("asks")
        );
        assert!(!inbox_of(&profile).exists());
        let _ = std::fs::remove_dir_all(&profile);
    }

    /// The Stage's drop does not wait on the tab's word.
    /// The numbers of a session that ended go from its tab (`tab_meter.rs`):
    /// one drop with no value and no text, on air and off air.
    #[test]
    fn a_session_s_end_writes_the_drop_that_takes_the_tab_s_numbers_away() {
        let meter_of = |profile: &Path| {
            crate::tab_meter::INBOX
                .iter()
                .fold(profile.to_path_buf(), |p, part| p.join(part))
        };
        for (tag, stored) in [
            ("end-off", r#"{"on": false}"#),
            ("end-on", r#"{"on": true}"#),
        ] {
            for reason in ["clear", "resume", "logout", "prompt_input_exit", "other"] {
                let profile = profile(tag, stored);
                let end = input(
                    "SessionEnd",
                    serde_json::json!({"reason": reason, "note": "SECRET-NOTE"}),
                );
                // It is no card of the Stage and no word of the tab.
                assert_eq!(run_with(&profile, &end), None, "{tag} {reason}");
                let folder = meter_of(&profile);
                assert_eq!(names(&folder), ["7-5-001abcff.json"], "{tag} {reason}");
                assert_eq!(
                    std::fs::read_to_string(folder.join("7-5-001abcff.json")).unwrap(),
                    format!(
                        r#"{{"v":1,"tab":7,"token":"{}","percent":null,"cents":null,"model":null}}"#,
                        token()
                    )
                );
                assert!(!state_of(&profile).exists() && !inbox_of(&profile).exists());
                let _ = std::fs::remove_dir_all(&profile);
            }
        }
        // No other event writes there, and a bad token writes nothing.
        let profile = profile("end-none", r#"{"on": true}"#);
        for event in ["Stop", "SessionStart", "UserPromptSubmit", "SubagentStop"] {
            let _ = run_with(&profile, &input(event, serde_json::json!({})));
        }
        let end = input("SessionEnd", serde_json::json!({"reason": "other"}));
        assert_eq!(
            handle(Some("7"), Some("ff"), Some(&profile), &end[..], 5, RANDOM),
            None
        );
        assert!(!meter_of(&profile).exists());
        let hook = code(include_str!("stage_hook.rs"));
        assert_eq!(hook.matches("crate::tab_meter::").count(), 4);
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn on_air_a_full_state_folder_does_not_stop_the_stage_s_drop() {
        let profile = profile("full-state", r#"{"on": true}"#);
        let state = stage_dir::make(&profile, &crate::tab_state::INBOX).unwrap();
        for n in 0..crate::tab_state::MAX_FILES {
            std::fs::write(state.join(format!("9-1-{n:08x}.json")), b"{}").unwrap();
        }
        let tool = input("PreToolUse", serde_json::json!({"tool_name": "Bash"}));
        assert!(run_with(&profile, &tool).is_some());
        assert_eq!(names(&state).len(), crate::tab_state::MAX_FILES);
        assert_eq!(names(&inbox_of(&profile)), ["7-5-001abcff.json"]);
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_bad_token_no_tab_or_too_much_input_writes_no_word() {
        let profile = profile("bad-word", r#"{"on": false}"#);
        let good = token();
        let upper = good.to_uppercase();
        let long = format!("{good}0");
        for bad in [
            None,
            Some(""),
            Some(&good[..63]),
            Some(long.as_str()),
            Some(upper.as_str()),
        ] {
            assert_eq!(
                handle(Some("7"), bad, Some(&profile), &stop()[..], 5, RANDOM),
                None
            );
        }
        for tab in [None, Some(""), Some("-1"), Some("7a"), Some("..\\7")] {
            assert_eq!(
                handle(tab, Some(&good), Some(&profile), &stop()[..], 5, RANDOM),
                None,
                "{tab:?}"
            );
        }
        assert_eq!(
            handle(Some("7"), Some(&good), None, &stop()[..], 5, RANDOM),
            None
        );
        // An input over the cap is dropped whole: its event is not read.
        let big = input(
            "Stop",
            serde_json::json!({"last_assistant_message": "x".repeat(MAX_STDIN as usize)}),
        );
        assert_eq!(run_with(&profile, &big), None);
        assert!(wrote_nothing(&profile));
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn the_word_is_written_before_the_mode_is_read_and_the_card_only_after() {
        let hook = code(include_str!("stage_hook.rs"));
        let handle = &hook[hook.find("fnhandle(").unwrap()..hook.find("pubfnrun()").unwrap()];
        assert!(handle.contains(
            "letprofile=profile?;letinput=input?;\
             ifletSome(state)=crate::tab_state::from_input(&input){\
             lettold=crate::tab_state::Drop{v:1,tab,token:token.to_owned(),state,};\
             let_=crate::tab_state::write(profile,&told,&file_stem(tab,now_ms,random));}\
             ifcrate::tab_meter::ended(&input){\
             letgone=crate::tab_meter::Drop::of(tab,token,crate::tab_meter::Meter::default());\
             let_=crate::tab_meter::write(profile,&gone,&file_stem(tab,now_ms,random));}\
             letstored=file::read(profile);if!stored.on(){returnNone;}\
             letdrop=drop_for(&input,tab,token,&Aliases::new(stored.aliases()))?;"
        ));
        assert_eq!(hook.matches("crate::tab_state::").count(), 3);
        // The tab and the token are checked first.
        let word = handle.find("crate::tab_state::from_input").unwrap();
        assert!(handle.find("lettab=parse_tab(tab?)?;").unwrap() < word);
        assert!(
            handle
                .find("lettoken=token.filter(|t|token_shape(t))?;")
                .unwrap()
                < word
        );
        // Off air the run ends before the Stage's folder is made.
        assert!(handle.find("if!stored.on()").unwrap() < handle.find("stage_dir::make(").unwrap());
    }

    /// The hook's code, with no comments and no tests, and no spaces.
    fn code(source: &str) -> String {
        // Not at the first `cfg(test)`: in some files that is near the top.
        let source = source.split("mod tests {").next().unwrap_or(source);
        source
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect()
    }

    #[test]
    fn the_hook_reads_no_other_field_of_its_input() {
        let hook = code(include_str!("stage_hook.rs"));
        assert!(hook.contains(
            "#[derive(Deserialize)]structInput{hook_event_name:Option<String>,message_id:Option<String>,index:Option<u32>,r#final:Option<bool>,delta:Option<String>,tool_name:Option<String>,tool_use_id:Option<String>,duration_ms:Option<f64>,session_id:Option<String>,}"
        ));
        for no in [
            "tool_input",
            "tool_response",
            "cwd",
            "transcript_path",
            "turn_id",
            "error:",
        ] {
            assert!(!hook.contains(no), "{no}");
        }
        // The session's id is read in one place, and only an id of the
        // shape that `claude` takes goes on (`reopen.rs`).
        let id = ["session", "_id"].concat();
        assert_eq!(hook.matches(&id).count(), 3);
        assert!(hook
            .contains("letsession=input.session_id.filter(|id|crate::resume::session_id_ok(id));"));
        // The input is parsed into that struct and in no other way.
        assert_eq!(hook.matches("from_slice").count(), 1);
        assert!(hook.contains("letinput:Input=serde_json::from_slice(input).ok()?;"));
        assert!(!hook.contains("Value") && !hook.contains("from_str"));
        // The raw name goes to the list of kinds and nowhere else.
        assert_eq!(hook.matches("input.tool_name").count(), 1);
        assert!(
            hook.contains("letkind=input.tool_name.as_deref().map_or(ToolKind::Other,kind_of);")
        );
    }

    #[test]
    fn no_part_of_a_path_comes_from_stdin() {
        let hook = code(include_str!("stage_hook.rs"));
        assert!(
            hook.contains("constINBOX:[&str;4]=[\".626labs\",\"terminal\",\"stage\",\"inbox\"];")
        );
        assert_eq!(hook.matches("stage_dir::make(").count(), 1);
        assert!(hook.contains("stage_dir::make(profile,&INBOX)"));
        assert_eq!(hook.matches(".join(").count(), 2);
        assert!(hook.contains("lettemp=inbox.join(format!(\"{stem}.626tmp\"));"));
        assert!(hook.contains("letdone=inbox.join(format!(\"{stem}.json\"));"));
        assert!(hook.contains("letstem=file_stem(drop.tab,now_ms,random);"));
        for no in [".push(", "PathBuf::from", "Path::new", "with_file_name"] {
            assert!(!hook.contains(no), "{no}");
        }
    }

    #[test]
    fn main_runs_the_hook_before_any_of_the_app() {
        let main = code(include_str!("main.rs"));
        let hook = "fnmain(){let_=dll::limit();ifstd::env::args_os().nth(1).is_some_and(|a|a==stage_hook::FLAG){stage_hook::run();return;}";
        assert_eq!(FLAG, "--stage-hook");
        assert_eq!(main.matches(hook).count(), 1);
        let at = main.find(hook).unwrap();
        for later in [
            "agent_start::run(",
            "tauri::Builder::default()",
            "tauri_plugin_single_instance::init(",
        ] {
            assert!(at < main.find(later).unwrap(), "{later}");
        }
    }

    #[test]
    fn the_hook_prints_nothing() {
        for (name, source) in [
            ("stage_hook.rs", include_str!("stage_hook.rs")),
            ("tab_state.rs", include_str!("tab_state.rs")),
            ("tab_meter.rs", include_str!("tab_meter.rs")),
            ("stage_dir.rs", include_str!("broadcast/stage_dir.rs")),
            ("file.rs", include_str!("broadcast/file.rs")),
            ("mask.rs", include_str!("broadcast/mask.rs")),
        ] {
            let source = code(source);
            for no in ["println!", "print!", "dbg!", "stdout", "stderr"] {
                assert!(!source.contains(no), "{name}: {no}");
            }
        }
        // A panic says nothing and ends the run.
        let hook = code(include_str!("stage_hook.rs"));
        assert!(hook
            .contains("std::panic::set_hook(Box::new(|_|{}));let_=std::panic::catch_unwind(||{"));
        assert!(!hook.contains("process::exit"));
    }
}
