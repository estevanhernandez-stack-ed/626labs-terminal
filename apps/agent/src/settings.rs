//! The Settings window's data (build plan B7).
//!
//! policy.json changes only here, from the window on this machine. The Lab
//! never writes it. A save checks every folder before anything is written:
//! the same path text rules as a command's path, then the folder must exist,
//! must not be too broad (a drive, the profile or a folder holding it,
//! AppData, a dot folder of the profile, system folders), and must not lead
//! elsewhere through a link.
//!
//! On Unix the folder the disk gives back must also pass the text rules, be
//! on a local file system and not end in a space. What is saved is that
//! resolved folder, on both platforms: it is the folder that is enforced, and
//! it is spelled as the disk spells it, so two spellings of one folder on a
//! disk that ignores case are saved once.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::actions::plain_path;
use crate::policy::{
    self, broad_folder_reason, check_path_text, Loaded, PathKind, Policy, Senders, POLICY_VERSION,
};

/// At most this many allowed folders.
pub const MAX_FOLDERS: usize = 20;

/// What the window shows. camelCase for the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    /// `read`, `createdDefault` or `damaged`.
    pub policy_status: &'static str,
    pub allowed_folders: Vec<String>,
    pub senders: Senders,
}

/// What the window sends to save. camelCase from the window.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChange {
    pub allowed_folders: Vec<String>,
    pub senders: Senders,
}

pub fn view(loaded: &Loaded) -> SettingsView {
    let policy_status = match loaded {
        Loaded::Read(_) => "read",
        Loaded::CreatedDefault(_) => "createdDefault",
        Loaded::Damaged(_) => "damaged",
    };
    SettingsView {
        policy_status,
        allowed_folders: loaded
            .policy()
            .allowed_folders
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        senders: loaded.policy().senders,
    }
}

/// The profile in its resolved form, so it compares with resolved folders.
fn resolved_profile(user_profile: &Path) -> PathBuf {
    fs::canonicalize(user_profile)
        .map(|p| plain_path(&p))
        .unwrap_or_else(|_| user_profile.to_path_buf())
}

/// The Unix rules on the folder the disk gave back. They run before the link
/// rule, so a link to a broad folder is refused as that folder.
#[cfg(unix)]
fn check_resolved(
    resolved: &Path,
    user_profile: &Path,
    local: &dyn Fn(&Path) -> bool,
) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("{}: {why}", resolved.display()));
    let Some(text) = resolved.to_str() else {
        return refuse("the folder cannot be read");
    };
    if let Err(r) = check_path_text(text) {
        return refuse(r.reason());
    }
    if !local(resolved) {
        return refuse(policy::Refusal::NetworkPath.reason());
    }
    // Every save trims the typed text, so such a folder would later be read
    // as its neighbor without the space.
    if text != text.trim_end() {
        return refuse("a folder whose name ends in a space cannot be an allowed folder");
    }
    match broad_folder_reason(resolved, &resolved_profile(user_profile)) {
        Some(reason) => refuse(reason),
        None => Ok(()),
    }
}

/// Checks one folder typed in the window. The reason is shown in the window,
/// on this machine, so it may name the folder.
pub fn check_folder(raw: &str, user_profile: &Path) -> Result<PathBuf, String> {
    check_exact(raw.trim(), user_profile)
}

/// Checks a folder that came from the disk and not from a text box.
#[cfg(windows)]
fn check_found(folder: &Path, user_profile: &Path) -> Result<PathBuf, String> {
    check_folder(&folder.display().to_string(), user_profile)
}

/// Checks a folder that came from the disk and not from a text box. A Mac
/// name may end in a space, and trimming it would check, and allow, another
/// folder than the one in the prompt.
#[cfg(unix)]
fn check_found(folder: &Path, user_profile: &Path) -> Result<PathBuf, String> {
    check_exact(&folder.display().to_string(), user_profile)
}

/// [`check_folder`] on the text as it is.
fn check_exact(raw: &str, user_profile: &Path) -> Result<PathBuf, String> {
    let path = check_path_text(raw).map_err(|r| format!("{raw}: {}", r.reason()))?;
    // Without a last `/` or `.`: either would follow a link, and hide it.
    #[cfg(unix)]
    let path: PathBuf = path.components().collect();
    if path.parent().is_none() {
        return Err(format!(
            "{}: a whole drive cannot be an allowed folder",
            path.display()
        ));
    }
    let meta = fs::metadata(&path)
        .map_err(|_| format!("{}: the folder does not exist", path.display()))?;
    if !meta.is_dir() {
        return Err(format!("{}: this is a file, not a folder", path.display()));
    }
    // A link or junction as the root itself would make "inside" mean
    // somewhere else. Rust reports a junction as a link on Windows.
    let is_link = fs::symlink_metadata(&path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(true);
    let resolved = fs::canonicalize(&path)
        .map(|p| plain_path(&p))
        .map_err(|_| format!("{}: the folder cannot be read", path.display()))?;
    #[cfg(unix)]
    check_resolved(&resolved, user_profile, &policy::on_local_disk)?;
    if is_link {
        return Err(format!(
            "{}: the folder is a link to {}; add that folder instead",
            path.display(),
            resolved.display()
        ));
    }
    // Checked and saved in its resolved form (short 8.3 names expanded,
    // links in parent folders followed), so the folder shown is the folder
    // enforced, and a link cannot dress up a broad folder as a narrow one.
    if let Some(reason) = broad_folder_reason(&resolved, &resolved_profile(user_profile)) {
        return Err(format!("{}: {reason}", resolved.display()));
    }
    Ok(resolved)
}

#[cfg(windows)]
fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_lowercase()
    };
    norm(a) == norm(b)
}

/// Both are resolved folders, so each name is spelled as the disk has it.
#[cfg(unix)]
fn same_path(a: &Path, b: &Path) -> bool {
    a == b
}

/// Checks a change from the window and returns the policy to save.
pub fn checked(change: &SettingsChange, user_profile: &Path) -> Result<Policy, String> {
    if change.allowed_folders.len() > MAX_FOLDERS {
        return Err(format!("at most {MAX_FOLDERS} allowed folders"));
    }
    let mut folders: Vec<PathBuf> = Vec::new();
    for raw in change
        .allowed_folders
        .iter()
        .filter(|r| !r.trim().is_empty())
    {
        let folder = check_folder(raw, user_profile)?;
        if !folders.iter().any(|f| same_path(f, &folder)) {
            folders.push(folder);
        }
    }
    Ok(Policy {
        version: POLICY_VERSION,
        allowed_folders: folders,
        senders: change.senders,
    })
}

/// Checks, saves and returns the new state. Nothing is written on a failure.
pub fn save(home: &Path, change: &SettingsChange, user_profile: &Path) -> Result<Loaded, String> {
    let policy = checked(change, user_profile)?;
    policy::save(home, &policy).map_err(|e| format!("policy.json could not be saved: {e}"))?;
    Ok(Loaded::Read(policy))
}

/// What one Always allow on the approval bar writes to policy.json: a
/// folder (already checked) added to the allowed folders. An action turned
/// off in Settings is never turned on from a prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Grant {
    Folder(PathBuf),
}

/// The folder Always allow would add for a path outside the allowed
/// folders: a file's own folder, or the folder itself. It must pass every
/// check a folder typed in Settings passes, the broad-folder rule included.
/// The error says why, for the prompt.
pub fn folder_grant(path: &Path, kind: PathKind, user_profile: &Path) -> Result<PathBuf, String> {
    let path = plain_path(path);
    let folder = match kind {
        PathKind::File => path
            .parent()
            .map(Path::to_path_buf)
            .ok_or("the file has no folder")?,
        PathKind::Folder => path,
    };
    check_found(&folder, user_profile).map_err(|e| {
        // The prompt names the folder already; keep the rule only.
        e.split_once(": ").map(|(_, r)| r.to_owned()).unwrap_or(e)
    })
}

/// Applies Always allow grants to the policy and saves it. Each folder is
/// checked again at save time. Nothing is written on a failure.
pub fn grant(
    home: &Path,
    current: &Policy,
    grants: &[Grant],
    user_profile: &Path,
) -> Result<Loaded, String> {
    let mut p = current.clone();
    for g in grants {
        match g {
            Grant::Folder(folder) => {
                let folder = check_found(folder, user_profile)?;
                if !p.allowed_folders.iter().any(|f| same_path(f, &folder)) {
                    if p.allowed_folders.len() >= MAX_FOLDERS {
                        return Err(format!("at most {MAX_FOLDERS} allowed folders"));
                    }
                    p.allowed_folders.push(folder);
                }
            }
        }
    }
    policy::save(home, &p).map_err(|e| format!("policy.json could not be saved: {e}"))?;
    Ok(Loaded::Read(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::ActionSet;

    /// A profile that holds none of the test folders.
    const PROFILE: &str = r"C:\Users\nobody-626";

    fn profile() -> &'static Path {
        Path::new(PROFILE)
    }

    fn change(folders: &[&str]) -> SettingsChange {
        SettingsChange {
            allowed_folders: folders.iter().map(|s| (*s).to_owned()).collect(),
            senders: Senders {
                connected_apps: ActionSet::NONE,
                agent_keys: ActionSet::ALL,
            },
        }
    }

    fn save_in(home: &Path, change: &SettingsChange) -> Result<Loaded, String> {
        save(home, change, profile())
    }

    #[cfg(windows)]
    #[test]
    fn a_grant_adds_the_folder_once_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("Work");
        fs::create_dir_all(&work).unwrap();
        fs::write(work.join("a.md"), "x").unwrap();
        let folder = folder_grant(&work.join("a.md"), PathKind::File, profile()).unwrap();
        assert!(folder.ends_with("Work"));
        let start = Policy::deny_all();
        let grants = [Grant::Folder(folder.clone()), Grant::Folder(folder.clone())];
        let saved = grant(dir.path(), &start, &grants, profile()).unwrap();
        let p = saved.policy();
        assert_eq!(p.allowed_folders, vec![folder]);
        assert_eq!(p.senders, start.senders);
        assert_eq!(policy::load_or_create(dir.path(), dir.path()), saved);
    }

    #[cfg(windows)]
    #[test]
    fn a_broad_folder_is_never_a_grant() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("someone");
        fs::create_dir_all(&profile).unwrap();
        fs::write(profile.join("notes.md"), "x").unwrap();
        let err = folder_grant(&profile.join("notes.md"), PathKind::File, &profile).unwrap_err();
        assert!(err.contains("profile"), "{err}");
        // Even if asked directly, the save refuses it and writes nothing.
        let home = dir.path().join("home");
        let out = grant(
            &home,
            &Policy::deny_all(),
            &[Grant::Folder(profile.clone())],
            &profile,
        );
        assert!(out.is_err());
        assert!(!home.join(policy::POLICY_FILE).exists());
    }

    #[cfg(windows)]
    #[test]
    fn refuses_the_profile_and_its_broad_folders() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("someone");
        for sub in ["Projects", "AppData\\Local", ".ssh"] {
            fs::create_dir_all(profile.join(sub)).unwrap();
        }
        let ok = check_folder(&profile.join("Projects").display().to_string(), &profile);
        assert!(ok.is_ok(), "{ok:?}");
        for bad in [
            profile.clone(),
            dir.path().to_path_buf(),
            profile.join("AppData").join("Local"),
            profile.join(".ssh"),
        ] {
            let err = check_folder(&bad.display().to_string(), &profile).unwrap_err();
            assert!(err.contains("cannot") || err.contains("profile"), "{err}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn saves_checked_folders_and_the_sender_table() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("Projects");
        fs::create_dir_all(&a).unwrap();
        let a_text = a.display().to_string();
        let upper = a_text.to_uppercase();
        let loaded = save_in(dir.path(), &change(&[&a_text, &upper, "  "])).unwrap();
        let p = loaded.policy();
        // Duplicates (case-insensitive) and blank lines are dropped.
        assert_eq!(p.allowed_folders.len(), 1);
        assert_eq!(p.senders.connected_apps, ActionSet::NONE);
        // Reloading reads what was saved.
        let again = policy::load_or_create(dir.path(), dir.path());
        assert_eq!(again, Loaded::Read(p.clone()));
        let text = fs::read_to_string(dir.path().join(policy::POLICY_FILE)).unwrap();
        assert!(text.contains("allowedFolders") && text.contains("connectedApps"));
    }

    #[cfg(windows)]
    #[test]
    fn refuses_bad_folders_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "x").unwrap();
        let missing = dir.path().join("missing");
        for bad in [
            r"\\host\share".to_owned(),
            r"\\?\C:\Users".to_owned(),
            "relative".to_owned(),
            "C:\\".to_owned(),
            file.display().to_string(),
            missing.display().to_string(),
            format!("{}\\..\\x", dir.path().display()),
        ] {
            assert!(save_in(dir.path(), &change(&[&bad])).is_err(), "{bad}");
        }
        assert!(!dir.path().join(policy::POLICY_FILE).exists());
    }

    #[cfg(windows)]
    #[test]
    fn refuses_a_junction_as_an_allowed_folder() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real");
        fs::create_dir_all(&target).unwrap();
        let link = dir.path().join("link");
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !ok {
            return;
        }
        let err = check_folder(&link.display().to_string(), profile()).unwrap_err();
        assert!(err.contains("link"), "{err}");
    }

    #[cfg(windows)]
    #[test]
    fn a_short_8_3_name_is_accepted_and_saved_resolved() {
        let dir = tempfile::tempdir().unwrap();
        let long = dir.path().join("A Long Folder Name");
        fs::create_dir_all(&long).unwrap();
        // Ask Windows for the short name; skip where 8.3 names are off.
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("cmd")
            .raw_arg(format!(
                "/C for %I in (\"{}\") do @echo %~sI",
                long.display()
            ))
            .output()
            .unwrap();
        let short = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if short.is_empty() || !short.contains('~') {
            eprintln!("8.3 names are off here; skipped");
            return;
        }
        eprintln!("short name: {short}");
        let saved = check_folder(&short, profile()).unwrap();
        assert!(saved.to_string_lossy().ends_with("A Long Folder Name"));
    }

    #[test]
    fn caps_the_number_of_folders() {
        let dir = tempfile::tempdir().unwrap();
        let one = dir.path().display().to_string();
        let many: Vec<&str> = std::iter::repeat_n(one.as_str(), MAX_FOLDERS + 1).collect();
        assert!(save_in(dir.path(), &change(&many)).is_err());
    }

    #[test]
    fn the_view_names_the_load_status() {
        let p = Policy::deny_all();
        assert_eq!(view(&Loaded::Damaged(p.clone())).policy_status, "damaged");
        assert_eq!(view(&Loaded::Read(p.clone())).policy_status, "read");
        assert_eq!(
            view(&Loaded::CreatedDefault(p)).policy_status,
            "createdDefault"
        );
    }

    #[cfg(unix)]
    mod unix {
        use super::*;
        use crate::policy::{Placed, Refusal};
        use std::os::unix::fs::symlink;

        /// A home that holds none of the test folders.
        fn profile() -> &'static Path {
            Path::new("/Users/nobody-626")
        }

        fn save_in(home: &Path, change: &SettingsChange) -> Result<Loaded, String> {
            save(home, change, profile())
        }

        /// A temporary folder that may be an allowed folder. The system's own
        /// temporary folder is under `/private`, which is refused, so this one
        /// is beside the test program in the build folder.
        fn temp() -> (tempfile::TempDir, PathBuf) {
            let exe = std::env::current_exe().unwrap();
            let dir = tempfile::Builder::new()
                .prefix("626labs-settings-")
                .tempdir_in(exe.parent().unwrap())
                .unwrap();
            let real = fs::canonicalize(dir.path()).unwrap();
            (dir, real)
        }

        fn text(p: &Path) -> String {
            p.to_str().unwrap().to_owned()
        }

        fn refusal(path: &Path, home: &Path) -> String {
            check_folder(&text(path), home).unwrap_err()
        }

        #[test]
        fn a_grant_adds_the_folder_once_and_nothing_else() {
            let (_dir, base) = temp();
            let work = base.join("Work");
            fs::create_dir_all(&work).unwrap();
            fs::write(work.join("a.md"), "x").unwrap();
            let folder = folder_grant(&work.join("a.md"), PathKind::File, profile()).unwrap();
            assert_eq!(folder, work);
            let start = Policy::deny_all();
            let grants = [Grant::Folder(folder.clone()), Grant::Folder(folder.clone())];
            let home = base.join("home");
            let saved = grant(&home, &start, &grants, profile()).unwrap();
            assert_eq!(saved.policy().allowed_folders, vec![folder]);
            assert_eq!(saved.policy().senders, start.senders);
            assert_eq!(policy::load_or_create(&home, &base), saved);
        }

        #[test]
        fn a_broad_folder_is_never_a_grant() {
            let (_dir, base) = temp();
            let me = base.join("someone");
            fs::create_dir_all(&me).unwrap();
            fs::write(me.join("notes.md"), "x").unwrap();
            let err = folder_grant(&me.join("notes.md"), PathKind::File, &me).unwrap_err();
            assert!(err.contains("home folder"), "{err}");
            // Even if asked directly, the save refuses it and writes nothing.
            let home = base.join("home");
            let out = grant(
                &home,
                &Policy::deny_all(),
                &[Grant::Folder(me.clone())],
                &me,
            );
            assert!(out.is_err());
            assert!(!home.join(policy::POLICY_FILE).exists());
        }

        #[test]
        fn refuses_the_home_folder_and_its_broad_folders() {
            let (_dir, base) = temp();
            let me = base.join("someone");
            for sub in ["Projects", "Documents", "Library/Caches", ".ssh"] {
                fs::create_dir_all(me.join(sub)).unwrap();
            }
            for fine in ["Projects", "Documents"] {
                assert_eq!(check_folder(&text(&me.join(fine)), &me), Ok(me.join(fine)));
            }
            for (bad, why) in [
                (me.clone(), "home folder"),
                (base.clone(), "home folder"),
                (me.join("Library"), "Library"),
                (me.join("Library/Caches"), "Library"),
                (me.join(".ssh"), "dot folders"),
                (PathBuf::from("/"), "whole drive"),
                (PathBuf::from("/usr/local"), "system"),
                (PathBuf::from("/private/var"), "system"),
                (PathBuf::from("/Applications"), "system"),
                (PathBuf::from("/Volumes"), "every mounted disk"),
            ] {
                let err = refusal(&bad, &me);
                assert!(err.contains(why), "{bad:?}: {err}");
            }
        }

        #[test]
        fn saves_the_resolved_folders_lists_them_and_removes_them() {
            let (_dir, base) = temp();
            let a = base.join("Projects");
            let b = base.join("Work");
            fs::create_dir_all(&a).unwrap();
            fs::create_dir_all(&b).unwrap();
            let home = base.join("home");
            let spelled = format!("  {}/./  ", text(&a));
            let shouted = text(&base.join("PROJECTS"));
            let ignores_case = Path::new(&shouted).exists();
            let mut typed = vec![text(&a), spelled, "  ".to_owned(), text(&b)];
            if ignores_case {
                typed.push(shouted);
            }
            let typed: Vec<&str> = typed.iter().map(String::as_str).collect();
            let loaded = save_in(&home, &change(&typed)).unwrap();
            assert_eq!(loaded.policy().allowed_folders, vec![a.clone(), b.clone()]);
            assert_eq!(loaded.policy().senders.connected_apps, ActionSet::NONE);
            assert_eq!(view(&loaded).allowed_folders, vec![text(&a), text(&b)]);
            assert_eq!(policy::load_or_create(&home, &base), loaded);

            let one = save_in(&home, &change(&[&text(&b)])).unwrap();
            assert_eq!(one.policy().allowed_folders, vec![b]);
            let none = save_in(&home, &change(&[])).unwrap();
            assert!(none.policy().allowed_folders.is_empty());
            assert_eq!(policy::load_or_create(&home, &base), none);
        }

        #[test]
        fn a_saved_folder_is_what_a_command_may_touch() {
            let (_dir, base) = temp();
            let work = base.join("Work");
            fs::create_dir_all(&work).unwrap();
            fs::write(work.join("a.md"), "x").unwrap();
            let home = base.join("home");
            let before = Policy::default_for(&base);
            let file = text(&work.join("a.md"));
            assert_eq!(
                before.check_path(&file, PathKind::File),
                Err(Refusal::OutsideAllowedFolders)
            );
            let saved = save_in(&home, &change(&[&text(&work)])).unwrap();
            assert_eq!(
                saved.policy().place_path(&file, PathKind::File),
                Ok(Placed::Inside(work.join("a.md")))
            );
        }

        #[test]
        fn refuses_bad_text_missing_folders_and_files_and_writes_nothing() {
            let (_dir, base) = temp();
            let file = base.join("a.txt");
            fs::write(&file, "x").unwrap();
            let home = base.join("home");
            for (bad, why) in [
                ("//host/share".to_owned(), "network"),
                ("/dev/fd".to_owned(), "device"),
                // Would name the whole disk, or a dot folder, past every rule.
                ("/.nofollow".to_owned(), "device"),
                (format!("/.nofollow{}", text(&base)), "device"),
                ("relative".to_owned(), "absolute"),
                ("~/Projects".to_owned(), "absolute"),
                (format!("{}/../x", text(&base)), ".."),
                (format!("{}/a\u{7}b", text(&base)), "control"),
                (text(&file), "not a folder"),
                (text(&base.join("missing")), "does not exist"),
            ] {
                let err = save_in(&home, &change(&[&bad])).unwrap_err();
                assert!(err.contains(why), "{bad:?}: {err}");
            }
            assert!(!home.exists());
        }

        #[test]
        fn refuses_a_link_as_an_allowed_folder() {
            let (_dir, base) = temp();
            let target = base.join("real");
            fs::create_dir_all(target.join("sub")).unwrap();
            let link = base.join("link");
            symlink(&target, &link).unwrap();
            // A last `/` or `.` follows the link, and must not hide it.
            for tail in ["", "/", "/.", "/./"] {
                let err = check_folder(&format!("{}{tail}", text(&link)), profile()).unwrap_err();
                assert!(
                    err.contains("is a link to") && err.contains(&text(&target)),
                    "{tail}: {err}"
                );
            }
            // A link above the folder is followed, and the target is saved.
            assert_eq!(
                check_folder(&text(&link.join("sub")), profile()),
                Ok(target.join("sub"))
            );
        }

        #[test]
        fn a_link_to_a_broad_folder_is_refused_as_that_folder() {
            let (_dir, base) = temp();
            let me = base.join("someone");
            fs::create_dir_all(me.join(".ssh/keys")).unwrap();
            let way = base.join("way");
            fs::create_dir_all(&way).unwrap();
            for (name, to, why) in [
                ("ssh", me.join(".ssh"), "dot folders"),
                ("home", me.clone(), "home folder"),
                ("disk", PathBuf::from("/"), "whole disk"),
                ("temp", PathBuf::from("/tmp"), "system"),
                ("apps", PathBuf::from("/Applications"), "system"),
            ] {
                symlink(&to, way.join(name)).unwrap();
                let err = refusal(&way.join(name), &me);
                assert!(err.contains(why), "{name}: {err}");
            }
            // Through a link above it, too.
            let err = refusal(&way.join("home/.ssh/keys"), &me);
            assert!(err.contains("dot folders"), "{err}");
        }

        #[test]
        fn a_broad_folder_typed_in_another_case_is_still_refused() {
            let (_dir, base) = temp();
            let me = base.join("someone");
            fs::create_dir_all(me.join("Library")).unwrap();
            if !base.join("SOMEONE").exists() {
                return;
            }
            // The disk gives its own spelling back, so the rules see it.
            for (typed, why) in [
                (base.join("SOMEONE"), "home folder"),
                (base.join("Someone/library"), "Library"),
                (PathBuf::from("/applications"), "system"),
                (PathBuf::from("/PRIVATE/VAR"), "system"),
            ] {
                let err = refusal(&typed, &me);
                assert!(err.contains(why), "{typed:?}: {err}");
            }
        }

        #[test]
        fn a_folder_on_a_file_system_that_is_not_local_is_refused() {
            let (_dir, base) = temp();
            let err = check_resolved(&base, profile(), &|_| false).unwrap_err();
            assert!(err.ends_with(Refusal::NetworkPath.reason()), "{err}");
            assert_eq!(check_resolved(&base, profile(), &|_| true), Ok(()));
        }

        #[test]
        fn a_folder_whose_name_ends_in_a_space_is_never_allowed() {
            let (_dir, base) = temp();
            let plain = base.join("work");
            let spaced = base.join("work ");
            fs::create_dir_all(&plain).unwrap();
            fs::create_dir_all(&spaced).unwrap();
            fs::write(spaced.join("a.md"), "x").unwrap();
            // Always allow must not add the neighbor without the space.
            let err = folder_grant(&spaced.join("a.md"), PathKind::File, profile()).unwrap_err();
            assert!(err.contains("space"), "{err}");
            let home = base.join("home");
            let grants = [Grant::Folder(spaced)];
            assert!(grant(&home, &Policy::deny_all(), &grants, profile()).is_err());
            assert!(!home.exists());
        }
    }
}
