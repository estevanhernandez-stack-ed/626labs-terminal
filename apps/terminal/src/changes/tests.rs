//! No test here starts git, but the last one, which is ignored and run by
//! hand. The parsers get fixed text, and the files are in folders that the
//! test made.

use super::*;

fn folder_for(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("terminal-changes-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder for the test");
    // The folder as the disk names it, as `doc::real` gives it.
    doc::real(&dir).expect("the folder is real")
}

/// Records with a NUL after each, as `-z` writes them.
fn z(records: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for record in records {
        out.extend_from_slice(record.as_bytes());
        out.push(0);
    }
    out
}

const H: &str = "1111111111111111111111111111111111111111";
const I: &str = "2222222222222222222222222222222222222222";

fn one(xy: &str, path: &str) -> String {
    format!("1 {xy} N... 100644 100644 100644 {H} {I} {path}")
}

/// A file of the list: its path, its state, its counts, and binary or not.
type Row<'a> = (&'a str, State, Option<u32>, Option<u32>, bool);

fn paths(status: &Status) -> Vec<(&str, State)> {
    status
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.state))
        .collect()
}

#[test]
fn the_list_is_read_record_by_record() {
    let text = z(&[
        &format!("# branch.oid {H}"),
        "# branch.head feat/a b",
        "# branch.upstream origin/feat",
        "# branch.ab +1 -0",
        &one(".M", "src/main.rs"),
        &one("M.", "a name with spaces.txt"),
        &one("MM", "both.rs"),
        &one("A.", "added.rs"),
        &one("AM", "added then changed.rs"),
        &one(".D", "gone.rs"),
        &one("D.", "staged gone.rs"),
        &one("AD", "added then gone.rs"),
        &one(".T", "now a link"),
        &format!("2 R. N... 100644 100644 100644 {H} {I} R100 new/name.rs"),
        "old/name.rs",
        &format!("2 C. N... 100644 100644 100644 {H} {I} C75 copy.rs"),
        "source.rs",
        &format!("u UU N... 100644 100644 100644 100644 {H} {I} {H} both changed.rs"),
        "? new file.txt",
        "? nested/repo/",
        "? d\u{e9}j\u{e0} vu.md",
    ]);
    let status = parse_status(&text, false);
    assert_eq!(status.branch.as_deref(), Some("feat/a b"));
    assert!(!status.initial);
    assert!(!status.more);
    assert_eq!(
        paths(&status),
        [
            ("src/main.rs", State::Modified),
            ("a name with spaces.txt", State::Modified),
            ("both.rs", State::Modified),
            ("added.rs", State::Added),
            ("added then changed.rs", State::Added),
            ("gone.rs", State::Deleted),
            ("staged gone.rs", State::Deleted),
            ("added then gone.rs", State::Deleted),
            ("now a link", State::Modified),
            ("new/name.rs", State::Renamed),
            ("copy.rs", State::Added),
            ("both changed.rs", State::Conflict),
            ("new file.txt", State::New),
            ("nested/repo/", State::New),
            ("d\u{e9}j\u{e0} vu.md", State::New),
        ]
    );
    // Only a rename keeps the path it came from.
    let from: Vec<Option<&str>> = status.files.iter().map(|f| f.orig.as_deref()).collect();
    assert_eq!(from.iter().flatten().collect::<Vec<_>>(), [&"old/name.rs"]);
    assert_eq!(from[9], Some("old/name.rs"));
    assert_eq!(status.files[9].orig_shown.as_deref(), Some("old/name.rs"));
    assert_eq!(status.files[10].orig_shown, None);
    // A folder with a repository of its own is marked.
    let folders: Vec<&str> = status
        .files
        .iter()
        .filter(|f| f.folder)
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(folders, ["nested/repo/"]);
    // What shows starts as the path, and nothing is counted yet.
    assert!(status.files.iter().all(|f| f.shown == f.path));
    assert!(status
        .files
        .iter()
        .all(|f| f.added.is_none() && f.removed.is_none() && !f.binary));
}

#[test]
fn a_list_with_no_commit_and_no_branch() {
    let status = parse_status(
        &z(&["# branch.oid (initial)", "# branch.head main", "? a.txt"]),
        false,
    );
    assert!(status.initial);
    assert_eq!(status.branch.as_deref(), Some("main"));
    assert_eq!(paths(&status), [("a.txt", State::New)]);
    let status = parse_status(
        &z(&[&format!("# branch.oid {H}"), "# branch.head (detached)"]),
        false,
    );
    assert!(!status.initial);
    assert_eq!(status.branch, None);
    assert!(status.files.is_empty());
    assert_eq!(parse_status(b"", false), Status::default());
}

#[test]
fn what_is_not_understood_is_left_out() {
    let mut text = z(&[
        // A submodule is not looked into.
        &format!("1 .M S.M. 160000 160000 160000 {H} {I} vendor/lib"),
        &format!("2 R. SC.. 160000 160000 160000 {H} {I} R100 moved/lib"),
        "? was the old path of the submodule",
        // Too few parts.
        "1 .M N... 100644",
        "u UU N...",
        "! ignored.txt",
        "x what is this",
        "",
        &one(".M", "kept.rs"),
    ]);
    // A name that is not UTF-8, and a rename with one: its second record
    // is not read as a record of its own.
    text.extend_from_slice(b"? bad \xff name\0");
    text.extend_from_slice(b"2 R. N... 100644 100644 100644 a b R100 bad \xff\0? not a new file\0");
    text.extend_from_slice(&z(&["? last.txt"]));
    let status = parse_status(&text, false);
    assert_eq!(
        paths(&status),
        [("kept.rs", State::Modified), ("last.txt", State::New)]
    );
    assert!(!status.more);
}

#[test]
fn a_list_that_was_cut_drops_its_last_record() {
    let mut text = z(&[&one(".M", "a.rs"), &one(".M", "b.rs")]);
    text.extend_from_slice(b"? half a na");
    let status = parse_status(&text, true);
    assert_eq!(
        paths(&status),
        [("a.rs", State::Modified), ("b.rs", State::Modified)]
    );
    assert!(status.more);
    // With nothing cut, what has no NUL at its end is still no record.
    let status = parse_status(&text, false);
    assert_eq!(status.files.len(), 2);
    assert!(!status.more);
}

#[test]
fn a_list_holds_300_files() {
    let names: Vec<String> = (0..MAX_FILES).map(|n| format!("? f{n}.txt")).collect();
    let mut records: Vec<&str> = names.iter().map(String::as_str).collect();
    let status = parse_status(&z(&records), false);
    assert_eq!(status.files.len(), 300);
    assert!(!status.more);
    records.push("? one more.txt");
    let status = parse_status(&z(&records), false);
    assert_eq!(status.files.len(), 300);
    assert_eq!(status.files[299].path, "f299.txt");
    assert!(status.more);
    assert_eq!(MAX_FILES, 300);
}

#[test]
fn the_counts_are_read_and_put_on_their_files() {
    let mut text = z(&["3\t1\tsrc/main.rs", "0\t12\tgone.rs", "-\t-\tlogo.png"]);
    // A rename: the counts, then the old path, then the new one.
    text.extend_from_slice(&z(&["4\t2\t", "old/name.rs", "new/name.rs"]));
    text.extend_from_slice(&z(&[
        "7\t0\ta\tname with a tab.txt",
        "x\t1\tnot a number.rs",
        "no tabs",
        "9\t9\tnot in the list.rs",
    ]));
    let counts = parse_counts(&text);
    let got: Vec<(&str, Option<(u32, u32)>)> =
        counts.iter().map(|c| (c.path.as_str(), c.lines)).collect();
    assert_eq!(
        got,
        [
            ("src/main.rs", Some((3, 1))),
            ("gone.rs", Some((0, 12))),
            ("logo.png", None),
            ("new/name.rs", Some((4, 2))),
            ("a\tname with a tab.txt", Some((7, 0))),
            ("not in the list.rs", Some((9, 9))),
        ]
    );
    // The two paths of a rename are never read as counts, whatever they
    // hold: a name can have tabs in it.
    let odd = parse_counts(&z(&[
        "1\t1\t",
        "8\t8\told.rs",
        "9\t9\tnew.rs",
        "2\t0\tnext.rs",
    ]));
    let got: Vec<(&str, Option<(u32, u32)>)> =
        odd.iter().map(|c| (c.path.as_str(), c.lines)).collect();
    assert_eq!(
        got,
        [("9\t9\tnew.rs", Some((1, 1))), ("next.rs", Some((2, 0)))]
    );
    // A rename that was cut after its counts is no count.
    assert!(parse_counts(&z(&["4\t2\t", "old only"])).is_empty());
    assert!(parse_counts(b"").is_empty());

    let status = parse_status(
        &z(&[
            "# branch.head main",
            &one(".M", "src/main.rs"),
            &one(".D", "gone.rs"),
            &one(".M", "logo.png"),
            &format!("2 R. N... 100644 100644 100644 {H} {I} R90 new/name.rs"),
            "old/name.rs",
            "? fresh.txt",
        ]),
        false,
    );
    let list = listing("repo".to_owned(), status, &counts);
    assert_eq!(list.repo, "repo");
    assert_eq!(list.branch.as_deref(), Some("main"));
    let got: Vec<(&str, Option<u32>, Option<u32>, bool)> = list
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.added, f.removed, f.binary))
        .collect();
    assert_eq!(
        got,
        [
            ("src/main.rs", Some(3), Some(1), false),
            ("gone.rs", Some(0), Some(12), false),
            ("logo.png", None, None, true),
            ("new/name.rs", Some(4), Some(2), false),
            ("fresh.txt", None, None, false),
        ]
    );
    // The sums are of the files in the list.
    assert_eq!((list.added, list.removed), (7, 15));
    assert!(!list.more && !list.initial);
}

fn texts(hunk: &Hunk) -> Vec<(Kind, Option<u32>, Option<u32>, &str)> {
    hunk.lines
        .iter()
        .map(|l| (l.kind, l.old, l.new, l.text.as_str()))
        .collect()
}

const PATCH: &str = "diff --git a/src/a.rs b/src/a.rs
index 1111111..2222222 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,4 +1,5 @@ fn top() {
 one
-two
+TWO
+two and a half

 four
@@ -40,3 +41,2 @@
 forty
-forty-one
 forty-two
\\ No newline at end of file
";

#[test]
fn a_diff_is_read_into_hunks_with_line_numbers() {
    use Kind::{Added, Context, Note, Removed};
    let diff = parse_diff(PATCH.as_bytes());
    assert_eq!(diff.note, None);
    assert!(!diff.cut);
    assert_eq!(diff.hunks.len(), 2);
    assert_eq!(diff.hunks[0].head, "@@ -1,4 +1,5 @@ fn top() {");
    assert_eq!(
        texts(&diff.hunks[0]),
        [
            (Context, Some(1), Some(1), "one"),
            (Removed, Some(2), None, "two"),
            (Added, None, Some(2), "TWO"),
            (Added, None, Some(3), "two and a half"),
            // Git can write an empty line with no space before it.
            (Context, Some(3), Some(4), ""),
            (Context, Some(4), Some(5), "four"),
        ]
    );
    assert_eq!(diff.hunks[1].head, "@@ -40,3 +41,2 @@");
    assert_eq!(
        texts(&diff.hunks[1]),
        [
            (Context, Some(40), Some(41), "forty"),
            (Removed, Some(41), None, "forty-one"),
            (Context, Some(42), Some(42), "forty-two"),
            (Note, None, None, "No newline at end of file"),
        ]
    );
    // The same text with no line end after its last line.
    assert_eq!(parse_diff(PATCH.trim_end().as_bytes()), diff);
}

#[test]
fn a_diff_of_two_files_keeps_both_and_no_head_line() {
    let text = "diff --git a/old.rs b/old.rs
deleted file mode 100644
--- a/old.rs
+++ /dev/null
@@ -1,2 +0,0 @@
-first
-second
diff --git a/new.rs b/new.rs
new file mode 100644
--- /dev/null
+++ b/new.rs
@@ -0,0 +1 @@
+only
";
    let diff = parse_diff(text.as_bytes());
    assert_eq!(diff.hunks.len(), 2);
    assert_eq!(
        texts(&diff.hunks[0]),
        [
            (Kind::Removed, Some(1), None, "first"),
            (Kind::Removed, Some(2), None, "second"),
        ]
    );
    // The next file's first line ended the hunk: it is not a line of it.
    assert_eq!(
        texts(&diff.hunks[1]),
        [(Kind::Added, None, Some(1), "only")]
    );
    assert_eq!(diff.note, None);
}

#[test]
fn a_diff_with_no_lines_says_why() {
    let binary = "diff --git a/logo.png b/logo.png
index 1111111..2222222 100644
Binary files a/logo.png and b/logo.png differ
";
    let diff = parse_diff(binary.as_bytes());
    assert!(diff.hunks.is_empty());
    assert_eq!(diff.note, Some(NOTE_BINARY));
    assert_eq!(
        parse_diff(b"diff --git a/x b/x\nGIT binary patch\nliteral 3\n").note,
        Some(NOTE_BINARY)
    );
    // Nothing, and a change of the file's mode only.
    assert_eq!(parse_diff(b"").note, Some(NOTE_SAME));
    assert!(parse_diff(b"").hunks.is_empty());
    let mode = "diff --git a/run.sh b/run.sh\nold mode 100644\nnew mode 100755\n";
    assert_eq!(parse_diff(mode.as_bytes()).note, Some(NOTE_SAME));
    // A merge conflict: git's combined form is not drawn.
    let both = "diff --cc both.rs\nindex 1,2..3\n--- a/both.rs\n+++ b/both.rs\n@@@ -1,3 -1,3 +1,7 @@@\n  one\n++<<<<<<< HEAD\n";
    let diff = parse_diff(both.as_bytes());
    assert_eq!(diff.note, Some(NOTE_CONFLICT));
    assert!(diff.hunks.is_empty());
    // A line above a hunk that is not a hunk's line is not one.
    let odd = "@@ what @@\n+not a line\n@@ -1 +1 @@\n-a\n+b\n";
    let diff = parse_diff(odd.as_bytes());
    assert_eq!(diff.hunks.len(), 1);
    assert_eq!(diff.hunks[0].lines.len(), 2);
}

#[test]
fn a_change_of_line_ends_is_said() {
    let to_lf = "@@ -1,2 +1,2 @@\n-one\r\n-two\r\n+one\n+two\n";
    let diff = parse_diff(to_lf.as_bytes());
    assert_eq!(diff.note, Some(NOTE_TO_LF));
    // The line end is not part of what shows.
    assert_eq!(
        texts(&diff.hunks[0]),
        [
            (Kind::Removed, Some(1), None, "one"),
            (Kind::Removed, Some(2), None, "two"),
            (Kind::Added, None, Some(1), "one"),
            (Kind::Added, None, Some(2), "two"),
        ]
    );
    let to_crlf = "@@ -1,2 +1,2 @@\n-one\n-two\n+one\r\n+two\r\n";
    assert_eq!(parse_diff(to_crlf.as_bytes()).note, Some(NOTE_TO_CRLF));
    // Both sides in CRLF, a file in LF, and one side only: nothing to say.
    for same in [
        "@@ -1 +1 @@\n-one\r\n+ONE\r\n",
        "@@ -1 +1 @@\n-one\n+ONE\n",
        "@@ -1 +0,0 @@\n-one\r\n",
        "@@ -0,0 +1 @@\n+one\r\n",
        // Not every removed line ended in CRLF.
        "@@ -1,2 +1,2 @@\n-one\r\n-two\n+one\n+two\n",
    ] {
        assert_eq!(parse_diff(same.as_bytes()).note, None, "{same:?}");
    }
    // A context line's line end is cut too.
    let diff = parse_diff(b"@@ -1,2 +1,2 @@\n same\r\n-a\r\n+b\r\n");
    assert_eq!(diff.hunks[0].lines[0].text, "same");
}

#[test]
fn a_diff_has_a_size() {
    let mut text = String::from("@@ -0,0 +1,6000 @@\n");
    for n in 0..MAX_LINES + 7 {
        text.push_str(&format!("+line {n}\n"));
    }
    let diff = parse_diff(text.as_bytes());
    assert!(diff.cut);
    assert_eq!(diff.hunks[0].lines.len(), MAX_LINES);
    assert_eq!(diff.hunks[0].lines[4999].new, Some(5000));
    // Exactly the most is not cut.
    let mut text = String::from("@@ -0,0 +1,5000 @@\n");
    for n in 0..MAX_LINES {
        text.push_str(&format!("+line {n}\n"));
    }
    let diff = parse_diff(text.as_bytes());
    assert!(!diff.cut);
    assert_eq!(diff.hunks[0].lines.len(), MAX_LINES);
    // A long line is cut, on a character, and says so with three dots.
    let long = format!("@@ -0,0 +1 @@\n+{}\n", "\u{e9}".repeat(MAX_LINE_CHARS + 50));
    let diff = parse_diff(long.as_bytes());
    let shown = &diff.hunks[0].lines[0].text;
    assert_eq!(shown.chars().count(), MAX_LINE_CHARS + 1);
    assert!(shown.ends_with('\u{2026}'));
    let fits = format!("@@ -0,0 +1 @@\n+{}\n", "x".repeat(MAX_LINE_CHARS));
    let diff = parse_diff(fits.as_bytes());
    assert_eq!(diff.hunks[0].lines[0].text.len(), MAX_LINE_CHARS);
    assert_eq!((MAX_LINES, MAX_LINE_CHARS), (5000, 2000));
    // Bytes that are not UTF-8 still show.
    let diff = parse_diff(b"@@ -1 +1 @@\n-caf\xe9\n+cafe\n");
    assert_eq!(diff.hunks[0].lines[0].text, "caf\u{fffd}");
}

#[test]
fn a_new_file_is_all_added_lines() {
    let diff = new_file(b"one\ntwo\n\nfour\n");
    assert_eq!(diff.note, None);
    assert!(!diff.cut);
    assert_eq!(diff.hunks.len(), 1);
    assert_eq!(diff.hunks[0].head, NEW_FILE);
    assert_eq!(
        texts(&diff.hunks[0]),
        [
            (Kind::Added, None, Some(1), "one"),
            (Kind::Added, None, Some(2), "two"),
            (Kind::Added, None, Some(3), ""),
            (Kind::Added, None, Some(4), "four"),
        ]
    );
    // No line end after the last line, CRLF, and a byte order mark.
    assert_eq!(new_file(b"one\ntwo\n\nfour"), diff);
    assert_eq!(new_file(b"one\r\ntwo\r\n\r\nfour\r\n"), diff);
    assert_eq!(new_file(b"\xef\xbb\xbfone\ntwo\n\nfour\n"), diff);
    // One line end is one empty line.
    assert_eq!(new_file(b"\n").hunks[0].lines.len(), 1);
    assert_eq!(new_file(b"").note, Some(NOTE_EMPTY));
    assert!(new_file(b"").hunks.is_empty());
    // Not text.
    for bytes in [&b"\xff\xfe\x00a"[..], b"a\0b", b"\x89PNG\r\n\x1a\n\0"] {
        let diff = new_file(bytes);
        assert_eq!(diff.note, Some(NOTE_BINARY));
        assert!(diff.hunks.is_empty());
    }
    let many = "x\n".repeat(MAX_LINES + 1);
    let diff = new_file(many.as_bytes());
    assert!(diff.cut);
    assert_eq!(diff.hunks[0].lines.len(), MAX_LINES);
    assert!(!new_file("x\n".repeat(MAX_LINES).as_bytes()).cut);
}

#[test]
fn a_file_s_path_is_checked_as_text() {
    for good in [
        "a.rs",
        "src/main.rs",
        "a name with spaces.txt",
        "d\u{e9}j\u{e0}/vu.md",
        ".gitignore",
        "..hidden/...three",
        "-starts-with-a-dash",
        "--option",
        "a*b?[c]",
    ] {
        assert!(rel_ok(good), "{good}");
    }
    for bad in [
        "",
        "/etc/passwd",
        "a//b",
        "a/",
        "nested/repo/",
        "..",
        "../up.rs",
        "a/../../up.rs",
        "a/./b",
        ".",
        "a\nb",
        "a\tb",
        "a\0b",
        "a\u{7f}b",
    ] {
        assert!(!rel_ok(bad), "{bad:?}");
    }
    assert!(rel_ok(&"a".repeat(4096)));
    assert!(!rel_ok(&"a".repeat(4097)));
    // On Windows these name another folder, another drive or a stream.
    for other in ["a\\b", "C:/x", "C:x", "a.txt:stream", "\\\\server\\share"] {
        assert_eq!(rel_ok(other), cfg!(not(windows)), "{other}");
    }
}

#[test]
fn the_arguments_are_fixed_and_a_path_comes_after_two_dashes() {
    assert_eq!(
        arguments(&LIST, &[]),
        [
            "--no-pager",
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "safe.bareRepository=explicit",
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
            "--ignore-submodules=all",
        ]
    );
    assert_eq!(
        arguments(&count_command(), &[]),
        [
            "--no-pager",
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "safe.bareRepository=explicit",
            "diff",
            "HEAD",
            "--numstat",
            "-z",
            "-M",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-relative",
            "--ignore-submodules=all",
        ]
    );
    // A path that looks like an option is after `--`, where git reads
    // names only.
    assert_eq!(
        arguments(&file_command(), &["--output=x", "old name.rs"]),
        [
            "--no-pager",
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "safe.bareRepository=explicit",
            "diff",
            "HEAD",
            "--patch",
            "-M",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-relative",
            "--ignore-submodules=all",
            "--",
            "--output=x",
            "old name.rs",
        ]
    );
    // No command here writes.
    for command in [&LIST[..], &count_command(), &file_command()] {
        assert!(matches!(command[0], "status" | "diff"), "{command:?}");
    }
}

#[test]
fn the_repository_is_the_nearest_folder_with_a_git_entry() {
    let top = folder_for("root");
    let deep = top.join("a").join("b").join("c");
    std::fs::create_dir_all(&deep).expect("folders");
    assert_eq!(root_of(&deep), None);
    assert_eq!(root_of(&top), None);
    std::fs::create_dir(top.join(".git")).expect("a .git folder");
    assert_eq!(root_of(&deep).as_deref(), Some(top.as_path()));
    assert_eq!(root_of(&top).as_deref(), Some(top.as_path()));
    // A work tree has a `.git` file, and the nearest one wins.
    let inner = top.join("a").join("b");
    std::fs::write(inner.join(".git"), "gitdir: elsewhere\n").expect("a .git file");
    assert_eq!(root_of(&deep).as_deref(), Some(inner.as_path()));
    assert_eq!(root_of(&top.join("a")).as_deref(), Some(top.as_path()));
    // Not further up than 32 folders.
    let mut far = top.clone();
    std::fs::remove_file(inner.join(".git")).expect("remove the file");
    for n in 0..MAX_UP {
        far.push(format!("d{n}"));
    }
    std::fs::create_dir_all(&far).expect("deep folders");
    assert_eq!(root_of(&far), None);
    assert_eq!(
        root_of(far.parent().expect("a parent")).as_deref(),
        Some(top.as_path())
    );
    assert_eq!(MAX_UP, 32);
    let _ = std::fs::remove_dir_all(&top);
}

#[test]
fn a_folder_that_is_no_repository_is_refused_before_git_is_looked_for() {
    assert_eq!(repository(None), Err(Refusal::NoFolder));
    for bad in [
        "",
        "relative/folder",
        "\\\\server\\share\\repo",
        "//server/share",
    ] {
        assert_eq!(repository(Some(bad)), Err(Refusal::Folder), "{bad}");
    }
    let top = folder_for("none");
    let text = top.to_string_lossy().into_owned();
    assert_eq!(repository(Some(&text)), Err(Refusal::NoRepo));
    assert_eq!(list(Some(&text)), Err(Refusal::NoRepo));
    assert_eq!(
        file(Some(&text), "a.txt", None, false),
        Err(Refusal::NoRepo)
    );
    let missing = top.join("not there");
    assert_eq!(
        repository(Some(&missing.to_string_lossy())),
        Err(Refusal::Folder)
    );
    // The name is checked before the folder is.
    assert_eq!(file(None, "../a.txt", None, true), Err(Refusal::Name));
    assert_eq!(
        file(Some(&text), "a.txt", Some("../old.txt"), false),
        Err(Refusal::Name)
    );
    assert_eq!(file(None, "a.txt", None, true), Err(Refusal::NoFolder));
    let _ = std::fs::remove_dir_all(&top);
}

#[test]
fn a_new_file_is_read_only_when_it_is_a_plain_file_in_the_repository() {
    let top = folder_for("new");
    std::fs::create_dir(top.join(".git")).expect("a .git folder");
    std::fs::create_dir_all(top.join("src")).expect("a folder");
    std::fs::write(top.join("src").join("a.txt"), "one\ntwo\n").expect("a file");
    std::fs::write(top.join("logo.bin"), [0u8, 1, 2]).expect("a file");
    std::fs::write(top.join("big.txt"), vec![b'x'; MAX_FILE_BYTES + 1]).expect("a file");
    std::fs::write(top.join("fits.txt"), vec![b'x'; MAX_FILE_BYTES]).expect("a file");
    let text = top.to_string_lossy().into_owned();
    // From a folder inside the repository too: the path is from the top.
    let inside = top.join("src").to_string_lossy().into_owned();
    for folder in [&text, &inside] {
        let diff = file(Some(folder), "src/a.txt", None, true).expect("the file");
        assert_eq!(diff.hunks[0].head, NEW_FILE);
        assert_eq!(diff.hunks[0].lines.len(), 2);
        assert_eq!(diff.hunks[0].lines[1].text, "two");
    }
    assert_eq!(
        file(Some(&text), "logo.bin", None, true)
            .expect("binary")
            .note,
        Some(NOTE_BINARY)
    );
    assert_eq!(
        file(Some(&text), "big.txt", None, true),
        Err(Refusal::TooLarge)
    );
    assert!(file(Some(&text), "fits.txt", None, true).is_ok());
    assert_eq!(
        file(Some(&text), "not there.txt", None, true),
        Err(Refusal::Gone)
    );
    assert_eq!(file(Some(&text), "src", None, true), Err(Refusal::NotAFile));
    assert_eq!((MAX_FILE_BYTES, MAX_LIST_BYTES), (409_600, 1_048_576));
    let _ = std::fs::remove_dir_all(&top);
}

/// A link is not followed: its target could be any file.
#[cfg(unix)]
#[test]
fn a_new_file_that_is_a_link_is_not_read() {
    let top = folder_for("link");
    let out = folder_for("link-out");
    std::fs::create_dir(top.join(".git")).expect("a .git folder");
    std::fs::write(out.join("secret.txt"), "not for the view\n").expect("a file");
    std::fs::write(top.join("plain.txt"), "in the repository\n").expect("a file");
    std::os::unix::fs::symlink(out.join("secret.txt"), top.join("to-file")).expect("a link");
    std::os::unix::fs::symlink(top.join("plain.txt"), top.join("to-inside")).expect("a link");
    std::os::unix::fs::symlink(&out, top.join("to-folder")).expect("a link");
    let text = top.to_string_lossy().into_owned();
    assert_eq!(file(Some(&text), "to-file", None, true), Err(Refusal::Link));
    assert_eq!(
        file(Some(&text), "to-inside", None, true),
        Err(Refusal::Link)
    );
    // A plain file behind a folder that is a link to the outside.
    assert_eq!(
        file(Some(&text), "to-folder/secret.txt", None, true),
        Err(Refusal::Link)
    );
    let _ = std::fs::remove_dir_all(&top);
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn git_is_looked_for_in_full_folders_only() {
    #[cfg(windows)]
    {
        let env = |name: &str| {
            match name {
            "ProgramW6432" | "ProgramFiles" => Some("C:\\Program Files".to_owned()),
            "ProgramFiles(x86)" => Some("C:\\Program Files (x86)".to_owned()),
            "LOCALAPPDATA" => Some("C:\\Users\\someone\\AppData\\Local".to_owned()),
            "PATH" => Some(
                "C:\\Windows\\system32; D:\\tools\\git\\cmd ;.;bin;\\\\server\\share\\bin;;\\\\?\\C:\\x;C:\\Program Files\\Git\\cmd"
                    .to_owned(),
            ),
            _ => None,
        }
        };
        let got: Vec<String> = places(env)
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            got,
            [
                "C:\\Program Files\\Git\\cmd",
                "C:\\Program Files (x86)\\Git\\cmd",
                "C:\\Users\\someone\\AppData\\Local\\Programs\\Git\\cmd",
                "C:\\Windows\\system32",
                "D:\\tools\\git\\cmd",
            ]
        );
        assert_eq!(PROGRAM, "git.exe");
    }
    #[cfg(not(windows))]
    {
        let env = |name: &str| {
            (name == "PATH").then(|| "/usr/bin:/home/someone/bin:.:bin::/usr/local/bin".to_owned())
        };
        let got: Vec<String> = places(env)
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let mut want = vec![
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/Library/Developer/CommandLineTools/usr/bin",
            "/Applications/Xcode.app/Contents/Developer/usr/bin",
        ];
        // On macOS the program in /usr/bin is a stand-in.
        if !cfg!(target_os = "macos") {
            want.push("/usr/bin");
        }
        want.push("/home/someone/bin");
        assert_eq!(got, want);
        assert_eq!(PROGRAM, "git");
    }
    // With no environment nothing outside the fixed places is looked at.
    assert!(places(|_| None)
        .iter()
        .all(|p| p.is_absolute() || cfg!(windows)));
    #[cfg(windows)]
    assert!(places(|_| None).is_empty());
}

#[test]
fn only_four_programs_run_at_once() {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let held: Vec<Slot> = (0..MAX_RUNNING)
        .map(|_| Slot::take(&COUNT).expect("a place"))
        .collect();
    assert!(Slot::take(&COUNT).is_none());
    assert_eq!(COUNT.load(Ordering::SeqCst), MAX_RUNNING);
    drop(held);
    assert_eq!(COUNT.load(Ordering::SeqCst), 0);
    let one = Slot::take(&COUNT).expect("a place again");
    assert_eq!(COUNT.load(Ordering::SeqCst), 1);
    drop(one);
    assert_eq!(MAX_RUNNING, 4);
    assert_eq!(TIME, Duration::from_secs(10));
}

#[test]
fn a_refusal_is_one_plain_sentence_with_no_path() {
    let all = [
        Refusal::Folder,
        Refusal::NoFolder,
        Refusal::NoRepo,
        Refusal::NoGit,
        Refusal::Failed,
        Refusal::Slow,
        Refusal::Busy,
        Refusal::Name,
        Refusal::TooLarge,
        Refusal::NotAFile,
        Refusal::Link,
        Refusal::Gone,
    ];
    let mut seen = std::collections::HashSet::new();
    for refusal in all {
        let text = refusal.message();
        assert!(seen.insert(text), "{text}");
        assert!(text.ends_with('.'), "{text}");
        assert!(!text.contains(['\\', '/', '<', '>']), "{text}");
    }
    for note in [
        NOTE_BINARY,
        NOTE_SAME,
        NOTE_EMPTY,
        NOTE_CONFLICT,
        NOTE_TO_LF,
        NOTE_TO_CRLF,
    ] {
        assert!(note.ends_with('.') && !note.contains(['\\', '/']), "{note}");
    }
}

/// What the page gets is camelCase, and a state is one lower-case word.
#[test]
fn the_page_gets_plain_data() {
    let status = parse_status(
        &z(&[
            "# branch.head main",
            &format!("2 R. N... 100644 100644 100644 {H} {I} R90 b.rs"),
            "a.rs",
        ]),
        false,
    );
    let list = listing(
        "repo".to_owned(),
        status,
        &parse_counts(&z(&["1\t2\t", "a.rs", "b.rs"])),
    );
    assert_eq!(
        serde_json::to_string(&list).expect("json"),
        "{\"repo\":\"repo\",\"branch\":\"main\",\"initial\":false,\"files\":[{\"path\":\"b.rs\",\"shown\":\"b.rs\",\"orig\":\"a.rs\",\"origShown\":\"a.rs\",\"state\":\"renamed\",\"added\":1,\"removed\":2,\"binary\":false,\"folder\":false}],\"more\":false,\"added\":1,\"removed\":2}"
    );
    let diff = parse_diff(b"@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file\n");
    assert_eq!(
        serde_json::to_string(&diff).expect("json"),
        "{\"hunks\":[{\"head\":\"@@ -1 +1 @@\",\"lines\":[{\"kind\":\"removed\",\"old\":1,\"new\":null,\"text\":\"a\"},{\"kind\":\"added\",\"old\":null,\"new\":1,\"text\":\"b\"},{\"kind\":\"note\",\"old\":null,\"new\":null,\"text\":\"No newline at end of file\"}]}],\"note\":null,\"cut\":false}"
    );
    let states = [
        State::Modified,
        State::Added,
        State::Deleted,
        State::Renamed,
        State::New,
        State::Conflict,
    ];
    assert_eq!(
        serde_json::to_string(&states).expect("json"),
        "[\"modified\",\"added\",\"deleted\",\"renamed\",\"new\",\"conflict\"]"
    );
}

/// With broadcast mode on, the names and every line show masked. The path
/// that goes back to Rust stays.
#[test]
fn on_air_the_names_and_the_lines_are_masked() {
    let mode = crate::broadcast::Broadcast::default();
    let status = parse_status(
        &z(&[
            "# branch.head fix/mail-someone@example.com",
            &format!("2 R. N... 100644 100644 100644 {H} {I} R90 notes for someone@example.com.md"),
            "old someone@example.com.md",
        ]),
        false,
    );
    let list = listing("repo of someone@example.com".to_owned(), status, &[]);
    let patch = b"@@ -1 +1 @@ at C:\\Users\\someone\\x\n-see C:\\Users\\someone\\notes.md\n+mail someone@example.com\n";
    let diff = parse_diff(patch);
    // Off air nothing changes.
    assert_eq!(mode.changes(list.clone()), list);
    assert_eq!(mode.diff(diff.clone()), diff);
    mode.set_on(true);
    let shown = mode.changes(list.clone());
    let f = &shown.files[0];
    assert_eq!(f.path, "notes for someone@example.com.md");
    assert_eq!(f.orig.as_deref(), Some("old someone@example.com.md"));
    for text in [
        shown.repo.as_str(),
        shown.branch.as_deref().expect("a branch"),
        f.shown.as_str(),
        f.orig_shown.as_deref().expect("the old path"),
    ] {
        assert!(!text.contains("someone"), "{text}");
        assert!(text.contains('\u{2022}'), "{text}");
    }
    let shown = mode.diff(diff.clone());
    let hunk = &shown.hunks[0];
    assert!(hunk.head.starts_with("@@ -1 +1 @@ at "));
    for text in [&hunk.head, &hunk.lines[0].text, &hunk.lines[1].text] {
        assert!(!text.contains("someone"), "{text}");
        assert!(text.contains('\u{2022}'), "{text}");
    }
    // The numbers and the kinds are the same.
    assert_eq!(hunk.lines[0].old, Some(1));
    assert_eq!(hunk.lines[1].kind, Kind::Added);
    assert_eq!(shown.note, diff.note);
}

const SELF: &str = include_str!("../changes.rs");
const MAIN: &str = include_str!("../main.rs");

/// Text with no white space and no comment lines.
fn code(text: &str) -> String {
    text.lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace())
        .collect()
}

#[test]
fn one_place_starts_a_program_and_it_gets_no_shell_and_no_window() {
    let text = code(SELF);
    assert_eq!(text.matches("Command::new").count(), 1);
    assert!(text.contains(
        "letmutcommand=Command::new(git);command.current_dir(root).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).env(\"GIT_TERMINAL_PROMPT\",\"0\");fornameinDROPPED{command.env_remove(name);}"
    ));
    assert!(text.contains(
        "#[cfg(windows)]{usestd::os::windows::process::CommandExt;command.creation_flags(NO_WINDOW);}"
    ));
    assert!(text.contains("constNO_WINDOW:u32=0x0800_0000;"));
    // No shell, and no other way to start one.
    for word in [
        "cmd.exe",
        "\"cmd\"",
        "/bin/sh",
        "powershell",
        "ShellExecute",
        ".spawn_blocking",
        "shell(",
    ] {
        assert!(!text.contains(word), "{word}");
    }
    assert_eq!(text.matches(".spawn()").count(), 1);
    // The program is a file with its full path, from a full folder.
    assert!(text.contains(
        "fnfind_git()->Option<PathBuf>{places(|name|std::env::var(name).ok()).into_iter().map(|dir|dir.join(PROGRAM)).find(|program|program.is_file())}"
    ));
    assert!(text.contains(
        "ifletOk(path)=folder::check_folder_text(&dir){if!out.contains(&path){out.push(path);}}"
    ));
    // The folder is checked and resolved before the repository is looked
    // for, and git runs in the repository's folder.
    assert!(text.contains(
        "letraw=folder.ok_or(Refusal::NoFolder)?;letasked=folder::check_folder(raw).map_err(|_|Refusal::Folder)?;letreal=doc::real(&asked).map_err(|_|Refusal::Folder)?;root_of(&real).ok_or(Refusal::NoRepo)"
    ));
    // The names that could point git elsewhere are not passed on.
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_EXTERNAL_DIFF",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
    ] {
        assert!(DROPPED.contains(&name), "{name}");
    }
    assert_eq!(DROPPED.len(), 10);
    // It has a time and a size, and it ends when either is passed.
    assert!(text.contains(
        "letmutbytes=matchtold.recv_timeout(TIME){Ok(Ok(bytes))=>bytes,Ok(Err(_))=>{end(&mutchild);returnErr(Refusal::Failed);}Err(_)=>{end(&mutchild);returnErr(Refusal::Slow);}};ifbytes.len()>limit{end(&mutchild);bytes.truncate(limit);returnOk((bytes,true));}"
    ));
    assert!(text.contains("letread=(&mutoutput).take(limitasu64+1).read_to_end(&mutbytes);"));
    assert!(
        text.contains("fnend(child:&mutstd::process::Child){let_=child.kill();let_=child.wait();}")
    );
    assert!(text.contains("letslot=Slot::take(&RUNNING).ok_or(Refusal::Busy)?;"));
}

#[test]
fn the_name_is_checked_before_anything_and_a_new_file_starts_no_git() {
    let text = code(SELF);
    // The folder: the text rules and the disk first, then the links are
    // resolved, and the walk starts at what is real.
    assert!(text.contains(
        "fnrepository(folder:Option<&str>)->Result<PathBuf,Refusal>{letraw=folder.ok_or(Refusal::NoFolder)?;letasked=folder::check_folder(raw).map_err(|_|Refusal::Folder)?;letreal=doc::real(&asked).map_err(|_|Refusal::Folder)?;root_of(&real).ok_or(Refusal::NoRepo)}"
    ));
    assert!(text.contains(
        "if!rel_ok(rel)||orig.is_some_and(|o|!rel_ok(o)){returnErr(Refusal::Name);}letroot=repository(folder)?;iffresh{returnread_new(&root,rel);}letgit=find_git().ok_or(Refusal::NoGit)?;"
    ));
    // A diff that was cut is not shown as if it were whole.
    assert!(text.contains(
        "matchrun(&git,&root,&args,MAX_FILE_BYTES)?{(_,true)=>Err(Refusal::TooLarge),(bytes,false)=>Ok(parse_diff(&bytes)),}"
    ));
    // The new file: not a link, a file, under the repository, not too long.
    assert!(text.contains(
        "letmeta=path.symlink_metadata().map_err(|_|Refusal::Gone)?;ifmeta.file_type().is_symlink(){returnErr(Refusal::Link);}if!meta.is_file(){returnErr(Refusal::NotAFile);}letreal=doc::real(&path).map_err(|_|Refusal::Gone)?;lettop=doc::real(root).map_err(|_|Refusal::Folder)?;if!doc::within(&real,&top){returnErr(Refusal::Link);}ifmeta.len()>MAX_FILE_BYTESasu64{returnErr(Refusal::TooLarge);}"
    ));
    // The commands give what the mask has seen, and the refusal's words.
    let main = code(MAIN);
    assert!(main.contains(
        "fnchanges_list(mode:State<'_,broadcast::Broadcast>,folder:Option<String>,)->Result<changes::Listing,String>{changes::list(folder.as_deref()).map(|list|mode.changes(list)).map_err(|r|r.message().to_owned())}"
    ));
    assert!(main.contains(
        "fnchanges_file(mode:State<'_,broadcast::Broadcast>,folder:Option<String>,path:String,orig:Option<String>,fresh:bool,)->Result<changes::Diff,String>{changes::file(folder.as_deref(),&path,orig.as_deref(),fresh).map(|diff|mode.diff(diff)).map_err(|r|r.message().to_owned())}"
    ));
    assert_eq!(main.matches("changes::list(").count(), 1);
    assert_eq!(main.matches("changes::file(").count(), 1);
    assert!(main.contains("doc_unsaved,changes_list,changes_file,"));
    // Both run off the window's thread: git can take seconds.
    assert_eq!(
        main.matches("#[tauri::command(async)]fnchanges_").count(),
        2
    );
}

const PAGE: &str = include_str!("../../ui/changes.js");
const PANEL: &str = include_str!("../../ui/doc.js");

#[test]
fn the_view_shows_text_only_and_asks_rust_for_everything() {
    let page = code(PAGE);
    // No HTML enters the page here, no style is set from data, and nothing
    // leaves the page but the two calls.
    for word in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
        ".style",
        "cssText",
        "eval(",
        "Function(",
        "__TAURI__",
        "fetch(",
        "window.open",
        "location",
        "href",
        ".src",
    ] {
        assert!(!page.contains(word), "{word}");
    }
    assert_eq!(page.matches("invoke(").count(), 2);
    assert!(page.contains("parts.invoke(\"changes_list\",{folder:tab.folder||null}).then("));
    assert!(page.contains(
        "parts.invoke(\"changes_file\",{folder:tab.folder||null,path:f.path,orig:f.orig||null,fresh:f.state===\"new\"||!!(listing&&listing.initial),}).then("
    ));
    // A class name comes from this file's own lists, never from the data.
    assert!(page.contains(
        "functionstateOf(f){returnObject.prototype.hasOwnProperty.call(STATES,f.state)?f.state:\"modified\";}"
    ));
    assert!(page.contains(
        "varkind=Object.prototype.hasOwnProperty.call(SIGNS,l.kind)?l.kind:\"context\";varline=el(\"div\",\"chg-line\"+kind);"
    ));
    assert!(
        page.contains("varstate=stateOf(f);entry.file=f;entry.row.className=\"chg-row\"+state;")
    );
    assert_eq!(page.matches("className").count(), 2);
    // What is drawn is the text that the mask has seen. The path itself is
    // a key and goes back to Rust.
    assert!(page.contains("vartwo=split(String(f.shown));"));
    assert!(page.contains("entry.from.textContent=f.origShown?\"from\"+f.origShown:\"\";"));
    assert!(page.contains("sum.title=String(got.repo);"));
    for drawn in [
        "textContent=f.path",
        "String(f.path)",
        "textContent=path",
        "String(f.orig)",
    ] {
        assert!(!page.contains(drawn), "{drawn}");
    }
    assert_eq!(page.matches("f.path").count(), 4);
    // A line of a diff is four pieces of text.
    assert!(page.contains(
        "line.appendChild(el(\"span\",\"chg-no\",typeofl.old===\"number\"?String(l.old):\"\"));line.appendChild(el(\"span\",\"chg-no\",typeofl.new===\"number\"?String(l.new):\"\"));line.appendChild(el(\"span\",\"chg-sign\",SIGNS[kind]));line.appendChild(el(\"span\",\"chg-text\",String(l.text)));"
    ));
    // The sizes that the page names are Rust's.
    assert!(PAGE.contains("\"The first 300 files. There are more.\""));
    assert!(PAGE.contains("\"The first 5,000 lines. This file has more.\""));
    assert_eq!((MAX_FILES, MAX_LINES), (300, 5000));
}

#[test]
fn the_view_reads_again_every_5_s_only_while_it_shows() {
    let page = code(PAGE);
    assert!(page.contains("varRELOAD_MS=5000;"));
    assert!(page.contains(
        "functioninit(active){setInterval(function(){vartab=active();if(!tab||tab.closed||document.hidden||!tab.doc)return;tab.doc.changes.tick();},RELOAD_MS);}"
    ));
    assert_eq!(page.matches("setInterval(").count(), 1);
    assert_eq!(page.matches("setTimeout(").count(), 0);
    assert!(page.contains("tick:function(){if(!root.hidden&&parts.shown())load();},"));
    // One call at a time, and a late answer is dropped.
    assert!(page.contains("functionload(){if(busy)return;busy=true;varmine=++seq;"));
    assert_eq!(page.matches("if(tab.closed||mine!==seq)return;").count(), 2);
    assert_eq!(
        page.matches("if(tab.closed||mine!==entry.seq||open.indexOf(path)===-1)return;")
            .count(),
        2
    );
    // After the list, the diffs that are open. The same answer is not
    // drawn again.
    assert!(page.contains("draw(got);open.slice().forEach(loadFile);"));
    assert!(page.contains(
        "varkey=JSON.stringify(diff);if(key===entry.last)return;entry.last=key;drawDiff(entry,diff);"
    ));
    // At most six diffs are open.
    assert!(page.contains("varMAX_OPEN=6;"));
    assert!(page.contains(
        "open.push(path);if(open.length>MAX_OPEN)close(open[0]);entry.diff.hidden=false;entry.row.setAttribute(\"aria-expanded\",\"true\");loadFile(path);"
    ));
    // The view shows before its list comes: the focus waits on Refresh and
    // goes on to the first row, unless the person moved it.
    assert!(page.contains(
        "focus:function(){varfirst=rows.querySelector(\".chg-row\");wantsRow=!first;(first||again).focus();},"
    ));
    assert!(page.contains(
        "if(wantsRow&&document.activeElement===again&&want.length)want[0].firstChild.focus();wantsRow=false;"
    ));
    // A folder with its own repository asks Rust nothing.
    assert!(page.contains("if(f.folder){entry.last=null;drawDiff(entry,{note:FOLDER});return;}"));
    // Broadcast mode changed: what shows goes at once, and an answer that
    // is on its way is dropped.
    assert!(page.contains(
        "again:function(){seq+=1;busy=false;listing=null;entries={};rows.textContent=\"\";sum.textContent=\"\";say(\"\");if(!root.hidden)load();},"
    ));
    let panel = code(PANEL);
    assert!(panel.contains(
        "if(tab.doc&&tab.doc.view&&!tab.doc.editing)reload(tab);if(tab.doc)tab.doc.changes.again();"
    ));
    assert!(panel.contains("setInterval(check,CHECK_MS);window.DocChanges.init(hooks.active);"));
}

#[test]
fn the_panel_has_the_view_as_its_second_one() {
    let panel = code(PANEL);
    assert!(panel.contains(
        "functionsetChanges(tab,on){vardoc=tab.doc;if(doc.changing===on)return;doc.changing=on;doc.el.classList.toggle(\"changes\",on);if(on){closeWeb(doc);hideList(doc);hideCopy(doc);setStatus(doc,\"\");doc.changes.show();}elsedoc.changes.hide();drawHead(doc);}"
    ));
    // Unsaved text in the editor asks first.
    assert!(panel.contains(
        "functionshowChanges(tab){leave(tab,function(){setChanges(tab,true);setShown(tab,true);tab.doc.changes.focus();});}"
    ));
    // A file takes the panel back.
    assert!(panel.contains("functionarrive(tab,view){vardoc=tab.doc;setChanges(tab,false);"));
    assert!(panel.contains(
        "varchanges=window.DocChanges.make(tab,{invoke:hooks.invoke,shown:function(){returndoc.shown&&doc.changing;},});panel.insertBefore(changes.el,quotes.el);"
    ));
    assert_eq!(panel.matches("window.DocChanges.").count(), 2);
    // The button is a switch, and the key shows the view or hides the panel.
    assert!(panel.contains(
        "changesBtn.addEventListener(\"click\",function(){if(!doc.changing){showChanges(tab);return;}setChanges(tab,false);doc.body.focus();});"
    ));
    assert!(panel.contains(
        "vartab=hooks.active();if(!tab)return;if(what===\"panel\"||(tab.doc.shown&&tab.doc.changing))toggle(tab);elseshowChanges(tab);"
    ));
    assert!(panel.contains("third.addEventListener(\"click\",function(){showChanges(tab);});"));
    assert_eq!(panel.matches("showChanges(tab)").count(), 4);
    // The head: the buttons that belong to a file are off.
    assert!(panel
        .contains("doc.name.textContent=doc.changing?\"Changes\":view?view.name:\"Markdown\";"));
    assert!(panel.contains("doc.name.title=view&&!doc.changing?view.pathShown:\"\";"));
    assert!(panel.contains(
        "doc.copyBtn.disabled=!view||doc.editing||doc.changing;doc.quoteBtn.disabled=!view||doc.editing||doc.changing;doc.editBtn.disabled=!view||doc.changing;doc.changesBtn.setAttribute(\"aria-pressed\",doc.changing?\"true\":\"false\");"
    ));
    assert!(panel.contains(
        "functiongo(tab,delta){vardoc=tab.doc;if(doc.changing)return;varto=doc.index+delta;"
    ));
    let css = code(include_str!("../../ui/style.css"));
    assert!(css.contains(
        ".doc.changes.doc-body,.doc.changes.doc-back,.doc.changes.doc-forward,.doc.changes.doc-edit-on,.doc.changes.doc-quote-add,.doc.changes.doc-copy,.doc.changes.doc-files{display:none;}"
    ));
    for rule in [
        ".chg[hidden]{display:none;}",
        ".chg-note[hidden]{display:none;}",
        ".chg-from[hidden]{display:none;}",
        ".chg-diff[hidden]{display:none;}",
        ".chg-line.added{background:rgba(46,230,201,0.12);}",
        ".chg-line.removed{background:rgba(242,47,137,0.14);}",
        ".chg-text{flex:11auto;min-width:0;white-space:pre-wrap;overflow-wrap:anywhere;tab-size:4;}",
    ] {
        assert!(css.contains(rule), "{rule}");
    }
    // A copy of lines takes the text, not the numbers or the signs.
    for part in [".chg-no{", ".chg-sign{", ".chg-hunk{", ".chg-diff-note{"] {
        let rule = css.split(part).nth(1).and_then(|r| r.split('}').next());
        assert!(
            rule.is_some_and(|r| r.contains(";user-select:none;-webkit-user-select:none;")),
            "{part}"
        );
    }
}

#[test]
fn one_key_shows_the_view_and_no_shell_gets_it() {
    let keys = code(include_str!("../../ui/keys.js"));
    assert!(keys.contains("changes:\"Ctrl+Shift+G\","));
    assert!(keys.contains("changes:\"Cmd+Shift+G\","));
    assert!(keys.contains(
        "if(k===\"a\"&&e.shiftKey)return\"needs\";if(k===\"g\"&&e.shiftKey)return\"changes\";}}"
    ));
    assert!(keys.contains("if(k===\"a\")return\"needs\";if(k===\"g\")return\"changes\";"));
    assert_eq!(keys.matches("return\"changes\";").count(), 2);
    let smoke = code(include_str!("../../ui/smoke.js"));
    for row in [
        "\"keydowncsGchanges\"",
        "\"keydowncsgchanges\"",
        "\"keydowncg-\"",
        "\"keydowncsaG-\"",
        "\"keydowncsmG-\"",
        "\"keydownmsgchanges\"",
        "\"keydownmsGchanges\"",
        "\"keydownmg-\"",
        "\"keydowncsG-\"",
        "\"keydownmscg-\"",
        "\"keydownmsag-\"",
    ] {
        assert_eq!(smoke.matches(row).count(), 1, "{row}");
    }
    // The key is taken before the shell sees it.
    let panel = code(PANEL);
    assert!(panel.contains(
        "document.addEventListener(\"keydown\",function(e){varwhat=window.Keys.of(e);if(what!==\"panel\"&&what!==\"changes\")return;e.preventDefault();e.stopPropagation();"
    ));
    assert!(panel.contains("window.Keys.hint(\"changes\")"));
    let html = code(include_str!("../../ui/index.html"));
    let view = html.find("src=\"changes.js\"").expect("the view");
    let doc = html.find("src=\"doc.js\"").expect("the panel");
    assert!(view < doc);
}

/// The real thing, by hand: `cargo test -p terminal -- --ignored
/// changes::tests::a_real_repository`. It starts the git of this machine in
/// a folder that it makes, and leaves nothing behind.
#[test]
#[ignore = "starts git: run by hand"]
fn a_real_repository() {
    let top = folder_for("real");
    let git = find_git().expect("git on this machine");
    let make = |args: &[&str]| {
        let done = Command::new(&git)
            .current_dir(&top)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(["-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("git runs");
        assert!(done.success(), "{args:?}");
    };
    make(&["init", "--quiet", "--initial-branch=main"]);
    let text = top.to_string_lossy().into_owned();
    std::fs::write(top.join("kept.txt"), "one\ntwo\nthree\n").expect("a file");
    std::fs::write(top.join("gone.txt"), "bye\n").expect("a file");
    std::fs::write(top.join("old name.txt"), "a\nb\nc\nd\ne\nf\n").expect("a file");
    // No commit yet: every file is new.
    let first = list(Some(&text)).expect("a list");
    assert!(first.initial);
    assert_eq!(first.branch.as_deref(), Some("main"));
    assert_eq!(first.files.len(), 3);
    assert!(first.files.iter().all(|f| f.state == State::New));
    make(&["add", "--all"]);
    make(&["commit", "--quiet", "-m", "first"]);
    assert!(list(Some(&text)).expect("a list").files.is_empty());

    std::fs::write(top.join("kept.txt"), "one\nTWO\nthree\nfour\n").expect("a file");
    std::fs::remove_file(top.join("gone.txt")).expect("remove");
    make(&["mv", "old name.txt", "new name.txt"]);
    std::fs::create_dir(top.join("sub")).expect("a folder");
    std::fs::write(top.join("sub").join("--new.txt"), "fresh\n").expect("a file");
    std::fs::write(top.join("logo.bin"), [0u8, 159, 146, 150]).expect("a file");
    make(&["add", "logo.bin"]);

    // From a folder inside the repository the list is the same.
    let inside = top.join("sub").to_string_lossy().into_owned();
    let got = list(Some(&inside)).expect("a list");
    assert_eq!(got, list(Some(&text)).expect("a list"));
    assert!(!got.initial && !got.more);
    assert_eq!(got.repo, top.file_name().expect("a name").to_string_lossy());
    let mut seen: Vec<Row> = got
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.state, f.added, f.removed, f.binary))
        .collect();
    seen.sort_by_key(|f| f.0);
    assert_eq!(
        seen,
        [
            ("gone.txt", State::Deleted, Some(0), Some(1), false),
            ("kept.txt", State::Modified, Some(2), Some(1), false),
            ("logo.bin", State::Added, None, None, true),
            ("new name.txt", State::Renamed, Some(0), Some(0), false),
            ("sub/--new.txt", State::New, None, None, false),
        ]
    );
    assert_eq!((got.added, got.removed), (2, 2));
    let renamed = got
        .files
        .iter()
        .find(|f| f.state == State::Renamed)
        .expect("the rename");
    assert_eq!(renamed.orig.as_deref(), Some("old name.txt"));

    let diff = file(Some(&inside), "kept.txt", None, false).expect("a diff");
    assert_eq!(diff.note, None);
    assert_eq!(
        texts(&diff.hunks[0]),
        [
            (Kind::Context, Some(1), Some(1), "one"),
            (Kind::Removed, Some(2), None, "two"),
            (Kind::Added, None, Some(2), "TWO"),
            (Kind::Context, Some(3), Some(3), "three"),
            (Kind::Added, None, Some(4), "four"),
        ]
    );
    let diff = file(Some(&text), "gone.txt", None, false).expect("a diff");
    assert_eq!(
        texts(&diff.hunks[0]),
        [(Kind::Removed, Some(1), None, "bye")]
    );
    // A rename with no change of text has no lines.
    let diff = file(Some(&text), "new name.txt", Some("old name.txt"), false).expect("a diff");
    assert_eq!(diff.note, Some(NOTE_SAME));
    assert_eq!(
        file(Some(&text), "logo.bin", None, false)
            .expect("a diff")
            .note,
        Some(NOTE_BINARY)
    );
    // A name that starts with dashes is a name.
    let diff = file(Some(&text), "sub/--new.txt", None, true).expect("the file");
    assert_eq!(
        texts(&diff.hunks[0]),
        [(Kind::Added, None, Some(1), "fresh")]
    );
    assert_eq!(
        file(Some(&text), "sub/--new.txt", None, false)
            .expect("git's answer")
            .note,
        Some(NOTE_SAME)
    );
    // The look wrote nothing: the index is as the last `add` left it.
    let index = std::fs::metadata(top.join(".git").join("index")).expect("the index");
    let before = index.modified().expect("a time");
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::write(top.join("kept.txt"), "one\nTWO\nthree\nfour\n").expect("touch");
    let _ = list(Some(&text)).expect("a list");
    let _ = file(Some(&text), "kept.txt", None, false).expect("a diff");
    let after = std::fs::metadata(top.join(".git").join("index"))
        .expect("the index")
        .modified()
        .expect("a time");
    assert_eq!(before, after);
    assert_eq!(RUNNING.load(Ordering::SeqCst), 0);
    let _ = std::fs::remove_dir_all(&top);
}
