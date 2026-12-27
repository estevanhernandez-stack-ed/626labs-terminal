//! Timed approvals (build plan item 6): timed-approvals.json in the Agent
//! home. A grant lets one exact command, or one recipe with the same
//! parameter values, run without a prompt for 1, 7 or 30 days. It never
//! lasts longer than 30 days.
//!
//! This item holds the store, the key and the choices. The command flow
//! does not read it yet (the next item wires it in).
//!
//! # The key
//!
//! `key` is the lowercase hex SHA-256 of a length-prefixed encoding (each
//! field is a u64 little-endian length, then its bytes, so no two field
//! lists encode alike) of: a version tag; the subject; the canonical folder
//! (see [`canonical_folder`]); the exact command text, or for a recipe the
//! recipe hash and its parameter values in sorted name order; the sender
//! kind; the Lab's sender id; and the machine id from machine.json. One
//! character of change in any field gives a different key. A re-enroll
//! gives a new machine id, so every earlier grant misses.
//!
//! [`key`] returns `None` when the sender id or the machine id is empty:
//! with no id there is nothing to bind the grant to, so it never matches.
//!
//! # Fail closed
//!
//! A file that cannot be read or parsed, or that holds any entry that
//! fails the checks (a bad id or key, an expiry more than 30 days after
//! its grant, more than 100 entries), loads as no grants plus a `damaged`
//! flag. `load` and `find` never rewrite a damaged file. Only a new grant
//! or Revoke all replaces it. Expired entries are dropped on load and on
//! every find; `find` saves the pruned list when it dropped any.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::recipes::{ParamKind, Recipe};

pub const FILE: &str = "timed-approvals.json";
pub const VERSION: u32 = 1;
/// At most this many live entries.
pub const MAX_LIVE: usize = 100;
/// The longest a grant may last.
pub const MAX_DAYS: u64 = 30;
const DAY_MS: u64 = 86_400_000;
const MAX_LABEL_CHARS: usize = 80;

/// What a grant covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Subject {
    Command,
    Recipe,
}

impl Subject {
    fn word(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Recipe => "recipe",
        }
    }
}

/// What the key is made over, besides the folder and the sender.
#[derive(Debug, Clone, Copy)]
pub enum KeyBody<'a> {
    /// The exact command text.
    Command(&'a str),
    /// A recipe by its hash ([`crate::recipes::hash`]) and the parameter
    /// values it runs with.
    Recipe {
        hash: &'a str,
        params: &'a BTreeMap<String, String>,
    },
}

impl KeyBody<'_> {
    pub fn subject(&self) -> Subject {
        match self {
            Self::Command(_) => Subject::Command,
            Self::Recipe { .. } => Subject::Recipe,
        }
    }
}

/// One grant on disk. camelCase, like every file in the Agent home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub subject: Subject,
    pub key: String,
    pub label: String,
    pub folder: String,
    pub sender_kind: String,
    pub sender_name: String,
    pub granted_at_ms: u64,
    pub expires_at_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoreFile {
    version: u32,
    entries: Vec<Entry>,
}

/// An entry as the window sees it. The key stays in the Agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewEntry {
    pub id: String,
    pub subject: Subject,
    pub label: String,
    pub folder: String,
    pub sender_kind: String,
    pub sender_name: String,
    pub granted_at_ms: u64,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimedView {
    pub entries: Vec<ViewEntry>,
    /// The file exists but could not be trusted, so no grant is live.
    pub damaged: bool,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ---- the key ---------------------------------------------------------

/// The folder as the key sees it: backslashes only, no trailing backslash
/// (except a drive root), lowercase. The caller passes the resolved path.
#[cfg(windows)]
pub fn canonical_folder(resolved: &str) -> String {
    let mut s = resolved.replace('/', "\\").to_lowercase();
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s
}

/// On a Mac: the resolved path as the file system gave it, with no trailing
/// slash (except the root). It is not lowercased and not normalized: a volume
/// can tell two spellings apart, and a grant for one must never cover the
/// other. Two spellings of one folder only mean that the person is asked
/// again.
#[cfg(unix)]
pub fn canonical_folder(resolved: &str) -> String {
    let mut s = resolved.to_owned();
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    s
}

fn put(buf: &mut Vec<u8>, field: &[u8]) {
    buf.extend_from_slice(&(field.len() as u64).to_le_bytes());
    buf.extend_from_slice(field);
}

/// The key of a grant. See the module comment. `None` when the sender id
/// or the machine id is empty.
pub fn key(
    body: &KeyBody<'_>,
    resolved_folder: &str,
    sender_kind: &str,
    sender_id: &str,
    machine_id: &str,
) -> Option<String> {
    if sender_id.is_empty() || machine_id.is_empty() {
        return None;
    }
    let mut buf = Vec::new();
    put(&mut buf, b"626labs-timed-approval-v1");
    put(&mut buf, body.subject().word().as_bytes());
    put(&mut buf, canonical_folder(resolved_folder).as_bytes());
    match body {
        KeyBody::Command(text) => put(&mut buf, text.as_bytes()),
        KeyBody::Recipe { hash, params } => {
            put(&mut buf, hash.as_bytes());
            put(&mut buf, &(params.len() as u64).to_le_bytes());
            // A BTreeMap iterates in sorted name order.
            for (name, value) in params.iter() {
                put(&mut buf, name.as_bytes());
                put(&mut buf, value.as_bytes());
            }
        }
    }
    put(&mut buf, sender_kind.as_bytes());
    put(&mut buf, sender_id.as_bytes());
    put(&mut buf, machine_id.as_bytes());
    Some(hex(&Sha256::digest(&buf)))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

// ---- the choices -----------------------------------------------------

/// A command that asks for admin rights. Case-insensitive, on the whole
/// text: `runas` (also in `-Verb RunAs` and `-Verb:RunAs`), `sudo` (also
/// `gsudo`), and `Start-Process` (or `saps`) with any `-Verb`. A false
/// match only costs the person a timed choice, so the check errs wide.
#[cfg(windows)]
pub fn asks_for_admin(command: &str) -> bool {
    let lower = command.to_lowercase();
    if lower.contains("runas") || lower.contains("sudo") {
        return true;
    }
    let words: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || matches!(c, ':' | '=' | ';' | '(' | ')' | '"' | '\''))
        .filter(|w| !w.is_empty())
        .collect();
    let starts_process = words.iter().any(|w| *w == "start-process" || *w == "saps");
    starts_process && words.iter().any(|w| w.starts_with("-v"))
}

/// A command that asks for admin rights on a Mac. Case-insensitive, on the
/// whole text, and again with quotes and backslashes taken out, as the shell
/// reads `su''do` as `sudo`. A false match only costs the person a timed
/// choice, so the check errs wide. It cannot see into a script or a variable.
///
/// - `sudo` (also `visudo`), `doas` and `pkexec`, anywhere; `su` as a word.
/// - `osascript` with `administrator`.
/// - `launchctl` with `bootstrap` and `system`.
/// - `authorizationdb` and `execute-with-privileges` (both of `security`),
///   `dscl` and `dsenableroot` (users and groups), `csrutil`.
/// - `spctl` with `--master-disable` or `--global-disable`.
/// - `chown` with `root`; `chmod` with a setuid or setgid form.
#[cfg(unix)]
pub fn asks_for_admin(command: &str) -> bool {
    let lower = command.to_lowercase();
    let bare: String = lower
        .chars()
        .filter(|c| !matches!(c, '\'' | '"' | '\\'))
        .collect();
    admin_in_text(&lower) || admin_in_text(&bare)
}

#[cfg(unix)]
fn admin_in_text(text: &str) -> bool {
    const ANYWHERE: [&str; 8] = [
        "sudo",
        "doas",
        "pkexec",
        "authorizationdb",
        "execute-with-privileges",
        "dscl",
        "dsenableroot",
        "csrutil",
    ];
    let has = |w: &str| text.contains(w);
    let su = text
        .split(|c: char| c.is_whitespace() || ";&|()<>{}'\"`$=:/\\".contains(c))
        .any(|w| w == "su");
    // `4755`, `2755`, `u+s`, `g=rws`.
    let setuid = |w: &str| {
        let octal = w.trim_start_matches('0');
        let octal = octal.len() == 4
            && octal.bytes().all(|b| (b'0'..=b'7').contains(&b))
            && !matches!(octal.as_bytes()[0], b'1');
        let symbolic = w.split(',').any(|part| {
            part.find(['+', '='])
                .is_some_and(|at| part[at + 1..].contains('s'))
        });
        octal || symbolic
    };
    su || ANYWHERE.into_iter().any(has)
        || (has("osascript") && has("administrator"))
        || (has("launchctl") && has("bootstrap") && has("system"))
        || (has("spctl") && (has("--master-disable") || has("--global-disable")))
        || (has("chown") && has("root"))
        || (has("chmod")
            && text
                .split(|c: char| c.is_whitespace() || ";&|()'\"`".contains(c))
                .any(setuid))
}

/// The choices the bar may offer. `command` is the exact text that would
/// run (for a recipe, the rendered command). Only "once" when the subject
/// is a recipe with a text parameter or the admin flag, or when the
/// command asks for admin rights.
pub fn offered_choices(subject: Subject, recipe: Option<&Recipe>, command: &str) -> Vec<String> {
    let once_only = asks_for_admin(command)
        || match subject {
            Subject::Command => false,
            // A recipe subject with no recipe cannot be judged: once.
            Subject::Recipe => {
                recipe.is_none_or(|r| r.admin || r.params.iter().any(|p| p.kind == ParamKind::Text))
            }
        };
    let all: &[&str] = if once_only {
        &["once"]
    } else {
        &["once", "1d", "7d", "30d"]
    };
    all.iter().map(|s| (*s).to_owned()).collect()
}

/// A timed choice's length in milliseconds. Only "1d", "7d" and "30d".
pub fn duration_ms(choice: &str) -> Option<u64> {
    let days = match choice {
        "1d" => 1,
        "7d" => 7,
        "30d" => 30,
        _ => return None,
    };
    debug_assert!(days <= MAX_DAYS);
    Some(days * DAY_MS)
}

/// Whole days left, rounded UP: a 7-day grant just made shows 7, not 6.
/// Under one hour is 0, which reads "less than an hour left".
const HOUR_MS: u64 = 3_600_000;

pub fn days_left(expires_at_ms: u64, now: u64) -> u64 {
    let left = expires_at_ms.saturating_sub(now);
    // Round up, so a grant just made reads its full length. Under an hour
    // is 0, said as "less than an hour left".
    if left < HOUR_MS {
        0
    } else {
        left.div_ceil(DAY_MS)
    }
}

/// The words for a day count: "less than an hour left", "1 day left", "N days left".
/// The one shared wording for the toast, the reply and the approvals view.
pub fn days_left_words(days: u64) -> String {
    match days {
        0 => "less than an hour left".to_owned(),
        1 => "1 day left".to_owned(),
        n => format!("{n} days left"),
    }
}

/// The toast text for a timed run. Plain text.
pub fn run_toast_text(label: &str, days_left: u64) -> String {
    format!(
        "Ran {label} under your approval, {}",
        days_left_words(days_left)
    )
}

// ---- the store -------------------------------------------------------

fn entry_ok(e: &Entry) -> bool {
    is_hex(&e.id, 32)
        && is_hex(&e.key, 64)
        && e.expires_at_ms > e.granted_at_ms
        && e.expires_at_ms - e.granted_at_ms <= MAX_DAYS * DAY_MS
}

struct Loaded {
    entries: Vec<Entry>,
    damaged: bool,
    /// Expired entries were dropped from `entries`.
    pruned: bool,
}

fn load_raw(home: &Path, now: u64) -> Loaded {
    let empty = |damaged| Loaded {
        entries: Vec::new(),
        damaged,
        pruned: false,
    };
    let text = match fs::read_to_string(home.join(FILE)) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return empty(false),
        Err(_) => return empty(true),
    };
    let Ok(file) = serde_json::from_str::<StoreFile>(&text) else {
        return empty(true);
    };
    if file.version != VERSION || !file.entries.iter().all(entry_ok) {
        return empty(true);
    }
    let total = file.entries.len();
    let entries: Vec<Entry> = file
        .entries
        .into_iter()
        .filter(|e| e.expires_at_ms > now)
        .collect();
    if entries.len() > MAX_LIVE {
        return empty(true);
    }
    Loaded {
        pruned: entries.len() != total,
        entries,
        damaged: false,
    }
}

fn write_atomic(home: &Path, entries: &[Entry]) -> io::Result<()> {
    let file = StoreFile {
        version: VERSION,
        entries: entries.to_vec(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(io::Error::other)?;
    crate::files::make_dir(home)?;
    let tmp = home.join("timed-approvals.json.tmp");
    crate::files::write(&tmp, text)?;
    fs::rename(&tmp, home.join(FILE))
}

/// The live grants, for the window. Never writes. A damaged file shows no
/// grants and the flag.
pub fn load(home: &Path, now: u64) -> TimedView {
    let l = load_raw(home, now);
    TimedView {
        entries: l
            .entries
            .into_iter()
            .map(|e| ViewEntry {
                id: e.id,
                subject: e.subject,
                label: e.label,
                folder: e.folder,
                sender_kind: e.sender_kind,
                sender_name: e.sender_name,
                granted_at_ms: e.granted_at_ms,
                expires_at_ms: e.expires_at_ms,
            })
            .collect(),
        damaged: l.damaged,
    }
}

/// The live grant with this key, if any. An expired grant never matches.
/// Expired entries are dropped, and the file is saved without them. A
/// damaged file matches nothing and is left as it is.
pub fn find(home: &Path, key: &str, now: u64) -> Option<Entry> {
    let l = load_raw(home, now);
    if l.damaged {
        return None;
    }
    if l.pruned {
        // Best effort: a failed save only means the next find prunes again.
        let _ = write_atomic(home, &l.entries);
    }
    if !is_hex(key, 64) {
        return None;
    }
    l.entries
        .into_iter()
        .find(|e| e.key == key && e.expires_at_ms > now)
}

/// Why a grant was refused. Fixed words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantError {
    /// Not "1d", "7d" or "30d".
    BadDuration,
    /// That timed choice is not one this command or recipe may offer.
    NotOffered,
    /// The key is not 64 lowercase hex characters.
    BadKey,
    /// 100 live grants already.
    Full,
    /// The file could not be written.
    Write,
}

impl GrantError {
    pub fn words(self) -> &'static str {
        match self {
            Self::BadDuration => "a timed approval lasts 1, 7 or 30 days",
            Self::NotOffered => "this command can only be allowed once",
            Self::BadKey => "the approval key is not valid",
            Self::Full => "there are 100 timed approvals already: revoke one first",
            Self::Write => "timed-approvals.json could not be saved",
        }
    }
}

/// What a grant needs. `command` is the exact text that would run (for a
/// recipe, the rendered command): `grant` asks [`offered_choices`] again,
/// as a second check behind the bar.
pub struct GrantRequest<'a> {
    pub subject: Subject,
    pub recipe: Option<&'a Recipe>,
    pub command: &'a str,
    pub key: &'a str,
    pub label: &'a str,
    /// The resolved folder, shown in the window as its last segment.
    pub folder: &'a str,
    pub sender_kind: &'a str,
    pub sender_name: &'a str,
    /// "1d", "7d" or "30d".
    pub choice: &'a str,
}

fn plain(s: &str, max: usize) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect()
}

fn random_id() -> Option<String> {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).ok()?;
    Some(hex(&b))
}

/// Records a grant. A second grant with the same key replaces the first.
/// A damaged file is replaced by a new one holding only this grant.
pub fn grant(home: &Path, req: &GrantRequest<'_>, now: u64) -> Result<Entry, GrantError> {
    let len = duration_ms(req.choice).ok_or(GrantError::BadDuration)?;
    if !offered_choices(req.subject, req.recipe, req.command)
        .iter()
        .any(|c| c == req.choice)
    {
        return Err(GrantError::NotOffered);
    }
    if !is_hex(req.key, 64) {
        return Err(GrantError::BadKey);
    }
    let mut entries = load_raw(home, now).entries;
    entries.retain(|e| e.key != req.key);
    if entries.len() >= MAX_LIVE {
        return Err(GrantError::Full);
    }
    let entry = Entry {
        id: random_id().ok_or(GrantError::Write)?,
        subject: req.subject,
        key: req.key.to_owned(),
        label: plain(req.label, MAX_LABEL_CHARS),
        folder: req.folder.to_owned(),
        sender_kind: plain(req.sender_kind, 20),
        sender_name: plain(req.sender_name, 60),
        granted_at_ms: now,
        expires_at_ms: now + len,
    };
    entries.push(entry.clone());
    write_atomic(home, &entries).map_err(|_| GrantError::Write)?;
    Ok(entry)
}

/// Removes one grant. `Ok(true)` when it was there. A damaged file holds
/// no grant, so it answers `Ok(false)` and stays as it is.
pub fn revoke(home: &Path, id: &str, now: u64) -> Result<bool, GrantError> {
    let l = load_raw(home, now);
    if l.damaged {
        return Ok(false);
    }
    let before = l.entries.len();
    let entries: Vec<Entry> = l.entries.into_iter().filter(|e| e.id != id).collect();
    if entries.len() == before {
        return Ok(false);
    }
    write_atomic(home, &entries).map_err(|_| GrantError::Write)?;
    Ok(true)
}

/// Removes every grant, and replaces a damaged file with an empty list.
/// Returns the ids that were live.
pub fn revoke_all(home: &Path, now: u64) -> Result<Vec<String>, GrantError> {
    let ids: Vec<String> = load_raw(home, now)
        .entries
        .into_iter()
        .map(|e| e.id)
        .collect();
    write_atomic(home, &[]).map_err(|_| GrantError::Write)?;
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipes::Param;

    const NOW: u64 = 1_800_000_000_000;
    const FOLDER: &str = r"C:\Users\me\Projects\App";

    fn key_for(body: &KeyBody, folder: &str, kind: &str, sid: &str, mid: &str) -> String {
        key(body, folder, kind, sid, mid).unwrap()
    }

    fn base() -> String {
        key_for(&KeyBody::Command("npm test"), FOLDER, "agent", "k1", "m_1")
    }

    fn recipe(params: Vec<Param>, command: &str, admin: bool) -> Recipe {
        Recipe {
            name: "build".into(),
            title: "Build".into(),
            folder: FOLDER.into(),
            command: command.into(),
            params,
            admin,
            return_result: false,
        }
    }

    fn choice(name: &str) -> Param {
        Param {
            name: name.into(),
            kind: ParamKind::Choice,
            choices: Some(vec!["debug".into(), "release".into()]),
        }
    }

    fn text(name: &str) -> Param {
        Param {
            name: name.into(),
            kind: ParamKind::Text,
            choices: None,
        }
    }

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    }

    fn req<'a>(key: &'a str, command: &'a str, choice: &'a str) -> GrantRequest<'a> {
        GrantRequest {
            subject: Subject::Command,
            recipe: None,
            command,
            key,
            label: "Run tests",
            folder: FOLDER,
            sender_kind: "agent",
            sender_name: "Duet",
            choice,
        }
    }

    fn granted(dir: &Path, command: &str) -> (String, Entry) {
        let k = key_for(&KeyBody::Command(command), FOLDER, "agent", "k1", "m_1");
        let e = grant(dir, &req(&k, command, "1d"), NOW).unwrap();
        (k, e)
    }

    #[cfg(windows)]
    #[test]
    fn the_same_inputs_match_a_live_grant() {
        let dir = tempfile::tempdir().unwrap();
        let (k, e) = granted(dir.path(), "npm test");
        assert_eq!(k, base());
        assert_eq!(k.len(), 64);
        assert_eq!(e.id.len(), 32);
        let got = find(dir.path(), &base(), NOW + 1).unwrap();
        assert_eq!(got, e);
        // The folder spelling does not matter: case and slashes.
        let same = key_for(
            &KeyBody::Command("npm test"),
            "c:/users/ME/projects/app/",
            "agent",
            "k1",
            "m_1",
        );
        assert_eq!(same, k);
    }

    #[test]
    fn one_changed_character_of_the_command_misses() {
        let dir = tempfile::tempdir().unwrap();
        granted(dir.path(), "npm test");
        for other in ["npm tests", "npm  test", "Npm test", "npm test ", "npm tes"] {
            let k = key_for(&KeyBody::Command(other), FOLDER, "agent", "k1", "m_1");
            assert!(find(dir.path(), &k, NOW + 1).is_none(), "{other}");
        }
    }

    #[test]
    fn a_different_folder_misses() {
        let dir = tempfile::tempdir().unwrap();
        granted(dir.path(), "npm test");
        let k = key_for(
            &KeyBody::Command("npm test"),
            r"C:\Users\me\Projects\App2",
            "agent",
            "k1",
            "m_1",
        );
        assert!(find(dir.path(), &k, NOW + 1).is_none());
    }

    #[test]
    fn a_different_sender_id_or_kind_misses() {
        let dir = tempfile::tempdir().unwrap();
        granted(dir.path(), "npm test");
        let id = key_for(&KeyBody::Command("npm test"), FOLDER, "agent", "k2", "m_1");
        let kind = key_for(&KeyBody::Command("npm test"), FOLDER, "oauth", "k1", "m_1");
        assert!(find(dir.path(), &id, NOW + 1).is_none());
        assert!(find(dir.path(), &kind, NOW + 1).is_none());
    }

    #[test]
    fn a_re_enroll_misses() {
        let dir = tempfile::tempdir().unwrap();
        granted(dir.path(), "npm test");
        let k = key_for(&KeyBody::Command("npm test"), FOLDER, "agent", "k1", "m_2");
        assert!(find(dir.path(), &k, NOW + 1).is_none());
    }

    #[test]
    fn a_missing_sender_or_machine_id_has_no_key() {
        let body = KeyBody::Command("ls");
        assert!(key(&body, FOLDER, "agent", "", "m_1").is_none());
        assert!(key(&body, FOLDER, "agent", "k1", "").is_none());
    }

    #[test]
    fn fields_cannot_shift_into_each_other() {
        let a = key_for(&KeyBody::Command("ab"), "c:\\x", "agent", "c", "m_1");
        let b = key_for(&KeyBody::Command("a"), "c:\\x", "agent", "bc", "m_1");
        assert_ne!(a, b);
        let c = key_for(&KeyBody::Command("x"), "c:\\x", "ag", "entk1", "m_1");
        let d = key_for(&KeyBody::Command("x"), "c:\\x", "agent", "k1", "m_1");
        assert_ne!(c, d);
    }

    #[test]
    fn a_recipe_param_value_or_hash_change_misses() {
        let p1 = map(&[("mode", "debug"), ("name", "a")]);
        let p2 = map(&[("mode", "release"), ("name", "a")]);
        let p3 = map(&[("mode", "debug"), ("name", "b")]);
        let k = |hash: &str, p: &BTreeMap<String, String>| {
            key_for(
                &KeyBody::Recipe { hash, params: p },
                FOLDER,
                "agent",
                "k1",
                "m_1",
            )
        };
        let base = k("h1", &p1);
        assert_eq!(base, k("h1", &p1.clone()));
        assert_ne!(base, k("h1", &p2));
        assert_ne!(base, k("h1", &p3));
        assert_ne!(base, k("h2", &p1));
        // A recipe never matches a command with the same words.
        let cmd = key_for(&KeyBody::Command("h1"), FOLDER, "agent", "k1", "m_1");
        assert_ne!(base, cmd);
        // Order of insertion does not matter: names are sorted.
        let mut rev = BTreeMap::new();
        rev.insert("name".to_owned(), "a".to_owned());
        rev.insert("mode".to_owned(), "debug".to_owned());
        assert_eq!(base, k("h1", &rev));
    }

    #[test]
    fn turning_the_result_on_needs_a_new_approval() {
        let dir = tempfile::tempdir().unwrap();
        let p = map(&[]);
        let off = recipe(vec![], "npm test", false);
        let on = Recipe {
            return_result: true,
            ..off.clone()
        };
        let k = |r: &Recipe| {
            let hash = crate::recipes::hash(r);
            let body = KeyBody::Recipe {
                hash: &hash,
                params: &p,
            };
            key_for(&body, FOLDER, "agent", "k1", "m_1")
        };
        grant(dir.path(), &req(&k(&off), "npm test", "30d"), NOW).unwrap();
        assert!(find(dir.path(), &k(&off), NOW).is_some());
        assert!(find(dir.path(), &k(&on), NOW).is_none());
    }

    #[test]
    fn a_grant_expires() {
        let dir = tempfile::tempdir().unwrap();
        let (k, e) = granted(dir.path(), "npm test");
        assert_eq!(e.expires_at_ms, NOW + DAY_MS);
        assert!(find(dir.path(), &k, NOW + DAY_MS - 1).is_some());
        assert!(find(dir.path(), &k, NOW + DAY_MS).is_none());
        // The expired entry is gone from the file after the find.
        let text = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!text.contains(&k), "{text}");
        assert!(load(dir.path(), NOW).entries.is_empty());
    }

    #[test]
    fn load_drops_expired_entries() {
        let dir = tempfile::tempdir().unwrap();
        granted(dir.path(), "a");
        assert_eq!(load(dir.path(), NOW + 1).entries.len(), 1);
        assert!(load(dir.path(), NOW + 2 * DAY_MS).entries.is_empty());
    }

    #[test]
    fn only_1d_7d_and_30d_are_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let k = base();
        for (c, days) in [("1d", 1), ("7d", 7), ("30d", 30)] {
            let e = grant(dir.path(), &req(&k, "npm test", c), NOW).unwrap();
            assert_eq!(e.expires_at_ms - e.granted_at_ms, days * DAY_MS);
            assert!(e.expires_at_ms - e.granted_at_ms <= MAX_DAYS * DAY_MS);
        }
        for bad in [
            "60d", "31d", "0d", "once", "", "1D", "30 d", "1h", "-1d", "365d",
        ] {
            assert_eq!(
                grant(dir.path(), &req(&k, "npm test", bad), NOW).unwrap_err(),
                GrantError::BadDuration,
                "{bad}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn every_admin_pattern_offers_once_only() {
        let admin = [
            "runas /user:Administrator cmd",
            "RUNAS x",
            "sudo ls",
            "gsudo npm i",
            "GSUDO npm i",
            "Start-Process cmd -Verb RunAs",
            "start-process cmd -verb:runas",
            "Start-Process notepad -Verb Open",
            "start-process notepad -Verb:Edit",
            "saps notepad -verb print",
            "pwsh -c \"Start-Process foo -Verb RunAs\"",
        ];
        for c in admin {
            assert_eq!(offered_choices(Subject::Command, None, c), ["once"], "{c}");
        }
        for c in [
            "npm run build",
            "echo run",
            "Start-Process notepad",
            "git status",
        ] {
            assert_eq!(
                offered_choices(Subject::Command, None, c),
                ["once", "1d", "7d", "30d"],
                "{c}"
            );
        }
    }

    #[test]
    fn a_recipe_with_a_text_param_or_the_admin_flag_offers_once_only() {
        let plain = recipe(vec![choice("mode")], "build {mode}", false);
        assert_eq!(
            offered_choices(Subject::Recipe, Some(&plain), "build debug"),
            ["once", "1d", "7d", "30d"]
        );
        let with_text = recipe(vec![text("msg")], "echo {msg}", false);
        assert_eq!(
            offered_choices(Subject::Recipe, Some(&with_text), "echo 'x'"),
            ["once"]
        );
        let admin = recipe(vec![], "build", true);
        assert_eq!(
            offered_choices(Subject::Recipe, Some(&admin), "build"),
            ["once"]
        );
        // An admin command inside a plain recipe's rendered text.
        let sneaky = recipe(vec![choice("mode")], "sudo build {mode}", false);
        assert_eq!(
            offered_choices(Subject::Recipe, Some(&sneaky), "sudo build debug"),
            ["once"]
        );
        // A recipe subject with no recipe cannot be judged.
        assert_eq!(offered_choices(Subject::Recipe, None, "build"), ["once"]);
    }

    /// The same folder text gives the same grant on a Mac: the folder is taken
    /// as the file system gave it.
    #[cfg(unix)]
    #[test]
    fn the_same_inputs_match_a_live_grant_on_a_mac() {
        let dir = tempfile::tempdir().unwrap();
        let folder = "/Users/someone/Projects/App";
        let body = KeyBody::Command("npm test");
        let k = key_for(&body, folder, "agent", "k1", "m_1");
        let e = grant(dir.path(), &req(&k, "npm test", "1d"), NOW).unwrap();
        assert_eq!(e.id.len(), 32);
        assert_eq!(find(dir.path(), &k, NOW + 1).unwrap(), e);
        // A slash at the end is no other folder.
        let slashed = format!("{folder}//");
        assert_eq!(key_for(&body, &slashed, "agent", "k1", "m_1"), k);
        // Another spelling is: case, a backslash (a plain letter of a name
        // here) and another Unicode form.
        for other in [
            "/Users/someone/projects/App",
            "/Users/someone/Projects/app",
            r"\Users\someone\Projects\App",
            "/Users/someone/Projects/App ",
        ] {
            assert_ne!(key_for(&body, other, "agent", "k1", "m_1"), k, "{other}");
        }
        assert_ne!(
            key_for(&body, "/x/caf\u{e9}", "agent", "k1", "m_1"),
            key_for(&body, "/x/cafe\u{301}", "agent", "k1", "m_1")
        );
        assert_eq!(canonical_folder("/"), "/");
        assert_eq!(canonical_folder("/Users/Me/A B/"), "/Users/Me/A B");
    }

    /// Both platforms make one key of the same inputs: only the form of the
    /// folder differs, and this folder text is the same in both forms.
    #[test]
    fn the_key_is_the_same_on_both_platforms() {
        let folder = r"c:\work\app";
        assert_eq!(canonical_folder(folder), folder);
        assert_eq!(
            key_for(&KeyBody::Command("npm test"), folder, "agent", "k1", "m_1"),
            "2a36562999bdc70472557b8749b70dae6e8c243d5c9d5153ff09cad44dd19209"
        );
        let params = map(&[("mode", "debug")]);
        let body = KeyBody::Recipe {
            hash: "h1",
            params: &params,
        };
        assert_eq!(
            key_for(&body, folder, "oauth", "k2", "m_2"),
            "5d27062f59cc4830e2a5a5aa1c502374bc6953d1bbe79e45119bb238b5ac2df6"
        );
    }

    #[cfg(unix)]
    #[test]
    fn every_mac_admin_pattern_offers_once_only() {
        let admin = [
            "sudo ls",
            "SUDO ls",
            "/usr/bin/sudo -n ls",
            "visudo",
            "su''do ls",
            r"s\udo ls",
            "doas ls",
            "pkexec ls",
            "su",
            "su - root",
            "su -c id root",
            "/usr/bin/su root",
            "echo x | su",
            r"\su root",
            "\"su\" root",
            "osascript -e 'do shell script \"id\" with administrator privileges'",
            "osascript -l JavaScript -e 'a.doShellScript(\"id\",{administratorPrivileges:true})'",
            "launchctl bootstrap system /Library/LaunchDaemons/x.plist",
            "security authorizationdb write system.preferences allow",
            "security execute-with-privileges /bin/ls",
            "dscl . -append /Groups/admin GroupMembership me",
            "dsenableroot",
            "csrutil disable",
            "spctl --master-disable",
            "spctl --global-disable",
            "chown root:wheel x",
            "chown -R root x",
            "chmod 4755 x",
            "chmod 2755 x",
            "chmod 04755 x",
            "chmod u+s x",
            "chmod g=rws x",
            "chmod a+x,u+s x",
        ];
        for c in admin {
            assert_eq!(offered_choices(Subject::Command, None, c), ["once"], "{c}");
        }
        for c in [
            "npm run build",
            "echo run",
            "git status",
            "npm run summary",
            "git submodule status",
            "launchctl list",
            "launchctl bootstrap gui/501 x.plist",
            "osascript -e 'beep'",
            "chmod 755 x",
            "chmod 0644 x",
            "chmod 1777 x",
            "chmod +x scripts/test.sh",
            "chmod u+rwx x",
            "chown me x",
            "runas x",
            "Start-Process notepad -Verb Open",
        ] {
            assert_eq!(
                offered_choices(Subject::Command, None, c),
                ["once", "1d", "7d", "30d"],
                "{c}"
            );
        }
    }

    #[test]
    fn a_grant_of_an_unoffered_choice_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let k = base();
        let e = grant(dir.path(), &req(&k, "sudo ls", "7d"), NOW).unwrap_err();
        assert_eq!(e, GrantError::NotOffered);
        let with_text = recipe(vec![text("msg")], "echo {msg}", false);
        let mut r = req(&k, "echo 'x'", "30d");
        r.subject = Subject::Recipe;
        r.recipe = Some(&with_text);
        assert_eq!(
            grant(dir.path(), &r, NOW).unwrap_err(),
            GrantError::NotOffered
        );
        let admin = recipe(vec![], "build", true);
        r.recipe = Some(&admin);
        r.command = "build";
        assert_eq!(
            grant(dir.path(), &r, NOW).unwrap_err(),
            GrantError::NotOffered
        );
        assert!(!dir.path().join(FILE).exists());
    }

    #[test]
    fn a_bad_key_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        for k in ["", "abc", &"G".repeat(64), &"A".repeat(64)] {
            assert_eq!(
                grant(dir.path(), &req(k, "ls", "1d"), NOW).unwrap_err(),
                GrantError::BadKey
            );
        }
    }

    #[test]
    fn revoke_and_revoke_all() {
        let dir = tempfile::tempdir().unwrap();
        let (k1, e1) = granted(dir.path(), "a");
        let (k2, e2) = granted(dir.path(), "b");
        let (k3, _) = granted(dir.path(), "c");
        assert!(revoke(dir.path(), &e1.id, NOW + 1).unwrap());
        assert!(!revoke(dir.path(), &e1.id, NOW + 1).unwrap());
        assert!(!revoke(dir.path(), "nope", NOW + 1).unwrap());
        assert!(find(dir.path(), &k1, NOW + 1).is_none());
        assert!(find(dir.path(), &k2, NOW + 1).is_some());
        let ids = revoke_all(dir.path(), NOW + 1).unwrap();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&e2.id));
        assert!(find(dir.path(), &k2, NOW + 1).is_none());
        assert!(find(dir.path(), &k3, NOW + 1).is_none());
        assert!(load(dir.path(), NOW + 1).entries.is_empty());
    }

    #[test]
    fn a_second_grant_for_the_same_key_replaces_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let k = base();
        grant(dir.path(), &req(&k, "npm test", "1d"), NOW).unwrap();
        let e = grant(dir.path(), &req(&k, "npm test", "7d"), NOW).unwrap();
        let all = load(dir.path(), NOW).entries;
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, e.id);
    }

    #[test]
    fn a_damaged_file_means_no_grants_and_is_not_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        let (k, _) = granted(dir.path(), "npm test");
        let path = dir.path().join(FILE);
        for bad in ["not json", "{}", "", "[]"] {
            fs::write(&path, bad).unwrap();
            assert!(find(dir.path(), &k, NOW + 1).is_none());
            let v = load(dir.path(), NOW + 1);
            assert!(v.damaged && v.entries.is_empty());
            assert!(!revoke(dir.path(), "x", NOW + 1).unwrap());
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
    }

    #[test]
    fn an_edited_file_that_fails_the_checks_is_damaged() {
        let dir = tempfile::tempdir().unwrap();
        let (k, e) = granted(dir.path(), "npm test");
        let path = dir.path().join(FILE);
        let good = fs::read_to_string(&path).unwrap();
        // Extended past 30 days by hand.
        let long = good.replace(
            &e.expires_at_ms.to_string(),
            &(e.granted_at_ms + 31 * DAY_MS).to_string(),
        );
        fs::write(&path, &long).unwrap();
        assert!(find(dir.path(), &k, NOW + 1).is_none());
        assert!(load(dir.path(), NOW + 1).damaged);
        // An unknown field, a wrong version, a bad key.
        for bad in [
            good.replace("\"label\"", "\"extra\": 1, \"label\""),
            good.replace("\"version\": 1", "\"version\": 2"),
            good.replace(&k, &"Z".repeat(64)),
        ] {
            fs::write(&path, &bad).unwrap();
            assert!(find(dir.path(), &k, NOW + 1).is_none());
            assert!(load(dir.path(), NOW + 1).damaged);
        }
        // The file is plain camelCase.
        assert!(good.contains("grantedAtMs") && good.contains("expiresAtMs"));
        assert!(good.contains("senderKind") && good.contains("\"subject\": \"command\""));
    }

    #[test]
    fn a_new_grant_or_revoke_all_replaces_a_damaged_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        fs::write(&path, "garbage").unwrap();
        let (k, _) = granted(dir.path(), "npm test");
        assert!(find(dir.path(), &k, NOW + 1).is_some());
        fs::write(&path, "garbage").unwrap();
        revoke_all(dir.path(), NOW + 1).unwrap();
        let v = load(dir.path(), NOW + 1);
        assert!(!v.damaged && v.entries.is_empty());
    }

    #[test]
    fn at_most_100_live_grants() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..MAX_LIVE {
            granted(dir.path(), &format!("cmd {n}"));
        }
        assert_eq!(load(dir.path(), NOW + 1).entries.len(), MAX_LIVE);
        let over = key_for(&KeyBody::Command("one more"), FOLDER, "agent", "k1", "m_1");
        assert_eq!(
            grant(dir.path(), &req(&over, "one more", "1d"), NOW).unwrap_err(),
            GrantError::Full
        );
        // Renewing a live grant is not a new one.
        granted(dir.path(), "cmd 5");
        assert_eq!(load(dir.path(), NOW + 1).entries.len(), MAX_LIVE);
        // Expired ones make room.
        assert!(grant(dir.path(), &req(&over, "one more", "1d"), NOW + 2 * DAY_MS).is_ok());
    }

    #[test]
    fn a_file_over_100_live_entries_is_damaged() {
        let dir = tempfile::tempdir().unwrap();
        let entries: Vec<Entry> = (0..=MAX_LIVE)
            .map(|n| Entry {
                id: format!("{n:032x}"),
                subject: Subject::Command,
                key: format!("{n:064x}"),
                label: "x".into(),
                folder: FOLDER.into(),
                sender_kind: "agent".into(),
                sender_name: "n".into(),
                granted_at_ms: NOW,
                expires_at_ms: NOW + DAY_MS,
            })
            .collect();
        write_atomic(dir.path(), &entries).unwrap();
        assert!(load(dir.path(), NOW + 1).damaged);
    }

    #[test]
    fn the_toast_text_names_the_days_left() {
        assert_eq!(
            run_toast_text("Run tests", 6),
            "Ran Run tests under your approval, 6 days left"
        );
        assert_eq!(
            run_toast_text("x", 1),
            "Ran x under your approval, 1 day left"
        );
        assert_eq!(
            run_toast_text("x", 0),
            "Ran x under your approval, less than an hour left"
        );
        assert_eq!(days_left(NOW + 3 * DAY_MS + 5, NOW), 4);
        assert_eq!(days_left(NOW - 1, NOW), 0);
    }

    #[test]
    fn days_left_rounds_up_to_whole_days() {
        // Right after a grant of 1, 7 and 30 days.
        for d in [1, 7, 30] {
            assert_eq!(days_left(NOW + d * DAY_MS, NOW), d);
        }
        assert_eq!(days_left(NOW + 7 * DAY_MS - 1000, NOW), 7);
        let words = |ms| days_left_words(days_left(NOW + ms, NOW));
        assert_eq!(words(23 * HOUR_MS), "1 day left");
        assert_eq!(words(HOUR_MS), "1 day left");
        assert_eq!(words(HOUR_MS - 1), "less than an hour left");
        assert_eq!(words(DAY_MS - 1), "1 day left");
        assert_eq!(words(DAY_MS), "1 day left");
        assert_eq!(words(DAY_MS + 1), "2 days left");
        assert_eq!(words(7 * DAY_MS - 1), "7 days left");
    }

    #[test]
    fn labels_and_names_are_stored_as_plain_one_line_text() {
        let dir = tempfile::tempdir().unwrap();
        let k = base();
        let mut r = req(&k, "ls", "1d");
        let long = format!("a\r\nb{}", "x".repeat(200));
        r.label = &long;
        let e = grant(dir.path(), &r, NOW).unwrap();
        assert!(!e.label.contains('\n') && !e.label.contains('\r'));
        assert_eq!(e.label.chars().count(), MAX_LABEL_CHARS);
    }
}
