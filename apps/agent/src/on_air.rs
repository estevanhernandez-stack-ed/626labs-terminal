//! Whether the Terminal is on a live stream, read from its `broadcast.json`.
//! The Agent holds an update while it is (`updater.rs`): an install closes
//! every Terminal window, the one on air among them.
//!
//! The file is `<profile>/.626labs/terminal/broadcast.json`. The Terminal
//! owns it (`apps/terminal/src/broadcast/file.rs`); the Agent has no
//! dependency on that crate, takes the one field `on`, and never writes the
//! file. Every doubt is "not on air", so a bad file never blocks an update:
//! no file, a link, a folder, a file over the size cap, a read error, bad
//! JSON, an `on` that is not `true`, or a list of aliases that the Terminal
//! refuses.
//!
//! That last one keeps the two programs in step. The Terminal counts a file
//! with a bad alias list as broken and starts off air (`parse` in its
//! `file.rs`). If the Agent read only `on`, it would hold updates for a
//! stream that the Terminal does not show. So [`parse`] here judges the file
//! by the same rules, and a test holds the limits to the Terminal's.

use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::paths;

/// The Terminal's folder under [`paths::LABS_DIR`].
const TERMINAL_DIR: &str = "terminal";
/// The Terminal's file.
const FILE: &str = "broadcast.json";
/// The largest file read, in bytes. The Terminal's own cap.
const MAX_BYTES: u64 = 64 * 1024;
/// The most aliases, and the longest name or `show`, in characters. The
/// Terminal's own limits.
const MAX_ALIASES: usize = 500;
const MAX_TEXT: usize = 200;

fn path_in(profile: &Path) -> PathBuf {
    profile.join(paths::LABS_DIR).join(TERMINAL_DIR).join(FILE)
}

/// A name or a `show` that the Terminal takes: not blank, not too long, no
/// control character.
fn text(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        !s.trim().is_empty() && s.chars().count() <= MAX_TEXT && !s.chars().any(char::is_control)
    })
}

/// One alias as the Terminal takes it: a name, and a `show` that is absent,
/// null, empty or text.
fn alias(item: &Value) -> bool {
    let Value::Object(a) = item else {
        return false;
    };
    let show = match a.get("show") {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) if s.is_empty() => true,
        Some(v) => text(v),
    };
    a.get("name").is_some_and(text) && show
}

/// What the file's bytes say: on air only when the Terminal would read the
/// same bytes as a good file with `on` true. Pure.
fn parse(bytes: &[u8]) -> bool {
    let Ok(Value::Object(fields)) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    if fields.get("on") != Some(&Value::Bool(true)) {
        return false;
    }
    match fields.get("aliases") {
        None => true,
        Some(Value::Array(list)) => list.len() <= MAX_ALIASES && list.iter().all(alias),
        Some(_) => false,
    }
}

/// Whether the file under `profile` says on air.
pub fn on_air(profile: &Path) -> bool {
    let path = path_in(profile);
    // Of the name itself: a link is not a file here.
    let file = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file());
    if !file {
        return false;
    }
    let Ok(open) = std::fs::File::open(&path) else {
        return false;
    };
    // One byte over the cap tells a file that is too big.
    let mut bytes = Vec::new();
    if open.take(MAX_BYTES + 1).read_to_end(&mut bytes).is_err() {
        return false;
    }
    bytes.len() as u64 <= MAX_BYTES && parse(&bytes)
}

/// [`on_air`] of this user's profile.
pub fn on_air_here() -> bool {
    paths::profile_dir_from_env().is_some_and(|profile| on_air(&profile))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temp profile whose `broadcast.json` holds `contents`.
    fn profile(contents: &[u8]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
        dir
    }

    #[test]
    fn the_file_is_the_terminals() {
        let want = Path::new(".626labs")
            .join("terminal")
            .join("broadcast.json");
        assert!(path_in(Path::new("profile")).ends_with(want));
        assert_eq!(MAX_BYTES, 64 * 1024);
        // The same parts and the same cap as the Terminal's reader.
        let theirs = include_str!("../../terminal/src/broadcast/file.rs");
        for line in [
            "const FOLDER: [&str; 2] = [\".626labs\", \"terminal\"];",
            "pub const FILE: &str = \"broadcast.json\";",
            "const MAX_BYTES: u64 = 64 * 1024;",
            "const MAX_ALIASES: usize = 500;",
            "const MAX_TEXT: usize = 200;",
        ] {
            assert!(theirs.contains(line), "{line}");
        }
        assert_eq!((MAX_ALIASES, MAX_TEXT), (500, 200));
    }

    /// The Terminal reads a file with a bad alias list as broken, and starts
    /// off air. The Agent must not hold an update for that file.
    #[test]
    fn a_file_the_terminal_refuses_is_not_on_air() {
        let on = |aliases: &str| {
            let text = format!("{{\"on\": true, \"aliases\": {aliases}}}");
            on_air(profile(text.as_bytes()).path())
        };
        // Lists that the Terminal takes.
        for good in [
            "[]",
            r#"[{"name": "Example"}]"#,
            r#"[{"name": "Example", "show": "Host"}]"#,
            r#"[{"name": "Example", "show": null}]"#,
            r#"[{"name": "Example", "show": ""}]"#,
            r#"[{"name": "Example", "other": 1}]"#,
        ] {
            assert!(on(good), "{good}");
        }
        // Lists that it refuses.
        for bad in [
            "{}",
            "\"Example\"",
            "null",
            r#"["Example"]"#,
            r#"[{}]"#,
            r#"[{"name": ""}]"#,
            r#"[{"name": "  "}]"#,
            r#"[{"name": 7}]"#,
            r#"[{"name": "a\tb"}]"#,
            r#"[{"name": "Example", "show": 7}]"#,
            r#"[{"name": "Example", "show": " "}]"#,
        ] {
            assert!(!on(bad), "{bad}");
        }
        // The limits: 200 characters of text, 500 aliases.
        let name = |len: usize| format!("[{{\"name\": \"{}\"}}]", "a".repeat(len));
        assert!(on(&name(MAX_TEXT)));
        assert!(!on(&name(MAX_TEXT + 1)));
        let many = |count: usize| format!("[{}]", vec![r#"{"name":"a"}"#; count].join(","));
        assert!(on(&many(MAX_ALIASES)));
        assert!(!on(&many(MAX_ALIASES + 1)));
        // With `on` false, a good list changes nothing.
        assert!(!on_air(profile(br#"{"on": false, "aliases": []}"#).path()));
    }

    #[test]
    fn on_is_on_air_and_off_is_not() {
        assert!(on_air(profile(br#"{"on": true}"#).path()));
        assert!(on_air(
            profile(br#"{"on": true, "aliases": [{"name": "Example"}]}"#).path()
        ));
        assert!(!on_air(profile(br#"{"on": false}"#).path()));
        assert!(!on_air(profile(br#"{"aliases": []}"#).path()));
    }

    #[test]
    fn a_missing_file_is_not_on_air() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!on_air(dir.path()));
        // A folder in the file's place.
        std::fs::create_dir_all(path_in(dir.path())).unwrap();
        assert!(!on_air(dir.path()));
    }

    #[test]
    fn a_damaged_file_is_not_on_air() {
        for bad in [
            &b""[..],
            b"not json",
            b"{\"on\": true",
            b"{\"on\": true} more",
            b"[true]",
            b"true",
            b"{\"on\": \"true\"}",
            b"{\"on\": 1}",
            b"\xff\xfe",
        ] {
            assert!(
                !on_air(profile(bad).path()),
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    #[test]
    fn a_file_over_the_cap_is_not_on_air() {
        // Good JSON that says on, padded to a length.
        let of = |len: u64| {
            let mut bytes = br#"{"on": true}"#.to_vec();
            bytes.resize(len as usize, b' ');
            bytes
        };
        assert!(on_air(profile(&of(MAX_BYTES)).path()));
        assert!(!on_air(profile(&of(MAX_BYTES + 1)).path()));
    }

    /// Unix only: a link on Windows needs a right that a test run may not
    /// have.
    #[cfg(unix)]
    #[test]
    fn a_link_in_the_files_place_is_not_on_air() {
        let real = profile(br#"{"on": true}"#);
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(path_in(real.path()), &path).unwrap();
        assert!(!on_air(dir.path()));
    }

    /// The Agent reads the Terminal's file and never writes it: no other
    /// source names it, and this one has no call that writes. (`files.rs`
    /// holds the folder and mode calls of the whole crate.)
    #[test]
    fn the_agent_never_writes_the_terminals_file() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut seen = 0;
        for entry in std::fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            let text = std::fs::read_to_string(entry.path())
                .unwrap()
                .replace("\r\n", "\n");
            let code = text.split("\nmod tests {").next().unwrap();
            let code: Vec<&str> = code
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect();
            let code = code.join("\n");
            if entry.file_name() != "on_air.rs" {
                for name in ["broadcast.json", "TERMINAL_DIR", "join(\"terminal\")"] {
                    assert!(!code.contains(name), "{:?}: {name}", entry.file_name());
                }
                continue;
            }
            seen += 1;
            for call in [
                "write",
                "files::",
                "OpenOptions",
                "File::create",
                "rename",
                "remove",
                "create",
                "set_len",
                "set_permissions",
                "copy",
            ] {
                assert!(!code.contains(call), "{call}");
            }
            // The one open is for reading.
            assert_eq!(code.matches("File::").count(), 1);
            assert_eq!(code.matches("File::open(").count(), 1);
        }
        assert_eq!(seen, 1);
    }
}
