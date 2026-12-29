//! The editor of the Markdown panel: a file's text for the text box, and
//! the save.
//!
//! This is the one place in the Terminal that writes a file the person
//! owns. The rules:
//!
//! - **A save runs every check that opening runs**, on the path's text
//!   and then on the real file (`doc::read`): the three file types, a
//!   local file, links resolved, 2 MB at most.
//! - **A save writes only a file it has read.** The window sends back the
//!   hash it got when the edit started. When the bytes on disk have
//!   another hash, the file changed in between: nothing is written, and
//!   the answer holds the text on disk for the person to choose from.
//! - **The bytes go to a new file beside the real one, then one rename
//!   puts it in place.** So a crash leaves the old file or the new one,
//!   never a half of each. The new file is made with "create new", which
//!   cannot open or follow a file that is already there.
//! - **The file keeps its shape:** its byte order mark, its kind of line
//!   end, and a line end after the last line when it had one. The text box
//!   works with `\n` only, in both directions.
//!
//! Limits: a rename gives the file the folder's own permissions, and a
//! second hard link keeps the old text.
//!
//! On macOS the write is in `edit/unix.rs`. The new file gets the old
//! file's permission bits before the rename. Extended attributes, ACLs and
//! the owner are not kept, so a file that another user owns, or that its
//! owner may not write, counts as read-only. A file with no line end counts
//! as LF there.

#[cfg(windows)]
use std::io::Write;
#[cfg(windows)]
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::doc;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix::write_through;

/// How often a new name is tried for the file beside the real one.
const TEMP_TRIES: u64 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A rule of `doc.rs` on the path or the file.
    Doc(doc::Refusal),
    /// The file was there when the edit started and is not there now.
    Gone,
    ReadOnly,
    TooLarge,
    NotText,
    Failed,
}

impl Refusal {
    /// Plain text for the window. Never holds the path or the text.
    pub fn message(&self) -> &'static str {
        match self {
            Refusal::Doc(r) => r.message(),
            Refusal::Gone => "The file is gone from disk. Your text is still in the box.",
            Refusal::ReadOnly => "The file is read-only.",
            Refusal::TooLarge => "The text is over 2 MB.",
            Refusal::NotText => "The text has a character that a text file cannot hold.",
            Refusal::Failed => "The file could not be saved. Your text is still in the box.",
        }
    }
}

/// A kind of line end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Ends {
    Crlf,
    Lf,
    Cr,
}

impl Ends {
    fn text(self) -> &'static str {
        match self {
            Ends::Crlf => "\r\n",
            Ends::Lf => "\n",
            Ends::Cr => "\r",
        }
    }
}

/// What a save must keep of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    /// The file starts with a byte order mark.
    pub bom: bool,
    /// The kind of line end that most lines have. A file with no line end
    /// counts as the system's kind: CRLF on Windows, LF on macOS.
    pub ends: Ends,
    /// The file has more than one kind. A save writes them all as `ends`.
    pub mixed: bool,
    /// The last line has a line end.
    pub last: bool,
}

/// Reads the shape of a file from its text (the byte order mark is given).
pub fn shape(text: &str, bom: bool) -> Shape {
    let (mut crlf, mut lf, mut cr) = (0usize, 0usize, 0usize);
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => {
                crlf += 1;
                i += 1;
            }
            b'\r' => cr += 1,
            b'\n' => lf += 1,
            _ => {}
        }
        i += 1;
    }
    let ends = if cfg!(unix) && crlf + lf + cr == 0 {
        Ends::Lf
    } else if crlf >= lf && crlf >= cr {
        Ends::Crlf
    } else if lf >= cr {
        Ends::Lf
    } else {
        Ends::Cr
    };
    Shape {
        bom,
        ends,
        mixed: [crlf, lf, cr].iter().filter(|n| **n > 0).count() > 1,
        last: text.ends_with(['\n', '\r']),
    }
}

/// The text with `\n` as its only line end: what the text box holds.
pub fn plain(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// The bytes a save writes: `text` in the shape of the file.
pub fn encode(text: &str, shape: Shape) -> Vec<u8> {
    let mut text = plain(text);
    // A file that ended with a line end still ends with one.
    if shape.last && !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    let mut out = Vec::with_capacity(text.len() + 3);
    if shape.bom {
        out.extend_from_slice("\u{feff}".as_bytes());
    }
    match shape.ends {
        Ends::Lf => out.extend_from_slice(text.as_bytes()),
        ends => out.extend_from_slice(text.replace('\n', ends.text()).as_bytes()),
    }
    out
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A file for the text box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub path: String,
    pub name: String,
    /// The file's text, with `\n` as its only line end.
    pub text: String,
    /// The hash of the bytes on disk. A save sends it back.
    pub base: String,
    pub ends: Ends,
    pub mixed: bool,
}

/// Reads a file for the text box, through every check of `doc::read`.
pub fn start(path: &str) -> Result<Draft, Refusal> {
    let raw = doc::read(None, path, None).map_err(Refusal::Doc)?;
    let base = hash(&raw.bytes);
    let (bom, text) = doc::decode(raw.bytes).map_err(Refusal::Doc)?;
    let shape = shape(&text, bom);
    Ok(Draft {
        name: raw
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: raw.path.to_string_lossy().into_owned(),
        text: plain(&text),
        base,
        ends: shape.ends,
        mixed: shape.mixed,
    })
}

/// What a save did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Answer {
    /// The text is on disk. `base` is the hash of the new bytes.
    Saved { base: String },
    /// The file changed on disk after the edit started. Nothing was
    /// written. `text` and `base` are of the file as it is now.
    Changed { text: String, base: String },
}

fn seed() -> u64 {
    let mut b = [0u8; 8];
    // With no random bytes the first name is a fixed one. "Create new"
    // still cannot write over a file that is there.
    let _ = getrandom::getrandom(&mut b);
    u64::from_le_bytes(b)
}

/// Saves `text` to the file at `path`, when the bytes on disk still have
/// the hash `base`.
pub fn save(path: &str, text: &str, base: &str) -> Result<Answer, Refusal> {
    save_seeded(path, text, base, seed())
}

fn save_seeded(path: &str, text: &str, base: &str, seed: u64) -> Result<Answer, Refusal> {
    // The text first, before the disk.
    if text.contains('\0') {
        return Err(Refusal::NotText);
    }
    if text.len() as u64 > doc::MAX_BYTES {
        return Err(Refusal::TooLarge);
    }
    let raw = doc::read(None, path, None).map_err(|r| match r {
        doc::Refusal::Path(crate::folder::Refusal::NotFound) => Refusal::Gone,
        r => Refusal::Doc(r),
    })?;
    let now = hash(&raw.bytes);
    let (bom, disk) = doc::decode(raw.bytes).map_err(Refusal::Doc)?;
    if now != base {
        return Ok(Answer::Changed {
            text: plain(&disk),
            base: now,
        });
    }
    if raw.read_only {
        return Err(Refusal::ReadOnly);
    }
    let bytes = encode(text, shape(&disk, bom));
    if bytes.len() as u64 > doc::MAX_BYTES {
        return Err(Refusal::TooLarge);
    }
    write_through(&raw.path, &bytes, seed)?;
    Ok(Answer::Saved { base: hash(&bytes) })
}

/// The name of the file that a save writes first, beside the real one.
fn temp_name(name: &str, salt: u64) -> String {
    format!("{name}.{salt:016x}.626tmp")
}

/// Writes `bytes` to a new file beside `target`, then renames it over
/// `target`. `target` is a real path: links are resolved already.
#[cfg(windows)]
fn write_through(target: &Path, bytes: &[u8], seed: u64) -> Result<(), Refusal> {
    let dir = target.parent().ok_or(Refusal::Failed)?;
    let name = target
        .file_name()
        .ok_or(Refusal::Failed)?
        .to_string_lossy()
        .into_owned();
    for n in 0..TEMP_TRIES {
        let temp = dir.join(temp_name(&name, seed.wrapping_add(n)));
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
        {
            Ok(file) => file,
            // A file with that name is there. It is not ours: try another.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(Refusal::Failed),
        };
        let written = file.write_all(bytes).and_then(|_| file.sync_all()).is_ok();
        drop(file);
        // The new file must be in the folder of the real one. A folder that
        // became a link in between is not followed.
        let placed = written
            && doc::real(&temp)
                .ok()
                .is_some_and(|real| real.parent() == Some(dir));
        if placed && std::fs::rename(&temp, target).is_ok() {
            return Ok(());
        }
        let _ = std::fs::remove_file(&temp);
        return Err(Refusal::Failed);
    }
    Err(Refusal::Failed)
}

/// The two texts as one, for the person to work out by hand. Lines that
/// both start with and both end with come once. The lines between come
/// twice, between marker lines: the person's first, then the disk's.
pub fn both(mine: &str, theirs: &str) -> Result<String, Refusal> {
    if mine.len() as u64 > doc::MAX_BYTES || theirs.len() as u64 > doc::MAX_BYTES {
        return Err(Refusal::TooLarge);
    }
    let (mine, theirs) = (plain(mine), plain(theirs));
    if mine == theirs {
        return Ok(mine);
    }
    let a: Vec<&str> = mine.split('\n').collect();
    let b: Vec<&str> = theirs.split('\n').collect();
    let most = a.len().min(b.len());
    let head = (0..most).take_while(|i| a[*i] == b[*i]).count();
    let tail = (0..most - head)
        .take_while(|i| a[a.len() - 1 - i] == b[b.len() - 1 - i])
        .count();
    let mut out: Vec<&str> = Vec::with_capacity(a.len() + b.len() + 3);
    out.extend_from_slice(&a[..head]);
    out.push("<<<<<<< mine");
    out.extend_from_slice(&a[head..a.len() - tail]);
    out.push("=======");
    out.extend_from_slice(&b[head..b.len() - tail]);
    out.push(">>>>>>> on disk");
    out.extend_from_slice(&a[a.len() - tail..]);
    Ok(out.join("\n"))
}

/// How far the ask about unsaved text is, for the window's close button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ask {
    /// Nobody was asked.
    #[default]
    None,
    /// The window was told to ask. It did not say yet that it does.
    Sent,
    /// The window shows the ask.
    Seen,
}

/// How long the window has to say that it shows the ask. After that, the
/// next close goes through: a page that hangs must not keep the window
/// open.
pub const UNSEEN_MS: u128 = 3000;

/// What a close of the window does. With no unsaved text it goes through.
/// With unsaved text it is held, and the window asks the person; a close
/// while the ask shows is held again. Only a window that never said that
/// it shows the ask lets a later close through. `since_ms` is the time
/// after the ask was sent. Returns (hold the close, the ask after it).
pub fn on_close(unsaved: bool, ask: Ask, since_ms: u128) -> (bool, Ask) {
    match (unsaved, ask) {
        (false, _) => (false, Ask::None),
        (true, Ask::None) => (true, Ask::Sent),
        (true, Ask::Seen) => (true, Ask::Seen),
        (true, Ask::Sent) if since_ms < UNSEEN_MS => (true, Ask::Sent),
        (true, Ask::Sent) => (false, Ask::None),
    }
}

#[derive(Default)]
struct ClosingState {
    unsaved: bool,
    ask: Ask,
    sent: Option<Instant>,
}

/// What Rust knows about unsaved text, for the window's close button. The
/// window is the one that knows the text; it says here when a tab has
/// unsaved text and when none has.
#[derive(Default)]
pub struct Closing(Mutex<ClosingState>);

impl Closing {
    pub fn set_unsaved(&self, unsaved: bool) {
        if let Ok(mut s) = self.0.lock() {
            s.unsaved = unsaved;
            if !unsaved {
                s.ask = Ask::None;
            }
        }
    }

    /// The window shows the ask.
    pub fn seen(&self) {
        if let Ok(mut s) = self.0.lock() {
            if s.ask == Ask::Sent {
                s.ask = Ask::Seen;
            }
        }
    }

    /// The person answered the ask, or the last tab closed. With `close`
    /// nothing is unsaved any more.
    pub fn decided(&self, close: bool) {
        if let Ok(mut s) = self.0.lock() {
            s.ask = Ask::None;
            if close {
                s.unsaved = false;
            }
        }
    }

    /// The window is asked to close. True when the close must be held and
    /// the window told to ask.
    pub fn hold(&self) -> bool {
        let Ok(mut s) = self.0.lock() else {
            return false;
        };
        let since = s.sent.map(|t| t.elapsed().as_millis()).unwrap_or(0);
        let (hold, ask) = on_close(s.unsaved, s.ask, since);
        if ask == Ask::Sent && s.ask != Ask::Sent {
            s.sent = Some(Instant::now());
        }
        s.ask = ask;
        hold
    }
}

/// The close state of each window, by the window's label. A window with
/// unsaved text asks before it closes, and another window's text does not
/// hold it.
#[derive(Default)]
pub struct Closings(Mutex<std::collections::HashMap<String, std::sync::Arc<Closing>>>);

impl Closings {
    /// The state of this window.
    pub fn of(&self, label: &str) -> std::sync::Arc<Closing> {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.entry(label.to_owned()).or_default().clone()
    }

    /// The window is gone.
    pub fn gone(&self, label: &str) {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.remove(label);
    }
}

#[cfg(all(test, windows))]
mod tests;

#[cfg(test)]
mod pin_tests;

#[cfg(all(test, unix))]
mod unix_tests;
