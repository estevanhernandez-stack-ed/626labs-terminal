//! `mdv <file>`: the command that puts a file in the Markdown panel of the
//! tab it is typed in.
//!
//! The command is one small file, `mdv.cmd`, in
//! `%USERPROFILE%\.626labs\terminal\bin`. Each tab's shell gets that folder
//! at the END of its `PATH`, so it can never stand in front of another
//! program, and two variables: the tab's number and the path of this
//! Terminal. The file starts `terminal.exe --md <file> --tab <n>`, which
//! is the route a second launch already takes (`main.rs`); nothing new
//! listens.
//!
//! The name is not `md`: that is `mkdir` in PowerShell and in cmd.
//!
//! The file is the only one the Terminal writes. Its text is fixed. It is
//! written when it is missing or differs, and not at all when the folder
//! resolves through a link. A tab starts with or without it.
//!
//! On macOS the command is a `sh` script, `mdv` in `~/.626labs/terminal/bin`,
//! with mode 0755, in a `terminal` folder of mode 0700. It is also written
//! when its mode differs. No part of the folder and not the file may be a
//! link: with one, nothing is written and the tab has no command.

use std::ffi::{OsStr, OsString};
#[cfg(unix)]
use std::io::Write;
use std::path::{Path, PathBuf};

/// The file in the folder. The command is its name without the type.
#[cfg(windows)]
pub const FILE: &str = "mdv.cmd";
/// The tab's number, for `--tab`.
pub const TAB_VAR: &str = "LABS_TERMINAL_TAB";
/// The full path of the Terminal that owns the tab.
pub const EXE_VAR: &str = "LABS_TERMINAL_EXE";
/// The folder under the user profile.
const FOLDER: [&str; 3] = [".626labs", "terminal", "bin"];

/// The file in the folder, and the command's name.
#[cfg(unix)]
pub const FILE: &str = "mdv";

/// The whole command on Unix. It runs one program, this Terminal, with the
/// file as one argument. It prints only when it cannot do its work, in the
/// words and with the exit code of the Windows command.
#[cfg(unix)]
pub const TEXT: &str = r#"#!/bin/sh
# 626 Labs Terminal: opens a Markdown file in the panel of this tab.
# The Terminal writes this file again when it differs. Do not edit it.
[ -n "$LABS_TERMINAL_EXE" ] && [ -n "$LABS_TERMINAL_TAB" ] || { echo 'mdv works in a tab of the 626 Labs Terminal.' >&2; exit 1; }
[ -n "$1" ] || { echo 'Usage: mdv file.md' >&2; exit 1; }
exec "$LABS_TERMINAL_EXE" --md "$1" --tab "$LABS_TERMINAL_TAB"
"#;

/// The whole command. It prints only when it cannot do its work: outside a
/// tab, or with no file. The file's name goes on in quotes, as one
/// argument. A refusal of the file shows in the panel, not here.
#[cfg(windows)]
pub const TEXT: &str = "@echo off\r\n\
rem 626 Labs Terminal: opens a Markdown file in the panel of this tab.\r\n\
rem The Terminal writes this file again when it differs. Do not edit it.\r\n\
if not defined LABS_TERMINAL_EXE goto :outside\r\n\
if not defined LABS_TERMINAL_TAB goto :outside\r\n\
if \"%~1\"==\"\" goto :usage\r\n\
\"%LABS_TERMINAL_EXE%\" --md \"%~1\" --tab %LABS_TERMINAL_TAB%\r\n\
exit /b 0\r\n\
:usage\r\n\
echo Usage: mdv file.md\r\n\
exit /b 1\r\n\
:outside\r\n\
echo mdv works in a tab of the 626 Labs Terminal.\r\n\
exit /b 1\r\n";

#[cfg(any(windows, test))]
fn folder_in(profile: &Path) -> PathBuf {
    FOLDER
        .iter()
        .fold(profile.to_path_buf(), |p, part| p.join(part))
}

/// Makes sure the command is in its folder under `profile`, and gives the
/// folder. Nothing (and no command in the tab) when the folder cannot be
/// made, resolves somewhere else through a link, or cannot be written.
#[cfg(windows)]
pub fn ensure(profile: &Path) -> Option<PathBuf> {
    let folder = folder_in(profile);
    std::fs::create_dir_all(&folder).ok()?;
    // A link in the way would send the file somewhere else.
    let real = std::fs::canonicalize(&folder).ok()?;
    let want = folder_in(&std::fs::canonicalize(profile).ok()?);
    if real != want {
        return None;
    }
    let file = folder.join(FILE);
    let is_link = std::fs::symlink_metadata(&file)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    if !is_link && std::fs::read(&file).ok().as_deref() == Some(TEXT.as_bytes()) {
        return Some(folder);
    }
    let temp = folder.join(format!("{FILE}.{}.tmp", std::process::id()));
    if std::fs::write(&temp, TEXT).is_err() || std::fs::rename(&temp, &file).is_err() {
        let _ = std::fs::remove_file(&temp);
        return None;
    }
    Some(folder)
}

/// The Unix form of `ensure`. Each part under `profile` is looked at with
/// `symlink_metadata`, so a link is never followed. The bytes go to a new
/// file, then one rename puts it in place.
#[cfg(unix)]
pub fn ensure(profile: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    let mut folder = profile.to_path_buf();
    // `.626labs` keeps the mode it gets: other programs share it.
    for (part, mode) in FOLDER.iter().zip([None, Some(0o700), Some(0o755)]) {
        folder.push(part);
        match std::fs::create_dir(&folder) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
        // A link is not a folder here, wherever it leads.
        let found = std::fs::symlink_metadata(&folder).ok()?;
        if !found.is_dir() {
            return None;
        }
        if let Some(mode) = mode {
            if found.mode() & 0o7777 != mode {
                std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).ok()?;
            }
        }
    }
    let file = folder.join(FILE);
    match std::fs::symlink_metadata(&file) {
        Ok(found) if found.is_symlink() => return None,
        Ok(found)
            if found.is_file()
                && found.mode() & 0o7777 == 0o755
                && found.len() == TEXT.len() as u64
                && std::fs::read(&file).ok().as_deref() == Some(TEXT.as_bytes()) =>
        {
            return Some(folder)
        }
        _ => {}
    }
    let mut salt = [0u8; 8];
    // With no random bytes the name is a fixed one. "Create new" still
    // cannot write over a file that is there.
    let _ = getrandom::getrandom(&mut salt);
    let temp = folder.join(format!("{FILE}.{:016x}.626tmp", u64::from_le_bytes(salt)));
    let mut new = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&temp)
        .ok()?;
    // The mode on the open file: the one given at create goes through the
    // umask.
    let written = new
        .write_all(TEXT.as_bytes())
        .and_then(|_| new.set_permissions(std::fs::Permissions::from_mode(0o755)))
        .and_then(|_| new.sync_all())
        .is_ok();
    drop(new);
    if !written || std::fs::rename(&temp, &file).is_err() {
        let _ = std::fs::remove_file(&temp);
        return None;
    }
    Some(folder)
}

/// `PATH` with `folder` at the end. The same `PATH` when it is there
/// already; nothing when the two cannot be joined.
pub fn path_with(path: Option<&OsStr>, folder: &Path) -> Option<OsString> {
    let mut parts: Vec<PathBuf> = path
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    if !parts.iter().any(|p| p == folder) {
        parts.push(folder.to_path_buf());
    }
    std::env::join_paths(parts).ok()
}

/// What a tab's shell gets on top of the Terminal's own environment.
pub fn env(tab: u32, exe: &Path, folder: &Path, path: Option<&OsStr>) -> Vec<(OsString, OsString)> {
    let Some(path) = path_with(path, folder) else {
        return Vec::new();
    };
    vec![
        (TAB_VAR.into(), tab.to_string().into()),
        (EXE_VAR.into(), exe.as_os_str().to_owned()),
        ("PATH".into(), path),
    ]
}

/// [`env`] for this process and this user. Empty when anything is missing:
/// the tab then starts as it did before, without the command.
#[cfg(windows)]
pub fn env_here(tab: u32) -> Vec<(OsString, OsString)> {
    let Some(profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) else {
        return Vec::new();
    };
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    match ensure(&profile) {
        Some(folder) => env(tab, &exe, &folder, std::env::var_os("PATH").as_deref()),
        None => Vec::new(),
    }
}

/// [`env_here`] on Unix: the one place that reads the user's home folder.
/// No test calls it, so no test writes there.
#[cfg(unix)]
pub fn env_here(tab: u32) -> Vec<(OsString, OsString)> {
    let Some(home) = std::env::var_os(crate::folder::PROFILE_VAR).map(PathBuf::from) else {
        return Vec::new();
    };
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    env_in(tab, &home, &exe, std::env::var_os("PATH").as_deref())
}

/// [`env_here`], with its values passed in. Nothing for a `home` that is not
/// a full path: the script would land in the folder the Terminal runs in.
#[cfg(unix)]
fn env_in(tab: u32, home: &Path, exe: &Path, path: Option<&OsStr>) -> Vec<(OsString, OsString)> {
    if !home.is_absolute() {
        return Vec::new();
    }
    // An empty PATH would leave an empty entry, which means "this folder".
    let path = path.filter(|p| !p.is_empty());
    match ensure(home) {
        Some(folder) => env(tab, exe, &folder, path),
        None => Vec::new(),
    }
}

#[cfg(all(test, unix))]
mod unix_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mdv-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_command_is_written_once_and_mended_when_it_differs() {
        let profile = temp("write");
        let folder = ensure(&profile).expect("the folder is made");
        assert_eq!(
            folder,
            profile.join(".626labs").join("terminal").join("bin")
        );
        let file = folder.join(FILE);
        assert_eq!(std::fs::read(&file).unwrap(), TEXT.as_bytes());

        // The same text: the file is left alone.
        let before = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert_eq!(ensure(&profile), Some(folder.clone()));
        assert_eq!(
            std::fs::metadata(&file).unwrap().modified().unwrap(),
            before
        );

        // Other text: the fixed text comes back.
        std::fs::write(&file, "@echo changed\r\n").unwrap();
        assert_eq!(ensure(&profile), Some(folder.clone()));
        assert_eq!(std::fs::read(&file).unwrap(), TEXT.as_bytes());

        // Nothing else is in the folder afterwards.
        let names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, [OsString::from(FILE)]);
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn nothing_is_written_when_the_place_cannot_hold_the_file() {
        // A file stands where the folder must be.
        let profile = temp("blocked");
        std::fs::write(profile.join(".626labs"), "not a folder").unwrap();
        assert_eq!(ensure(&profile), None);
        // A folder stands where the file must be.
        let profile2 = temp("dir");
        std::fs::create_dir_all(folder_in(&profile2).join(FILE)).unwrap();
        assert_eq!(ensure(&profile2), None);
        assert!(folder_in(&profile2).join(FILE).is_dir());
        // No profile at all.
        assert_eq!(
            ensure(&profile.join("missing").join("deeper").join("x\0y")),
            None
        );
        let _ = std::fs::remove_dir_all(&profile);
        let _ = std::fs::remove_dir_all(&profile2);
    }

    #[cfg(windows)]
    #[test]
    fn a_link_in_the_way_stops_the_write() {
        let profile = temp("link");
        let elsewhere = temp("link-target");
        std::fs::create_dir_all(profile.join(".626labs")).unwrap();
        let link = profile.join(".626labs").join("terminal");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(&elsewhere)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        assert!(made, "a junction can be made in the temp folder");
        assert_eq!(ensure(&profile), None);
        assert!(!elsewhere.join("bin").join(FILE).exists());
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&profile);
        let _ = std::fs::remove_dir_all(&elsewhere);
    }

    #[cfg(windows)]
    #[test]
    fn the_folder_goes_at_the_end_of_path_once() {
        let folder = Path::new(r"C:\Users\x\.626labs\terminal\bin");
        let path = OsString::from(r"C:\Windows\system32;C:\Windows");
        let with = path_with(Some(&path), folder).unwrap();
        assert_eq!(
            with,
            OsString::from(r"C:\Windows\system32;C:\Windows;C:\Users\x\.626labs\terminal\bin")
        );
        // A tab started from a tab: not twice.
        assert_eq!(path_with(Some(&with), folder).unwrap(), with);
        assert_eq!(path_with(None, folder).unwrap(), folder.as_os_str());
    }

    #[cfg(windows)]
    #[test]
    fn a_tab_gets_its_number_the_exe_and_the_path() {
        let folder = Path::new(r"C:\u\.626labs\terminal\bin");
        let exe = Path::new(r"C:\apps\terminal.exe");
        let got = env(7, exe, folder, Some(OsStr::new(r"C:\Windows")));
        assert_eq!(
            got,
            [
                (OsString::from("LABS_TERMINAL_TAB"), OsString::from("7")),
                (
                    OsString::from("LABS_TERMINAL_EXE"),
                    OsString::from(r"C:\apps\terminal.exe")
                ),
                (
                    OsString::from("PATH"),
                    OsString::from(r"C:\Windows;C:\u\.626labs\terminal\bin")
                ),
            ]
        );
    }

    /// Runs `line` in a real shell that has the tab's variables, with a
    /// stand-in for the Terminal that prints what it was started with.
    #[cfg(windows)]
    fn run_in(shell: &crate::pty::Shell, line: &str, without: &[&str]) -> (String, Option<i32>) {
        use std::os::windows::process::CommandExt;
        let home = temp(&format!("real-{}-{}", shell.id, without.len()));
        let folder = ensure(&home).expect("the command is written");
        let probe = home.join("probe.cmd");
        std::fs::write(&probe, "@echo GOT[%~1][%~2][%~3][%~4][%CD%]\r\n").unwrap();
        let work = home.join("work here");
        std::fs::create_dir_all(&work).unwrap();
        let mut cmd = std::process::Command::new(&shell.path);
        if shell.id == "cmd" {
            cmd.args(["/d", "/c"]).raw_arg(line);
        } else {
            cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", line]);
        }
        cmd.current_dir(&work);
        for (name, value) in env(7, &probe, &folder, std::env::var_os("PATH").as_deref()) {
            if without.iter().any(|w| name == *w) {
                cmd.env_remove(name);
            } else {
                cmd.env(name, value);
            }
        }
        let out = cmd.output().expect("the shell runs");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let _ = std::fs::remove_dir_all(&home);
        (text, out.status.code())
    }

    #[cfg(windows)]
    #[test]
    fn each_shell_finds_the_command_and_hands_on_the_file_and_the_tab() {
        let shells = crate::pty::shells_here();
        assert!(!shells.is_empty());
        for shell in &shells {
            let line = if shell.id == "cmd" {
                r#"mdv "docs\the plan.md""#
            } else {
                r"mdv 'docs\the plan.md'"
            };
            let (text, _) = run_in(shell, line, &[]);
            // One argument for the file, spaces and all; the tab's number;
            // and the folder the shell is in, for a path with no drive.
            assert!(
                text.contains(r"GOT[--md][docs\the plan.md][--tab][7]["),
                "{}: {text}",
                shell.id
            );
            assert!(
                text.trim_end().ends_with(r"\work here]"),
                "{}: {text}",
                shell.id
            );

            let (text, code) = run_in(shell, "mdv", &[]);
            assert!(text.contains("Usage: mdv file.md"), "{}: {text}", shell.id);
            assert!(!text.contains("GOT["), "{}: {text}", shell.id);
            assert_eq!(code, Some(1), "{}", shell.id);

            // Outside a tab the command starts nothing: with one of the
            // two variables missing, or both.
            for without in [&[EXE_VAR][..], &[TAB_VAR][..], &[EXE_VAR, TAB_VAR][..]] {
                let (text, code) = run_in(shell, "mdv plan.md", without);
                assert!(
                    text.contains("mdv works in a tab of the 626 Labs Terminal."),
                    "{} {without:?}: {text}",
                    shell.id
                );
                assert!(!text.contains("GOT["), "{} {without:?}: {text}", shell.id);
                assert_eq!(code, Some(1), "{} {without:?}", shell.id);
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_text_is_the_fixed_one() {
        // Windows line ends only: cmd reads labels wrong with bare LF.
        assert!(!TEXT.replace("\r\n", "").contains(['\r', '\n']));
        assert!(TEXT.is_ascii());
        // One line starts a program: the Terminal, with the file as one
        // quoted argument and the tab's number.
        let starts: Vec<&str> = TEXT.lines().filter(|l| l.starts_with('"')).collect();
        assert_eq!(
            starts,
            [r#""%LABS_TERMINAL_EXE%" --md "%~1" --tab %LABS_TERMINAL_TAB%"#]
        );
        // Every other line is one of these words.
        for line in TEXT.lines().filter(|l| !l.starts_with('"')) {
            let word = line.split(' ').next().unwrap();
            assert!(
                ["@echo", "rem", "if", "exit", "echo", ":usage", ":outside"].contains(&word),
                "{line}"
            );
        }
        assert!(TEXT.contains(TAB_VAR) && TEXT.contains(EXE_VAR));
        assert_eq!(FILE, "mdv.cmd");
    }
}
