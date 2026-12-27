//! The Unix side of `resume.rs`: how an approved command reads in zsh and
//! bash, and the file.
//!
//! # The command
//!
//! An approved command is typed into zsh or bash, so it is read by their
//! quoting and not by PowerShell's. A record is made only when the line is
//! one plain command that both shells read the same way: a line that a tab
//! would not run as it reads (`pipe::text`), or that holds anything a shell
//! may act on, keeps nothing. A missed record costs one entry in the list. A
//! wrong one would let Resume write a command for a session that the person
//! did not start that way.
//!
//! - Inside single quotes every character is plain. The one escape read is
//!   the recipe's `'\''`, which puts a `'` into the value. Any other
//!   backslash outside single quotes keeps nothing.
//! - Inside double quotes a `$`, a backtick, a `\` or a `!` keeps nothing.
//! - A word with a quote in it is a value. A shell drops the quotes before
//!   `claude` reads the word, so a quoted flag that would be refused bare is
//!   refused too.
//! - No option is read at or after a `--`.
//!
//! # The file
//!
//! The file is in the Agent home, which only the Agent makes: with no home
//! the records last as long as this run. It is written with mode 0600 into a
//! folder of the user that nobody else can open, as a new file and one
//! rename, never through a link. It is read only when it is a plain file of
//! the user that nobody else may write, in a folder of the same kind.

use super::{File, Record, Store, Word};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

/// What a shell acts on outside quotes. `#`, `~` and `^` are refused
/// anywhere in a word: with `extendedglob` zsh reads each as a pattern.
const ACTS: &[u8] = b";&|<>()$`\\{}*?[]!#~^";
/// The options that are refused in any form but the two plain ones.
const FLAGS: [&str; 4] = [
    "--session-id",
    "--permission-mode",
    "--dangerously",
    "--allow-dangerously",
];
/// The most bytes read. Twenty records are far under this.
const MAX_FILE_BYTES: u64 = 256 * 1024;
const TEMP_TRIES: u32 = 8;

/// The words of one plain `claude` command for zsh and bash, up to a `--`.
/// `None` for any other line.
pub(super) fn words(command: &str) -> Option<Vec<Word>> {
    pipe::text::runs_as_shown(command).ok()?;
    let bytes = command.as_bytes();
    // Each word's value, and whether a quote was in it.
    let mut found: Vec<(String, bool)> = Vec::new();
    let mut word: Option<(String, bool)> = None;
    // 0 outside, 1 in single quotes, 2 in double quotes.
    let mut state = 0u8;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        // A line end or another control character is typed as a key.
        if b.is_ascii_control() {
            return None;
        }
        let c = char::from(b);
        match state {
            1 => {
                let held = &mut word.as_mut()?.0;
                if c != '\'' {
                    held.push(c);
                } else if bytes[i + 1..].starts_with(br"\''") {
                    held.push('\'');
                    i += 3;
                } else {
                    state = 0;
                }
            }
            2 => match c {
                '"' => state = 0,
                '$' | '`' | '\\' | '!' => return None,
                _ => word.as_mut()?.0.push(c),
            },
            _ => match c {
                '\'' | '"' => {
                    state = if c == '\'' { 1 } else { 2 };
                    word.get_or_insert_default().1 = true;
                }
                ' ' => found.extend(word.take()),
                _ if ACTS.contains(&b) => return None,
                // zsh reads `=name` as the path of the program `name`.
                '=' if word.is_none() => return None,
                _ => word.get_or_insert_default().0.push(c),
            },
        }
        i += 1;
    }
    if state != 0 {
        return None;
    }
    found.extend(word);
    // Exactly `claude`, bare: no path, no `env`, `sudo`, `command` or
    // assignment before it.
    if !matches!(found.first(), Some((w, false)) if w == "claude") {
        return None;
    }
    if let Some(end) = found.iter().position(|(w, _)| w == "--") {
        found.truncate(end);
    }
    if found
        .iter()
        .any(|(w, quoted)| *quoted && FLAGS.iter().any(|f| w.starts_with(f)))
    {
        return None;
    }
    Some(
        found
            .into_iter()
            .map(|(w, quoted)| if quoted { Word::Quoted } else { Word::Plain(w) })
            .collect(),
    )
}

fn user() -> u32 {
    // SAFETY: the call takes nothing, touches no memory and cannot fail.
    unsafe { libc::geteuid() }
}

/// The folder of the file: there, a folder and not a link, of this user, and
/// with none of the mode bits in `closed`.
fn folder_ok(path: &Path, closed: u32) -> bool {
    path.parent()
        .and_then(|dir| std::fs::symlink_metadata(dir).ok())
        .is_some_and(|m| m.is_dir() && m.uid() == user() && m.mode() & closed == 0)
}

/// Reads the records. A file or a folder that is not as the module says
/// gives none.
pub(super) fn load(path: &Path) -> Vec<Record> {
    if !folder_ok(path, 0o022) {
        return Vec::new();
    }
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        // A link is not followed, and a pipe of this name does not hang.
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    else {
        return Vec::new();
    };
    // The checks are on the open file, so it is the file that is read.
    let plain = file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.uid() == user() && m.mode() & 0o022 == 0);
    let mut text = String::new();
    if !plain
        || file
            .take(MAX_FILE_BYTES + 1)
            .read_to_string(&mut text)
            .is_err()
        || text.len() as u64 > MAX_FILE_BYTES
    {
        return Vec::new();
    }
    match serde_json::from_str::<File>(&text) {
        Ok(f) if f.version == 1 => Store::from_records(f.tabs).records,
        _ => Vec::new(),
    }
}

/// Writes the records. It makes no folder.
pub(super) fn save(path: &Path, records: &[Record]) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    let refused = || Error::from(ErrorKind::PermissionDenied);
    if !folder_ok(path, 0o077) {
        return Err(refused());
    }
    if std::fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        return Err(refused());
    }
    let file = File {
        version: 1,
        tabs: records.to_vec(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(Error::other)?;
    for n in 0..TEMP_TRIES {
        let temp = path.with_extension(format!("{}-{n}.tmp", std::process::id()));
        let mut new = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&temp)
        {
            Ok(new) => new,
            // A file with that name is there. It is not ours: try another.
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let written = new
            .write_all(text.as_bytes())
            .and_then(|()| new.sync_all())
            .and_then(|()| std::fs::rename(&temp, path));
        if written.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        return written;
    }
    Err(Error::from(ErrorKind::AlreadyExists))
}

#[cfg(test)]
mod tests;
