//! Tests of the Unix `mdv` command. Every one uses a temp folder as the home
//! folder.

use super::*;
use std::fs;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};

const SCRIPT: &str = "#!/bin/sh\n\
# 626 Labs Terminal: opens a Markdown file in the panel of this tab.\n\
# The Terminal writes this file again when it differs. Do not edit it.\n\
[ -n \"$LABS_TERMINAL_EXE\" ] && [ -n \"$LABS_TERMINAL_TAB\" ] || { echo 'mdv works in a tab of the 626 Labs Terminal.' >&2; exit 1; }\n\
[ -n \"$1\" ] || { echo 'Usage: mdv file.md' >&2; exit 1; }\n\
exec \"$LABS_TERMINAL_EXE\" --md \"$1\" --tab \"$LABS_TERMINAL_TAB\"\n";

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mdv-unix-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(&dir).unwrap()
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn names(dir: &Path) -> Vec<OsString> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect()
}

#[test]
fn the_script_has_these_bytes_and_these_modes() {
    let home = temp("bytes");
    let folder = ensure(&home).expect("the folder is made");
    assert_eq!(folder, home.join(".626labs").join("terminal").join("bin"));
    let file = folder.join("mdv");
    assert_eq!(fs::read(&file).unwrap(), SCRIPT.as_bytes());
    assert_eq!(mode(&file), 0o755);
    assert_eq!(mode(&home.join(".626labs").join("terminal")), 0o700);
    assert_eq!(mode(&folder), 0o755);
    // One line runs a program.
    let runs: Vec<&str> = SCRIPT.lines().filter(|l| l.starts_with("exec ")).collect();
    assert_eq!(runs.len(), 1);
    for word in ["$@", "$*", "eval", "`", "$("] {
        assert!(!SCRIPT.contains(word), "{word}");
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn it_is_written_when_the_text_or_a_mode_differs_and_not_else() {
    let home = temp("mend");
    let folder = ensure(&home).unwrap();
    let file = folder.join(FILE);
    let inode = fs::metadata(&file).unwrap().ino();
    assert_eq!(ensure(&home), Some(folder.clone()));
    assert_eq!(fs::metadata(&file).unwrap().ino(), inode);

    fs::write(&file, "#!/bin/sh\necho changed\n").unwrap();
    assert!(ensure(&home).is_some());
    assert_eq!(fs::read(&file).unwrap(), SCRIPT.as_bytes());

    set_mode(&file, 0o644);
    set_mode(&home.join(".626labs").join("terminal"), 0o755);
    assert!(ensure(&home).is_some());
    assert_eq!(mode(&file), 0o755);
    assert_eq!(mode(&home.join(".626labs").join("terminal")), 0o700);
    assert_eq!(names(&folder), [OsString::from(FILE)]);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_link_at_any_part_stops_the_write() {
    for part in 0..FOLDER.len() {
        let home = temp(&format!("link-{part}"));
        let elsewhere = temp(&format!("link-target-{part}"));
        let mut link = home.clone();
        for name in &FOLDER[..part] {
            link.push(name);
            fs::create_dir(&link).unwrap();
        }
        link.push(FOLDER[part]);
        symlink(&elsewhere, &link).unwrap();
        let before = mode(&elsewhere);
        assert_eq!(ensure(&home), None, "{part}");
        assert!(names(&elsewhere).is_empty(), "{part}");
        assert_eq!(mode(&elsewhere), before, "{part}");
        let _ = fs::remove_dir_all(&home);
        let _ = fs::remove_dir_all(&elsewhere);
    }
}

#[test]
fn a_script_that_is_a_link_is_left_alone() {
    let home = temp("file-link");
    let folder = ensure(&home).unwrap();
    let file = folder.join(FILE);
    let target = home.join("target");
    fs::write(&target, "mine").unwrap();
    set_mode(&target, 0o600);
    fs::remove_file(&file).unwrap();
    symlink(&target, &file).unwrap();
    assert_eq!(ensure(&home), None);
    assert_eq!(fs::read(&target).unwrap(), b"mine");
    assert_eq!(mode(&target), 0o600);
    assert!(fs::symlink_metadata(&file).unwrap().is_symlink());
    assert_eq!(names(&folder), [OsString::from(FILE)]);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_tab_gets_its_number_the_exe_and_the_folder_at_the_end_of_path() {
    let home = temp("env");
    let folder = home.join(".626labs").join("terminal").join("bin");
    let exe = Path::new("/Applications/x y/terminal");
    let want = |path: String| {
        vec![
            (OsString::from("LABS_TERMINAL_TAB"), OsString::from("7")),
            (
                OsString::from("LABS_TERMINAL_EXE"),
                OsString::from("/Applications/x y/terminal"),
            ),
            (OsString::from("PATH"), OsString::from(path)),
        ]
    };
    let shown = folder.display();
    let got = env_in(7, &home, exe, Some(OsStr::new("/usr/bin:/bin")));
    assert_eq!(got, want(format!("/usr/bin:/bin:{shown}")));
    assert!(folder.join(FILE).is_file());
    // A tab started from a tab: not twice.
    let again = format!("/usr/bin:{shown}");
    assert_eq!(
        env_in(7, &home, exe, Some(OsStr::new(&again))),
        want(again.clone())
    );
    // No PATH, or an empty one: the folder alone, with no empty entry.
    assert_eq!(env_in(7, &home, exe, None), want(shown.to_string()));
    assert_eq!(
        env_in(7, &home, exe, Some(OsStr::new(""))),
        want(shown.to_string())
    );
    // A home that is not a full path: nothing is written.
    for bad in ["", "relative/home"] {
        assert!(env_in(7, Path::new(bad), exe, None).is_empty());
    }
    assert!(!Path::new("relative").exists());
    let _ = fs::remove_dir_all(&home);
}

/// Runs the command in a real `sh`, with a stand-in for the Terminal that
/// prints its folder and each argument.
fn run(home: &Path, args: &[&str], without: &[&str]) -> (String, String, Option<i32>) {
    let folder = ensure(home).unwrap();
    let probe = home.join("probe app");
    fs::write(
        &probe,
        "#!/bin/sh\nprintf 'IN[%s]' \"$(pwd -P)\"\nfor a in \"$@\"; do printf '[%s]' \"$a\"; done\n",
    )
    .unwrap();
    set_mode(&probe, 0o755);
    let work = home.join("work here");
    fs::create_dir_all(&work).unwrap();
    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.env_clear()
        .env("HOME", home)
        .current_dir(&work)
        .args(["-c", "mdv \"$@\"", "sh"])
        .args(args);
    for (name, value) in env(7, &probe, &folder, Some(OsStr::new("/usr/bin:/bin"))) {
        if !without.iter().any(|w| name == *w) {
            cmd.env(name, value);
        }
    }
    let out = cmd.output().expect("sh runs");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code(),
    )
}

#[test]
fn the_command_hands_on_one_file_and_the_tab() {
    let home = temp("run");
    let work = home.join("work here");
    let hostile = "docs/the $(touch ran) `touch ran`; plan.md";
    let (out, err, code) = run(&home, &[hostile, "--dir", "/x"], &[]);
    assert_eq!(
        out,
        format!("IN[{}][--md][{hostile}][--tab][7]", work.display()),
        "{err}"
    );
    assert_eq!(code, Some(0));
    assert!(!work.join("ran").exists());

    for args in [&[][..], &[""][..]] {
        let (out, err, code) = run(&home, args, &[]);
        assert_eq!((out.as_str(), code), ("", Some(1)), "{args:?}");
        assert_eq!(err, "Usage: mdv file.md\n");
    }
    for without in [&[EXE_VAR][..], &[TAB_VAR][..]] {
        let (out, err, code) = run(&home, &["plan.md"], without);
        assert_eq!((out.as_str(), code), ("", Some(1)), "{without:?}");
        assert_eq!(err, "mdv works in a tab of the 626 Labs Terminal.\n");
    }
    let _ = fs::remove_dir_all(&home);
}
