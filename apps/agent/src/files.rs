//! Every write in the Agent home goes through here, so that a new writer
//! cannot forget who may read it. A test below holds the other source files
//! to that.
//!
//! On Windows these are the standard library's calls and nothing more: the
//! home is in the user's profile, which other users cannot open.
//!
//! On Unix a folder is made 0700 and a file 0600, by the call that makes it,
//! so there is no moment where it is open wider. One that is there and is
//! wider is narrowed when it is next written, and nothing is ever widened.
//! A file name that is a link is not written through.
//!
//! The home's rule is one: no bit for group or other. The pipe states it and
//! refuses a home that breaks it (`home_ok` in `crates/pipe/src/unix.rs`);
//! these calls keep it.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

/// Makes `dir`, and each folder missing above it.
#[cfg(windows)]
pub fn make_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

/// Makes `dir`, and each folder missing above it, with mode 0700. A `dir`
/// that is there and is wider is narrowed. A folder above it is not changed,
/// and neither is what a link leads to.
#[cfg(unix)]
pub fn make_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let meta = fs::symlink_metadata(dir)?;
    let mode = meta.permissions().mode() & 0o7777;
    if meta.is_dir() && mode & !0o700 != 0 {
        fs::set_permissions(dir, fs::Permissions::from_mode(mode & 0o700))?;
    }
    Ok(())
}

/// Writes a whole file, over what is there.
#[cfg(windows)]
pub fn write(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    fs::write(path, contents)
}

/// Writes a whole file, over what is there, with mode 0600.
#[cfg(unix)]
pub fn write(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    use std::io::Write;
    let mut file = open(
        OpenOptions::new().write(true).create(true).truncate(true),
        path,
    )?;
    file.write_all(contents.as_ref())
}

/// Writes a file that is not there yet. A file or a link of that name is an
/// error and stays as it is.
#[cfg(windows)]
pub fn write_new(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    use std::io::Write;
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(contents.as_ref())
}

/// Writes a file that is not there yet, with mode 0600. A file or a link of
/// that name is an error and stays as it is.
#[cfg(unix)]
pub fn write_new(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    use std::io::Write;
    let mut file = open(OpenOptions::new().write(true).create_new(true), path)?;
    file.write_all(contents.as_ref())
}

/// Puts a new file in the place of the one at `path`. It is written beside it
/// (create-new, so mode 0600 on Unix) and then renamed over it, so a reader
/// finds the old text or the new one and never a part. A link at `path` is
/// replaced, never followed.
pub fn replace(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    let mut name = path.as_os_str().to_owned();
    name.push(".new");
    let beside = std::path::PathBuf::from(name);
    // One that a stopped Agent left.
    let _ = fs::remove_file(&beside);
    write_new(&beside, contents)?;
    fs::rename(&beside, path).inspect_err(|_| {
        let _ = fs::remove_file(&beside);
    })
}

/// Opens a file to add to its end, making it when it is missing.
#[cfg(windows)]
pub fn append(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

/// Opens a file to add to its end, making it with mode 0600 when it is
/// missing.
#[cfg(unix)]
pub fn append(path: &Path) -> io::Result<File> {
    open(OpenOptions::new().create(true).append(true), path)
}

/// Opens a file for writing and takes from it every mode bit past 0600,
/// before anything is written.
#[cfg(unix)]
fn open(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let file = options
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    let mode = file.metadata()?.permissions().mode() & 0o7777;
    if mode & !0o600 != 0 {
        file.set_permissions(fs::Permissions::from_mode(mode & 0o600))?;
    }
    Ok(file)
}

#[cfg(test)]
mod pin_tests {
    use std::fs;
    use std::path::Path;

    /// The calls that write a file or make a folder.
    const CALLS: [&str; 7] = [
        "fs::write(",
        "File::create",
        "OpenOptions",
        "create_dir",
        "DirBuilder",
        "fs::copy(",
        "set_permissions",
    ];

    /// A new writer that goes around this module would leave the mode to the
    /// process umask.
    #[test]
    fn no_other_source_file_writes_a_file_or_makes_a_folder() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut seen = 0;
        for entry in fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            // A folder of sources would need its own walk.
            assert!(entry.file_type().unwrap().is_file(), "{:?}", entry.path());
            if entry.file_name() == "files.rs" {
                continue;
            }
            let text = fs::read_to_string(entry.path())
                .unwrap()
                .replace("\r\n", "\n");
            // Tests make their own files.
            let code = text.split("\nmod tests {").next().unwrap();
            for line in code.lines().filter(|l| !l.trim_start().starts_with("//")) {
                for call in CALLS {
                    assert!(!line.contains(call), "{:?}: {line}", entry.file_name());
                }
            }
            seen += 1;
        }
        assert!(seen > 20, "{seen}");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::activity_log::{ActivityLog, Event};
    use crate::policy::{self, Policy};
    use crate::sessions::{Launch, Running, Sessions};
    use crate::{
        approval_history, connection, enrollment, missed, phone_crypto, phones, recipes, report,
        session_inbox, timed,
    };
    use std::os::unix::fs::{symlink, PermissionsExt};
    use std::path::PathBuf;
    use std::sync::Arc;

    /// Names the Agent home for the child process below.
    const CHILD_HOME: &str = "LABS_FILES_TEST_HOME";

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
    }

    fn widen(path: &Path, to: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(to)).unwrap();
    }

    /// Every file under `dir`, with each folder checked on the way.
    fn files_in(dir: &Path, root: &Path, out: &mut Vec<String>) {
        assert_eq!(mode(dir), 0o700, "{dir:?}");
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files_in(&path, root, out);
            } else {
                assert_eq!(mode(&path), 0o600, "{path:?}");
                out.push(path.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }

    /// The umask belongs to the whole process, so each value runs in a child
    /// of its own and no other test sees it.
    #[test]
    fn every_writer_makes_0700_folders_and_0600_files_under_any_umask() {
        for umask in ["022", "000"] {
            let dir = tempfile::tempdir().unwrap();
            let labs = dir.path().join(".626labs");
            let home = labs.join("agent");
            let out = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(format!(
                    "umask {umask}; exec \"$0\" --exact files::tests::write_with_every_writer --ignored"
                ))
                .arg(std::env::current_exe().unwrap())
                .env(CHILD_HOME, &home)
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && said.contains("1 passed"),
                "{said}{}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(mode(&labs), 0o700, "umask {umask}");
            let mut files = Vec::new();
            files_in(&home, &home, &mut files);
            files.sort();
            assert_eq!(
                files,
                [
                    "approvals.json",
                    "finished.json",
                    "inbox/1-5.json",
                    "logs/agent.log",
                    "machine.json",
                    "missed.json",
                    "phones.json",
                    "policy.json",
                    "recipes.json",
                    "reports/r1.json",
                    "sessions.json",
                    "sessions/1/settings.json",
                    "timed-approvals.json",
                ],
                "umask {umask}"
            );
        }
    }

    struct Still;

    impl Running for Still {
        fn pid(&self) -> u32 {
            1
        }
        fn exit_code(&mut self) -> Option<i64> {
            None
        }
        fn kill(&mut self) {}
    }

    /// Starts nothing.
    struct NoLaunch;

    impl Launch for NoLaunch {
        fn launch(
            &self,
            _: &Path,
            _: &[String],
            _: &Path,
            _: &[(String, String)],
        ) -> io::Result<Box<dyn Running>> {
            Ok(Box::new(Still))
        }
    }

    #[test]
    #[ignore = "run by the test above, in a child process with its own umask"]
    fn write_with_every_writer() {
        let Some(home) = std::env::var_os(CHILD_HOME).map(PathBuf::from) else {
            return;
        };
        policy::save(&home, &Policy::deny_all()).unwrap();
        let machine = enrollment::MachineRecord {
            machine_id: "machine_1".into(),
            name: "mac".into(),
            enrolled_at_ms: 1,
        };
        enrollment::save_machine(&home, &machine).unwrap();
        let approval = approval_history::Entry {
            at_ms: 1,
            sender_kind: "agent".into(),
            action: "openFile".into(),
            repo: "app".into(),
            choice: "once".into(),
        };
        approval_history::append(&home, approval).unwrap();
        let prompt = missed::Entry {
            command_id: "c1".into(),
            kind: missed::APPROVAL.into(),
            sender: "Duet (connected app)".into(),
            at_ms: 1,
            question: String::new(),
            options: Vec::new(),
            action: "openFile".into(),
            repo: "app".into(),
            state: missed::MISSED.into(),
        };
        missed::Missed::new(home.clone()).add(prompt, None).unwrap();
        let keys = Arc::new(phones::MemorySealKeys::default());
        let paired = phones::Phones::new(
            home.clone(),
            keys,
            Box::new(|| "machine_1".to_owned()),
            None,
        );
        let pairing = phone_crypto::vectors::pairing(0);
        let phone = phones::Phone {
            id: "p1".into(),
            name: "Fold".into(),
            approval_key: phone_crypto::vectors::text(&pairing, "approvalKey").into(),
            lab_key: phone_crypto::vectors::text(&pairing, "labKey").into(),
            paired_at_ms: 1,
            suspended: false,
        };
        paired.add("machine_1", phone, &[0; 32]).unwrap();
        recipes::save(&home, &[], &Policy::deny_all()).unwrap();
        let grant = timed::GrantRequest {
            subject: timed::Subject::Command,
            recipe: None,
            command: "git status",
            key: &"a".repeat(64),
            label: "git status",
            folder: "/Users/someone/app",
            sender_kind: "agent",
            sender_name: "Duet",
            choice: "1d",
        };
        timed::grant(&home, &grant, 1).unwrap();
        let repos = home.parent().unwrap().parent().unwrap().join("Projects");
        fs::create_dir_all(repos.join("app").join(".git")).unwrap();
        let allowed = Policy {
            allowed_folders: vec![repos.clone()],
            ..Policy::deny_all()
        };
        Sessions::new(home.clone(), Box::new(NoLaunch))
            .start_with(
                &allowed,
                repos.join("app").to_str().unwrap(),
                "default",
                Some(Path::new("/usr/local/bin/claude")),
                "0101",
                Some(Path::new("/Users/someone/agent")),
            )
            .unwrap();
        let stored = report::Stored {
            id: "r1".into(),
            title: "t".into(),
            sender_kind: "agent".into(),
            sender_name: "Duet".into(),
            at_ms: 1,
            markdown: "# t".into(),
        };
        report::save(&home, &stored).unwrap();
        let reply = session_inbox::Drop {
            id: 1,
            token: "t".into(),
            text: "done".into(),
        };
        session_inbox::write_drop(&home.join(session_inbox::INBOX_DIR), &reply, 5).unwrap();
        connection::Finished::load(&home).record("c1", "completed");
        ActivityLog::new(&home.join("logs"), 1024, 2).record(&Event::Started);
    }

    #[test]
    fn a_wider_file_is_narrowed_by_the_next_write() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("agent");
        fs::create_dir_all(home.join("logs")).unwrap();
        let log = home.join("logs").join("agent.log");
        for old in [
            home.join(policy::POLICY_FILE),
            home.join("policy.json.tmp"),
            log.clone(),
        ] {
            fs::write(&old, "old").unwrap();
            widen(&old, 0o644);
        }
        widen(&home, 0o755);
        widen(&home.join("logs"), 0o777);

        policy::save(&home, &Policy::deny_all()).unwrap();
        assert_eq!(mode(&home), 0o700);
        assert_eq!(mode(&home.join(policy::POLICY_FILE)), 0o600);

        ActivityLog::new(&home.join("logs"), 1024, 2).record(&Event::Started);
        assert_eq!(mode(&home.join("logs")), 0o700);
        assert_eq!(mode(&log), 0o600);
        // Added to, not written over.
        assert!(fs::read_to_string(&log).unwrap().starts_with("old"));
    }

    #[test]
    fn a_narrower_file_or_folder_is_not_widened() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a");
        write(&file, "one").unwrap();
        widen(&file, 0o400);
        assert!(write(&file, "two").is_err());
        assert!(append(&file).is_err());
        assert_eq!(mode(&file), 0o400);
        assert_eq!(fs::read_to_string(&file).unwrap(), "one");

        let folder = dir.path().join("f");
        make_dir(&folder).unwrap();
        widen(&folder, 0o500);
        make_dir(&folder).unwrap();
        assert_eq!(mode(&folder), 0o500);
        widen(&folder, 0o700);
    }

    #[test]
    fn a_link_is_not_written_through_and_its_target_keeps_its_mode() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        fs::write(&target, "keep").unwrap();
        widen(&target, 0o644);
        let link = dir.path().join("link");
        symlink(&target, &link).unwrap();
        assert!(write(&link, "new").is_err());
        assert!(append(&link).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
        assert_eq!(mode(&target), 0o644);

        let shared = dir.path().join("shared");
        fs::create_dir(&shared).unwrap();
        widen(&shared, 0o755);
        let way = dir.path().join("way");
        symlink(&shared, &way).unwrap();
        make_dir(&way).unwrap();
        assert_eq!(mode(&shared), 0o755);
    }
}
