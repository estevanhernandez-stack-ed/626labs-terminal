//! Tests of the save on Unix. The Windows ones are in `tests.rs`.

use super::unix::write_as;
use super::*;
use crate::folder;
use std::fs;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// A new empty folder for one test, by its real path.
fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("terminal-edit-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    doc::real(&dir).unwrap()
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The names in a folder, in order.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn a_save_writes_the_file_and_leaves_nothing_beside_it() {
    let dir = temp("save");
    let file = dir.join("plan.md");
    fs::write(&file, "one\ntwo\n").unwrap();
    let draft = start(&text(&file)).unwrap();
    let answer = save(&text(&file), "one\ntwo\nthree", &draft.base).unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"one\ntwo\nthree\n");
    assert_eq!(
        answer,
        Answer::Saved {
            base: hash(b"one\ntwo\nthree\n")
        }
    );
    assert_eq!(names(&dir), ["plan.md"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_file_with_no_line_end_gets_lf() {
    assert_eq!(shape("one line", false).ends, Ends::Lf);
    assert_eq!(shape("", false).ends, Ends::Lf);
    // A file that has CRLF keeps it.
    assert_eq!(shape("a\r\nb", false).ends, Ends::Crlf);
    assert_eq!(encode("a\nb", shape("one line", false)), b"a\nb");
}

#[test]
fn a_file_that_changed_on_disk_is_not_written() {
    let dir = temp("changed");
    let file = dir.join("plan.md");
    fs::write(&file, "one\n").unwrap();
    let draft = start(&text(&file)).unwrap();
    fs::write(&file, "theirs\n").unwrap();
    let answer = save(&text(&file), "mine\n", &draft.base).unwrap();
    assert_eq!(
        answer,
        Answer::Changed {
            text: "theirs\n".to_owned(),
            base: hash(b"theirs\n"),
        }
    );
    assert_eq!(fs::read(&file).unwrap(), b"theirs\n");
    assert_eq!(names(&dir), ["plan.md"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_new_file_has_the_permission_bits_of_the_old_one() {
    let dir = temp("mode");
    for bits in [0o640, 0o600, 0o755, 0o666, 0o604] {
        let file = dir.join(format!("plan-{bits:o}.md"));
        fs::write(&file, "one\n").unwrap();
        set_mode(&file, bits);
        let answer = save(&text(&file), "two\n", &hash(b"one\n")).unwrap();
        assert!(matches!(answer, Answer::Saved { .. }), "{bits:o}");
        assert_eq!(mode(&file), bits, "{bits:o}");
        assert_eq!(fs::read(&file).unwrap(), b"two\n");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_file_its_owner_may_not_write_or_of_another_user_is_refused() {
    let dir = temp("owner");
    let file = dir.join("plan.md");
    fs::write(&file, "one\n").unwrap();
    let base = hash(b"one\n");
    // No write bit at all, and a write bit for the group only.
    for bits in [0o400, 0o444, 0o460, 0o406] {
        set_mode(&file, bits);
        assert_eq!(
            save(&text(&file), "two\n", &base),
            Err(Refusal::ReadOnly),
            "{bits:o}"
        );
        assert_eq!(mode(&file), bits);
    }
    // A test cannot give a file away, so the user who saves is another one.
    set_mode(&file, 0o664);
    let other = fs::metadata(&file).unwrap().uid() + 1;
    assert_eq!(write_as(&file, b"two\n", 7, other), Err(Refusal::ReadOnly));
    assert_eq!(fs::read(&file).unwrap(), b"one\n");
    assert_eq!(names(&dir), ["plan.md"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_save_goes_to_the_target_of_a_link_and_the_link_stays() {
    let dir = temp("link");
    let real = dir.join("real");
    fs::create_dir(&real).unwrap();
    let file = real.join("plan.md");
    fs::write(&file, "one\n").unwrap();
    let link = dir.join("link.md");
    symlink(&file, &link).unwrap();
    let draft = start(&text(&link)).unwrap();
    assert_eq!(draft.path, text(&file));
    let answer = save(&text(&link), "two\n", &draft.base).unwrap();
    assert!(matches!(answer, Answer::Saved { .. }));
    assert_eq!(fs::read(&file).unwrap(), b"two\n");
    assert_eq!(fs::read_link(&link).unwrap(), file);
    assert_eq!(names(&real), ["plan.md"]);
    assert_eq!(names(&dir), ["link.md", "real"]);

    // A link to a file that does not open here is not written.
    let notes = real.join("notes.txt");
    fs::write(&notes, "mine").unwrap();
    let bad = dir.join("bad.md");
    symlink(&notes, &bad).unwrap();
    assert_eq!(
        save(&text(&bad), "two\n", &hash(b"mine")),
        Err(Refusal::Doc(doc::Refusal::NotMarkdown))
    );
    assert_eq!(fs::read(&notes).unwrap(), b"mine");

    // The write itself, given a link: it became one after the checks. It
    // is not replaced and not written through.
    assert_eq!(write_through(&link, b"three\n", 7), Err(Refusal::Failed));
    assert_eq!(fs::read(&file).unwrap(), b"two\n");
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());

    // A folder that is a link: the new file lands in another folder than
    // the one named, so it is removed and nothing is put in place.
    let folder_link = dir.join("folder");
    symlink(&real, &folder_link).unwrap();
    assert_eq!(
        write_through(&folder_link.join("plan.md"), b"three\n", 7),
        Err(Refusal::Failed)
    );
    assert_eq!(fs::read(&file).unwrap(), b"two\n");
    assert_eq!(names(&real), ["notes.txt", "plan.md"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_leftover_temp_name_is_never_written_over() {
    let dir = temp("taken");
    let file = dir.join("plan.md");
    fs::write(&file, "one\n").unwrap();
    let seed = 0x1122_3344_5566_7788u64;
    // A file, and a link that leads somewhere else.
    let taken = dir.join(temp_name("plan.md", seed));
    fs::write(&taken, "not ours").unwrap();
    let elsewhere = dir.join("elsewhere");
    let linked = dir.join(temp_name("plan.md", seed + 1));
    symlink(&elsewhere, &linked).unwrap();
    let answer = save_seeded(&text(&file), "two\n", &hash(b"one\n"), seed).unwrap();
    assert!(matches!(answer, Answer::Saved { .. }));
    assert_eq!(fs::read(&file).unwrap(), b"two\n");
    assert_eq!(fs::read(&taken).unwrap(), b"not ours");
    assert!(!elsewhere.exists());
    assert!(fs::symlink_metadata(&linked).unwrap().is_symlink());
    assert_eq!(names(&dir).len(), 3);

    // Every name is taken: nothing is written, and nothing is removed.
    for n in 2..TEMP_TRIES {
        fs::write(dir.join(temp_name("plan.md", seed + n)), "not ours").unwrap();
    }
    assert_eq!(
        save_seeded(&text(&file), "three\n", &hash(b"two\n"), seed),
        Err(Refusal::Failed)
    );
    assert_eq!(fs::read(&file).unwrap(), b"two\n");
    assert_eq!(names(&dir).len(), 1 + TEMP_TRIES as usize);
    let _ = fs::remove_dir_all(&dir);
}

/// The file's "immutable" flag makes the rename fail after the new file was
/// made and written.
#[cfg(target_os = "macos")]
#[test]
fn a_failed_rename_leaves_the_old_file_and_no_new_one() {
    let dir = temp("failed");
    let file = dir.join("plan.md");
    fs::write(&file, "one\n").unwrap();
    let flag = |name: &str| {
        let done = std::process::Command::new("/usr/bin/chflags")
            .arg(name)
            .arg(&file)
            .status()
            .unwrap();
        assert!(done.success());
    };
    flag("uchg");
    let answer = save(&text(&file), "two\n", &hash(b"one\n"));
    let after = (fs::read(&file).unwrap(), names(&dir));
    flag("nouchg");
    assert_eq!(answer, Err(Refusal::Failed));
    assert_eq!(after, (b"one\n".to_vec(), vec!["plan.md".to_owned()]));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_folder_that_takes_no_new_file_leaves_the_old_one() {
    let dir = temp("closed");
    let file = dir.join("plan.md");
    fs::write(&file, "one\n").unwrap();
    set_mode(&dir, 0o500);
    let answer = save(&text(&file), "two\n", &hash(b"one\n"));
    set_mode(&dir, 0o700);
    assert_eq!(answer, Err(Refusal::Failed));
    assert_eq!(fs::read(&file).unwrap(), b"one\n");
    assert_eq!(names(&dir), ["plan.md"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_text_is_refused_before_the_disk() {
    let dir = temp("text");
    let nowhere = text(&dir.join("none.md"));
    let big = "x".repeat(doc::MAX_BYTES as usize + 1);
    assert_eq!(save(&nowhere, "a\0b", "base"), Err(Refusal::NotText));
    assert_eq!(save(&nowhere, &big, "base"), Err(Refusal::TooLarge));
    assert_eq!(save(&nowhere, "a", "base"), Err(Refusal::Gone));
    assert_eq!(
        save("//host/share/a.md", "a", "base"),
        Err(Refusal::Doc(doc::Refusal::Path(
            folder::Refusal::NetworkPath
        )))
    );
    let _ = fs::remove_dir_all(&dir);
}

fn packed(text: &str) -> String {
    text.split_whitespace().collect()
}

#[test]
fn the_unix_write_makes_one_new_file_and_renames_once() {
    let src = packed(include_str!("unix.rs"));
    assert_eq!(src.matches("OpenOptions::new()").count(), 1);
    assert!(src.contains(".write(true).create_new(true)"));
    assert!(src.contains(".custom_flags(libc::O_NOFOLLOW).open(&temp)"));
    assert_eq!(src.matches("fs::rename(").count(), 1);
    assert_eq!(src.matches("fs::remove_file(").count(), 1);
    for word in ["fs::write(", "File::create(", ".truncate(", "fs::copy("] {
        assert!(!src.contains(word), "{word}");
    }
    // Only the save calls the write.
    let edit = packed(
        include_str!("../edit.rs")
            .split("#[cfg(all(test, windows))]")
            .next()
            .unwrap(),
    );
    assert!(edit.contains("write_through(&raw.path,&bytes,seed)?;"));
}

/// Quit and Close Window of the menu (Cmd+Q, Cmd+Shift+W) close the window,
/// so the close is held and asked about, as the red button's is.
#[test]
fn every_close_on_macos_goes_through_the_ask() {
    let menu = packed(include_str!("../menu.rs"));
    assert!(menu.contains(
        "ifevent.id()==QUIT||event.id()==CLOSE_WINDOW{matchapp.get_webview_window(\"main\"){Some(window)=>{let_=window.close();}"
    ));
    assert!(!menu.contains("PredefinedMenuItem::quit"));
    assert!(!menu.contains("PredefinedMenuItem::close_window"));
    let main = packed(include_str!("../main.rs"));
    assert!(main.contains(
        "tauri::WindowEvent::CloseRequested{api,..}=>{letapp=window.app_handle();ifapp.state::<edit::Closings>().of(window.label()).hold(){api.prevent_close();let_=app.emit_to(window.label(),\"close-asked\",());}}"
    ));
    let closing = Closing::default();
    closing.set_unsaved(true);
    assert!(closing.hold());
    closing.seen();
    assert!(closing.hold());
}
