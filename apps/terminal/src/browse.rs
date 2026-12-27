//! The file list of the Markdown panel: every `.md`, `.markdown` and `.mmd`
//! file under a tab's folder.
//!
//! The walk reads folder entries only: a name and a type for each. It opens
//! no file and reads no content. A file in the list opens through
//! `doc::open`, with every check, like any other path.
//!
//! Limits, so a large tree costs little:
//!
//! - [`MAX_FILES`] files in the list.
//! - [`MAX_DEPTH`] folders below the tab's folder.
//! - [`MAX_SEEN`] entries looked at in all.
//! - [`MAX_PATH`] characters in a path from the folder.
//! - The folders in [`SKIPPED`] are not entered.
//! - A link or a junction is not followed and not listed: the list holds
//!   only what is really under the folder. On Unix a FIFO, a socket or a
//!   device is not listed either.
//! - A name that is not Unicode text is left out: it cannot come back from
//!   the window as a path.
//!
//! The walk goes level by level, so when a limit stops it, the files near
//! the top are the ones in the list.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::{doc, folder};

/// The most files a list holds.
pub const MAX_FILES: usize = 2000;
/// The most folders below the tab's folder that a listed file is in.
pub const MAX_DEPTH: usize = 8;
/// The most entries (files and folders) the walk looks at.
pub const MAX_SEEN: usize = 50_000;
/// Folders that are not entered, at any level. Names compare without case.
pub const SKIPPED: [&str; 3] = [".git", "node_modules", "target"];
/// The longest path in the list, in characters, from the tab's folder.
pub const MAX_PATH: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub files: usize,
    pub depth: usize,
    pub seen: usize,
    pub path: usize,
}

impl Limits {
    pub const DEFAULT: Limits = Limits {
        files: MAX_FILES,
        depth: MAX_DEPTH,
        seen: MAX_SEEN,
        path: MAX_PATH,
    };
}

/// What the window gets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    /// The real folder the paths start from: the base for `doc_open`.
    pub folder: String,
    /// Paths from that folder, with `/` between names, in name order.
    pub files: Vec<String>,
    /// True when a limit stopped the walk before the end.
    pub more: bool,
}

/// The tab's folder, checked as `--dir` is, then resolved. A folder on a
/// network share is refused, as a file there is.
fn root_of(raw: &str) -> Result<PathBuf, folder::Refusal> {
    let asked = folder::check_folder(raw)?;
    doc::real(&asked).map_err(folder_refusal)
}

/// What the real path's check said, as a refusal of a folder: a folder
/// behind a mapped network drive is refused as a network path.
fn folder_refusal(refusal: doc::Refusal) -> folder::Refusal {
    match refusal {
        doc::Refusal::Path(refusal) => refusal,
        _ => folder::Refusal::NotFound,
    }
}

fn skipped(name: &str) -> bool {
    SKIPPED.iter().any(|s| s.eq_ignore_ascii_case(name))
}

/// The entries of one folder on disk as (name, is a folder). Links and
/// junctions are left out. A folder that cannot be read gives nothing.
fn entries(dir: &Path) -> Vec<(String, bool)> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    read.filter_map(|entry| {
        let entry = entry.ok()?;
        let kind = entry.file_type().ok()?;
        if kind.is_symlink() {
            return None;
        }
        // A FIFO, a socket or a device named like a file is not one.
        #[cfg(unix)]
        if !kind.is_dir() && !kind.is_file() {
            return None;
        }
        let name = entry.file_name().into_string().ok()?;
        Some((name, kind.is_dir()))
    })
    .collect()
}

/// Walks the disk under `root` level by level within the limits.
pub fn walk(root: &Path, limits: Limits) -> (Vec<String>, bool) {
    walk_with(root, limits, entries)
}

/// The walk, with the reader of a folder passed in. Each folder's entries
/// are taken in name order, so a limit always cuts at the same place.
fn walk_with(
    root: &Path,
    limits: Limits,
    read: impl Fn(&Path) -> Vec<(String, bool)>,
) -> (Vec<String>, bool) {
    let mut files: Vec<String> = Vec::new();
    let mut seen = 0usize;
    // A folder, its path from the root, and how many folders deep it is.
    let mut queue: VecDeque<(PathBuf, String, usize)> = VecDeque::new();
    queue.push_back((root.to_path_buf(), String::new(), 0));
    let mut more = false;
    'walk: while let Some((dir, prefix, depth)) = queue.pop_front() {
        let mut found = read(&dir);
        found.sort_by_cached_key(|(name, _)| (name.to_lowercase(), name.clone()));
        for (name, is_dir) in found {
            if seen == limits.seen {
                more = true;
                break 'walk;
            }
            seen += 1;
            if is_dir {
                if skipped(&name) {
                    continue;
                }
                if depth == limits.depth {
                    // Not looked into: there may be more below.
                    more = true;
                    continue;
                }
                queue.push_back((dir.join(&name), format!("{prefix}{name}/"), depth + 1));
            } else if doc::kind_of(&name).is_some() {
                let path = format!("{prefix}{name}");
                if path.chars().count() > limits.path {
                    // Too long to list. The note says the list is not whole.
                    more = true;
                    continue;
                }
                if files.len() == limits.files {
                    more = true;
                    break 'walk;
                }
                files.push(path);
            }
        }
    }
    files.sort_by_cached_key(|path| (path.to_lowercase(), path.clone()));
    (files, more)
}

/// The list for a tab's folder.
pub fn list(raw: &str) -> Result<Listing, folder::Refusal> {
    let root = root_of(raw)?;
    let (files, more) = walk(&root, Limits::DEFAULT);
    Ok(Listing {
        folder: root.to_string_lossy().into_owned(),
        files,
        more,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("terminal-browse-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        doc::real(&dir).unwrap()
    }

    fn put(root: &Path, path: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "x").unwrap();
    }

    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) -> bool {
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    const WIDE: Limits = Limits {
        files: 100,
        depth: 8,
        seen: 1000,
        path: 200,
    };

    #[test]
    fn lists_the_three_types_in_name_order_and_nothing_else() {
        let root = temp("types");
        for path in [
            "README.md",
            "b.MD",
            "a.markdown",
            "flow.mmd",
            "notes.txt",
            "main.rs",
            "md",
            ".md",
            "x.md.bak",
            "docs/plan.md",
            "docs/Deep/b.mmd",
            "docs/Deep/a.md",
            "Zeta/z.md",
            "alpha/a.md",
        ] {
            put(&root, path);
        }
        let (files, more) = walk(&root, WIDE);
        assert_eq!(
            files,
            [
                "a.markdown",
                "alpha/a.md",
                "b.MD",
                "docs/Deep/a.md",
                "docs/Deep/b.mmd",
                "docs/plan.md",
                "flow.mmd",
                "README.md",
                "Zeta/z.md",
            ]
        );
        assert!(!more);
        // Every path opens through the file rules from the folder.
        let base = root.to_string_lossy().into_owned();
        for path in &files {
            assert!(doc::open(Some(&base), path, None).is_ok(), "{path}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_skipped_folders_are_not_entered_at_any_level() {
        let root = temp("skipped");
        for path in [
            "keep.md",
            ".git/a.md",
            "node_modules/pkg/README.md",
            "target/doc/a.md",
            "sub/Node_Modules/b.md",
            "sub/TARGET/c.md",
            "sub/.git/d.md",
            "sub/targets/e.md",
            ".claude/notes.md",
        ] {
            put(&root, path);
        }
        let (files, more) = walk(&root, WIDE);
        assert_eq!(files, [".claude/notes.md", "keep.md", "sub/targets/e.md"]);
        assert!(!more);
        assert_eq!(SKIPPED, [".git", "node_modules", "target"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_is_not_followed_and_not_listed() {
        let root = temp("links");
        let outside = temp("links-outside");
        put(&root, "in.md");
        put(&outside, "secret.md");
        put(&outside, "deep/more.md");
        if !junction(&root.join("out"), &outside) {
            return;
        }
        // The junction is there, and a plain read would go through it.
        assert!(root.join("out").join("secret.md").exists());
        let (files, more) = walk(&root, WIDE);
        assert_eq!(files, ["in.md"]);
        assert!(!more);
        let _ = fs::remove_dir(root.join("out"));
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn the_depth_limit_counts_folders_below_the_root() {
        let root = temp("depth");
        put(&root, "0.md");
        put(&root, "a/1.md");
        put(&root, "a/b/2.md");
        put(&root, "a/b/c/3.md");
        let limits = Limits { depth: 2, ..WIDE };
        let (files, more) = walk(&root, limits);
        assert_eq!(files, ["0.md", "a/1.md", "a/b/2.md"]);
        assert!(more, "a folder was not looked into");
        let (files, more) = walk(&root, Limits { depth: 3, ..WIDE });
        assert_eq!(files.len(), 4);
        assert!(!more);
        // At depth 0 only the folder's own files.
        let (files, more) = walk(&root, Limits { depth: 0, ..WIDE });
        assert_eq!(files, ["0.md"]);
        assert!(more);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_file_limit_keeps_the_files_near_the_top() {
        let root = temp("files");
        for path in ["z.md", "y.md", "deep/a.md", "deep/b.md", "deep/er/c.md"] {
            put(&root, path);
        }
        let (files, more) = walk(&root, Limits { files: 3, ..WIDE });
        assert_eq!(files, ["deep/a.md", "y.md", "z.md"]);
        assert!(more);
        // Exactly the limit, and no more files: nothing was cut.
        let (files, more) = walk(&root, Limits { files: 5, ..WIDE });
        assert_eq!(files.len(), 5);
        assert!(!more);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_seen_limit_stops_a_large_folder() {
        let root = temp("seen");
        for i in 0..30 {
            put(&root, &format!("junk-{i:02}.txt"));
        }
        put(&root, "zz-last.md");
        put(&root, "a-first.md");
        let (files, more) = walk(&root, Limits { seen: 10, ..WIDE });
        assert_eq!(files, ["a-first.md"]);
        assert!(more);
        let (files, more) = walk(&root, Limits { seen: 32, ..WIDE });
        assert_eq!(files, ["a-first.md", "zz-last.md"]);
        assert!(!more);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_is_taken_in_name_order_whatever_the_disk_gives() {
        // A reader that gives the names backwards, as some disks do.
        let read = |dir: &Path| -> Vec<(String, bool)> {
            if dir == Path::new("C:\\r") {
                ["zeta.md", "Beta.md", "sub", "alpha.md", "beta.md", "Sub2"]
                    .iter()
                    .map(|n| (n.to_string(), !n.contains('.')))
                    .collect()
            } else if dir == Path::new("C:\\r\\sub") {
                vec![("y.md".to_owned(), false), ("x.md".to_owned(), false)]
            } else {
                vec![("only.md".to_owned(), false)]
            }
        };
        let root = Path::new("C:\\r");
        let (files, more) = walk_with(root, WIDE, read);
        assert_eq!(
            files,
            [
                "alpha.md",
                "Beta.md",
                "beta.md",
                "sub/x.md",
                "sub/y.md",
                "Sub2/only.md",
                "zeta.md"
            ]
        );
        assert!(!more);
        // Three entries seen: the first three by name, not the first three given.
        let (files, more) = walk_with(root, Limits { seen: 3, ..WIDE }, read);
        assert_eq!(files, ["alpha.md", "Beta.md", "beta.md"]);
        assert!(more);
        // Two entries seen is two, not three.
        let (files, more) = walk_with(root, Limits { seen: 2, ..WIDE }, read);
        assert_eq!(files, ["alpha.md", "Beta.md"]);
        assert!(more);
        // Five files: the folder's own four, then the first of `sub`.
        let (files, more) = walk_with(root, Limits { files: 5, ..WIDE }, read);
        assert_eq!(
            files,
            ["alpha.md", "Beta.md", "beta.md", "sub/x.md", "zeta.md"]
        );
        assert!(more);
    }

    #[test]
    fn a_path_over_the_limit_is_left_out_and_the_note_says_so() {
        let root = temp("long");
        put(&root, "short.md");
        put(&root, "folder/a-long-name.md");
        put(&root, "folder/b.md");
        // "folder/b.md" is 11 characters, "folder/a-long-name.md" is 21.
        let (files, more) = walk(&root, Limits { path: 11, ..WIDE });
        assert_eq!(files, ["folder/b.md", "short.md"]);
        assert!(more);
        let (files, more) = walk(&root, Limits { path: 21, ..WIDE });
        assert_eq!(files.len(), 3);
        assert!(!more);
        // The count is in characters, not bytes.
        put(&root, "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}.md");
        let (files, _) = walk(&root, Limits { path: 9, ..WIDE });
        assert_eq!(
            files,
            ["short.md", "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}.md"]
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn a_name_that_is_not_unicode_text_is_left_out() {
        use std::os::windows::ffi::OsStringExt;
        let root = temp("names");
        put(&root, "good.md");
        // "a", half of a pair, ".md": a name Windows takes and a string cannot hold.
        let odd = std::ffi::OsString::from_wide(&[0x61, 0xD800, 0x2E, 0x6D, 0x64]);
        if fs::write(root.join(&odd), "x").is_err() {
            return;
        }
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
        let (files, more) = walk(&root, WIDE);
        assert_eq!(files, ["good.md"]);
        assert!(!more);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn the_folder_is_checked_as_a_tab_folder_is() {
        use folder::Refusal as F;
        let root = temp("root");
        put(&root, "a.md");
        let text = root.to_string_lossy().into_owned();
        let listing = list(&text).unwrap();
        assert_eq!(listing.folder, text);
        assert_eq!(listing.files, ["a.md"]);
        assert!(!listing.more);
        // With `/` and a slash at the end: the same folder.
        let other = format!("{}/", text.replace('\\', "/"));
        assert_eq!(list(&other).unwrap().files, ["a.md"]);
        for (raw, want) in [
            ("", F::EmptyPath),
            ("docs", F::NotAbsolute),
            ("\\\\server\\share\\docs", F::NetworkPath),
            ("\\\\?\\C:\\Windows", F::DevicePath),
            ("C:\\Windows\\..\\Users", F::ParentReference),
            ("C:\\no-such-folder-626", F::NotFound),
        ] {
            assert_eq!(list(raw), Err(want), "{raw}");
        }
        // A file is not a folder.
        assert_eq!(
            list(&root.join("a.md").to_string_lossy()),
            Err(F::NotADirectory)
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_real_path_refusal_is_the_folder_refusal() {
        use folder::Refusal as F;
        assert_eq!(
            folder_refusal(doc::Refusal::Path(F::NetworkPath)),
            F::NetworkPath
        );
        assert_eq!(
            folder_refusal(doc::Refusal::Path(F::DevicePath)),
            F::DevicePath
        );
        assert_eq!(folder_refusal(doc::Refusal::Path(F::NotFound)), F::NotFound);
        assert_eq!(folder_refusal(doc::Refusal::NotAFile), F::NotFound);
    }

    #[test]
    fn the_real_limits_stop_eight_folders_down_and_say_so() {
        let root = temp("eight");
        put(&root, "a/b/c/d/e/f/g/h/eight.md");
        let whole = list(&root.to_string_lossy()).unwrap();
        assert_eq!(whole.files, ["a/b/c/d/e/f/g/h/eight.md"]);
        assert!(!whole.more);
        put(&root, "a/b/c/d/e/f/g/h/i/nine.md");
        let cut = list(&root.to_string_lossy()).unwrap();
        assert_eq!(cut.files, ["a/b/c/d/e/f/g/h/eight.md"]);
        assert!(cut.more);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_behind_a_junction_is_listed_by_its_real_path() {
        let real = temp("real");
        let holder = temp("real-holder");
        put(&real, "a.md");
        if !junction(&holder.join("link"), &real) {
            return;
        }
        let listing = list(&holder.join("link").to_string_lossy()).unwrap();
        assert_eq!(listing.folder, real.to_string_lossy());
        assert_eq!(listing.files, ["a.md"]);
        let _ = fs::remove_dir(holder.join("link"));
        let _ = fs::remove_dir_all(&holder);
        let _ = fs::remove_dir_all(&real);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed_and_not_listed() {
        use std::os::unix::fs::symlink;
        let root = temp("ulinks");
        let outside = temp("ulinks-outside");
        put(&root, "in.md");
        put(&outside, "secret.md");
        put(&outside, "deep/more.md");
        symlink(&outside, root.join("out")).unwrap();
        symlink(outside.join("secret.md"), root.join("file-link.md")).unwrap();
        symlink(root.join("in.md"), root.join("in-link.md")).unwrap();
        // A socket named like a file is no file.
        let socket = std::os::unix::net::UnixListener::bind(root.join("s.md"));
        // The link is there, and a plain read would go through it.
        assert!(root.join("out").join("secret.md").exists());
        let (files, more) = walk(&root, WIDE);
        assert_eq!(files, ["in.md"]);
        assert!(!more);
        drop(socket);
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_behind_a_link_is_listed_by_its_real_path() {
        let real = temp("ureal");
        let holder = temp("ureal-holder");
        put(&real, "a.md");
        std::os::unix::fs::symlink(&real, holder.join("link")).unwrap();
        let listing = list(&holder.join("link").to_string_lossy()).unwrap();
        assert_eq!(listing.folder, real.to_string_lossy());
        assert_eq!(listing.files, ["a.md"]);
        let _ = fs::remove_dir_all(&holder);
        let _ = fs::remove_dir_all(&real);
    }

    #[cfg(unix)]
    #[test]
    fn a_unix_folder_is_taken_in_name_order_whatever_the_disk_gives() {
        // A reader that gives the names backwards, as some disks do.
        let read = |dir: &Path| -> Vec<(String, bool)> {
            if dir == Path::new("/r") {
                ["zeta.md", "Beta.md", "sub", "alpha.md", "beta.md", "Sub2"]
                    .iter()
                    .map(|n| (n.to_string(), !n.contains('.')))
                    .collect()
            } else if dir == Path::new("/r/sub") {
                vec![("y.md".to_owned(), false), ("x.md".to_owned(), false)]
            } else {
                vec![("only.md".to_owned(), false)]
            }
        };
        let root = Path::new("/r");
        let (files, more) = walk_with(root, WIDE, read);
        assert_eq!(
            files,
            [
                "alpha.md",
                "Beta.md",
                "beta.md",
                "sub/x.md",
                "sub/y.md",
                "Sub2/only.md",
                "zeta.md"
            ]
        );
        assert!(!more);
        let (files, more) = walk_with(root, Limits { seen: 3, ..WIDE }, read);
        assert_eq!(files, ["alpha.md", "Beta.md", "beta.md"]);
        assert!(more);
        let (files, more) = walk_with(root, Limits { files: 5, ..WIDE }, read);
        assert_eq!(
            files,
            ["alpha.md", "Beta.md", "beta.md", "sub/x.md", "zeta.md"]
        );
        assert!(more);
    }

    #[cfg(unix)]
    #[test]
    fn the_unix_folder_is_checked_as_a_tab_folder_is() {
        use folder::Refusal as F;
        let root = temp("uroot");
        put(&root, "a.md");
        let text = root.to_string_lossy().into_owned();
        let listing = list(&text).unwrap();
        assert_eq!(listing.folder, text);
        assert_eq!(listing.files, ["a.md"]);
        assert!(!listing.more);
        // With a slash at the end: the same folder.
        assert_eq!(list(&format!("{text}/")).unwrap().files, ["a.md"]);
        for (raw, want) in [
            ("", F::EmptyPath),
            ("docs", F::NotAbsolute),
            ("~/docs", F::NotAbsolute),
            ("//server/share/docs", F::NetworkPath),
            ("/dev", F::DevicePath),
            ("/usr/../etc", F::ParentReference),
            ("/no-such-folder-626", F::NotFound),
        ] {
            assert_eq!(list(raw), Err(want), "{raw}");
        }
        // A file is not a folder.
        assert_eq!(
            list(&root.join("a.md").to_string_lossy()),
            Err(F::NotADirectory)
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_list_uses_the_limits_in_the_notes() {
        assert_eq!(
            Limits::DEFAULT,
            Limits {
                files: 2000,
                depth: 8,
                seen: 50_000,
                path: 1024
            }
        );
        assert_eq!(
            walk(Path::new("C:\\no-such-folder-626"), WIDE),
            (vec![], false)
        );
        let packed: String = include_str!("browse.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap()
            .split_whitespace()
            .collect();
        assert!(packed.contains("let(files,more)=walk(&root,Limits::DEFAULT);"));
        // The walk asks for names and types only.
        for word in ["fs::read(", "read_to_string", "File::open", "metadata("] {
            assert!(!packed.contains(word), "{word}");
        }
        assert!(packed.contains("ifkind.is_symlink(){returnNone;}"));
    }

    #[test]
    fn the_window_gets_camel_case() {
        let listing = Listing {
            folder: "C:\\work".to_owned(),
            files: vec!["a.md".to_owned()],
            more: true,
        };
        assert_eq!(
            serde_json::to_value(&listing).unwrap(),
            serde_json::json!({ "folder": "C:\\work", "files": ["a.md"], "more": true })
        );
    }
}
