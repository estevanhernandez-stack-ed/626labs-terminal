//! The local policy: which senders may run which actions, and in which folders.
//!
//! `policy.json` lives in the Agent's home folder. It changes only from the
//! Settings window; the Lab cannot widen it. Defaults follow the scope's
//! table: Claude Duet (and other connected apps) and your agent keys may each
//! show a notification, ask a question, open a file and open a terminal.
//! Allowed folders start as `<profile>\Projects` on Windows. On Unix they
//! start empty.
//!
//! Path checks run in two stages. The text of the path is checked first, with
//! no filesystem access: network (UNC), `\\?\` and `\\.\` device paths,
//! reserved device names, alternate data streams, `..`, relative paths and
//! anything not under an allowed folder are refused there. Only then is the
//! path resolved on disk, and a path whose symlinks or junctions lead outside
//! every allowed folder is refused.
//!
//! Each rule has a Windows form and a Unix form. A Unix path is checked in
//! three steps: the text rules; then whether the text is under an allowed
//! folder at all, and a path that is not is "outside" with the disk not read;
//! only then are links resolved. The resolved path is the one every later
//! rule reads and the one handed back: its text again, a local file system
//! (a mounted share looks like any other folder), and inside an allowed
//! folder, part by part, with the allowed folders resolved too. No name is
//! compared without case there: the disk gives each name as it has it. The
//! caller opens the path it got back, never the text it sent.

use std::fs;
use std::io;
#[cfg(unix)]
use std::path::Component;
#[cfg(windows)]
use std::path::{Component, Prefix};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::activity_log::CommandKind;
use crate::files;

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
    // Only a Windows path has these two shapes.
    #[cfg_attr(not(windows), allow(dead_code))]
    ReservedName,
    #[cfg_attr(not(windows), allow(dead_code))]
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
    #[cfg(windows)]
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

    /// The scope table's senders, and no folder: a new Mac allows none until
    /// a person adds one in Settings.
    #[cfg(unix)]
    pub fn default_for(_user_profile: &Path) -> Self {
        Self {
            version: POLICY_VERSION,
            allowed_folders: Vec::new(),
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
    #[cfg(windows)]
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
    #[cfg(windows)]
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

#[cfg(windows)]
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

#[cfg(windows)]
fn is_reserved(component: &str) -> bool {
    let stem = component.split('.').next().unwrap_or("");
    let stem = stem.trim_end_matches([' ', '.']);
    RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem))
}

/// The text-only checks. No filesystem access.
#[cfg(windows)]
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
#[cfg(windows)]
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

#[cfg(windows)]
fn lexically_within(path: &Path, root: &Path) -> bool {
    let p = normalized_parts(path);
    let r = normalized_parts(root);
    !r.is_empty() && p.len() >= r.len() && p[..r.len()] == r[..]
}

/// Folders under a drive that hold the system or installed programs.
#[cfg(windows)]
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
#[cfg(windows)]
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

// ---- The Unix forms. The Windows forms above are the model for each rule.

/// Names at the top of a Mac's disk that are not folders: they tell the
/// system how to look up what follows. `/.nofollow/Users/x/.ssh` opens the
/// same folder as `/Users/x/.ssh`, and the disk gives the long form back as
/// it is, so no folder rule below would know it.
#[cfg(unix)]
const LOOKUP_PREFIXES: [&str; 4] = [".file", ".nofollow", ".resolve", ".vol"];

/// The text-only checks of a Unix path. No filesystem access. `~` is never
/// expanded here, so a path that starts with it is not a full path. The
/// Terminal's `check_folder_text` has the same rules, and both run the table
/// in `tests/unix-path-cases.json`.
#[cfg(unix)]
pub fn check_path_text(raw: &str) -> Result<PathBuf, Refusal> {
    if raw.trim().is_empty() {
        return Err(Refusal::EmptyPath);
    }
    if raw.chars().count() > MAX_PATH_CHARS {
        return Err(Refusal::PathTooLong);
    }
    // A name with a line break or an escape in it reads as something else in
    // a prompt.
    if raw.chars().any(|c| c.is_control()) {
        return Err(Refusal::ControlCharacters);
    }
    // A relative path, and `~`, would mean whatever folder the Agent is in.
    if !raw.starts_with('/') {
        return Err(Refusal::NotAbsolute);
    }
    // `//host/share` is how a network path is written.
    if raw.starts_with("//") {
        return Err(Refusal::NetworkPath);
    }
    // `..` after a link climbs from the link's target, not from the text.
    if raw.split('/').any(|part| part == "..") {
        return Err(Refusal::ParentReference);
    }
    // The first real name, so `/./dev` is caught too. Without case, as the
    // usual Mac disk reads names.
    let top = raw.split('/').find(|p| !p.is_empty() && *p != ".");
    if top.is_some_and(|t| {
        ["dev", "proc"]
            .iter()
            .chain(&LOOKUP_PREFIXES)
            .any(|name| t.eq_ignore_ascii_case(name))
    }) {
        return Err(Refusal::DevicePath);
    }
    Ok(PathBuf::from(raw))
}

/// True when a file system with these mount flags is on this Mac, and not a
/// network share.
#[cfg(target_os = "macos")]
fn is_local(flags: u32) -> bool {
    flags & libc::MNT_LOCAL as u32 != 0
}

/// The mount flags of the file system that holds `path`, links followed, or
/// nothing when the system does not say.
#[cfg(target_os = "macos")]
fn mount_flags(path: &Path) -> Option<u32> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut out = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `path` ends in a zero byte, and `statfs` fills the whole of
    // `out` when it answers 0. It is read only then.
    unsafe {
        (libc::statfs(path.as_ptr(), out.as_mut_ptr()) == 0).then(|| out.assume_init().f_flags)
    }
}

/// True when the file system that holds `path` is on this Mac. A path the
/// system says nothing about is not taken.
#[cfg(target_os = "macos")]
pub(crate) fn on_local_disk(path: &Path) -> bool {
    mount_flags(path).is_some_and(is_local)
}

/// No other Unix is a target of the Agent: with no way to ask, nothing is
/// taken.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn on_local_disk(_path: &Path) -> bool {
    false
}

/// What a path check asks of the disk. All of it goes through here, so a
/// test can hand in a disk that must not be read, and prove that a path
/// refused by its text was never looked up.
#[cfg(unix)]
trait Disk {
    /// The path with its links followed, spelled as the disk spells it.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;
    /// What is at the path itself: a link is not followed.
    fn metadata(&self, path: &Path) -> io::Result<fs::Metadata>;
    /// True when the file system that holds the path is on this Mac
    /// (`statfs`).
    fn is_local(&self, path: &Path) -> bool;
}

/// The disk of this Mac.
#[cfg(unix)]
struct RealDisk;

#[cfg(unix)]
impl Disk for RealDisk {
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        fs::canonicalize(path)
    }

    fn metadata(&self, path: &Path) -> io::Result<fs::Metadata> {
        fs::symlink_metadata(path)
    }

    fn is_local(&self, path: &Path) -> bool {
        on_local_disk(path)
    }
}

/// The path as the disk has it, links followed, after the text rules and the
/// local disk rule on that form. `text` has passed the text rules.
#[cfg(unix)]
fn resolve(text: &Path, disk: &dyn Disk) -> Result<PathBuf, Refusal> {
    let resolved = disk.canonicalize(text).map_err(|_| Refusal::NotFound)?;
    // A name that is not text could not be checked, shown or sent on.
    let name = resolved.to_str().ok_or(Refusal::NotFound)?;
    let path = check_path_text(name)?;
    if !disk.is_local(&path) {
        return Err(Refusal::NetworkPath);
    }
    Ok(path)
}

/// A resolved path of the wanted kind. A link that took its place since it
/// was resolved is neither kind.
#[cfg(unix)]
fn of_kind(resolved: PathBuf, kind: PathKind, disk: &dyn Disk) -> Result<PathBuf, Refusal> {
    let meta = disk.metadata(&resolved).map_err(|_| Refusal::NotFound)?;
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

/// The names of a path, each without letter case.
#[cfg(unix)]
fn folded(path: &Path) -> Vec<String> {
    names(path).iter().map(|name| name.to_lowercase()).collect()
}

#[cfg(unix)]
impl Policy {
    /// Like [`Policy::check_path`], but a real path outside every allowed
    /// folder comes back as [`Placed::Outside`] instead of a refusal, for
    /// the approval bar. Every other refusal stays: the text rules, the local
    /// disk rule, a link that leads out of an allowed folder, and the path
    /// must exist and be the right kind. The path given back is the resolved
    /// one, so it is never a link.
    ///
    /// As on Windows, a path that is outside by its text is then read from
    /// the disk, because the bar shows the person what is really there. One
    /// that resolves inside (a link from outside, `/var` for `/private/var`)
    /// is [`Placed::Inside`].
    pub fn place_path(&self, raw: &str, kind: PathKind) -> Result<Placed, Refusal> {
        self.place_path_on(raw, kind, &RealDisk)
    }

    /// Checks a path from the Lab and returns its resolved form. The text is
    /// checked before any filesystem access, and a path whose text is under
    /// no allowed folder is refused with no access at all, as on Windows.
    ///
    /// The answer is true when it is given. The caller opens the resolved
    /// path by its name, so a folder on it that is swapped for a link before
    /// the open is followed: nothing holds it open in between, as on Windows.
    pub fn check_path(&self, raw: &str, kind: PathKind) -> Result<PathBuf, Refusal> {
        self.check_path_on(raw, kind, &RealDisk)
    }

    /// Whether the text of a path is under an allowed folder as Settings
    /// stores it. Text alone: nothing is read. Whole parts are compared,
    /// each through `to_lowercase`.
    ///
    /// This only decides whether the disk is read. It lets nothing in: what
    /// passes is compared again, on the disk's own spelling. A path under an
    /// allowed folder letter for letter always passes, so on a disk that
    /// tells letter case apart nothing allowed is lost here, and what passes
    /// in another case is then not found inside. On a disk that ignores case
    /// some spellings the disk would take do not pass (another Unicode
    /// normalization, `/var` for `/private/var`). Those are "outside", as a
    /// short 8.3 name is on Windows: that refuses more, never less.
    fn under_by_text(&self, text: &Path) -> bool {
        let path = folded(text);
        self.allowed_folders
            .iter()
            .filter_map(|folder| check_path_text(folder.to_str()?).ok())
            .any(|folder| path.starts_with(&folded(&folder)))
    }

    /// The allowed folders as the disk has them now, so one that is a link
    /// matches where it leads. One that is gone, or that is not a full path,
    /// matches nothing.
    fn roots(&self, disk: &dyn Disk) -> Vec<PathBuf> {
        self.allowed_folders
            .iter()
            .filter_map(|folder| check_path_text(folder.to_str()?).ok())
            .filter_map(|folder| disk.canonicalize(&folder).ok())
            .collect()
    }

    /// [`Policy::check_path`], with the disk passed in.
    fn check_path_on(
        &self,
        raw: &str,
        kind: PathKind,
        disk: &dyn Disk,
    ) -> Result<PathBuf, Refusal> {
        // 1. The text rules.
        let text = check_path_text(raw)?;
        // 2. Outside by its text: refused before the disk is touched. A path
        // on an automount or on a dead share is never looked up here.
        if !self.under_by_text(&text) {
            return Err(Refusal::OutsideAllowedFolders);
        }
        // 3. Only now the disk.
        let resolved = resolve(&text, disk)?;
        // Part by part: `/a/proj-2` is not inside `/a/proj`.
        if !self
            .roots(disk)
            .iter()
            .any(|root| resolved.starts_with(root))
        {
            // It read as inside and is not: a link led out, or the disk
            // tells this letter case apart. No prompt either way.
            return Err(Refusal::ResolvesOutside);
        }
        of_kind(resolved, kind, disk)
    }

    /// [`Policy::place_path`], with the disk passed in.
    fn place_path_on(&self, raw: &str, kind: PathKind, disk: &dyn Disk) -> Result<Placed, Refusal> {
        match self.check_path_on(raw, kind, disk) {
            Ok(p) => Ok(Placed::Inside(p)),
            Err(Refusal::OutsideAllowedFolders) => {
                let path = resolve(&check_path_text(raw)?, disk)?;
                let path = of_kind(path, kind, disk)?;
                Ok(
                    if self.roots(disk).iter().any(|root| path.starts_with(root)) {
                        Placed::Inside(path)
                    } else {
                        Placed::Outside(path)
                    },
                )
            }
            Err(r) => Err(r),
        }
    }
}

/// Top folders of a Mac's disk that hold the system or installed programs.
/// `/etc`, `/tmp` and `/var` are links into `/private`, so both forms are
/// here.
#[cfg(unix)]
const SYSTEM_FOLDERS: [&str; 11] = [
    "Applications",
    "Library",
    "System",
    "bin",
    "cores",
    "etc",
    "private",
    "sbin",
    "tmp",
    "usr",
    "var",
];

/// The package managers' trees under `/opt`: programs that are on the PATH
/// and that the user may often write.
#[cfg(unix)]
const OPT_PROGRAMS: [&str; 2] = ["homebrew", "local"];

/// The names of a path, without the root.
#[cfg(unix)]
fn names(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

/// Why a folder is too broad to be an allowed folder, or `None` when it is
/// fine. One click must never open a whole home folder: the home itself, a
/// folder that holds it, anything in its Library or in a dot folder of it
/// (`.ssh`, `.config`, `.626labs`), a whole disk, and the system and program
/// folders. Desktop, Documents and Downloads pass, as they do on Windows.
///
/// Both paths must be resolved (canonical) forms: names are compared as they
/// are, and the disk gives each one in its own case.
#[cfg(unix)]
pub fn broad_folder_reason(folder: &Path, user_profile: &Path) -> Option<&'static str> {
    const SYSTEM: &str = "system and program folders cannot be allowed folders";
    const DISK: &str = "a whole disk cannot be an allowed folder";
    // Without a home to compare with, nothing can be judged.
    if !folder.is_absolute() || !user_profile.is_absolute() {
        return Some("the folder or your home folder is not a full path");
    }
    let all = names(folder);
    let parts: Vec<&str> = all.iter().map(String::as_str).collect();
    // What is left once the disk is named: a second disk under /Volumes has
    // system folders of its own, as a second drive has on Windows.
    let on_disk = match parts.as_slice() {
        [] => return Some(DISK),
        ["Volumes"] => return Some("this folder holds every mounted disk"),
        ["Volumes", _] => return Some(DISK),
        ["Volumes", _, rest @ ..] => rest,
        rest => rest,
    };
    if on_disk
        .first()
        .is_some_and(|top| SYSTEM_FOLDERS.contains(top))
    {
        return Some(SYSTEM);
    }
    // `/opt` and its first level, and the whole of a package manager's tree.
    match on_disk {
        ["opt"] | ["opt", _] => return Some(SYSTEM),
        ["opt", name, ..] if OPT_PROGRAMS.contains(name) => return Some(SYSTEM),
        _ => {}
    }
    if user_profile.starts_with(folder) {
        return Some("this is your whole home folder, or a folder that holds it");
    }
    if let Ok(below) = folder.strip_prefix(user_profile) {
        if let Some(first) = names(below).first() {
            if first == "Library" {
                return Some("folders in your Library cannot be allowed folders");
            }
            if first.starts_with('.') {
                return Some("hidden dot folders in your home folder cannot be allowed folders");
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
    files::make_dir(home)?;
    let tmp = home.join("policy.json.tmp");
    let text = serde_json::to_string_pretty(policy).map_err(io::Error::other)?;
    files::write(&tmp, text)?;
    fs::rename(&tmp, home.join(POLICY_FILE))
}

#[cfg(test)]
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

    #[cfg(windows)]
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

    #[cfg(windows)]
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

    #[cfg(windows)]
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

    #[cfg(windows)]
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

    #[cfg(windows)]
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

    #[cfg(windows)]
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

    #[cfg(windows)]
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

    #[cfg(unix)]
    mod unix {
        use super::*;
        use std::os::unix::fs::symlink;

        const HOME: &str = "/Users/someone";

        /// A temporary folder by its real path (`/private/var/...` on a Mac).
        fn temp_dir() -> (tempfile::TempDir, PathBuf) {
            let dir = tempfile::tempdir().unwrap();
            let real = fs::canonicalize(dir.path()).unwrap();
            (dir, real)
        }

        fn text(p: &Path) -> String {
            p.to_str().unwrap().to_owned()
        }

        /// `allowed/a.md`, `allowed/sub/`, `outside/b.md`.
        fn tree() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
            let (dir, base) = temp_dir();
            let allowed = base.join("allowed");
            let outside = base.join("outside");
            fs::create_dir_all(allowed.join("sub")).unwrap();
            fs::create_dir_all(&outside).unwrap();
            fs::write(allowed.join("a.md"), "x").unwrap();
            fs::write(outside.join("b.md"), "x").unwrap();
            (dir, base, allowed, outside)
        }

        /// A disk that must not be read.
        struct Untouched;

        impl Disk for Untouched {
            fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
                panic!("canonicalize {path:?}")
            }
            fn metadata(&self, path: &Path) -> io::Result<fs::Metadata> {
                panic!("metadata {path:?}")
            }
            fn is_local(&self, path: &Path) -> bool {
                panic!("statfs {path:?}")
            }
        }

        /// The real disk, but every path under the one folder is on a network
        /// share.
        struct ShareAt<'a>(&'a Path);

        impl Disk for ShareAt<'_> {
            fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
                RealDisk.canonicalize(path)
            }
            fn metadata(&self, path: &Path) -> io::Result<fs::Metadata> {
                RealDisk.metadata(path)
            }
            fn is_local(&self, path: &Path) -> bool {
                !path.starts_with(self.0)
            }
        }

        /// A disk that tells letter case apart and has no links: each path
        /// is what it says.
        struct CaseApart;

        impl Disk for CaseApart {
            fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
                Ok(path.components().collect())
            }
            fn metadata(&self, path: &Path) -> io::Result<fs::Metadata> {
                RealDisk.metadata(path)
            }
            fn is_local(&self, _path: &Path) -> bool {
                true
            }
        }

        #[test]
        fn a_path_outside_by_its_text_is_refused_and_nothing_is_read() {
            let p = policy_with(Path::new("/Users/someone/Projects"));
            for raw in [
                "/Network/Servers/x",
                "/home/x",
                "/Volumes/Share/Users/someone/Projects/a.md",
                // A sibling that only starts like the allowed folder.
                "/Users/someone/Projects-2/a.md",
                "/Users/someone/Project",
                // Another user's home.
                "/Users/other/Projects/a.md",
                // The folders above the allowed one.
                "/Users/someone",
                "/Users",
                "/",
                "/private/Users/someone/Projects/a.md",
            ] {
                for kind in [PathKind::File, PathKind::Folder] {
                    assert_eq!(
                        p.check_path_on(raw, kind, &Untouched),
                        Err(Refusal::OutsideAllowedFolders),
                        "{raw}"
                    );
                }
            }
            assert_eq!(
                Policy::deny_all().check_path_on("/Users/x", PathKind::Folder, &Untouched),
                Err(Refusal::OutsideAllowedFolders)
            );
        }

        #[test]
        fn a_text_refusal_reads_nothing() {
            let p = policy_with(Path::new("/"));
            for (raw, want) in [
                ("", Refusal::EmptyPath),
                ("x", Refusal::NotAbsolute),
                ("~/x", Refusal::NotAbsolute),
                ("//host/share", Refusal::NetworkPath),
                ("/a/../b", Refusal::ParentReference),
                ("/dev/x", Refusal::DevicePath),
                ("/.nofollow/Users/someone", Refusal::DevicePath),
                ("/a\nb", Refusal::ControlCharacters),
            ] {
                assert_eq!(
                    p.check_path_on(raw, PathKind::File, &Untouched),
                    Err(want.clone()),
                    "{raw:?}"
                );
                assert_eq!(
                    p.place_path_on(raw, PathKind::File, &Untouched),
                    Err(want),
                    "{raw:?}"
                );
            }
        }

        #[test]
        fn the_text_compare_takes_whole_parts_and_ignores_letter_case() {
            let p = policy_with(Path::new("/Users/someone/Café"));
            for under in [
                "/Users/someone/Café",
                "/Users/someone/Café/",
                "/Users/someone/Café/a/b",
                "/users/SOMEONE/CAFÉ/a",
                "/Users/./someone//café",
            ] {
                assert!(p.under_by_text(Path::new(under)), "{under}");
            }
            for outside in [
                "/Users/someone/Café-2",
                "/Users/someone/Caf",
                "/Users/someone",
                "/Volumes/Users/someone/Café",
            ] {
                assert!(!p.under_by_text(Path::new(outside)), "{outside}");
            }
        }

        #[test]
        fn another_case_that_passes_the_text_compare_is_refused_by_a_disk_that_tells_it_apart() {
            let (_dir, base, allowed, _) = tree();
            let p = policy_with(&allowed);
            assert_eq!(
                p.check_path_on(&text(&allowed.join("a.md")), PathKind::File, &CaseApart),
                Ok(allowed.join("a.md"))
            );
            let other = text(&base.join("ALLOWED/a.md"));
            assert!(p.under_by_text(Path::new(&other)));
            // Refused with no prompt.
            assert_eq!(
                p.check_path_on(&other, PathKind::File, &CaseApart),
                Err(Refusal::ResolvesOutside)
            );
            assert_eq!(
                p.place_path_on(&other, PathKind::File, &CaseApart),
                Err(Refusal::ResolvesOutside)
            );
        }

        /// The Terminal's `check_folder_text` runs the same table, so the two
        /// apps cannot drift apart.
        #[test]
        fn the_shared_unix_path_table_holds() {
            let rows: Vec<serde_json::Value> =
                serde_json::from_str(include_str!("../tests/unix-path-cases.json")).unwrap();
            assert!(rows.len() >= 40, "{}", rows.len());
            for row in rows {
                let mut raw = row["path"].as_str().unwrap().to_owned();
                raw.push_str(&"a".repeat(row["pad"].as_u64().unwrap_or(0) as usize));
                let word = match check_path_text(&raw) {
                    Ok(path) => {
                        assert_eq!(path.as_os_str(), raw.as_str(), "{raw:?}");
                        "ok"
                    }
                    Err(Refusal::EmptyPath) => "empty",
                    Err(Refusal::PathTooLong) => "tooLong",
                    Err(Refusal::ControlCharacters) => "control",
                    Err(Refusal::NotAbsolute) => "notAbsolute",
                    Err(Refusal::NetworkPath) => "network",
                    Err(Refusal::ParentReference) => "parent",
                    Err(Refusal::DevicePath) => "device",
                    Err(other) => panic!("{raw:?}: {other:?}"),
                };
                assert_eq!(Some(word), row["want"].as_str(), "{raw:?}");
            }
        }

        #[test]
        fn a_new_mac_allows_no_folder() {
            let (_dir, _, allowed, _) = tree();
            let p = Policy::default_for(Path::new(HOME));
            assert!(p.allowed_folders.is_empty());
            assert_eq!(p.senders.connected_apps, ActionSet::ALL);
            assert_eq!(p.senders.agent_keys, ActionSet::ALL);
            let file = text(&allowed.join("a.md"));
            assert_eq!(
                p.check_path(&file, PathKind::File),
                Err(Refusal::OutsideAllowedFolders)
            );
            assert!(matches!(
                p.place_path(&file, PathKind::File),
                Ok(Placed::Outside(_))
            ));
        }

        #[test]
        fn inside_an_allowed_folder_the_resolved_path_comes_back_and_the_kind_is_checked() {
            let (_dir, _, allowed, _) = tree();
            let p = policy_with(&allowed);
            let file = allowed.join("a.md");
            assert_eq!(p.check_path(&text(&file), PathKind::File), Ok(file.clone()));
            // Another spelling of the same file gives the same resolved path.
            let dotted = format!("{}/./sub//", text(&allowed));
            assert_eq!(
                p.check_path(&dotted, PathKind::Folder),
                Ok(allowed.join("sub"))
            );
            // The allowed folder itself is inside, as on Windows.
            assert_eq!(
                p.check_path(&text(&allowed), PathKind::Folder),
                Ok(allowed.clone())
            );
            assert_eq!(
                p.check_path(&text(&allowed), PathKind::File),
                Err(Refusal::WrongKind)
            );
            assert_eq!(
                p.check_path(&text(&file), PathKind::Folder),
                Err(Refusal::WrongKind)
            );
            assert_eq!(
                p.check_path(&text(&allowed.join("missing.md")), PathKind::File),
                Err(Refusal::NotFound)
            );
            // A socket is not a file.
            let socket = allowed.join("s");
            if std::os::unix::net::UnixListener::bind(&socket).is_ok() {
                assert_eq!(
                    p.check_path(&text(&socket), PathKind::File),
                    Err(Refusal::WrongKind)
                );
            }
        }

        #[test]
        fn a_link_that_leads_outside_is_refused_with_no_prompt() {
            let (_dir, _, allowed, outside) = tree();
            symlink(&outside, allowed.join("escape")).unwrap();
            symlink(outside.join("b.md"), allowed.join("b.md")).unwrap();
            let p = policy_with(&allowed);
            for (path, kind) in [
                (allowed.join("escape"), PathKind::Folder),
                (allowed.join("escape/b.md"), PathKind::File),
                (allowed.join("b.md"), PathKind::File),
                // The wrong kind does not get a different answer.
                (allowed.join("escape"), PathKind::File),
            ] {
                assert_eq!(
                    p.check_path(&text(&path), kind),
                    Err(Refusal::ResolvesOutside),
                    "{path:?}"
                );
                assert_eq!(
                    p.place_path(&text(&path), kind),
                    Err(Refusal::ResolvesOutside),
                    "{path:?}"
                );
            }
            assert_eq!(
                p.place_path(&text(&allowed.join("escape/none")), PathKind::File),
                Err(Refusal::NotFound)
            );
        }

        #[test]
        fn a_name_that_only_starts_like_an_allowed_folder_is_outside() {
            let (_dir, base) = temp_dir();
            let proj = base.join("proj");
            let other = base.join("proj-2");
            fs::create_dir_all(&proj).unwrap();
            fs::create_dir_all(&other).unwrap();
            let p = policy_with(&proj);
            assert_eq!(
                p.check_path(&text(&other), PathKind::Folder),
                Err(Refusal::OutsideAllowedFolders)
            );
            assert_eq!(
                p.place_path(&text(&other), PathKind::Folder),
                Ok(Placed::Outside(other))
            );
        }

        #[test]
        fn a_link_from_outside_into_an_allowed_folder_is_outside_by_its_text() {
            let (_dir, base, allowed, outside) = tree();
            let way = base.join("shortcut");
            symlink(&allowed, &way).unwrap();
            symlink(&outside, allowed.join("escape")).unwrap();
            let p = policy_with(&allowed);
            let typed = text(&way.join("a.md"));
            assert_eq!(
                p.check_path_on(&typed, PathKind::File, &Untouched),
                Err(Refusal::OutsideAllowedFolders)
            );
            // place_path reads it for the bar, and finds it inside.
            assert_eq!(
                p.place_path(&typed, PathKind::File),
                Ok(Placed::Inside(allowed.join("a.md")))
            );
            // In through one link and out through another: outside by its
            // text, so the bar is asked about where it really is.
            assert_eq!(
                p.place_path(&text(&way.join("escape/b.md")), PathKind::File),
                Ok(Placed::Outside(outside.join("b.md")))
            );
        }

        #[test]
        fn an_allowed_folder_that_is_a_link_matches_the_way_it_is_stored() {
            let (_dir, base, allowed, outside) = tree();
            let way = base.join("settings-folder");
            symlink(&allowed, &way).unwrap();
            let p = policy_with(&way);
            let file = allowed.join("a.md");
            assert_eq!(
                p.check_path(&text(&way.join("a.md")), PathKind::File),
                Ok(file.clone())
            );
            // Where it leads is another spelling: outside by its text.
            assert_eq!(
                p.check_path_on(&text(&file), PathKind::File, &Untouched),
                Err(Refusal::OutsideAllowedFolders)
            );
            assert_eq!(
                p.place_path(&text(&file), PathKind::File),
                Ok(Placed::Inside(file.clone()))
            );
            assert_eq!(
                p.check_path(&text(&outside.join("b.md")), PathKind::File),
                Err(Refusal::OutsideAllowedFolders)
            );
            // `/var` is a link to `/private/var` on a Mac.
            if let Ok(short) = file.strip_prefix("/private") {
                let short = text(&Path::new("/").join(short));
                let p = policy_with(&allowed);
                assert_eq!(
                    p.check_path_on(&short, PathKind::File, &Untouched),
                    Err(Refusal::OutsideAllowedFolders)
                );
                assert_eq!(
                    p.place_path(&short, PathKind::File),
                    Ok(Placed::Inside(file))
                );
            }
        }

        #[test]
        fn another_letter_case_matches_only_where_the_disk_ignores_case() {
            let (_dir, base) = temp_dir();
            let real = base.join("Projects");
            let outside = base.join("outside");
            fs::create_dir_all(&real).unwrap();
            fs::create_dir_all(&outside).unwrap();
            fs::write(real.join("Plan.md"), "x").unwrap();
            symlink(&outside, real.join("escape")).unwrap();
            let shouted = base.join("PROJECTS").join("PLAN.MD");
            let ignores_case = shouted.exists();
            for allowed in [real.clone(), base.join("projects")] {
                let p = policy_with(&allowed);
                let got = p.check_path(&text(&shouted), PathKind::File);
                if ignores_case {
                    // The disk's own spelling comes back.
                    assert_eq!(got, Ok(real.join("Plan.md")), "{allowed:?}");
                } else if allowed == real {
                    assert_eq!(got, Err(Refusal::NotFound));
                }
            }
            // A link out of the folder stays refused in any spelling.
            if ignores_case {
                assert_eq!(
                    policy_with(&real)
                        .place_path(&text(&base.join("PROJECTS/ESCAPE")), PathKind::Folder),
                    Err(Refusal::ResolvesOutside)
                );
            }
        }

        #[test]
        fn an_allowed_folder_that_is_gone_or_not_a_full_path_matches_nothing() {
            let (_dir, base, allowed, _) = tree();
            let file = text(&allowed.join("a.md"));
            let climbing = format!("{}/allowed/../allowed", text(&base));
            for root in [
                base.join("gone"),
                PathBuf::from("."),
                PathBuf::from("~"),
                PathBuf::from(climbing),
                PathBuf::new(),
            ] {
                assert_eq!(
                    policy_with(&root).check_path(&file, PathKind::File),
                    Err(Refusal::OutsideAllowedFolders),
                    "{root:?}"
                );
            }
        }

        #[test]
        fn a_path_outside_is_not_looked_up_for_the_answer() {
            let (_dir, _, allowed, outside) = tree();
            let p = policy_with(&allowed);
            // As on Windows: check_path says the same for what is there and
            // what is not, and place_path says "not found".
            for path in [outside.join("b.md"), outside.join("none.md")] {
                assert_eq!(
                    p.check_path(&text(&path), PathKind::File),
                    Err(Refusal::OutsideAllowedFolders)
                );
            }
            assert_eq!(
                p.place_path(&text(&outside.join("none.md")), PathKind::File),
                Err(Refusal::NotFound)
            );
            // A new file inside is not found either: nothing here places a
            // file that does not exist yet.
            assert_eq!(
                p.place_path(&text(&allowed.join("new.md")), PathKind::File),
                Err(Refusal::NotFound)
            );
        }

        #[test]
        fn place_path_marks_outside_and_keeps_every_other_refusal() {
            let (_dir, base, allowed, outside) = tree();
            let p = policy_with(&allowed);
            assert_eq!(
                p.place_path(&text(&allowed.join("a.md")), PathKind::File),
                Ok(Placed::Inside(allowed.join("a.md")))
            );
            assert_eq!(
                p.place_path(&text(&outside.join("b.md")), PathKind::File),
                Ok(Placed::Outside(outside.join("b.md")))
            );
            assert_eq!(
                p.place_path(&text(&outside), PathKind::File),
                Err(Refusal::WrongKind)
            );
            // A link outside comes back as what it leads to, never as itself.
            symlink(outside.join("b.md"), base.join("way.md")).unwrap();
            assert_eq!(
                p.place_path(&text(&base.join("way.md")), PathKind::File),
                Ok(Placed::Outside(outside.join("b.md")))
            );
            for bad in [
                "//host/share/x.md",
                "/dev/null",
                "/a/../b.md",
                "x.md",
                "~/x.md",
            ] {
                assert!(p.place_path(bad, PathKind::File).is_err(), "{bad}");
            }
        }

        #[test]
        fn a_text_refusal_and_a_missing_path_outside_answer_in_fixed_words() {
            let p = policy_with(Path::new("/no-such-626/Projects"));
            assert_eq!(
                p.check_path("//nowhere-host/share", PathKind::Folder),
                Err(Refusal::NetworkPath)
            );
            assert_eq!(
                p.check_path("/no-such-626/Other/x.md", PathKind::File),
                Err(Refusal::OutsideAllowedFolders)
            );
            assert_eq!(
                Policy::deny_all().check_path("/", PathKind::Folder),
                Err(Refusal::OutsideAllowedFolders)
            );
        }

        #[test]
        fn a_look_up_prefix_is_a_device_path() {
            let (_dir, base, allowed, _) = tree();
            let p = policy_with(&allowed);
            let file = text(&allowed.join("a.md"));
            // A link may carry one too.
            symlink(format!("/.nofollow{file}"), base.join("way.md")).unwrap();
            for raw in [
                "/.nofollow".to_owned(),
                "/.nofollow/Users/someone/.ssh".to_owned(),
                "/./.NOFOLLOW/usr".to_owned(),
                "/.resolve/1/usr".to_owned(),
                "/.vol/1/2".to_owned(),
                "/.file/id=1.2".to_owned(),
                format!("/.nofollow{file}"),
            ] {
                assert_eq!(check_path_text(&raw), Err(Refusal::DevicePath), "{raw}");
                assert_eq!(
                    p.place_path(&raw, PathKind::File),
                    Err(Refusal::DevicePath),
                    "{raw}"
                );
            }
            assert!(p
                .place_path(&text(&base.join("way.md")), PathKind::File)
                .map_or(true, |placed| placed
                    == Placed::Inside(allowed.join("a.md"))));
            // Only at the top, and only those names.
            for fine in ["/Users/someone/.vol", "/.volumes/x", "/a/.nofollow"] {
                assert!(check_path_text(fine).is_ok(), "{fine}");
            }
        }

        /// The Mac form of an alternate data stream.
        #[test]
        fn a_resource_fork_is_not_a_file() {
            let (_dir, _, allowed, _) = tree();
            let p = policy_with(&allowed);
            for tail in [
                "a.md/..namedfork/rsrc",
                "a.md/..namedfork/data",
                "a.md/rsrc",
            ] {
                assert!(
                    p.place_path(&text(&allowed.join(tail)), PathKind::File)
                        .is_err(),
                    "{tail}"
                );
            }
        }

        /// No network share exists where the tests run, so the answer about
        /// the file system is passed in.
        #[test]
        fn a_file_system_that_is_not_local_is_refused_inside_and_outside() {
            let (_dir, base, allowed, outside) = tree();
            let share = base.join("share");
            fs::create_dir_all(&share).unwrap();
            fs::write(share.join("c.md"), "x").unwrap();
            symlink(&share, allowed.join("mounted")).unwrap();
            symlink(&share, outside.join("mounted")).unwrap();
            let p = policy_with(&allowed);
            let disk = ShareAt(&share);
            // Through a link from inside, the resolved path is what is asked
            // about.
            let through = text(&allowed.join("mounted/c.md"));
            assert_eq!(
                p.check_path_on(&through, PathKind::File, &disk),
                Err(Refusal::NetworkPath)
            );
            // Outside by its text, check_path does not look, and place_path
            // refuses what it then finds.
            for path in [share.join("c.md"), outside.join("mounted/c.md")] {
                assert_eq!(
                    p.check_path_on(&text(&path), PathKind::File, &disk),
                    Err(Refusal::OutsideAllowedFolders),
                    "{path:?}"
                );
            }
            for path in [
                share.join("c.md"),
                allowed.join("mounted/c.md"),
                outside.join("mounted/c.md"),
            ] {
                assert_eq!(
                    p.place_path_on(&text(&path), PathKind::File, &disk),
                    Err(Refusal::NetworkPath),
                    "{path:?}"
                );
            }
            // A system that gives no answer takes nothing, allowed or not.
            let none = ShareAt(Path::new("/"));
            for path in [allowed.join("a.md"), outside.join("b.md")] {
                assert_eq!(
                    p.place_path_on(&text(&path), PathKind::File, &none),
                    Err(Refusal::NetworkPath)
                );
            }
        }

        #[cfg(target_os = "macos")]
        #[test]
        fn only_a_local_file_system_is_taken() {
            let local = libc::MNT_LOCAL as u32;
            assert!(is_local(local));
            assert!(is_local(local | libc::MNT_RDONLY as u32));
            assert!(!is_local(0));
            assert!(!is_local(!local));
            assert!(on_local_disk(&std::env::temp_dir()));
            assert_eq!(mount_flags(Path::new("/no-such-626")), None);
            assert!(!on_local_disk(Path::new("/no-such-626")));
        }

        fn refusal_for(folder: &str) -> Option<&'static str> {
            broad_folder_reason(Path::new(folder), Path::new(HOME))
        }

        #[test]
        fn each_broad_folder_is_named_by_its_rule() {
            const DISK: &str = "a whole disk cannot be an allowed folder";
            const SYSTEM: &str = "system and program folders cannot be allowed folders";
            const WHOLE: &str = "this is your whole home folder, or a folder that holds it";
            const LIBRARY: &str = "folders in your Library cannot be allowed folders";
            const DOT: &str = "hidden dot folders in your home folder cannot be allowed folders";
            for (want, folders) in [
                (DISK, &["/", "/Volumes/Work", "/Volumes/Macintosh HD"][..]),
                ("this folder holds every mounted disk", &["/Volumes"][..]),
                (
                    SYSTEM,
                    &[
                        "/System",
                        "/System/Library/CoreServices",
                        "/System/Volumes/Data",
                        "/System/Volumes/Data/Users/someone",
                        "/Library",
                        "/Library/LaunchDaemons",
                        "/usr",
                        "/usr/local/bin",
                        "/bin",
                        "/sbin",
                        "/etc",
                        "/var",
                        "/var/x",
                        "/tmp",
                        "/private",
                        "/private/var/x",
                        "/private/etc",
                        "/Applications",
                        "/Applications/Some.app/Contents",
                        "/cores",
                        "/opt",
                        "/opt/work",
                        "/opt/homebrew",
                        "/opt/homebrew/bin",
                        "/opt/local/lib/x",
                        "/Volumes/Work/System",
                        "/Volumes/Work/Applications/x",
                        "/Volumes/Work/private/var",
                    ][..],
                ),
                (WHOLE, &["/Users", "/Users/someone", "/Users/someone/"][..]),
                (
                    LIBRARY,
                    &[
                        "/Users/someone/Library",
                        "/Users/someone/Library/LaunchAgents",
                        "/Users/someone/Library/Mobile Documents/x",
                    ][..],
                ),
                (
                    DOT,
                    &[
                        "/Users/someone/.ssh",
                        "/Users/someone/.config",
                        "/Users/someone/.config/gh",
                        "/Users/someone/.626labs",
                        "/Users/someone/.626labs/agent",
                        "/Users/someone/.Trash",
                    ][..],
                ),
            ] {
                for folder in folders {
                    assert_eq!(refusal_for(folder), Some(want), "{folder}");
                }
            }
        }

        #[test]
        fn narrow_folders_pass() {
            for fine in [
                "/Users/someone/Projects",
                "/Users/someone/Projects/app/.github",
                "/Users/someone/Projects/Library",
                // Windows allows the three, so a Mac does too.
                "/Users/someone/Desktop",
                "/Users/someone/Documents",
                "/Users/someone/Downloads",
                "/Users/someone/Applications",
                "/Users/other",
                "/Users/Shared/work",
                "/Volumes/Work/app",
                "/Volumes/Work/Users/someone",
                "/opt/work/app",
                "/srv",
            ] {
                assert_eq!(refusal_for(fine), None, "{fine}");
            }
        }

        #[test]
        fn a_home_on_a_second_disk_keeps_the_same_rules() {
            let home = Path::new("/Volumes/Data/Users/someone");
            let reason = |f: &str| broad_folder_reason(Path::new(f), home);
            assert!(reason("/Volumes/Data").is_some());
            assert!(reason("/Volumes/Data/Users").is_some());
            assert!(reason("/Volumes/Data/Users/someone/.ssh").is_some());
            assert!(reason("/Volumes/Data/Users/someone/Library").is_some());
            assert_eq!(reason("/Volumes/Data/Users/someone/Projects"), None);
        }

        #[test]
        fn nothing_passes_when_a_path_is_not_a_full_path() {
            assert!(broad_folder_reason(Path::new("Projects"), Path::new(HOME)).is_some());
            for home in ["", "someone"] {
                assert!(
                    broad_folder_reason(Path::new("/Users/someone/Projects"), Path::new(home))
                        .is_some(),
                    "{home:?}"
                );
            }
        }
    }
}
