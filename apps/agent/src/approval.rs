//! The approval bar (Phase 2). When an openFile or openTerminal path is a
//! real local path outside every allowed folder, the Agent asks the person
//! at the machine first: Allow once, Always allow (adds the folder) or Deny.
//!
//! That is the only refusal that can prompt. An action turned off in
//! Settings stays off, and every other refusal (unknown sender, bad path
//! text, a link out of an allowed folder, a missing file) stays a hard
//! refusal with no prompt; `actions.rs` decides that before it gets here.
//!
//! This module holds the parts with no desktop: the prompt text (plain text
//! only), the wait, the reading of the answer and the cap on prompts.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::activity_log::CommandKind;

pub const ALLOW_ONCE: &str = "Allow once";
pub const ALWAYS_ALLOW: &str = "Always allow";
pub const DENY: &str = "Deny";

/// The wait when the person was at the machine.
pub const WAIT_AT_DESK: Duration = Duration::from_secs(45);
/// The wait when there was no keyboard or mouse input for [`AWAY_AFTER`].
/// The Lab's lease is 90 s from the claim. 70 s leaves 20 s for the
/// report and its retries, so a prompt never outlasts the lease (no second
/// delivery, no expired command for an action that ran).
pub const WAIT_AWAY: Duration = Duration::from_secs(70);
/// The Lab's command lease, counted from the poll that claims it.
pub const LAB_LEASE: Duration = Duration::from_secs(90);
pub const AWAY_AFTER: Duration = Duration::from_secs(120);

/// At most this many prompts per sender kind in [`RATE_WINDOW`].
pub const RATE_LIMIT: usize = 3;
pub const RATE_WINDOW: Duration = Duration::from_secs(60);

/// What the person chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Once,
    Always,
    Deny,
    NoAnswer,
}

impl Choice {
    /// The word for the activity log.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Always => "always",
            Self::Deny => "deny",
            Self::NoAnswer => "noAnswer",
        }
    }
}

/// How long to wait, from the time since the last keyboard or mouse input.
pub fn wait_for(idle: Duration) -> Duration {
    if idle >= AWAY_AFTER {
        WAIT_AWAY
    } else {
        WAIT_AT_DESK
    }
}

/// Reads the button the person chose. Anything else is no answer.
pub fn choice_from(answer: Option<&str>) -> Choice {
    match answer {
        Some(ALLOW_ONCE) => Choice::Once,
        Some(ALWAYS_ALLOW) => Choice::Always,
        Some(DENY) => Choice::Deny,
        _ => Choice::NoAnswer,
    }
}

/// What the prompt shows. Every string is plain text; the toast and the
/// window set it as text, never markup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub title: String,
    pub body: String,
    pub options: Vec<String>,
}

/// The command that needs approval, and what Always allow would do.
pub struct Ask<'a> {
    pub sender: &'a str,
    pub action: CommandKind,
    /// The resolved path, outside every allowed folder.
    pub path: &'a Path,
    /// The folder Always allow would add, when it may be added.
    pub folder: Option<&'a Path>,
    /// Why Always allow is off, when it is.
    pub no_always: Option<&'a str>,
}

pub fn prompt(ask: &Ask) -> Prompt {
    let what = match ask.action {
        CommandKind::OpenTerminal => format!("Open a terminal in {}.", ask.path.display()),
        _ => format!("Open {}.", ask.path.display()),
    };
    let always = match (ask.no_always, ask.folder) {
        (Some(reason), _) => format!("Always allow is off: {reason}."),
        (None, Some(f)) => format!("Always allow adds {} to the allowed folders.", f.display()),
        (None, None) => "Always allow is off.".to_owned(),
    };
    let mut options = vec![ALLOW_ONCE.to_owned()];
    if ask.no_always.is_none() && ask.folder.is_some() {
        options.push(ALWAYS_ALLOW.to_owned());
    }
    options.push(DENY.to_owned());
    Prompt {
        title: format!("Approve? From {}", ask.sender),
        body: format!("{what} It is outside the allowed folders. {always}"),
        options,
    }
}

/// Caps prompts (or reports) per sender kind in [`RATE_WINDOW`], so a sender
/// cannot flood the screen.
pub struct RateLimit {
    limit: usize,
    recent: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl Default for RateLimit {
    /// The approval bar's cap, [`RATE_LIMIT`].
    fn default() -> Self {
        Self::new(RATE_LIMIT)
    }
}

impl RateLimit {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            recent: Mutex::new(HashMap::new()),
        }
    }

    /// True when another prompt may open for this sender kind now; it then
    /// counts against the cap.
    pub fn admit(&self, lab_sender_kind: &str, now: Instant) -> bool {
        let mut recent = self.recent.lock().unwrap();
        let times = recent.entry(lab_sender_kind.to_owned()).or_default();
        while times
            .front()
            .is_some_and(|t| now.duration_since(*t) >= RATE_WINDOW)
        {
            times.pop_front();
        }
        if times.len() >= self.limit {
            return false;
        }
        times.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_is_longer_when_the_person_is_away() {
        assert_eq!(wait_for(Duration::ZERO), WAIT_AT_DESK);
        assert_eq!(wait_for(Duration::from_secs(119)), WAIT_AT_DESK);
        assert_eq!(wait_for(Duration::from_secs(120)), WAIT_AWAY);
        assert_eq!(wait_for(Duration::from_secs(3600)), WAIT_AWAY);
        // The longest wait, plus a 3 s poll, fits inside the 90 s lease.
        assert!(WAIT_AWAY + Duration::from_secs(3) < Duration::from_secs(90));
    }

    #[test]
    fn only_the_three_labels_are_choices() {
        assert_eq!(choice_from(Some("Allow once")), Choice::Once);
        assert_eq!(choice_from(Some("Always allow")), Choice::Always);
        assert_eq!(choice_from(Some("Deny")), Choice::Deny);
        assert_eq!(choice_from(Some("allow once")), Choice::NoAnswer);
        assert_eq!(choice_from(None), Choice::NoAnswer);
    }

    #[test]
    fn the_prompt_names_the_folder_always_allow_adds() {
        let p = prompt(&Ask {
            sender: "Duet (connected app)",
            action: CommandKind::OpenTerminal,
            path: Path::new(r"C:\Work\app"),
            folder: Some(Path::new(r"C:\Work\app")),
            no_always: None,
        });
        assert_eq!(p.title, "Approve? From Duet (connected app)");
        assert_eq!(
            p.body,
            r"Open a terminal in C:\Work\app. It is outside the allowed folders. Always allow adds C:\Work\app to the allowed folders."
        );
        assert_eq!(p.options, vec![ALLOW_ONCE, ALWAYS_ALLOW, DENY]);
    }

    #[test]
    fn a_broad_folder_leaves_out_always_allow_and_says_why() {
        let p = prompt(&Ask {
            sender: "x (agent key)",
            action: CommandKind::OpenFile,
            path: Path::new(r"C:\Users\someone\notes.md"),
            folder: None,
            no_always: Some("this is your whole profile, or a folder that holds it"),
        });
        assert_eq!(p.options, vec![ALLOW_ONCE, DENY]);
        assert!(p
            .body
            .contains("Always allow is off: this is your whole profile"));
    }

    #[test]
    fn the_longest_wait_leaves_room_for_the_report_inside_the_lease() {
        // Report: up to 5 s per call, plus at least one retry.
        assert!(WAIT_AWAY.max(WAIT_AT_DESK) + Duration::from_secs(15) <= LAB_LEASE);
    }

    #[test]
    fn at_most_three_prompts_a_minute_per_sender_kind() {
        let limit = RateLimit::default();
        let t0 = Instant::now();
        for _ in 0..3 {
            assert!(limit.admit("agent", t0));
        }
        assert!(!limit.admit("agent", t0 + Duration::from_secs(10)));
        // Another kind has its own count.
        assert!(limit.admit("oauth", t0));
        // A minute after the first, room again.
        assert!(limit.admit("agent", t0 + RATE_WINDOW));
    }
}
