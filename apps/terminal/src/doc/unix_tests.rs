//! The panel's file rules on Unix paths. `tests.rs` holds the Windows forms.

use super::*;
use folder::Refusal as F;
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{symlink, PermissionsExt};

const NOT_FOUND: Refusal = Refusal::Path(F::NotFound);
const HOME: Option<&str> = Some("/Users/someone");
const BASE: Option<&str> = Some("/Users/someone/app");

/// A new empty folder for one test, by its real path.
fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("terminal-udoc-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(&dir).unwrap()
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn fifo(path: &Path) {
    let name = CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: `name` ends in a zero byte.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
}

#[test]
fn the_kind_comes_from_the_end_of_the_name() {
    for (path, want) in [
        ("plan.md", Some(Kind::Markdown)),
        ("/a/PLAN.MD", Some(Kind::Markdown)),
        ("/a/b.markdown", Some(Kind::Markdown)),
        ("docs/flow.Mmd", Some(Kind::Diagram)),
        // A `\` is a character of a name here, not a folder.
        (r"/a/x\.md", Some(Kind::Markdown)),
        ("plan.md.txt", None),
        ("plan.mdx", None),
        (".md", None),
        ("/a/.mmd", None),
        ("/a.md/b", None),
        ("", None),
    ] {
        assert_eq!(kind_of(path), want, "{path}");
    }
}

/// A look-up prefix opens what is behind it under a name no rule knows.
#[test]
fn a_look_up_prefix_never_opens() {
    for (base, raw) in [
        (None, "/.nofollow/Users/someone/x.md"),
        (None, "/.resolve/1/Users/someone/x.md"),
        (None, "/.VOL/1/2/x.md"),
        (None, "/./.file/x.md"),
        // Worked out on the text first.
        (BASE, "../../../.nofollow/x.md"),
        (Some("/.nofollow/Users/someone"), "x.md"),
    ] {
        assert_eq!(
            check_text(base, raw),
            Err(Refusal::Path(F::DevicePath)),
            "{raw}"
        );
    }
}

#[test]
fn a_path_is_made_whole_on_its_text() {
    for (raw, want) in [
        ("/Users/someone/app/plan.md", "/Users/someone/app/plan.md"),
        ("plan.md", "/Users/someone/app/plan.md"),
        ("./docs/plan.md", "/Users/someone/app/docs/plan.md"),
        ("docs/sub/../plan.md", "/Users/someone/app/docs/plan.md"),
        ("../other/plan.md", "/Users/someone/other/plan.md"),
        ("../../../plan.md", "/plan.md"),
        ("/x/./y/../plan.mmd", "/x/plan.mmd"),
        ("docs//plan.md", "/Users/someone/app/docs/plan.md"),
        ("~/notes/a.md", "/Users/someone/notes/a.md"),
        ("~/../other/a.md", "/Users/other/a.md"),
        // A name that starts with `~` and has no folder is only a name.
        ("~draft.md", "/Users/someone/app/~draft.md"),
        ("docs/~/a.md", "/Users/someone/app/docs/~/a.md"),
        // Windows forms are plain names here.
        (r"C:\a.md", r"/Users/someone/app/C:\a.md"),
    ] {
        assert_eq!(
            check_text_from(HOME, BASE, raw),
            Ok(PathBuf::from(want)),
            "{raw}"
        );
    }
}

#[test]
fn the_text_is_refused_before_the_disk() {
    for (raw, want) in [
        ("", Refusal::Path(F::EmptyPath)),
        ("   ", Refusal::Path(F::EmptyPath)),
        ("plan\n.md", Refusal::Path(F::ControlCharacters)),
        ("plan\u{0}.md", Refusal::Path(F::ControlCharacters)),
        // Also in a part that a `..` would drop.
        ("a\u{7}/../plan.md", Refusal::Path(F::ControlCharacters)),
        ("//host/share/plan.md", Refusal::Path(F::NetworkPath)),
        ("/dev/plan.md", Refusal::Path(F::DevicePath)),
        ("/proc/self/plan.md", Refusal::Path(F::DevicePath)),
        ("/tmp/../dev/plan.md", Refusal::Path(F::DevicePath)),
        ("/../plan.md", Refusal::Path(F::ParentReference)),
        ("../../../../plan.md", Refusal::Path(F::ParentReference)),
        ("~someone/plan.md", Refusal::Path(F::NotAbsolute)),
        ("plan.md.", Refusal::TrailingDot),
        ("plan.md ", Refusal::TrailingDot),
        ("docs./plan.md", Refusal::TrailingDot),
        ("docs /plan.md", Refusal::TrailingDot),
        ("plan.txt", Refusal::NotMarkdown),
        ("plan.md.app", Refusal::NotMarkdown),
        ("~", Refusal::NotMarkdown),
        (".md", Refusal::NotMarkdown),
        ("/Users/someone/app", Refusal::NotMarkdown),
    ] {
        assert_eq!(check_text_from(HOME, BASE, raw), Err(want), "{raw:?}");
    }
    let long = format!("/{}.md", "a".repeat(1100));
    assert_eq!(check_text(None, &long), Err(Refusal::Path(F::PathTooLong)));
    // With no absolute folder to read from, a path needs its `/`. The
    // process's own folder is never used.
    for base in [None, Some(""), Some("app"), Some("~/app")] {
        assert_eq!(
            check_text(base, "plan.md"),
            Err(Refusal::Path(F::NotAbsolute)),
            "{base:?}"
        );
    }
    // A network folder as the base stays one.
    assert_eq!(
        check_text(Some("//host/share"), "plan.md"),
        Err(Refusal::Path(F::NetworkPath))
    );
    // With no home folder, `~/` is not put in.
    for home in [None, Some(""), Some("home")] {
        assert_eq!(
            check_text_from(home, BASE, "~/a.md"),
            Err(Refusal::Path(F::NotAbsolute)),
            "{home:?}"
        );
    }
    assert_eq!(
        Refusal::Path(F::ParentReference).message(),
        "The file path goes above the top folder."
    );
}

#[test]
fn opens_a_file_and_reads_it_whole() {
    let dir = temp("open");
    fs::create_dir_all(dir.join("docs")).unwrap();
    fs::write(dir.join("docs/Plan.md"), "# Plan\r\n\r\ntext \u{e9}\r\n").unwrap();
    fs::write(dir.join("flow.mmd"), "graph TD; a-->b;").unwrap();

    let got = open(Some(&text(&dir)), "docs/Plan.md", None).unwrap();
    assert_eq!(got.path, dir.join("docs/Plan.md"));
    assert_eq!(got.kind, Kind::Markdown);
    assert_eq!(got.text, "# Plan\r\n\r\ntext \u{e9}\r\n");
    assert_eq!(got.stamp.len, 19);
    assert_eq!(stamp(&text(&got.path)), Some(got.stamp));

    let got = open(None, &text(&dir.join("flow.mmd")), None).unwrap();
    assert_eq!(got.kind, Kind::Diagram);
    assert_eq!(open(Some(&text(&dir)), "gone.md", None), Err(NOT_FOUND));
    let _ = fs::remove_dir_all(&dir);
}

/// A usual Mac disk reads names without case. The resolved path has the name
/// as the disk holds it, so the compare by parts needs no lower case.
#[cfg(target_os = "macos")]
#[test]
fn the_resolved_path_has_the_names_of_the_disk() {
    let dir = temp("case");
    fs::create_dir(dir.join("Docs")).unwrap();
    fs::write(dir.join("Docs/Plan.md"), "x").unwrap();
    // A disk that reads names with case has no `docs` here.
    if dir.join("docs").exists() {
        let root = text(&dir.join("DOCS"));
        let got = open(Some(&text(&dir)), "docs/plan.MD", Some(&root)).unwrap();
        assert_eq!(got.path, dir.join("Docs/Plan.md"));
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_link_to_another_kind_of_file_is_refused() {
    let dir = temp("kind");
    fs::write(dir.join("secret.txt"), "no").unwrap();
    symlink(dir.join("secret.txt"), dir.join("plan.md")).unwrap();
    symlink("/dev/null", dir.join("null.md")).unwrap();
    symlink(dir.join("gone.md"), dir.join("broken.md")).unwrap();
    let base = text(&dir);
    assert_eq!(
        open(Some(&base), "plan.md", None),
        Err(Refusal::NotMarkdown)
    );
    assert_eq!(
        open(Some(&base), "null.md", None),
        Err(Refusal::Path(F::DevicePath))
    );
    assert_eq!(open(Some(&base), "broken.md", None), Err(NOT_FOUND));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn only_a_regular_file_is_read_and_a_fifo_never_blocks() {
    let dir = temp("fifo");
    fs::create_dir(dir.join("folder.md")).unwrap();
    fifo(&dir.join("pipe.md"));
    symlink(dir.join("pipe.md"), dir.join("to-pipe.md")).unwrap();
    let socket = std::os::unix::net::UnixListener::bind(dir.join("s.md"));
    let base = text(&dir);
    // No writer holds the FIFO: a plain open would wait for ever.
    for name in ["folder.md", "pipe.md", "to-pipe.md"] {
        assert_eq!(
            open(Some(&base), name, None),
            Err(Refusal::NotAFile),
            "{name}"
        );
    }
    // A temporary folder's path can be too long for a socket.
    if socket.is_ok() {
        assert_eq!(open(Some(&base), "s.md", None), Err(Refusal::NotAFile));
    }
    // The open itself, as for a path that changed after it was looked at.
    assert_eq!(
        open_file(&dir.join("pipe.md")).err(),
        Some(Refusal::NotAFile)
    );
    fs::write(dir.join("real.md"), "x").unwrap();
    symlink(dir.join("real.md"), dir.join("link.md")).unwrap();
    assert!(open_file(&dir.join("real.md")).is_ok());
    assert_eq!(open_file(&dir.join("link.md")).err(), Some(NOT_FOUND));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn size_and_bytes_have_limits() {
    let dir = temp("limits");
    let base = text(&dir);
    fs::write(dir.join("fits.md"), vec![b'a'; MAX_BYTES as usize]).unwrap();
    fs::write(dir.join("over.md"), vec![b'a'; MAX_BYTES as usize + 1]).unwrap();
    fs::write(dir.join("zero.md"), b"a\0b").unwrap();
    fs::write(dir.join("latin.md"), [b'a', 0xE9, b'b']).unwrap();
    fs::write(dir.join("bom.md"), "\u{feff}# x").unwrap();
    assert!(open(Some(&base), "fits.md", None).is_ok());
    for (name, want) in [
        ("over.md", Refusal::TooLarge),
        ("zero.md", Refusal::NotText),
        ("latin.md", Refusal::NotText),
    ] {
        assert_eq!(open(Some(&base), name, None), Err(want), "{name}");
    }
    assert_eq!(open(Some(&base), "bom.md", None).unwrap().text, "# x");
    fs::set_permissions(dir.join("bom.md"), fs::Permissions::from_mode(0o400)).unwrap();
    assert!(read(Some(&base), "bom.md", None).unwrap().read_only);
    let _ = fs::remove_dir_all(&dir);
}

/// No network share exists where the tests run, so the answer about the file
/// system is passed in.
#[test]
fn a_real_path_on_a_network_file_system_is_refused() {
    let dir = temp("local");
    fs::write(dir.join("a.md"), "x").unwrap();
    symlink(dir.join("a.md"), dir.join("link.md")).unwrap();
    let seen = std::cell::RefCell::new(None);
    let answer = real_on(&dir.join("link.md"), |p| {
        *seen.borrow_mut() = Some(p.to_path_buf());
        false
    });
    assert_eq!(answer, Err(Refusal::Path(F::NetworkPath)));
    // The question is about the real file, not the link.
    assert_eq!(seen.into_inner(), Some(dir.join("a.md")));
    assert_eq!(real(&dir.join("link.md")), Ok(dir.join("a.md")));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn below_means_part_by_part() {
    for (path, root, want) in [
        ("/a/proj/x.md", "/a/proj", true),
        ("/a/proj/sub/x.md", "/a/proj", true),
        ("/a/proj-2/x.md", "/a/proj", false),
        ("/a/pro/x.md", "/a/proj", false),
        ("/a/proj", "/a/proj", false),
        ("/a/x.md", "/a/proj", false),
        // Resolved paths carry the disk's case: no lower case by hand.
        ("/a/Proj/x.md", "/a/proj", false),
        ("/a/x.md", "/", true),
    ] {
        assert_eq!(
            within(Path::new(path), Path::new(root)),
            want,
            "{path} {root}"
        );
    }
}

#[test]
fn a_link_in_a_file_stays_under_the_tabs_folder() {
    let dir = temp("links");
    let proj = dir.join("proj");
    let sibling = dir.join("proj-2");
    fs::create_dir_all(proj.join("docs")).unwrap();
    fs::create_dir_all(&sibling).unwrap();
    fs::write(proj.join("README.md"), "root").unwrap();
    fs::write(proj.join("docs/plan.md"), "plan").unwrap();
    fs::write(proj.join("docs/~draft.md"), "draft").unwrap();
    fs::write(sibling.join("other.md"), "other").unwrap();
    fs::write(dir.join("above.md"), "above").unwrap();
    symlink(dir.join("above.md"), proj.join("docs/out.md")).unwrap();
    symlink(&sibling, proj.join("docs/side")).unwrap();
    // The tab's folder is behind a link, as `/tmp` is.
    symlink(&proj, dir.join("tab")).unwrap();
    let from = text(&proj.join("docs/plan.md"));
    let tab = text(&dir.join("tab"));

    assert_eq!(
        link_scope(&from, Some(&tab)),
        Ok((text(&proj.join("docs")), text(&proj)))
    );
    let go = |target: &str| open_link(&from, target, Some(&tab));
    assert_eq!(go("../README.md").unwrap().text, "root");
    assert_eq!(go("~draft.md").unwrap().text, "draft");
    for target in [
        "../../above.md",
        "../../proj-2/other.md",
        "out.md",
        "side/other.md",
    ] {
        assert_eq!(go(target), Err(Refusal::OutsideRoot), "{target}");
    }
    // `~/` in a file is a folder named `~`, never the home folder.
    assert_eq!(go("~/README.md"), Err(NOT_FOUND));
    for target in ["/etc/hosts.md", "file:///a.md", "a.txt"] {
        assert_eq!(go(target), Err(Refusal::NotMarkdown), "{target}");
    }

    // A file outside the tab's folder: its own folder is the limit. The tab
    // on `proj` does not hold `proj-2`.
    let elsewhere = text(&sibling.join("other.md"));
    assert_eq!(
        link_scope(&elsewhere, Some(&text(&proj))),
        Ok((text(&sibling), text(&sibling)))
    );
    assert_eq!(
        open_link(&elsewhere, "../proj/README.md", Some(&text(&proj))),
        Err(Refusal::OutsideRoot)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn md_takes_a_unix_path() {
    let value = |path: &str| {
        asked(
            &DocArg::Value {
                path: path.to_owned(),
                tab: Some(3),
            },
            BASE,
        )
        .map(|a| a.unwrap().path)
    };
    assert_eq!(value("plan.md").unwrap(), "/Users/someone/app/plan.md");
    assert_eq!(value("/x/plan.md").unwrap(), "/x/plan.md");
    assert_eq!(value("//h/plan.md"), Err(Refusal::Path(F::NetworkPath)));
}
