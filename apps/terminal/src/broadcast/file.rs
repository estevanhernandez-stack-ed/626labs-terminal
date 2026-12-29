//! `broadcast.json`: whether broadcast mode is on, and the person's aliases.
//!
//! The file is `%USERPROFILE%\.626labs\terminal\broadcast.json` (on macOS
//! `~/.626labs/terminal/broadcast.json`), camelCase JSON:
//!
//! ```json
//! {"on": true, "aliases": [{"name": "...", "show": "..."}], "cast": {"host": ["...", "..."]}}
//! ```
//!
//! The person writes the aliases by hand, and the names of the Stage's roles
//! under `cast` (`cast.rs` reads those); the Terminal writes only `on`, and
//! keeps every other field as it found it. A missing file is off with no
//! aliases. A broken file (not JSON, the wrong shape, too big, a link) is off
//! with no aliases too, and it is never written over: the toggle still works
//! for this run, and the window says the choice was not saved.

use super::mask::Alias;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// The parts of the path under the profile folder.
const FOLDER: [&str; 2] = [".626labs", "terminal"];
pub const FILE: &str = "broadcast.json";

/// The largest file read, in bytes.
const MAX_BYTES: u64 = 64 * 1024;
/// The most aliases, and the longest name or `show`, in characters.
const MAX_ALIASES: usize = 500;
const MAX_TEXT: usize = 200;

/// What the file says.
#[derive(Debug, PartialEq)]
pub enum Loaded {
    Missing,
    Broken,
    Good {
        on: bool,
        aliases: Vec<Alias>,
        fields: Map<String, Value>,
    },
}

impl Loaded {
    pub fn on(&self) -> bool {
        matches!(self, Loaded::Good { on: true, .. })
    }

    pub fn aliases(&self) -> Vec<Alias> {
        match self {
            Loaded::Good { aliases, .. } => aliases.clone(),
            _ => Vec::new(),
        }
    }
}

/// Why the choice was not saved.
#[derive(Debug, PartialEq, Eq)]
pub enum NotSaved {
    /// The file is there and broken; it stays as it is.
    Broken,
    /// The folder or the file could not be written.
    Write,
}

impl NotSaved {
    pub fn message(&self) -> &'static str {
        match self {
            NotSaved::Broken => "Broadcast mode changed for this run only: broadcast.json could not be read, so it was left as it is. Fix or remove the file to save the choice.",
            NotSaved::Write => "Broadcast mode changed for this run only: broadcast.json could not be written.",
        }
    }
}

pub fn path_in(profile: &Path) -> PathBuf {
    FOLDER
        .iter()
        .fold(profile.to_path_buf(), |p, part| p.join(part))
        .join(FILE)
}

fn text(v: &Value) -> Option<&str> {
    v.as_str()
        .filter(|s| !s.trim().is_empty() && s.chars().count() <= MAX_TEXT)
        .filter(|s| !s.chars().any(char::is_control))
}

/// The file's bytes, read. Pure.
pub fn parse(bytes: &[u8]) -> Loaded {
    let Ok(Value::Object(fields)) = serde_json::from_slice::<Value>(bytes) else {
        return Loaded::Broken;
    };
    let on = match fields.get("on") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Loaded::Broken,
    };
    let mut aliases = Vec::new();
    match fields.get("aliases") {
        None => {}
        Some(Value::Array(list)) if list.len() <= MAX_ALIASES => {
            for item in list {
                let Value::Object(a) = item else {
                    return Loaded::Broken;
                };
                let Some(name) = a.get("name").and_then(text) else {
                    return Loaded::Broken;
                };
                let show = match a.get("show") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(s)) if s.is_empty() => None,
                    Some(v) => match text(v) {
                        Some(s) => Some(s.to_owned()),
                        None => return Loaded::Broken,
                    },
                };
                aliases.push(Alias {
                    name: name.to_owned(),
                    show,
                });
            }
        }
        Some(_) => return Loaded::Broken,
    }
    Loaded::Good {
        on,
        aliases,
        fields,
    }
}

/// The file under `profile`. A link, a folder or a file over the limit is
/// broken.
pub fn read(profile: &Path) -> Loaded {
    let path = path_in(profile);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Loaded::Missing,
        Err(_) => return Loaded::Broken,
    };
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Loaded::Broken;
    }
    match std::fs::read(&path) {
        Ok(bytes) => parse(&bytes),
        Err(_) => Loaded::Broken,
    }
}

/// The bytes to write for `on`: the fields as they were, with `on` set.
pub fn bytes_for(loaded: &Loaded, on: bool) -> Result<Vec<u8>, NotSaved> {
    let mut fields = match loaded {
        Loaded::Broken => return Err(NotSaved::Broken),
        Loaded::Missing => {
            let mut m = Map::new();
            m.insert("aliases".to_owned(), Value::Array(Vec::new()));
            m
        }
        Loaded::Good { fields, .. } => fields.clone(),
    };
    fields.insert("on".to_owned(), Value::Bool(on));
    let mut out = serde_json::to_vec_pretty(&Value::Object(fields)).map_err(|_| NotSaved::Write)?;
    out.push(b'\n');
    Ok(out)
}

/// Saves `on` under `profile`, reading the file first. A broken file is
/// never written over.
pub fn save(profile: &Path, on: bool) -> Result<(), NotSaved> {
    let bytes = bytes_for(&read(profile), on)?;
    write(profile, &bytes)
}

#[cfg(windows)]
fn write(profile: &Path, bytes: &[u8]) -> Result<(), NotSaved> {
    let file = path_in(profile);
    let folder = file.parent().ok_or(NotSaved::Write)?;
    std::fs::create_dir_all(folder).map_err(|_| NotSaved::Write)?;
    // A link in the way would send the file somewhere else.
    let real = std::fs::canonicalize(folder).map_err(|_| NotSaved::Write)?;
    let want = std::fs::canonicalize(profile)
        .map_err(|_| NotSaved::Write)?
        .join(FOLDER[0])
        .join(FOLDER[1]);
    if real != want {
        return Err(NotSaved::Write);
    }
    let temp = folder.join(format!("{FILE}.{}.626tmp", std::process::id()));
    if std::fs::write(&temp, bytes).is_err() || std::fs::rename(&temp, &file).is_err() {
        let _ = std::fs::remove_file(&temp);
        return Err(NotSaved::Write);
    }
    Ok(())
}

/// The Unix form: folders 0700 (`.626labs` keeps its mode), the file 0600,
/// no part followed through a link, one rename into place.
#[cfg(unix)]
fn write(profile: &Path, bytes: &[u8]) -> Result<(), NotSaved> {
    use std::io::Write;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    let mut folder = profile.to_path_buf();
    for (part, mode) in FOLDER.iter().zip([None, Some(0o700)]) {
        folder.push(part);
        match std::fs::create_dir(&folder) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(NotSaved::Write),
        }
        let found = std::fs::symlink_metadata(&folder).map_err(|_| NotSaved::Write)?;
        if !found.is_dir() {
            return Err(NotSaved::Write);
        }
        if let Some(mode) = mode {
            if found.mode() & 0o7777 != mode {
                std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode))
                    .map_err(|_| NotSaved::Write)?;
            }
        }
    }
    let file = folder.join(FILE);
    if std::fs::symlink_metadata(&file).is_ok_and(|m| !m.is_file()) {
        return Err(NotSaved::Write);
    }
    let mut salt = [0u8; 8];
    let _ = getrandom::getrandom(&mut salt);
    let temp = folder.join(format!("{FILE}.{:016x}.626tmp", u64::from_le_bytes(salt)));
    let mut new = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&temp)
        .map_err(|_| NotSaved::Write)?;
    let written = new
        .write_all(bytes)
        .and_then(|_| new.set_permissions(std::fs::Permissions::from_mode(0o600)))
        .and_then(|_| new.sync_all())
        .is_ok();
    drop(new);
    if !written || std::fs::rename(&temp, &file).is_err() {
        let _ = std::fs::remove_file(&temp);
        return Err(NotSaved::Write);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("626-broadcast-file-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_missing_file_is_off_with_no_aliases_and_a_save_makes_it() {
        let profile = temp("missing");
        assert_eq!(read(&profile), Loaded::Missing);
        assert!(!read(&profile).on());
        save(&profile, true).unwrap();
        let back = read(&profile);
        assert!(back.on());
        assert!(back.aliases().is_empty());
        // It survives a restart: a new read sees the same.
        save(&profile, false).unwrap();
        assert!(!read(&profile).on());
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_broken_file_is_off_and_never_written_over() {
        for bad in [
            &b"not json"[..],
            b"[]",
            b"{\"on\": \"yes\"}",
            b"{\"aliases\": {}}",
            b"{\"aliases\": [{\"show\": \"x\"}]}",
            b"{\"aliases\": [{\"name\": 3}]}",
            b"{\"aliases\": [{\"name\": \"a\", \"show\": 3}]}",
        ] {
            assert_eq!(
                parse(bad),
                Loaded::Broken,
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
        let profile = temp("broken");
        let path = path_in(&profile);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"{ broken").unwrap();
        assert_eq!(read(&profile), Loaded::Broken);
        assert!(!read(&profile).on());
        assert_eq!(save(&profile, true), Err(NotSaved::Broken));
        assert_eq!(std::fs::read(&path).unwrap(), b"{ broken");
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_save_keeps_the_aliases_and_other_fields() {
        let profile = temp("keep");
        let path = path_in(&profile);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            br#"{"on": false, "aliases": [{"name": "Example", "show": "Host"}, {"name": "Other"}], "note": 1}"#,
        )
        .unwrap();
        save(&profile, true).unwrap();
        let back = read(&profile);
        assert!(back.on());
        assert_eq!(
            back.aliases(),
            vec![
                Alias {
                    name: "Example".to_owned(),
                    show: Some("Host".to_owned())
                },
                Alias {
                    name: "Other".to_owned(),
                    show: None
                },
            ]
        );
        let raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["note"], Value::from(1));
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn the_path_is_under_the_terminal_folder() {
        let p = path_in(Path::new("/profile"));
        assert!(p.ends_with(Path::new(".626labs").join("terminal").join(FILE)));
    }
}
