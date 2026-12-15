//! The Settings window's data (build plan B7).
//!
//! policy.json changes only here, from the window on this machine. The Lab
//! never writes it. A save checks every folder before anything is written:
//! the same path text rules as a command's path, then the folder must exist,
//! must not be too broad (a drive, the profile or a folder holding it,
//! AppData, a dot folder of the profile, system folders), and must not lead
//! elsewhere through a link.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::actions::plain_path;
use crate::activity_log::CommandKind;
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

/// Checks one folder typed in the window. The reason is shown in the window,
/// on this machine, so it may name the folder.
pub fn check_folder(raw: &str, user_profile: &Path) -> Result<PathBuf, String> {
    let path =
        check_path_text(raw.trim()).map_err(|r| format!("{}: {}", raw.trim(), r.reason()))?;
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

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_lowercase()
    };
    norm(a) == norm(b)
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

/// What one Always allow on the approval bar writes to policy.json.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Grant {
    /// Turn this action on for this Lab-stamped sender kind.
    Action {
        lab_sender_kind: String,
        action: CommandKind,
    },
    /// Add this folder (already checked) to the allowed folders.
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
    check_folder(&folder.display().to_string(), user_profile).map_err(|e| {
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
            Grant::Action {
                lab_sender_kind,
                action,
            } => {
                if !p.allow_action(lab_sender_kind, *action) {
                    return Err("that sender kind or action cannot be allowed".to_owned());
                }
            }
            Grant::Folder(folder) => {
                let folder = check_folder(&folder.display().to_string(), user_profile)?;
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

    #[test]
    fn a_grant_adds_the_folder_once_and_turns_on_one_action() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("Work");
        fs::create_dir_all(&work).unwrap();
        fs::write(work.join("a.md"), "x").unwrap();
        let folder = folder_grant(&work.join("a.md"), PathKind::File, profile()).unwrap();
        assert!(folder.ends_with("Work"));
        let start = Policy::deny_all();
        let grants = [
            Grant::Folder(folder.clone()),
            Grant::Folder(folder.clone()),
            Grant::Action {
                lab_sender_kind: "agent".into(),
                action: CommandKind::OpenFile,
            },
        ];
        let saved = grant(dir.path(), &start, &grants, profile()).unwrap();
        let p = saved.policy();
        assert_eq!(p.allowed_folders, vec![folder]);
        assert!(p.senders.agent_keys.open_file);
        assert!(!p.senders.connected_apps.open_file);
        assert!(!p.senders.agent_keys.open_terminal);
        assert_eq!(policy::load_or_create(dir.path(), dir.path()), saved);
    }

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
}
