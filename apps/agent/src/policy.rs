//! The local policy: which senders may run which actions, and in which folders.
//!
//! `policy.json` lives in the Agent's home folder. It changes only from the
//! Settings window; the Lab cannot widen it. Defaults follow the scope's
//! table: Claude Duet (and other connected apps) and your agent keys may each
//! show a notification, ask a question, open a file and open a terminal.
//! Allowed folders start as `<profile>\Projects`.
//!
//! Path checks run in two stages. The text of the path is checked first, with
//! no filesystem access: network (UNC), `\\?\` and `\\.\` device paths,
//! reserved device names, alternate data streams, `..`, relative paths and
//! anything not under an allowed folder are refused there. Only then is the
//! path resolved on disk, and a path whose symlinks or junctions lead outside
//! every allowed folder is refused.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};

use serde::{Deserialize, Serialize};

use crate::activity_log::CommandKind;

/// The file name in the Agent's home folder.
pub const POLICY_FILE: &str = "policy.json";
/// The current policy format. Version 2 added `proposeCommand` and
/// `runRecipe`. A version 1 file still loads: [`load_or_create`] reads it as
/// version 2 with both switches on, and leaves the file alone until Settings
/// saves.
pub const POLICY_VERSION: u32 = 2;
/// The oldest format that still loads.
const OLDEST_VERSION: u32 = 1;
const MAX_PATH_CHARS: usize = 1024;

/// Which of the seven actions a sender kind may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionSet {
    pub show_notification: bool,
    pub ask_user: bool,
    pub open_file: bool,
    pub open_terminal: bool,
    /// Added in 0.3.0. A policy.json written before has no field: on, since
    /// a report only shows text (report viewer spec, decision 2).
    #[serde(default = "on")]
    pub show_report: bool,
    /// Added in policy version 2. An older file has no field: on. Each run
    /// still waits for a person at this machine, unless a timed approval
    /// covers it.
    #[serde(default = "on")]
    pub propose_command: bool,
    /// Added in policy version 2, same default.
    #[serde(default = "on")]
    pub run_recipe: bool,
}

fn on() -> bool {
    true
}

impl ActionSet {
    pub const ALL: Self = Self {
        show_notification: true,
        ask_user: true,
        open_file: true,
        open_terminal: true,
        show_report: true,
        propose_command: true,
        run_recipe: true,
    };
    pub const NONE: Self = Self {
        show_notification: false,
        ask_user: false,
        open_file: false,
        open_terminal: false,
        show_report: false,
        propose_command: false,
        run_recipe: false,
    };

    fn allows(&self, kind: CommandKind) -> bool {
        match kind {
            CommandKind::ShowNotification => self.show_notification,
            CommandKind::AskUser => self.ask_user,
            CommandKind::OpenFile => self.open_file,
            CommandKind::OpenTerminal => self.open_terminal,
            CommandKind::ShowReport => self.show_report,
            CommandKind::ProposeCommand => self.propose_command,
            CommandKind::RunRecipe => self.run_recipe,
            CommandKind::Other => false,
        }
    }
}

/// The sender kinds the policy covers, keyed by how the Lab stamps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Senders {
    /// Lab stamp `oauth`: Claude Duet and any other connected app.
    pub connected_apps: ActionSet,
    /// Lab stamp `agent`: your agent keys (Claude Code, the bridge).
    pub agent_keys: ActionSet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    pub version: u32,
    pub allowed_folders: Vec<PathBuf>,
    pub senders: Senders,
}

/// Why the Agent refused. The text goes back to the Lab as the refusal reason,
/// so it names the rule and never echoes the path or payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    UnknownSender,
    ActionOff,
    UnknownAction,
    EmptyPath,
    PathTooLong,
    ControlCharacters,
    NetworkPath,
    DevicePath,
    ReservedName,
    AlternateStream,
    ParentReference,
    NotAbsolute,
    OutsideAllowedFolders,
    ResolvesOutside,
    NotFound,
    WrongKind,
}

impl Refusal {
    pub fn reason(&self) -> &'static str {
        match self {
            Self::UnknownSender => "the sender kind is not in this machine's policy",
            Self::ActionOff => "this machine's policy turns that action off for this sender",
            Self::UnknownAction => "the Agent does not run that command",
            Self::EmptyPath => "the path is empty",
            Self::PathTooLong => "the path is too long",
            Self::ControlCharacters => "the path holds control characters",
            Self::NetworkPath => "network paths are refused",
            Self::DevicePath => "device paths are refused",
            Self::ReservedName => "the path names a reserved device",
            Self::AlternateStream => "alternate data streams are refused",
            Self::ParentReference => "paths with .. are refused",
            Self::NotAbsolute => "the path is not an absolute local path",
            Self::OutsideAllowedFolders => "the path is outside the allowed folders",
            Self::ResolvesOutside => "the path leads outside the allowed folders through a link",
            Self::NotFound => "the path does not exist",
            Self::WrongKind => "the path is not the expected kind (file or folder)",
        }
    }
}

/// Where a checked path stands against the allowed folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placed {
    /// Inside an allowed folder. Runs with no prompt.
    Inside(PathBuf),
    /// A real local path of the right kind, outside every allowed folder.
    /// Only the approval bar can let it run.
    Outside(PathBuf),
}

/// What a command's path must be on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    File,
    Folder,
}

impl Policy {
    /// The scope table's starting point, with `<profile>\Projects` allowed.
    pub fn default_for(user_profile: &Path) -> Self {
        Self {
            version: POLICY_VERSION,
            allowed_folders: vec![user_profile.join("Projects")],
            senders: Senders {
                connected_apps: ActionSet::ALL,
                agent_keys: ActionSet::ALL,
            },
        }
    }

    /// Nothing allowed. Used when policy.json exists but cannot be read, so a
    /// damaged file never widens what runs.
    pub fn deny_all() -> Self {
        Self {
            version: POLICY_VERSION,
            allowed_folders: Vec::new(),
            senders: Senders {
                connected_apps: ActionSet::NONE,
                agent_keys: ActionSet::NONE,
            },
        }
    }

    /// May a sender of this Lab-stamped kind run this action?
    pub fn check_sender(&self, lab_sender_kind: &str, action: CommandKind) -> Result<(), Refusal> {
        self.check_known(lab_sender_kind, action)?;
        self.check_action(lab_sender_kind, action)
    }

    /// The first check, before any argument is read: the action is one the
    /// Agent runs and the stamped sender kind is in the policy. No prompt can
    /// open either.
    pub fn check_known(&self, lab_sender_kind: &str, action: CommandKind) -> Result<(), Refusal> {
        if action == CommandKind::Other {
            return Err(Refusal::UnknownAction);
        }
        self.actions_for(lab_sender_kind)
            .map(|_| ())
            .ok_or(Refusal::UnknownSender)
    }

    /// Is the action on for this sender kind? Off is final: no prompt.
    pub fn check_action(&self, lab_sender_kind: &str, action: CommandKind) -> Result<(), Refusal> {
        let set = self
            .actions_for(lab_sender_kind)
            .ok_or(Refusal::UnknownSender)?;
        if set.allows(action) {
            Ok(())
        } else {
            Err(Refusal::ActionOff)
        }
    }

    fn actions_for(&self, lab_sender_kind: &str) -> Option<&ActionSet> {
        match lab_sender_kind {
            "oauth" => Some(&self.senders.connected_apps),
            "agent" => Some(&self.senders.agent_keys),
            _ => None,
        }
    }

    /// Like [`Policy::check_path`], but a real path outside every allowed
    /// folder comes back as [`Placed::Outside`] instead of a refusal, for
    /// the approval bar. Every other refusal stays: the text checks run
    /// first with no disk access, a path inside an allowed folder that leads
    /// out through a link is refused, and the path must exist and be the
    /// right kind.
    ///
    /// A path whose text is outside but whose resolved form is inside an
    /// allowed folder (an 8.3 short name such as `C:\Users\RUNNER~1`, or a
    /// link from outside into an allowed folder) is [`Placed::Inside`]: what
    /// gets opened is the resolved path, and it is inside.
    pub fn place_path(&self, raw: &str, kind: PathKind) -> Result<Placed, Refusal> {
        match self.check_path(raw, kind) {
            Ok(p) => Ok(Placed::Inside(p)),
            Err(Refusal::OutsideAllowedFolders) => {
                let path = check_path_text(raw)?;
                let resolved = fs::canonicalize(&path).map_err(|_| Refusal::NotFound)?;
                let meta = fs::metadata(&resolved).map_err(|_| Refusal::NotFound)?;
                let ok = match kind {
                    PathKind::File => meta.is_file(),
                    PathKind::Folder => meta.is_dir(),
                };
                if !ok {
                    return Err(Refusal::WrongKind);
                }
                let inside = self.allowed_folders.iter().any(|root| {
                    fs::canonicalize(root)
                        .map(|r| lexically_within(&resolved, &r))
                        .unwrap_or(false)
                });
                Ok(if inside {
                    Placed::Inside(resolved)
                } else {
                    Placed::Outside(resolved)
                })
            }
            Err(r) => Err(r),
        }
    }

    /// Checks a path from the Lab and returns its resolved form. The text is
    /// checked before any filesystem access.
    pub fn check_path(&self, raw: &str, kind: PathKind) -> Result<PathBuf, Refusal> {
        let path = check_path_text(raw)?;
        if !self
            .allowed_folders
            .iter()
            .any(|root| lexically_within(&path, root))
        {
            return Err(Refusal::OutsideAllowedFolders);
        }
        // Only now touch the disk: resolve links and junctions.
        let resolved = fs::canonicalize(&path).map_err(|_| Refusal::NotFound)?;
        let inside = self.allowed_folders.iter().any(|root| {
            fs::canonicalize(root)
                .map(|r| lexically_within(&resolved, &r))
                .unwrap_or(false)
        });
        if !inside {
            return Err(Refusal::ResolvesOutside);
        }
        let meta = fs::metadata(&resolved).map_err(|_| Refusal::NotFound)?;
        let ok = match kind {
            PathKind::File => meta.is_file(),
            PathKind::Folder => meta.is_dir(),
        };
        if ok {
            Ok(resolved)
        } else {
            Err(Refusal::WrongKind)
        }
    }
}

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn is_reserved(component: &str) -> bool {
    let stem = component.split('.').next().unwrap_or("");
    let stem = stem.trim_end_matches([' ', '.']);
    RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem))
}

/// The text-only checks. No filesystem access.
pub fn check_path_text(raw: &str) -> Result<PathBuf, Refusal> {
    if raw.trim().is_empty() {
        return Err(Refusal::EmptyPath);
    }
    if raw.chars().count() > MAX_PATH_CHARS {
        return Err(Refusal::PathTooLong);
    }
    if raw.chars().any(|c| c.is_control()) {
        return Err(Refusal::ControlCharacters);
    }
    let unified = raw.replace('/', "\\");
    if unified.starts_with("\\\\?\\")
        || unified.starts_with("\\\\.\\")
        || unified.starts_with("\\??\\")
    {
        return Err(Refusal::DevicePath);
    }
    if unified.starts_with("\\\\") {
        return Err(Refusal::NetworkPath);
    }
    // A local absolute path: a drive letter, a colon, then a separator.
    let bytes = unified.as_bytes();
    if !(bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\')
    {
        return Err(Refusal::NotAbsolute);
    }
    let rest = &unified[3..];
    for part in rest.split('\\').filter(|p| !p.is_empty()) {
        if part == ".." {
            return Err(Refusal::ParentReference);
        }
        if part.contains(':') {
            return Err(Refusal::AlternateStream);
        }
        if is_reserved(part) {
            return Err(Refusal::ReservedName);
        }
    }
    Ok(PathBuf::from(unified))
}

/// Compares the parts as Windows does: drive and names without regard to case,
/// and `\\?\C:\` the same as `C:\`.
fn normalized_parts(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|c| match c {
            Component::Prefix(p) => match p.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                    Some(format!("{}:", (d as char).to_ascii_uppercase()))
                }
                _ => Some(p.as_os_str().to_string_lossy().to_uppercase()),
            },
            Component::RootDir | Component::CurDir => None,
            Component::ParentDir => Some("..".to_owned()),
            Component::Normal(s) => Some(s.to_string_lossy().to_uppercase()),
        })
        .collect()
}

fn lexically_within(path: &Path, root: &Path) -> bool {
    let p = normalized_parts(path);
    let r = normalized_parts(root);
    !r.is_empty() && p.len() >= r.len() && p[..r.len()] == r[..]
}

/// Folders under a drive that hold the system or installed programs.
const SYSTEM_FOLDERS: [&str; 4] = [
    "WINDOWS",
    "PROGRAM FILES",
    "PROGRAM FILES (X86)",
    "PROGRAMDATA",
];

/// Why a folder is too broad to be an allowed folder, or `None` when it is
/// fine. One click must never open a whole profile: the profile itself, a
/// folder that holds it, anything in AppData or in a dot folder of the
/// profile (`.ssh`, `.aws`, `.626labs`), a whole drive, and the system and
/// program folders. Both paths should be resolved (canonical) forms.
pub fn broad_folder_reason(folder: &Path, user_profile: &Path) -> Option<&'static str> {
    let f = normalized_parts(folder);
    let profile = normalized_parts(user_profile);
    if f.len() <= 1 {
        return Some("a whole drive cannot be an allowed folder");
    }
    if f.get(1)
        .is_some_and(|top| SYSTEM_FOLDERS.contains(&top.as_str()))
    {
        return Some("system and program folders cannot be allowed folders");
    }
    if !profile.is_empty() && lexically_within(user_profile, folder) {
        return Some("this is your whole profile, or a folder that holds it");
    }
    if lexically_within(folder, user_profile) {
        if let Some(first) = f.get(profile.len()) {
            if first == "APPDATA" {
                return Some("folders in AppData cannot be allowed folders");
            }
            if first.starts_with('.') {
                return Some("hidden dot folders in your profile cannot be allowed folders");
            }
        }
    }
    None
}

/// What loading found. The status line says which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded {
    Read(Policy),
    CreatedDefault(Policy),
    Damaged(Policy),
}

impl Loaded {
    pub fn policy(&self) -> &Policy {
        match self {
            Self::Read(p) | Self::CreatedDefault(p) | Self::Damaged(p) => p,
        }
    }
}

/// Reads policy.json. A missing file gets the defaults, written out. A file
/// that cannot be read or parsed gives deny-all and is left as it is.
pub fn load_or_create(home: &Path, user_profile: &Path) -> Loaded {
    let file = home.join(POLICY_FILE);
    match fs::read_to_string(&file) {
        Ok(text) => match serde_json::from_str::<Policy>(&text) {
            Ok(mut p) if (OLDEST_VERSION..=POLICY_VERSION).contains(&p.version) => {
                // An older file reads as the current format, with the new
                // switches on (their serde default). It is not rewritten
                // here: only a save from Settings writes it.
                p.version = POLICY_VERSION;
                Loaded::Read(p)
            }
            _ => Loaded::Damaged(Policy::deny_all()),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let p = Policy::default_for(user_profile);
            let _ = save(home, &p);
            Loaded::CreatedDefault(p)
        }
        Err(_) => Loaded::Damaged(Policy::deny_all()),
    }
}

/// Writes policy.json through a temp file and a rename, so a crash never
/// leaves half a file.
pub fn save(home: &Path, policy: &Policy) -> io::Result<()> {
    fs::create_dir_all(home)?;
    let tmp = home.join("policy.json.tmp");
    let text = serde_json::to_string_pretty(policy).map_err(io::Error::other)?;
    fs::write(&tmp, text)?;
    fs::rename(&tmp, home.join(POLICY_FILE))
}

#[cfg(test)]
// Off Windows the helpers of the Windows-only tests are unused until item 11
// of the macOS port list.
#[cfg_attr(not(windows), allow(dead_code, unused_imports))]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("626labs-policy-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn policy_with(folder: &Path) -> Policy {
        Policy {
            allowed_folders: vec![folder.to_path_buf()],
            ..Policy::default_for(Path::new(r"C:\Users\someone"))
        }
    }

    #[cfg(windows)] // mac-port item 11: Windows path form
    #[test]
    fn place_path_marks_outside_and_keeps_every_other_refusal() {
        let dir = temp("place");
        let inside = dir.join("Projects");
        let outside = dir.join("Elsewhere");
        fs::create_dir_all(&inside).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(inside.join("a.md"), "x").unwrap();
        fs::write(outside.join("b.md"), "x").unwrap();
        let p = policy_with(&inside);
        let text = |p: &Path| p.display().to_string();
        assert!(matches!(
            p.place_path(&text(&inside.join("a.md")), PathKind::File),
            Ok(Placed::Inside(_))
        ));
        match p.place_path(&text(&outside.join("b.md")), PathKind::File) {
            Ok(Placed::Outside(r)) => assert!(r.ends_with("b.md")),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            p.place_path(&text(&outside), PathKind::File),
            Err(Refusal::WrongKind)
        );
        assert_eq!(
            p.place_path(&text(&outside.join("none.md")), PathKind::File),
            Err(Refusal::NotFound)
        );
        for bad in [
            r"\\host\share\x.md",
            r"\\?\C:\x.md",
            r"C:\a\..\b.md",
            "x.md",
        ] {
            assert!(p.place_path(bad, PathKind::File).is_err(), "{bad}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)] // mac-port item 11: needs cmd mklink
    #[test]
    fn a_link_from_outside_into_an_allowed_folder_is_inside() {
        let dir = temp("into");
        let inside = dir.join("Projects");
        fs::create_dir_all(&inside).unwrap();
        fs::write(inside.join("a.md"), "x").unwrap();
        let link = dir.join("Shortcut");
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&inside)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            let p = policy_with(&inside);
            match p.place_path(&link.join("a.md").display().to_string(), PathKind::File) {
                Ok(Placed::Inside(r)) => assert!(r.ends_with("a.md")),
                other => panic!("{other:?}"),
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)] // mac-port item 11: Windows path form
    #[test]
    fn broad_folders_are_named_and_narrow_ones_pass() {
        let profile = Path::new(r"C:\Users\someone");
        for broad in [
            r"C:\",
            r"C:\Users",
            r"C:\Users\someone",
            r"C:\USERS\SOMEONE",
            r"C:\Users\someone\AppData",
            r"C:\Users\someone\AppData\Local\Temp",
            r"C:\Users\someone\.ssh",
            r"C:\Users\someone\.626labs\agent",
            r"C:\Windows\System32",
            r"D:\Program Files\App",
            r"C:\Program Files (x86)",
            r"C:\ProgramData\x",
        ] {
            assert!(
                broad_folder_reason(Path::new(broad), profile).is_some(),
                "{broad}"
            );
        }
        for fine in [
            r"C:\Users\someone\Projects",
            r"C:\Users\someone\Projects\app\.github",
            r"C:\Users\someone\Documents",
            r"C:\Users\other",
            r"D:\Work",
        ] {
            assert_eq!(
                broad_folder_reason(Path::new(fine), profile),
                None,
                "{fine}"
            );
        }
        // The long form compares the same.
        assert!(broad_folder_reason(Path::new(r"\\?\C:\Users\someone"), profile).is_some());
    }

    #[cfg(windows)] // mac-port item 11: Windows path form
    #[test]
    fn defaults_follow_the_scope_table() {
        let p = Policy::default_for(Path::new(r"C:\Users\someone"));
        assert_eq!(
            p.allowed_folders,
            vec![PathBuf::from(r"C:\Users\someone\Projects")]
        );
        for kind in [
            CommandKind::ShowNotification,
            CommandKind::AskUser,
            CommandKind::OpenFile,
            CommandKind::OpenTerminal,
        ] {
            assert_eq!(p.check_sender("oauth", kind), Ok(()));
            assert_eq!(p.check_sender("agent", kind), Ok(()));
        }
    }

    #[test]
    fn refuses_unknown_senders_and_actions() {
        let p = Policy::default_for(Path::new(r"C:\Users\someone"));
        for kind in ["stdio", "machine", "unknown", "", "OAUTH", "Duet"] {
            assert_eq!(
                p.check_sender(kind, CommandKind::ShowNotification),
                Err(Refusal::UnknownSender),
                "{kind}"
            );
        }
        assert_eq!(
            p.check_sender("agent", CommandKind::Other),
            Err(Refusal::UnknownAction)
        );
    }

    #[test]
    fn an_action_turned_off_is_refused_for_that_sender_only() {
        let mut p = Policy::default_for(Path::new(r"C:\Users\someone"));
        p.senders.connected_apps.open_terminal = false;
        assert_eq!(
            p.check_sender("oauth", CommandKind::OpenTerminal),
            Err(Refusal::ActionOff)
        );
        assert_eq!(p.check_sender("agent", CommandKind::OpenTerminal), Ok(()));
    }

    #[test]
    fn refuses_every_bad_path_shape_by_text() {
        let cases: &[(&str, Refusal)] = &[
            ("", Refusal::EmptyPath),
            ("   ", Refusal::EmptyPath),
            (r"\\server\share\x.txt", Refusal::NetworkPath),
            ("//server/share/x.txt", Refusal::NetworkPath),
            (r"\\?\C:\Users\x", Refusal::DevicePath),
            (r"\\?\UNC\server\share", Refusal::DevicePath),
            (r"\\.\pipe\x", Refusal::DevicePath),
            (r"\\.\PhysicalDrive0", Refusal::DevicePath),
            (r"\??\C:\x", Refusal::DevicePath),
            (r"C:\Projects\CON", Refusal::ReservedName),
            (r"C:\Projects\nul.txt", Refusal::ReservedName),
            (r"C:\Projects\com1 .log", Refusal::ReservedName),
            (r"C:\Projects\LPT9", Refusal::ReservedName),
            (r"C:\Projects\a.txt:secret", Refusal::AlternateStream),
            (r"C:\Projects\a.txt::$DATA", Refusal::AlternateStream),
            (r"C:\Projects\..\Windows", Refusal::ParentReference),
            ("C:/Projects/../Windows", Refusal::ParentReference),
            (r"Projects\x", Refusal::NotAbsolute),
            (r"\Projects\x", Refusal::NotAbsolute),
            (r"C:Projects\x", Refusal::NotAbsolute),
            ("/home/someone", Refusal::NotAbsolute),
            ("~/x", Refusal::NotAbsolute),
            ("C:\\Projects\\a\nb", Refusal::ControlCharacters),
            ("C:\\Projects\\a\u{0}b", Refusal::ControlCharacters),
        ];
        for (raw, want) in cases {
            assert_eq!(check_path_text(raw).as_ref().err(), Some(want), "{raw:?}");
        }
        assert_eq!(
            check_path_text(&format!(r"C:\{}", "a".repeat(1100))),
            Err(Refusal::PathTooLong)
        );
        assert_eq!(
            check_path_text("C:/Projects/x.md"),
            Ok(PathBuf::from(r"C:\Projects\x.md"))
        );
    }

    #[cfg(windows)] // mac-port item 11: Windows path form
    #[test]
    fn refuses_outside_the_allowed_folders_before_any_disk_access() {
        // Neither folder exists: a refusal here proves no disk lookup decided it.
        let p = policy_with(Path::new(r"Q:\does-not-exist\Projects"));
        assert_eq!(
            p.check_path(r"Q:\does-not-exist\Other\x.md", PathKind::File),
            Err(Refusal::OutsideAllowedFolders)
        );
        assert_eq!(
            p.check_path(r"Q:\does-not-exist\ProjectsEvil\x.md", PathKind::File),
            Err(Refusal::OutsideAllowedFolders)
        );
        assert_eq!(
            p.check_path(r"q:\DOES-NOT-EXIST\projects\x.md", PathKind::File),
            Err(Refusal::NotFound)
        );
        assert_eq!(
            Policy::deny_all().check_path(r"C:\x", PathKind::Folder),
            Err(Refusal::OutsideAllowedFolders)
        );
    }

    #[cfg(windows)] // mac-port item 11: Windows path form
    #[test]
    fn accepts_a_real_file_and_folder_inside_and_checks_the_kind() {
        let root = temp("inside");
        fs::create_dir_all(root.join("repo")).unwrap();
        fs::write(root.join("repo").join("plan.md"), "x").unwrap();
        let p = policy_with(&root);
        let file = root.join("repo").join("plan.md");
        let folder = root.join("repo");
        assert!(p.check_path(file.to_str().unwrap(), PathKind::File).is_ok());
        assert!(p
            .check_path(folder.to_str().unwrap(), PathKind::Folder)
            .is_ok());
        assert_eq!(
            p.check_path(folder.to_str().unwrap(), PathKind::File),
            Err(Refusal::WrongKind)
        );
        assert_eq!(
            p.check_path(root.join("missing.md").to_str().unwrap(), PathKind::File),
            Err(Refusal::NotFound)
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn refuses_a_junction_that_leads_outside() {
        let base = temp("junction");
        let allowed = base.join("allowed");
        let outside = base.join("outside");
        fs::create_dir_all(&allowed).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "x").unwrap();
        let link = allowed.join("escape");
        // A junction needs no admin rights, unlike a symlink.
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .output()
            .unwrap();
        assert!(made.status.success(), "mklink /J failed");
        let p = policy_with(&allowed);
        let through = link.join("secret.txt");
        assert_eq!(
            p.check_path(through.to_str().unwrap(), PathKind::File),
            Err(Refusal::ResolvesOutside)
        );
        assert_eq!(
            p.check_path(link.to_str().unwrap(), PathKind::Folder),
            Err(Refusal::ResolvesOutside)
        );
        let _ = fs::remove_dir(&link);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_missing_file_gets_defaults_and_a_damaged_one_denies_all() {
        let home = temp("load");
        let profile = Path::new(r"C:\Users\someone");
        let first = load_or_create(&home, profile);
        assert_eq!(first, Loaded::CreatedDefault(Policy::default_for(profile)));
        let text = fs::read_to_string(home.join(POLICY_FILE)).unwrap();
        assert!(
            text.contains("\"allowedFolders\"")
                && text.contains("\"connectedApps\"")
                && text.contains("\"openTerminal\"")
        );
        assert_eq!(
            load_or_create(&home, profile),
            Loaded::Read(Policy::default_for(profile))
        );

        fs::write(home.join(POLICY_FILE), "{ not json").unwrap();
        assert_eq!(
            load_or_create(&home, profile),
            Loaded::Damaged(Policy::deny_all())
        );
        // The damaged file stays for the owner to see; it is not overwritten.
        assert_eq!(
            fs::read_to_string(home.join(POLICY_FILE)).unwrap(),
            "{ not json"
        );

        fs::write(home.join(POLICY_FILE), r#"{"version":99,"allowedFolders":[],"senders":{"connectedApps":{"showNotification":true,"askUser":true,"openFile":true,"openTerminal":true},"agentKeys":{"showNotification":true,"askUser":true,"openFile":true,"openTerminal":true}}}"#).unwrap();
        assert!(matches!(load_or_create(&home, profile), Loaded::Damaged(_)));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_policy_from_before_show_report_reads_it_as_on() {
        let old = r#"{"version":1,"allowedFolders":[],"senders":{"connectedApps":{"showNotification":true,"askUser":true,"openFile":false,"openTerminal":true},"agentKeys":{"showNotification":true,"askUser":true,"openFile":true,"openTerminal":true}}}"#;
        let p: Policy = serde_json::from_str(old).unwrap();
        assert!(p.senders.connected_apps.show_report);
        assert!(p.senders.agent_keys.show_report);
        assert!(!p.senders.connected_apps.open_file);
        assert_eq!(p.check_sender("oauth", CommandKind::ShowReport), Ok(()));
        // Written back, the field is there and the format stays version 1.
        let text = serde_json::to_string(&p).unwrap();
        assert!(text.contains("\"showReport\":true"), "{text}");
        assert!(text.contains("\"version\":1"), "{text}");
    }

    #[test]
    fn a_version_1_file_loads_with_the_new_switches_on_and_is_not_rewritten() {
        let home = temp("migrate");
        let profile = Path::new(r"C:\Users\someone");
        let old = r#"{"version":1,"allowedFolders":[],"senders":{"connectedApps":{"showNotification":true,"askUser":true,"openFile":false,"openTerminal":true,"showReport":false},"agentKeys":{"showNotification":true,"askUser":true,"openFile":true,"openTerminal":true,"showReport":true}}}"#;
        fs::write(home.join(POLICY_FILE), old).unwrap();
        let loaded = load_or_create(&home, profile);
        let Loaded::Read(p) = &loaded else {
            panic!("{loaded:?}")
        };
        assert_eq!(p.version, POLICY_VERSION);
        for kind in ["oauth", "agent"] {
            assert_eq!(p.check_sender(kind, CommandKind::ProposeCommand), Ok(()));
            assert_eq!(p.check_sender(kind, CommandKind::RunRecipe), Ok(()));
        }
        // Old choices stay as they were.
        assert!(!p.senders.connected_apps.open_file);
        assert!(!p.senders.connected_apps.show_report);
        // The file on disk is the old text, byte for byte.
        assert_eq!(fs::read_to_string(home.join(POLICY_FILE)).unwrap(), old);
        // A future version is still damaged.
        fs::write(
            home.join(POLICY_FILE),
            old.replace("\"version\":1", "\"version\":3"),
        )
        .unwrap();
        assert!(matches!(load_or_create(&home, profile), Loaded::Damaged(_)));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_switch_turned_off_refuses_the_new_actions() {
        let mut p = Policy::default_for(Path::new(r"C:\Users\someone"));
        p.senders.agent_keys.propose_command = false;
        p.senders.connected_apps.run_recipe = false;
        assert_eq!(
            p.check_action("agent", CommandKind::ProposeCommand),
            Err(Refusal::ActionOff)
        );
        assert_eq!(p.check_action("agent", CommandKind::RunRecipe), Ok(()));
        assert_eq!(
            p.check_action("oauth", CommandKind::RunRecipe),
            Err(Refusal::ActionOff)
        );
        assert_eq!(p.check_action("oauth", CommandKind::ProposeCommand), Ok(()));
    }

    #[test]
    fn a_policy_missing_its_senders_does_not_parse() {
        let missing = r#"{"version":1,"allowedFolders":[]}"#;
        assert!(serde_json::from_str::<Policy>(missing).is_err());
    }
}
