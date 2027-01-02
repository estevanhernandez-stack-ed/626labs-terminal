//! The numbers of the Claude Code session in a tab: how full its context is,
//! what the session cost so far, and the model's name. The tab shows the
//! first as a thin line on its lower edge, and all three in its tooltip.
//!
//! Claude Code gives these numbers to one place only: the status line
//! command, as JSON on its standard input. No hook has them. A session has
//! one status line, and a `statusLine` in the Terminal's own settings file
//! would take the place of the person's own. So the Terminal sets none. This
//! file is a mode of the program, `terminal.exe --tab-meter`, that the
//! person's own status line command can pass its input to. In PowerShell:
//!
//! ```text
//! $raw = [Console]::In.ReadToEnd()
//! if ($env:LABS_TERMINAL_EXE) { $raw | & $env:LABS_TERMINAL_EXE --tab-meter }
//! ```
//!
//! The mode prints nothing, so it adds nothing to the status line, and it
//! ends with code 0 in every case. It reads three values and no text of the
//! session: no message, no path, no folder and no session id. The model's
//! name is the one text, and it is kept only when it is short plain words.
//! So the rule "off air no agent text reaches the disk" stays whole.
//!
//! The numbers of a session that ended would stay on the tab. So the hook
//! (`stage_hook.rs`) writes a drop with no value when Claude Code says that
//! the session ended, and the tab's line goes.
//!
//! This file is the mode's side: the three rules, the drop and the write.
//! The reader is `tab_meter_inbox.rs`.

use crate::broadcast::stage_dir;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The first argument that starts the mode.
pub const FLAG: &str = "--tab-meter";
/// The folder of the drops under the profile folder.
pub(crate) const INBOX: [&str; 4] = [".626labs", "terminal", "stage", "meter"];
/// The most files that the folder holds. A run that finds it full writes
/// none.
pub const MAX_FILES: usize = 300;
/// The highest cost that a drop holds, in cents: 999,999.99 dollars.
pub const MAX_CENTS: u32 = 99_999_999;
/// The longest name of a model, in bytes.
pub const MAX_MODEL: usize = 40;

/// The event of Claude Code's hooks that ends a session's numbers.
const ENDED: &str = "SessionEnd";

/// The one field of a hook's input that is read here.
#[derive(Deserialize)]
struct Event {
    hook_event_name: Option<String>,
}

/// True for a hook's input that says the session ended: on exit, on
/// `/clear` and on a switch to another session. The reason is not read.
pub fn ended(input: &[u8]) -> bool {
    serde_json::from_slice::<Event>(input)
        .ok()
        .and_then(|e| e.hook_event_name)
        .is_some_and(|name| name == ENDED)
}

/// The fields of the status line's input that are read. All others are
/// skipped by the parser and never held.
#[derive(Deserialize)]
struct Input {
    context_window: Option<Window>,
    cost: Option<Cost>,
    model: Option<Model>,
}

#[derive(Deserialize)]
struct Window {
    used_percentage: Option<f64>,
}

#[derive(Deserialize)]
struct Cost {
    total_cost_usd: Option<f64>,
}

#[derive(Deserialize)]
struct Model {
    display_name: Option<String>,
}

/// How full the context is, 0 to 100, from Claude Code's own percentage. A
/// value over 100 is 100. None for a value that is no number or is below 0.
pub fn percent_of(used: f64) -> Option<u8> {
    (used.is_finite() && used >= 0.0).then(|| used.round().min(100.0) as u8)
}

/// The cost in cents, from Claude Code's own estimate in dollars. None for
/// a value that is no number, is below 0 or is over [`MAX_CENTS`].
pub fn cents_of(usd: f64) -> Option<u32> {
    let cents = (usd * 100.0).round();
    (usd.is_finite() && usd >= 0.0 && cents <= f64::from(MAX_CENTS)).then_some(cents as u32)
}

/// True for a model's name that a drop can hold: 1 to [`MAX_MODEL`] ASCII
/// letters, digits, spaces, dots, hyphens and round brackets, and the first
/// is a letter or a digit.
pub fn model_ok(name: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'.' | b'-' | b'(' | b')');
    name.len() <= MAX_MODEL
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric())
        && name.bytes().all(plain)
}

/// The three values. Each one is there or not. With none the session
/// ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meter {
    pub percent: Option<u8>,
    pub cents: Option<u32>,
    pub model: Option<String>,
}

impl Meter {
    /// True when no value is there.
    pub fn is_empty(&self) -> bool {
        self.percent.is_none() && self.cents.is_none() && self.model.is_none()
    }
}

/// The values that a status line's input holds, or none: bad JSON, a value
/// of another type, or an input with none of the three. So the mode never
/// writes the drop that says "ended".
pub fn from_input(input: &[u8]) -> Option<Meter> {
    let input: Input = serde_json::from_slice(input).ok()?;
    let used = input.context_window.and_then(|w| w.used_percentage);
    let usd = input.cost.and_then(|c| c.total_cost_usd);
    let name = input.model.and_then(|m| m.display_name);
    let meter = Meter {
        percent: used.and_then(percent_of),
        cents: usd.and_then(cents_of),
        model: name.filter(|n| model_ok(n)),
    };
    (!meter.is_empty()).then_some(meter)
}

/// One drop file. A file with any other field is not a drop.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drop {
    pub v: u8,
    pub tab: u32,
    pub token: String,
    pub percent: Option<u8>,
    pub cents: Option<u32>,
    pub model: Option<String>,
}

impl Drop {
    /// The drop of a tab's values.
    pub fn of(tab: u32, token: &str, meter: Meter) -> Self {
        Self {
            v: 1,
            tab,
            token: token.to_owned(),
            percent: meter.percent,
            cents: meter.cents,
            model: meter.model,
        }
    }

    /// The values of a drop that a reader can trust: each one is in its
    /// range. The reader checks again what was written. A drop with no
    /// value says that the session ended.
    pub fn meter(&self) -> Option<Meter> {
        let fits = self.percent.is_none_or(|p| p <= 100)
            && self.cents.is_none_or(|c| c <= MAX_CENTS)
            && self.model.as_deref().is_none_or(model_ok);
        (self.v == 1 && fits).then(|| Meter {
            percent: self.percent,
            cents: self.cents,
            model: self.model.clone(),
        })
    }
}

/// Writes the drop as `<stem>.json` in the folder under `profile`: a
/// `.626tmp` file first, then one rename, so a reader never sees half a file.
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

/// One run with its inputs passed in. The order: stdin (read to its end in
/// every case), the tab and the token, the profile folder, the values, the
/// write. A step that fails ends it with nothing written.
fn handle(
    tab: Option<&str>,
    token: Option<&str>,
    profile: Option<&Path>,
    stdin: impl Read,
    now_ms: u128,
    random: [u8; 4],
) -> Option<PathBuf> {
    let input = crate::stage_hook::read_capped(stdin);
    let tab = crate::stage_hook::parse_tab(tab?)?;
    let token = token.filter(|t| crate::stage_hook::token_shape(t))?;
    let profile = profile?;
    let meter = from_input(&input?)?;
    let stem = crate::stage_hook::file_stem(tab, now_ms, random);
    write(profile, &Drop::of(tab, token, meter), &stem).ok()
}

/// The mode of the program. It prints nothing, it returns, and the program
/// exits 0.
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
mod tests;
