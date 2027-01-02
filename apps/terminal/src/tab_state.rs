//! What the Claude Code session in a tab does now, as its own hooks say it:
//! it works, it asks for the person, or its turn is done. The tab's mark
//! (`attention.rs`) then comes from the event, and not from the time of a
//! bell. A tab with no hooks keeps the bell rule.
//!
//! The hook (`stage_hook.rs`) writes one small drop for an event that tells a
//! state, on air and off air. The drop holds the tab, the tab's token and one
//! of three fixed words. It holds no text of the session: no message, no
//! prompt, no tool's name, no path and no session id. So the rule "off air no
//! agent text reaches the disk" stays whole.
//!
//! This file is the hook's side: the rule, the drop and the write. It prints
//! nothing. The reader is `tab_state_inbox.rs`.

use crate::broadcast::stage_dir;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The folder of the drops under the profile folder.
pub(crate) const INBOX: [&str; 4] = [".626labs", "terminal", "stage", "state"];
/// The most files that the folder holds. A hook that finds it full writes
/// none.
pub const MAX_FILES: usize = 300;

/// The three words. A drop and the window's event hold one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// The turn goes on.
    Working,
    /// The session waits for a permission or an answer.
    Asks,
    /// The turn ended.
    Done,
}

/// The fields of the hook's input that the state is read from. All others
/// are skipped by the parser and never held.
#[derive(Deserialize)]
struct Input {
    hook_event_name: Option<String>,
    notification_type: Option<String>,
    tool_name: Option<String>,
}

/// The state that one event tells, or none. The names are Claude Code's own.
/// A notification is read by its type, and a tool's start by two names: the
/// tool that puts a question to the person, and the tool that shows a plan
/// for the person to approve. Claude Code's hooks reference says that both
/// need the person.
pub fn state_of(event: &str, notification: Option<&str>, tool: Option<&str>) -> Option<State> {
    match event {
        "UserPromptSubmit" | "PostToolUse" | "PostToolUseFailure" => Some(State::Working),
        "PreToolUse" if matches!(tool, Some("AskUserQuestion" | "ExitPlanMode")) => {
            Some(State::Asks)
        }
        "PreToolUse" => Some(State::Working),
        "PermissionRequest" => Some(State::Asks),
        "Notification" => match notification? {
            "permission_prompt"
            | "elicitation_dialog"
            | "elicitation_url_dialog"
            | "agent_needs_input" => Some(State::Asks),
            "idle_prompt" | "agent_completed" => Some(State::Done),
            _ => None,
        },
        "Stop" => Some(State::Done),
        _ => None,
    }
}

/// The state that a hook's input tells, or none: bad JSON, or an event that
/// tells no state.
pub fn from_input(input: &[u8]) -> Option<State> {
    let input: Input = serde_json::from_slice(input).ok()?;
    state_of(
        input.hook_event_name.as_deref()?,
        input.notification_type.as_deref(),
        input.tool_name.as_deref(),
    )
}

/// One drop file. A file with any other field is not a drop.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drop {
    pub v: u8,
    pub tab: u32,
    pub token: String,
    pub state: State,
}

/// Writes the drop as `<stem>.json` in the folder under `profile`: a
/// `.626tmp` file first, then one rename, so a reader never sees half a file.
/// The stem is the hook's own (`stage_hook.rs`).
pub fn write(profile: &Path, drop: &Drop, stem: &str) -> std::io::Result<PathBuf> {
    let inbox = stage_dir::make(profile, &INBOX)?;
    if std::fs::read_dir(&inbox)?.take(MAX_FILES).count() >= MAX_FILES {
        return Err(std::io::Error::other("the folder is full"));
    }
    let temp = inbox.join(format!("{stem}.626tmp"));
    let done = inbox.join(format!("{stem}.json"));
    stage_dir::put(&done, &temp, &serde_json::to_vec(drop)?)?;
    Ok(done)
}

#[cfg(test)]
mod tests;
