use super::*;
use crate::folder;
use std::fs;
use std::path::PathBuf;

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

/// A junction needs no admin rights, unlike a symlink. False when the
/// machine refuses to make one.
fn junction(link: &Path, target: &Path) -> bool {
    std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

#[test]
fn the_hash_is_sha_256_in_hex() {
    assert_eq!(hash(b"abc"), ABC);
    assert_ne!(hash(b"abd"), ABC);
    assert_ne!(hash(b"abc\n"), ABC);
}

#[test]
fn the_shape_is_read_from_the_text() {
    let lf = Shape {
        bom: false,
        ends: Ends::Lf,
        mixed: false,
        last: true,
    };
    assert_eq!(shape("a\nb\n", false), lf);
    assert_eq!(
        shape("a\r\nb", true),
        Shape {
            bom: true,
            ends: Ends::Crlf,
            mixed: false,
            last: false
        }
    );
    assert_eq!(
        shape("a\rb\r", false),
        Shape {
            bom: false,
            ends: Ends::Cr,
            mixed: false,
            last: true
        }
    );
    // CR LF is one line end, not a CR and an LF.
    assert!(!shape("a\r\nb\r\n", false).mixed);
    // A file with more than one kind: the kind that most lines have.
    let mixed = shape("a\nb\nc\r\nd\n", false);
    assert_eq!((mixed.ends, mixed.mixed), (Ends::Lf, true));
    let mixed = shape("a\r\nb\r\nc\nd\r", false);
    assert_eq!((mixed.ends, mixed.mixed), (Ends::Crlf, true));
    let mixed = shape("a\rb\rc\n", false);
    assert_eq!((mixed.ends, mixed.mixed), (Ends::Cr, true));
    // No line end at all: the kind of Windows, and no last line end.
    let none = shape("one line", false);
    assert_eq!(
        (none.ends, none.mixed, none.last),
        (Ends::Crlf, false, false)
    );
    assert!(!shape("", false).last);
}

#[test]
fn the_box_holds_one_kind_of_line_end() {
    assert_eq!(plain("a\r\nb\rc\nd"), "a\nb\nc\nd");
    assert_eq!(plain("a\r\n\r\nb"), "a\n\nb");
    assert_eq!(plain("a\r\r\nb"), "a\n\nb");
    assert_eq!(plain(""), "");
}

#[test]
fn a_file_that_is_not_changed_is_written_back_byte_for_byte() {
    for bytes in [
        "\u{feff}# T\r\n\r\ntext\r\n".as_bytes(),
        b"# T\n\ntext",
        b"# T\n\ntext\n",
        b"a\rb\r",
        b"one line",
        b"",
        "\u{feff}".as_bytes(),
        "caf\u{e9} \u{1f600}\r\n".as_bytes(),
        b"  indent\n\ttab\n\n\n",
    ] {
        let (bom, text) = doc::decode(bytes.to_vec()).unwrap();
        let back = encode(&plain(&text), shape(&text, bom));
        assert_eq!(back, bytes, "{:?}", String::from_utf8_lossy(bytes));
    }
}

#[test]
fn a_save_keeps_the_mark_the_line_ends_and_the_last_line_end() {
    let crlf = Shape {
        bom: true,
        ends: Ends::Crlf,
        mixed: false,
        last: true,
    };
    // The box gives `\n`. The file gets its own kind, and its mark.
    assert_eq!(encode("a\nb\n", crlf), "\u{feff}a\r\nb\r\n".as_bytes());
    // The person removed the last line end: the file still ends with one.
    assert_eq!(encode("a\nb", crlf), "\u{feff}a\r\nb\r\n".as_bytes());
    // A file with no last line end gets none, and keeps one that is typed.
    let open = Shape {
        bom: false,
        ends: Ends::Lf,
        mixed: false,
        last: false,
    };
    assert_eq!(encode("a\nb", open), b"a\nb");
    assert_eq!(encode("a\nb\n", open), b"a\nb\n");
    // An empty text stays empty.
    assert_eq!(encode("", crlf), "\u{feff}".as_bytes());
    let cr = Shape {
        bom: false,
        ends: Ends::Cr,
        mixed: false,
        last: true,
    };
    assert_eq!(encode("a\nb", cr), b"a\rb\r");
    // Text that came in with another kind (a paste) gets the file's kind.
    assert_eq!(encode("a\r\nb\rc", open), b"a\nb\nc");
    assert_eq!(encode("a\r\nb", crlf), "\u{feff}a\r\nb\r\n".as_bytes());
}

#[test]
fn start_gives_the_text_for_the_box_and_the_hash_of_the_disk() {
    let dir = temp("start");
    let file = dir.join("Plan.md");
    let bytes = "\u{feff}# Plan\r\n\r\nline\r\n".as_bytes();
    fs::write(&file, bytes).unwrap();
    let draft = start(&text(&file)).unwrap();
    assert_eq!(draft.path, text(&file));
    assert_eq!(draft.name, "Plan.md");
    assert_eq!(draft.text, "# Plan\n\nline\n");
    assert_eq!(draft.base, hash(bytes));
    assert_eq!((draft.ends, draft.mixed), (Ends::Crlf, false));

    fs::write(dir.join("mix.md"), "a\nb\nc\r\n").unwrap();
    let draft = start(&text(&dir.join("mix.md"))).unwrap();
    assert_eq!((draft.ends, draft.mixed), (Ends::Lf, true));
    assert_eq!(draft.text, "a\nb\nc\n");

    // The same refusals as opening.
    fs::write(dir.join("notes.txt"), "x").unwrap();
    assert_eq!(
        start(&text(&dir.join("notes.txt"))),
        Err(Refusal::Doc(doc::Refusal::NotMarkdown))
    );
    assert_eq!(
        start(&text(&dir.join("none.md"))),
        Err(Refusal::Doc(doc::Refusal::Path(folder::Refusal::NotFound)))
    );
    assert_eq!(
        start(r"\\host\share\a.md"),
        Err(Refusal::Doc(doc::Refusal::Path(
            folder::Refusal::NetworkPath
        )))
    );
    fs::write(dir.join("bin.md"), [0xff, 0xfe, 0x00]).unwrap();
    assert_eq!(
        start(&text(&dir.join("bin.md"))),
        Err(Refusal::Doc(doc::Refusal::NotText))
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_save_writes_the_file_and_leaves_nothing_beside_it() {
    let dir = temp("save");
    let file = dir.join("plan.md");
    fs::write(&file, "\u{feff}one\r\ntwo\r\n").unwrap();
    let draft = start(&text(&file)).unwrap();

    let answer = save(&text(&file), "one\ntwo\nthree", &draft.base).unwrap();
    let want = "\u{feff}one\r\ntwo\r\nthree\r\n".as_bytes();
    assert_eq!(fs::read(&file).unwrap(), want);
    assert_eq!(answer, Answer::Saved { base: hash(want) });
    assert_eq!(names(&dir), ["plan.md"]);

    // The next save goes from the hash that the last one gave.
    let Answer::Saved { base } = answer else {
        unreachable!()
    };
    let answer = save(&text(&file), "", &base).unwrap();
    assert_eq!(fs::read(&file).unwrap(), "\u{feff}".as_bytes());
    assert!(matches!(answer, Answer::Saved { .. }));
    assert_eq!(names(&dir), ["plan.md"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_file_that_changed_on_disk_is_not_written() {
    let dir = temp("changed");
    let file = dir.join("plan.md");
    fs::write(&file, "one\n").unwrap();
    let draft = start(&text(&file)).unwrap();

    // Another program writes the file while the person types.
    let theirs = "one\r\ntheirs\r\n";
    fs::write(&file, theirs).unwrap();
    let answer = save(&text(&file), "one\nmine\n", &draft.base).unwrap();
    assert_eq!(
        answer,
        Answer::Changed {
            text: "one\ntheirs\n".to_owned(),
            base: hash(theirs.as_bytes()),
        }
    );
    assert_eq!(fs::read(&file).unwrap(), theirs.as_bytes());
    assert_eq!(names(&dir), ["plan.md"]);

    // A hash that is no hash at all, and an empty one: the same answer.
    for base in ["", "0", ABC, "not a hash"] {
        let answer = save(&text(&file), "mine", base).unwrap();
        assert!(matches!(answer, Answer::Changed { .. }), "{base}");
        assert_eq!(fs::read(&file).unwrap(), theirs.as_bytes());
    }

    // "Keep mine": the save goes again from the hash of the file as it is
    // now, and takes the shape that the file has now.
    let Answer::Changed { base, .. } = answer else {
        unreachable!()
    };
    let answer = save(&text(&file), "one\nmine\n", &base).unwrap();
    assert!(matches!(answer, Answer::Saved { .. }));
    assert_eq!(fs::read(&file).unwrap(), b"one\r\nmine\r\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_save_is_refused_with_the_file_as_it_was() {
    let dir = temp("refused");
    let file = dir.join("plan.md");
    let bytes = b"one\r\ntwo\r\n";
    fs::write(&file, bytes).unwrap();
    let base = hash(bytes);
    let big = "x".repeat(doc::MAX_BYTES as usize + 1);

    // The text is checked first, before the disk: these name a file that
    // is not there, and the answer is about the text.
    let nowhere = text(&dir.join("none.md"));
    assert_eq!(save(&nowhere, "a\0b", &base), Err(Refusal::NotText));
    assert_eq!(save(&nowhere, &big, &base), Err(Refusal::TooLarge));
    assert_eq!(save(&nowhere, "a", &base), Err(Refusal::Gone));

    // The path gets the checks of opening.
    fs::write(dir.join("notes.txt"), "x").unwrap();
    for (path, want) in [
        (text(&dir.join("notes.txt")), doc::Refusal::NotMarkdown),
        (
            r"\\host\share\a.md".to_owned(),
            doc::Refusal::Path(folder::Refusal::NetworkPath),
        ),
        (
            r"\\?\C:\a.md".to_owned(),
            doc::Refusal::Path(folder::Refusal::DevicePath),
        ),
        (
            "plan.md".to_owned(),
            doc::Refusal::Path(folder::Refusal::NotAbsolute),
        ),
        (text(&dir), doc::Refusal::NotMarkdown),
    ] {
        assert_eq!(save(&path, "a", &base), Err(Refusal::Doc(want)), "{path}");
    }
    assert_eq!(fs::read(dir.join("notes.txt")).unwrap(), b"x");

    // The text fits, but with the file's line ends it is over the limit.
    let lines = "\n".repeat(doc::MAX_BYTES as usize - 10);
    assert_eq!(save(&text(&file), &lines, &base), Err(Refusal::TooLarge));

    // A read-only file.
    let mut perms = fs::metadata(&file).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&file, perms.clone()).unwrap();
    assert_eq!(save(&text(&file), "a", &base), Err(Refusal::ReadOnly));
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    fs::set_permissions(&file, perms).unwrap();

    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert_eq!(names(&dir), ["notes.txt", "plan.md"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_new_file_never_opens_a_file_that_is_there() {
    let dir = temp("taken");
    let file = dir.join("plan.md");
    fs::write(&file, "one\n").unwrap();
    let base = hash(b"one\n");
    let seed = 0x1122_3344_5566_7788u64;
    assert_eq!(
        temp_name("plan.md", seed),
        "plan.md.1122334455667788.626tmp"
    );

    // A file with the first name is there. It is not ours: it stays as it
    // is, and the save takes the next name.
    let taken = dir.join(temp_name("plan.md", seed));
    fs::write(&taken, "not ours").unwrap();
    let answer = save_seeded(&text(&file), "two\n", &base, seed).unwrap();
    assert!(matches!(answer, Answer::Saved { .. }));
    assert_eq!(fs::read(&file).unwrap(), b"two\n");
    assert_eq!(fs::read(&taken).unwrap(), b"not ours");
    assert_eq!(names(&dir).len(), 2);

    // Every name is taken: nothing is written, and nothing is removed.
    for n in 0..TEMP_TRIES {
        fs::write(
            dir.join(temp_name("plan.md", seed.wrapping_add(n))),
            "not ours",
        )
        .unwrap();
    }
    let base = hash(b"two\n");
    assert_eq!(
        save_seeded(&text(&file), "three\n", &base, seed),
        Err(Refusal::Failed)
    );
    assert_eq!(fs::read(&file).unwrap(), b"two\n");
    assert_eq!(names(&dir).len(), 1 + TEMP_TRIES as usize);
    for n in 0..TEMP_TRIES {
        let other = dir.join(temp_name("plan.md", seed.wrapping_add(n)));
        assert_eq!(fs::read(other).unwrap(), b"not ours");
    }
    // The seed wraps at the end of its range.
    let last = u64::MAX;
    assert!(matches!(
        save_seeded(&text(&file), "three\n", &base, last),
        Ok(Answer::Saved { .. })
    ));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_save_goes_to_the_real_file_and_never_through_a_link() {
    let base_dir = temp("link");
    let real = base_dir.join("real");
    fs::create_dir_all(&real).unwrap();
    let file = real.join("plan.md");
    fs::write(&file, "one\n").unwrap();
    let link = base_dir.join("link");
    if !junction(&link, &real) {
        let _ = fs::remove_dir_all(&base_dir);
        return;
    }
    // A path through the link: the checks resolve it, and the new file is
    // made beside the real one.
    let through = text(&link.join("plan.md"));
    let draft = start(&through).unwrap();
    assert_eq!(draft.path, text(&file));
    let answer = save(&through, "two\n", &draft.base).unwrap();
    assert!(matches!(answer, Answer::Saved { .. }));
    assert_eq!(fs::read(&file).unwrap(), b"two\n");
    assert_eq!(names(&real), ["plan.md"]);

    // The write itself, given a folder that is a link: the new file lands
    // in another folder than the one named, so it is removed and nothing
    // is put in place.
    assert_eq!(
        write_through(&link.join("plan.md"), b"three\n", 7),
        Err(Refusal::Failed)
    );
    assert_eq!(fs::read(&file).unwrap(), b"two\n");
    assert_eq!(names(&real), ["plan.md"]);
    // The same call with the real folder writes.
    assert_eq!(write_through(&file, b"three\n", 7), Ok(()));
    assert_eq!(fs::read(&file).unwrap(), b"three\n");
    assert_eq!(names(&real), ["plan.md"]);
    let _ = fs::remove_dir(&link);
    let _ = fs::remove_dir_all(&base_dir);
}

#[test]
fn both_texts_come_as_one_with_the_shared_lines_once() {
    assert_eq!(
        both(
            "a\nb\nMINE\nc\nd",
            "a\r\nb\r\nTHEIRS 1\r\nTHEIRS 2\r\nc\r\nd"
        )
        .unwrap(),
        "a\nb\n<<<<<<< mine\nMINE\n=======\nTHEIRS 1\nTHEIRS 2\n>>>>>>> on disk\nc\nd"
    );
    // The same text: no marker lines.
    assert_eq!(both("a\nb\n", "a\r\nb\r\n").unwrap(), "a\nb\n");
    // One text is the start of the other.
    assert_eq!(
        both("a\nb", "a\nb\nc").unwrap(),
        "a\nb\n<<<<<<< mine\n=======\nc\n>>>>>>> on disk"
    );
    // A line that both start and end with is not counted twice.
    assert_eq!(
        both("a\na", "a").unwrap(),
        "a\n<<<<<<< mine\na\n=======\n>>>>>>> on disk"
    );
    assert_eq!(
        both("", "x").unwrap(),
        "<<<<<<< mine\n\n=======\nx\n>>>>>>> on disk"
    );
    // Nothing shared.
    assert_eq!(
        both("m", "t").unwrap(),
        "<<<<<<< mine\nm\n=======\nt\n>>>>>>> on disk"
    );
    let big = "x".repeat(doc::MAX_BYTES as usize + 1);
    assert_eq!(both(&big, "a"), Err(Refusal::TooLarge));
    assert_eq!(both("a", &big), Err(Refusal::TooLarge));
}

#[test]
fn the_window_gets_camel_case_and_plain_sentences() {
    let draft = Draft {
        path: r"C:\w\a.md".to_owned(),
        name: "a.md".to_owned(),
        text: "t".to_owned(),
        base: ABC.to_owned(),
        ends: Ends::Crlf,
        mixed: true,
    };
    assert_eq!(
        serde_json::to_value(&draft).unwrap(),
        serde_json::json!({
            "path": r"C:\w\a.md", "name": "a.md", "text": "t", "base": ABC,
            "ends": "crlf", "mixed": true
        })
    );
    assert_eq!(serde_json::to_value(Ends::Lf).unwrap(), "lf");
    assert_eq!(serde_json::to_value(Ends::Cr).unwrap(), "cr");
    assert_eq!(
        serde_json::to_value(Answer::Saved {
            base: ABC.to_owned()
        })
        .unwrap(),
        serde_json::json!({ "kind": "saved", "base": ABC })
    );
    assert_eq!(
        serde_json::to_value(Answer::Changed {
            text: "t".to_owned(),
            base: ABC.to_owned()
        })
        .unwrap(),
        serde_json::json!({ "kind": "changed", "text": "t", "base": ABC })
    );

    let all = [
        Refusal::Doc(doc::Refusal::NotMarkdown),
        Refusal::Gone,
        Refusal::ReadOnly,
        Refusal::TooLarge,
        Refusal::NotText,
        Refusal::Failed,
    ];
    let mut seen = Vec::new();
    for r in all {
        let m = r.message();
        assert!(m.ends_with('.') && m.len() > 10, "{m}");
        assert!(!m.contains('\\') && !m.contains('<'), "{m}");
        assert!(!seen.contains(&m), "{m}");
        seen.push(m);
    }
    assert_eq!(
        Refusal::Doc(doc::Refusal::NotMarkdown).message(),
        doc::Refusal::NotMarkdown.message()
    );
}

#[test]
fn the_close_button_asks_once_and_a_hung_window_still_closes() {
    // Nothing unsaved: the close goes through, whatever came before.
    for ask in [Ask::None, Ask::Sent, Ask::Seen] {
        assert_eq!(on_close(false, ask, 0), (false, Ask::None));
        assert_eq!(on_close(false, ask, UNSEEN_MS * 10), (false, Ask::None));
    }
    // Unsaved text: held, and the window is told to ask.
    assert_eq!(on_close(true, Ask::None, 0), (true, Ask::Sent));
    assert_eq!(on_close(true, Ask::None, UNSEEN_MS * 10), (true, Ask::Sent));
    // The ask shows: a second click on the button changes nothing, however
    // long the person takes.
    assert_eq!(on_close(true, Ask::Seen, 0), (true, Ask::Seen));
    assert_eq!(
        on_close(true, Ask::Seen, UNSEEN_MS * 1000),
        (true, Ask::Seen)
    );
    // The window did not say that it shows the ask. A quick second click
    // is held; after the wait, the close goes through.
    assert_eq!(on_close(true, Ask::Sent, 0), (true, Ask::Sent));
    assert_eq!(on_close(true, Ask::Sent, UNSEEN_MS - 1), (true, Ask::Sent));
    assert_eq!(on_close(true, Ask::Sent, UNSEEN_MS), (false, Ask::None));
    assert_eq!(UNSEEN_MS, 3000);

    let closing = Closing::default();
    assert!(!closing.hold());
    closing.set_unsaved(true);
    assert!(closing.hold());
    // A second click at once, before the window answered.
    assert!(closing.hold());
    closing.seen();
    assert!(closing.hold());
    assert_eq!(closing.0.lock().unwrap().ask, Ask::Seen);
    // Cancel: the window stays, and the next close asks again.
    closing.decided(false);
    assert_eq!(closing.0.lock().unwrap().ask, Ask::None);
    assert!(closing.hold());
    assert_eq!(closing.0.lock().unwrap().ask, Ask::Sent);
    // Close: nothing is unsaved any more.
    closing.decided(true);
    assert!(!closing.hold());
    // The text was saved while the ask was on its way.
    closing.set_unsaved(true);
    assert!(closing.hold());
    closing.set_unsaved(false);
    assert_eq!(closing.0.lock().unwrap().ask, Ask::None);
    assert!(!closing.hold());
    // "Seen" with no ask on its way changes nothing.
    closing.seen();
    assert_eq!(closing.0.lock().unwrap().ask, Ask::None);
}
