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

fn packed(text: &str) -> String {
    text.split_whitespace().collect()
}

/// The source of a Rust file with its tests cut off.
fn above_tests(src: &str) -> &str {
    src.split("#[cfg(all(test, windows))]").next().unwrap()
}

#[test]
fn one_place_writes_a_file_and_it_checks_first() {
    let raw = above_tests(include_str!("../edit.rs"));
    let src = packed(raw);
    // One way to make the new file, and it cannot open one that is there.
    assert_eq!(src.matches("OpenOptions").count(), 1);
    assert!(src.contains("std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)"));
    for word in [
        "fs::write(",
        "File::create(",
        ".truncate(",
        ".append(",
        ".create(true)",
        "fs::copy(",
        "remove_dir",
        "Command::",
    ] {
        assert!(!src.contains(word), "{word}");
    }
    // One rename, of a file that is in the folder of the real one. What
    // is removed is that new file and nothing else.
    assert_eq!(src.matches("fs::rename(").count(), 1);
    assert_eq!(src.matches("fs::remove_file(").count(), 1);
    assert!(src.contains(
        "letplaced=written&&doc::real(&temp).ok().is_some_and(|real|real.parent()==Some(dir));ifplaced&&std::fs::rename(&temp,target).is_ok(){returnOk(());}let_=std::fs::remove_file(&temp);returnErr(Refusal::Failed);"
    ));
    // The save: the text, then every check of opening, then the hash, and
    // only then the write.
    assert!(src.contains(
        "fnsave_seeded(path:&str,text:&str,base:&str,seed:u64)->Result<Answer,Refusal>{//Thetextfirst,beforethedisk.iftext.contains('\\0'){returnErr(Refusal::NotText);}iftext.len()asu64>doc::MAX_BYTES{returnErr(Refusal::TooLarge);}letraw=doc::read(None,path,None)"
    ));
    assert!(src.contains(
        "ifnow!=base{returnOk(Answer::Changed{text:plain(&disk),base:now,});}ifraw.read_only{returnErr(Refusal::ReadOnly);}letbytes=encode(text,shape(&disk,bom));ifbytes.len()asu64>doc::MAX_BYTES{returnErr(Refusal::TooLarge);}write_through(&raw.path,&bytes,seed)?;Ok(Answer::Saved{base:hash(&bytes)})}"
    ));
    // The write is called from the save and from nowhere else.
    assert_eq!(src.matches("write_through(").count(), 2);
    assert_eq!(src.matches("save_seeded(").count(), 2);

    // No other file of the Terminal's own code writes a file of the
    // person: the panel's rules read, and the commands hand over.
    let doc_rs = packed(above_tests(include_str!("../doc.rs")));
    for word in [
        "fs::write(",
        "File::create(",
        "OpenOptions",
        "fs::rename(",
        "fs::remove",
    ] {
        assert!(!doc_rs.contains(word), "{word}");
    }
    let main = packed(include_str!("../main.rs"));
    assert!(main.contains(
        "fndoc_edit_start(path:String)->Result<edit::Draft,String>{edit::start(&path).map_err(|r|r.message().to_owned())}"
    ));
    assert!(main.contains(
        "fndoc_edit_save(path:String,text:String,base:String)->Result<edit::Answer,String>{edit::save(&path,&text,&base).map_err(|r|r.message().to_owned())}"
    ));
    assert!(main.contains(
        "fndoc_edit_both(mine:String,theirs:String)->Result<String,String>{edit::both(&mine,&theirs).map_err(|r|r.message().to_owned())}"
    ));
    assert_eq!(main.matches("edit::save(").count(), 1);
    assert_eq!(main.matches("edit::start(").count(), 1);
}

#[test]
fn the_window_holds_the_text_and_rust_does_the_rest() {
    let raw = include_str!("../../ui/edit.js");
    // Three calls to Rust: read, save, and the two texts as one.
    assert_eq!(raw.matches("invoke(").count(), 3);
    assert!(raw.contains("parts.invoke(\"doc_edit_start\", { path: view.path })"));
    assert!(raw.contains("parts.invoke(\"doc_edit_save\", { path: path, text: text, base: base })"));
    assert!(
        raw.contains("parts.invoke(\"doc_edit_both\", { mine: code.get(), theirs: answer.text })")
    );
    let js = packed(raw);
    // The text is in the box of code.js. It goes nowhere else: no shell,
    // no clipboard, no storage, no log.
    assert!(js.contains("varcode=window.DocCode.make({changed:typed,"));
    assert_eq!(js.matches("code.set(").count(), 4);
    assert_eq!(js.matches("code.get()").count(), 3);
    // The only text box is the one of code.js.
    assert!(!js.contains("createElement(\"textarea\")"));
    // At the end of an edit the box is emptied and its undo steps go too,
    // so the text of one file cannot come back in the next.
    assert!(js.contains("wrap.hidden=true;code.set(\"\",true);"));
    // No key goes into the box while an ask shows.
    assert!(js.contains("ask.hidden=false;code.lock(true);"));
    assert_eq!(js.matches("window.").count(), 2);
    for word in [
        "pty_write",
        "doc_quote",
        "term.",
        "clipboard",
        "localStorage",
        "sessionStorage",
        "console.",
        "document.cookie",
        "execCommand",
        "\\r",
        "FileReader",
        "showSaveFilePicker",
    ] {
        assert!(!js.contains(word), "{word}");
    }
    // The path of a save is the one that Rust gave at the start.
    assert!(js.contains(
        "on=true;path=draft.path;base=draft.base;saved=String(draft.text);wrap.hidden=false;parts.mode(true);code.set(saved,true);"
    ));
    // A save that wrote; any other answer is a file that changed on disk.
    assert!(js.contains(
        "if(answer&&answer.kind===\"saved\"){base=answer.base;saved=text;warning=\"\";update();say(\"Saved.\",true);if(then)then();return;}conflict(answer);"
    ));
    assert!(js.contains("functionsave(then){if(!on||busy||theirs!==null)return;busy=true;"));
    // The three choices. "Keep mine" saves again from the file as it is
    // now; the other two write nothing.
    assert!(js.contains(
        "[{label:\"Keepmine\",run:keepMine},{label:\"Taketheirs\",run:takeTheirs},{label:\"Showboth\",run:showBoth},]"
    ));
    assert!(js.contains("functionkeepMine(){base=theirs.base;theirs=null;closeAsk();save(null);}"));
    assert!(js.contains(
        "functiontakeTheirs(){code.set(theirs.text,false);saved=theirs.text;base=theirs.base;theirs=null;closeAsk();update();"
    ));
    assert!(js.contains(
        "code.set(String(text),false);saved=answer.text;base=answer.base;theirs=null;closeAsk();update();"
    ));
    assert_eq!(js.matches("save(null)").count(), 3);
    // Unsaved text: the box is not the text on disk.
    assert!(js.contains("functionunsaved(){returnon&&code.get()!==saved;}"));
    assert!(js.contains("if(ask.hidden&&unsaved())save(null);"));
    // To leave asks first. Only Save (after it wrote) and Discard go on.
    assert!(js.contains(
        "functionleave(then,stay){if(!on){then();return;}if(!unsaved()){stop();then();return;}goOn();theirs=null;leaving={then:then,stay:stay||null};"
    ));
    assert!(js.contains(
        "label:\"Save\",cls:\"doc-edit-save\",run:function(){varl=leaving;closeAsk();//Nokeygoesintotheboxbetweenthesaveandtheleave.code.lock(true);save(function(){leaving=null;stop();if(l)l.then();});},"
    ));
    assert!(js.contains(
        "label:\"Discard\",run:function(){varl=leaving;leaving=null;stop();if(l)l.then();},"
    ));
    assert!(js.contains("label:\"Cancel\",run:function(){closeAsk();goOn();code.focus();},"));
    assert_eq!(js.matches("l.then()").count(), 2);
    assert_eq!(js.matches("then();").count(), 5);
    // A save that failed, or found a changed file, keeps the edit.
    assert!(js.contains("busy=false;update();say(String(err));goOn();"));
    assert!(js.contains("functionconflict(answer){theirs=answer;goOn();update();"));

    // The panel: Edit is a switch, and what would put another file in the
    // panel goes through the ask.
    let doc = packed(include_str!("../../ui/doc.js"));
    assert!(doc.contains(
        "functionleave(tab,then,stay){vardoc=tab.doc;if(!doc.edit.active()){then();return;}setShown(tab,true);doc.edit.leave(then,stay);}"
    ));
    assert!(doc.contains("functionunsaved(tab){return!!tab.doc&&tab.doc.edit.unsaved();}"));
    assert_eq!(doc.matches("leave(tab,function(){").count(), 3);
    assert!(doc.contains(
        "functionopen(tab,path,base){leave(tab,function(){ask(tab,\"doc_open\",{path:String(path),base:base||null},function(view){arrive(tab,view);});});}"
    ));
    assert!(doc.contains("if(doc.picking)return;leave(tab,function(){picked(tab);});}"));
    assert!(doc
        .contains("if(to<0||to>=doc.history.length)return;leave(tab,function(){keepScroll(doc);"));
    assert!(doc.contains(
        "editBtn.addEventListener(\"click\",function(){if(edit.active())edit.leave(done);elseedit.start(doc.view);});"
    ));
    assert!(doc.contains("changed:function(on){dot.hidden=!on;hooks.unsaved(tab,on);},"));
    assert!(doc.contains(
        "doc.copyBtn.disabled=!view||doc.editing;doc.quoteBtn.disabled=!view||doc.editing;doc.editBtn.disabled=!view;"
    ));
    assert!(doc.contains("panel.appendChild(quotes.el);"));
    assert!(doc.contains("panel.insertBefore(edit.el,quotes.el);"));

    let css = include_str!("../../ui/style.css");
    assert!(css.contains(".doc.editing .doc-body, .doc.editing .doc-quotes { display: none; }"));
    assert!(css.contains(".doc-edit[hidden] { display: none; }"));
    assert!(css.contains(".doc-edit-ask[hidden] { display: none; }"));
    assert!(css.contains(".doc-dot[hidden] { display: none; }"));
    // A narrow panel: the word buttons become signs, so the file's name
    // keeps its room. The rule comes after the one it must win over.
    assert!(css.contains(".doc { container: doc / inline-size; }"));
    assert!(css.contains("@container doc (max-width: 380px) {"));
    assert!(css.contains(".doc-btn.doc-edit-on::before { content: \"\\270e\"; }"));
    let narrow = css.find("@container doc").expect("the narrow rule");
    let wide = css
        .find(".doc-btn.doc-edit-on {")
        .expect("the Edit button's rule");
    assert!(wide < narrow);
}

/// The code editor is the bundled one, it gets text and gives text, and it
/// does nothing else.
#[test]
fn the_code_editor_is_the_bundled_one_and_gets_text_only() {
    let raw = include_str!("../../ui/code.js");
    // Two scripts, both bundled, loaded when a file is first edited.
    assert!(raw
        .contains("var SOURCES = [\"vendor/codemirror.js\", \"vendor/codemirror-markdown.js\"];"));
    let js = packed(raw);
    assert_eq!(js.matches("createElement(\"script\")").count(), 1);
    assert!(js.contains("vars=document.createElement(\"script\");s.src=SOURCES[i];"));
    assert_eq!(js.matches(".src=").count(), 1);
    let page = packed(include_str!("../../ui/index.html"));
    assert!(page.contains("<linkrel=\"stylesheet\"href=\"vendor/codemirror.css\"/>"));
    assert!(!page.contains("codemirror.js"));
    assert!(!page.contains("codemirror-markdown"));
    // The text goes in and comes out as text, in one place each.
    assert_eq!(js.matches("cm.setValue(value);").count(), 1);
    assert_eq!(js.matches("cm.getValue()").count(), 1);
    assert_eq!(js.matches("cm.setValue(").count(), 2);
    assert_eq!(js.matches("box.value").count(), 2);
    // A text that the code put in is not a key of the person.
    assert!(js.contains("quiet=true;cm.setValue(value);quiet=false;held=null;"));
    assert!(js.contains("cm.on(\"changes\",function(){held=null;if(!quiet)parts.changed();});"));
    // Another file's text: no undo step leads back to the file before.
    assert!(js.contains("if(fresh){cm.clearHistory();cm.setCursor(0,0);cm.scrollTo(0,0);}"));
    // It opens no file that is dropped on it, and it loads no mode for a
    // language inside a code block.
    assert!(js.contains("dragDrop:false,"));
    assert!(js.contains("fencedCodeBlockHighlighting:false,xml:false,"));
    assert!(js.contains("inputStyle:\"contenteditable\","));
    // The panel's keys stay the panel's. Tab indents, and Esc is the way out.
    assert!(js.contains("\"Ctrl-S\":false,\"Alt-Left\":false,\"Alt-Right\":false,"));
    assert!(js.contains("Esc:function(){parts.out();},"));
    assert!(js.contains("screenReaderLabel:LABEL+\".\"+KEYS,"));
    // The colours follow the name's ending and nothing else of the file.
    assert!(js.contains("if(/\\.(md|markdown)$/i.test(String(name))){"));
    assert_eq!(js.matches("setOption(\"mode\",modeFor(name))").count(), 1);
    // A screen reader gets a text field of several lines.
    assert!(js.contains(
        "field.setAttribute(\"role\",\"textbox\");field.setAttribute(\"aria-multiline\",\"true\");"
    ));
    // A text that a tool set in the field itself: only text and line
    // breaks count, and nothing is taken in while an ask shows.
    assert!(js.contains(
        "for(;n;n=n.nextSibling){if(n.nodeType===3)text+=n.nodeValue;elseif(n.nodeName===\"BR\")text+=\"\\n\";elsereturn;}if(cm.getOption(\"readOnly\"))cm.refresh();elsecm.setValue(text);},FOREIGN_MS);"
    ));
    assert!(js.contains("}).observe(field,{childList:true});"));
    // Not while an input method composes.
    assert!(js.contains("if(!n||composing)return;"));
    assert!(js.contains(
        "field.addEventListener(\"compositionstart\",function(){composing=true;});field.addEventListener(\"compositionend\",function(){composing=false;});"
    ));
    // When it does not load, the plain box does the work.
    assert!(js.contains("s.onerror=function(){done(false);};"));
    assert!(js.contains("if(ok&&!cm)build();"));
    assert!(js.contains("then(cm!==null);"));
    for word in [
        "invoke(",
        "__TAURI__",
        "pty_write",
        "clipboard",
        "localStorage",
        "sessionStorage",
        "console.",
        "document.cookie",
        "document.execCommand",
        "FileReader",
        "fetch(",
        "XMLHttpRequest",
        "http",
        "innerHTML",
    ] {
        assert!(!js.contains(word), "{word}");
    }
    // The editor fills its place and scrolls inside it.
    let css = include_str!("../../ui/style.css");
    assert!(
        css.contains(".doc-edit-code .CodeMirror { position: absolute; inset: 0; height: auto; }")
    );
    assert!(css.contains(".doc-edit-code.locked .CodeMirror { opacity: 0.6; }"));
    // Git keeps the bundled files byte for byte, so the pins hold on Windows.
    let attrs = include_str!("../../../../.gitattributes");
    for name in ["codemirror.js", "codemirror.css", "codemirror-markdown.js"] {
        assert!(attrs.contains(&format!("apps/terminal/ui/vendor/{name} -text")));
    }
}

#[test]
fn a_tab_and_the_window_ask_before_they_close_on_unsaved_text() {
    let main = packed(include_str!("../../ui/main.js"));
    // A tab closes through one function, which asks first.
    assert!(main.contains(
        "functioncloseTab(tab){if(tab.closed)return;if(!window.DocPanel.unsaved(tab)){endTab(tab);return;}activate(tab);window.DocPanel.leave(tab,function(){endTab(tab);});}"
    ));
    assert_eq!(main.matches("endTab(").count(), 3);
    assert_eq!(main.matches("tab.closed=true").count(), 1);
    // The tab shows a dot, does not close by itself, and Rust is told.
    assert!(main.contains(
        "unsaved:function(tab,on){tab.unsaved=on;tab.tabEl.classList.toggle(\"unsaved\",on);if(on)touch(tab);invoke(\"doc_unsaved\",{unsaved:tabs.some(function(t){returnt.unsaved===true;}),});},"
    ));
    // The window's close button: each tab with unsaved text asks in turn.
    assert!(main.contains(
        "functionclosing(){vartab=tabs.filter(function(t){returnwindow.DocPanel.unsaved(t);})[0];if(!tab){invoke(\"close_decided\",{close:true});return;}activate(tab);window.DocPanel.leave(tab,closing,function(){invoke(\"close_decided\",{close:false});});}"
    ));
    assert!(main.contains("on(\"close-asked\",function(){invoke(\"close_seen\");closing();});"));
    assert_eq!(main.matches("close_decided").count(), 2);

    let rust = packed(include_str!("../main.rs"));
    assert!(rust.contains(
        "tauri::WindowEvent::CloseRequested{api,..}=>{ifwindow.app_handle().state::<edit::Closing>().hold(){api.prevent_close();let_=window.emit(\"close-asked\",());}}"
    ));
    assert_eq!(rust.matches("prevent_close").count(), 1);
    assert!(rust.contains(".manage(edit::Closing::default())"));
    assert!(rust.contains(
        "fnclose_decided(window:tauri::WebviewWindow,closing:State<'_,edit::Closing>,close:bool){closing.decided(close);ifclose{let_=window.close();}}"
    ));
    assert!(rust.contains(
        "fnclose_window(window:tauri::WebviewWindow,closing:State<'_,edit::Closing>){closing.decided(true);let_=window.close();}"
    ));
    assert!(rust.contains(
        "fndoc_unsaved(closing:State<'_,edit::Closing>,unsaved:bool){closing.set_unsaved(unsaved);}"
    ));
    assert!(rust.contains("fnclose_seen(closing:State<'_,edit::Closing>){closing.seen();}"));
    assert!(rust.contains("close_window,close_seen,close_decided])"));
    let css = include_str!("../../ui/style.css");
    assert!(css.contains(".tab.unsaved .tab-close::before { content: \"\\25cf\";"));
}
