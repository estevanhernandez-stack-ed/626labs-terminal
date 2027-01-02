//! A Markdown file for the panel: which file may open, and how it is read.
//!
//! The person asks for a file by a click on a path, by the `md` command, by
//! the file dialog, or by a link in a file that is open. The text of the
//! path is checked before any disk access: the folder rules of `folder.rs`
//! (no network path, no device path, no reserved name, no colon in a name),
//! then the type. Only then are links resolved, and the real file is checked
//! again. So a `plan.md` that is a link to another kind of file, or to a
//! network share, is refused.
//!
//! The text rules have one form for Windows paths and one for Unix paths.
//! On macOS `~/` at the start is the home folder, and the real file must be
//! on a local file system: a share mounted under `/Volumes` looks like any
//! other folder in its text.
//!
//! A link inside a file has one more rule: it must stay under the folder
//! the file belongs to (see [`link_scope`]).
//!
//! Opening shows the file. Nothing in it runs, and nothing is written. The
//! one place that writes a file is the editor's save (`edit.rs`), and it
//! reads the file through the same checks first.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;

use crate::folder;

/// The largest file the panel opens, in bytes.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// The file types the panel opens, by the end of the name.
const TYPES: [(&str, Kind); 3] = [
    (".md", Kind::Markdown),
    (".markdown", Kind::Markdown),
    (".mmd", Kind::Diagram),
];

/// What a file is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Markdown text.
    Markdown,
    /// Mermaid source: one diagram.
    Diagram,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A rule of `folder.rs` on the path's text, or the file is missing.
    Path(folder::Refusal),
    /// A name that ends in a dot or a space. Windows opens another name.
    TrailingDot,
    NotMarkdown,
    NotAFile,
    TooLarge,
    NotText,
    OutsideRoot,
    MissingValue,
}

impl Refusal {
    /// Plain text for the window. Never holds the path itself.
    pub fn message(&self) -> &'static str {
        use folder::Refusal as F;
        match self {
            Refusal::Path(F::EmptyPath) => "The file path is empty.",
            Refusal::Path(F::PathTooLong) => "The file path is too long.",
            Refusal::Path(F::ControlCharacters) => "The file path has control characters.",
            Refusal::Path(F::NetworkPath) => "Files on the network do not open here.",
            Refusal::Path(F::DevicePath) => "Device paths are not allowed.",
            Refusal::Path(F::ReservedName) => "The file path has a reserved device name.",
            Refusal::Path(F::AlternateStream) => "The file path has a colon in a name.",
            #[cfg(windows)]
            Refusal::Path(F::ParentReference) => "The file path goes above its drive.",
            #[cfg(not(windows))]
            Refusal::Path(F::ParentReference) => "The file path goes above the top folder.",
            Refusal::Path(F::NotAbsolute) => "That file was not found from this tab's folder.",
            Refusal::Path(_) => "That file does not exist.",
            Refusal::TrailingDot => "The file path has a name that ends in a dot or a space.",
            Refusal::NotMarkdown => "Only .md, .markdown and .mmd files open here.",
            Refusal::NotAFile => "That path is not a file.",
            Refusal::TooLarge => "The file is over 2 MB.",
            Refusal::NotText => "The file is not UTF-8 text.",
            Refusal::OutsideRoot => "That link leads outside this folder.",
            Refusal::MissingValue => "--md needs a file.",
        }
    }
}

/// The kind of a file, from the end of its name. A name that is only the
/// type (`.md`) is not a file of that type.
pub fn kind_of(path: &str) -> Option<Kind> {
    #[cfg(windows)]
    let name = path.rsplit(['\\', '/']).next().unwrap_or("");
    // On Unix a `\` is a character of a name.
    #[cfg(unix)]
    let name = path.rsplit('/').next().unwrap_or("");
    let lower = name.to_lowercase();
    TYPES
        .iter()
        .find(|(end, _)| lower.ends_with(end) && lower.len() > end.len())
        .map(|(_, kind)| *kind)
}

#[cfg(windows)]
fn is_drive_path(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

/// The full path as text, with `.` and `..` worked out the way Windows does
/// it: on the text, before the disk. A path with no drive is joined to
/// `base`. Network and device paths pass through unchanged, for the text
/// check to refuse.
#[cfg(windows)]
fn full_text(base: Option<&str>, raw: &str) -> Result<String, Refusal> {
    let unified = raw.replace('/', "\\");
    let joined = if is_drive_path(&unified) || unified.starts_with('\\') {
        unified
    } else {
        let base = base.ok_or(Refusal::Path(folder::Refusal::NotAbsolute))?;
        format!("{}\\{}", base.replace('/', "\\"), unified)
    };
    if !is_drive_path(&joined) {
        return Ok(joined);
    }
    let (drive, rest) = joined.split_at(3);
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                parts
                    .pop()
                    .ok_or(Refusal::Path(folder::Refusal::ParentReference))?;
            }
            part => parts.push(part),
        }
    }
    Ok(format!("{drive}{}", parts.join("\\")))
}

/// The text-only checks. No filesystem access. `base` is the folder that a
/// path with no drive is read from.
#[cfg(windows)]
pub fn check_text(base: Option<&str>, raw: &str) -> Result<PathBuf, Refusal> {
    if raw.trim().is_empty() {
        return Err(Refusal::Path(folder::Refusal::EmptyPath));
    }
    let full = full_text(base, raw)?;
    let path = folder::check_folder_text(&full).map_err(Refusal::Path)?;
    if full[3..]
        .split('\\')
        .any(|part| part.ends_with('.') || part.ends_with(' '))
    {
        return Err(Refusal::TrailingDot);
    }
    kind_of(&full).ok_or(Refusal::NotMarkdown)?;
    Ok(path)
}

/// The full path as text on Unix, with `.` and `..` worked out on the text.
/// `~/` at the start is `home`. A path that is not absolute is joined to
/// `base`, never to the process's folder. A network form passes through
/// unchanged, for the text check to refuse.
#[cfg(unix)]
fn full_text(home: Option<&str>, base: Option<&str>, raw: &str) -> Result<String, Refusal> {
    let not_absolute = Refusal::Path(folder::Refusal::NotAbsolute);
    let absolute = |folder: &&str| folder.starts_with('/');
    let joined = if let Some(rest) = raw.strip_prefix("~/") {
        format!("{}/{rest}", home.filter(absolute).ok_or(not_absolute)?)
    } else if raw.starts_with('/') {
        raw.to_owned()
    } else if raw.starts_with('~') && raw.contains('/') {
        // `~someone/` is another person's home folder: it is not put in.
        return Err(not_absolute);
    } else {
        format!("{}/{raw}", base.filter(absolute).ok_or(not_absolute)?)
    };
    if joined.starts_with("//") {
        return Ok(joined);
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts
                    .pop()
                    .ok_or(Refusal::Path(folder::Refusal::ParentReference))?;
            }
            part => parts.push(part),
        }
    }
    Ok(format!("/{}", parts.join("/")))
}

/// The text-only checks of a Unix path. No filesystem access. `base` is the
/// folder that a relative path is read from.
#[cfg(unix)]
pub fn check_text(base: Option<&str>, raw: &str) -> Result<PathBuf, Refusal> {
    let home = std::env::var(folder::PROFILE_VAR).ok();
    check_text_from(home.as_deref(), base, raw)
}

/// [`check_text`], with the home folder passed in.
#[cfg(unix)]
fn check_text_from(home: Option<&str>, base: Option<&str>, raw: &str) -> Result<PathBuf, Refusal> {
    if raw.trim().is_empty() {
        return Err(Refusal::Path(folder::Refusal::EmptyPath));
    }
    // Before a `..` can drop the part that holds one.
    if raw.chars().any(char::is_control) {
        return Err(Refusal::Path(folder::Refusal::ControlCharacters));
    }
    let full = full_text(home, base, raw)?;
    let path = folder::check_folder_text(&full).map_err(Refusal::Path)?;
    if full
        .split('/')
        .any(|part| part.ends_with('.') || part.ends_with(' '))
    {
        return Err(Refusal::TrailingDot);
    }
    kind_of(&full).ok_or(Refusal::NotMarkdown)?;
    Ok(path)
}

/// A resolved path as plain text. Windows resolves to the `\\?\` form; a
/// network share behind a link or a mapped drive shows here and is refused.
#[cfg(windows)]
fn plain(resolved: &Path) -> Result<String, Refusal> {
    let text = resolved
        .to_str()
        .ok_or(Refusal::Path(folder::Refusal::NotFound))?;
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.to_ascii_uppercase().starts_with("UNC\\") => {
            Err(Refusal::Path(folder::Refusal::NetworkPath))
        }
        Some(rest) => Ok(rest.to_owned()),
        None => Ok(text.to_owned()),
    }
}

/// Follows links on disk, then checks the real path's text again.
#[cfg(windows)]
pub(crate) fn real(asked: &Path) -> Result<PathBuf, Refusal> {
    let resolved =
        std::fs::canonicalize(asked).map_err(|_| Refusal::Path(folder::Refusal::NotFound))?;
    let text = plain(&resolved)?;
    folder::check_folder_text(&text).map_err(Refusal::Path)
}

/// Follows links on disk, then checks the real path's text again, and on
/// macOS that it is on a local file system.
#[cfg(unix)]
pub(crate) fn real(asked: &Path) -> Result<PathBuf, Refusal> {
    #[cfg(target_os = "macos")]
    let local = folder::on_local_disk;
    #[cfg(not(target_os = "macos"))]
    let local = |_: &Path| true;
    real_on(asked, local)
}

/// [`real`], with the question about the file system passed in.
#[cfg(unix)]
fn real_on(asked: &Path, local: impl Fn(&Path) -> bool) -> Result<PathBuf, Refusal> {
    let not_found = Refusal::Path(folder::Refusal::NotFound);
    let resolved = std::fs::canonicalize(asked).map_err(|_| not_found)?;
    let text = resolved.to_str().ok_or(not_found)?;
    let path = folder::check_folder_text(text).map_err(Refusal::Path)?;
    if !local(&path) {
        return Err(Refusal::Path(folder::Refusal::NetworkPath));
    }
    Ok(path)
}

/// True when `path` is below `root`, both as resolved paths: the disk gave
/// their names, so they compare part by part as they are.
#[cfg(unix)]
pub fn within(path: &Path, root: &Path) -> bool {
    path != root && path.starts_with(root)
}

/// Opens a resolved file for reading on Unix. The open never waits on a FIFO
/// and never follows a link, and what was opened must be a regular file: the
/// path could have changed after it was looked at.
#[cfg(unix)]
pub(crate) fn open_file(path: &Path) -> Result<std::fs::File, Refusal> {
    use std::os::unix::fs::OpenOptionsExt;
    let not_found = Refusal::Path(folder::Refusal::NotFound);
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_NOCTTY)
        .open(path)
        .map_err(|_| not_found)?;
    if !file.metadata().map_err(|_| not_found)?.is_file() {
        return Err(Refusal::NotAFile);
    }
    Ok(file)
}

/// True when `path` is below `root`. Names compare without case, as on disk.
#[cfg(windows)]
pub fn within(path: &Path, root: &Path) -> bool {
    let mut parts = path.components();
    for want in root.components() {
        match parts.next() {
            Some(part) if part.as_os_str().eq_ignore_ascii_case(want.as_os_str()) => {}
            _ => return false,
        }
    }
    parts.next().is_some()
}

/// When a file was last changed and how long it is. The window asks for it
/// to see that the file changed on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stamp {
    pub modified_ms: u64,
    pub len: u64,
}

pub(crate) fn stamp_of(meta: &std::fs::Metadata) -> Stamp {
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Stamp {
        modified_ms,
        len: meta.len(),
    }
}

/// A file that passed every check, read whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    /// The real path, links resolved.
    pub path: PathBuf,
    pub kind: Kind,
    pub text: String,
    pub stamp: Stamp,
}

/// A file that passed every check, as its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Raw {
    /// The real path, links resolved.
    pub path: PathBuf,
    pub kind: Kind,
    pub bytes: Vec<u8>,
    pub stamp: Stamp,
    pub read_only: bool,
}

/// Opens a file for the panel. `base` is the folder a path with no drive is
/// read from. With `root`, the real file must be below that folder.
pub fn open(base: Option<&str>, raw: &str, root: Option<&str>) -> Result<Loaded, Refusal> {
    let raw = read(base, raw, root)?;
    Ok(Loaded {
        path: raw.path,
        kind: raw.kind,
        text: text_of(raw.bytes)?,
        stamp: raw.stamp,
    })
}

/// Every check of [`open`], and the file's bytes as they are on disk.
pub(crate) fn read(base: Option<&str>, raw: &str, root: Option<&str>) -> Result<Raw, Refusal> {
    let asked = check_text(base, raw)?;
    // Only now touch the disk.
    let path = real(&asked)?;
    let kind = kind_of(&path.to_string_lossy()).ok_or(Refusal::NotMarkdown)?;
    if let Some(root) = root {
        let root = folder::check_folder_text(root).map_err(Refusal::Path)?;
        if !within(&path, &real(&root)?) {
            return Err(Refusal::OutsideRoot);
        }
    }
    let meta = std::fs::metadata(&path).map_err(|_| Refusal::Path(folder::Refusal::NotFound))?;
    if !meta.is_file() {
        return Err(Refusal::NotAFile);
    }
    if meta.len() > MAX_BYTES {
        return Err(Refusal::TooLarge);
    }
    #[cfg(windows)]
    let file = std::fs::File::open(&path).map_err(|_| Refusal::Path(folder::Refusal::NotFound))?;
    #[cfg(unix)]
    let file = open_file(&path)?;
    let mut bytes = Vec::new();
    // One byte past the limit: a file that grew after the length was read.
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Refusal::Path(folder::Refusal::NotFound))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(Refusal::TooLarge);
    }
    Ok(Raw {
        path,
        kind,
        bytes,
        stamp: stamp_of(&meta),
        read_only: meta.permissions().readonly(),
    })
}

/// UTF-8 text, with a byte order mark cut off. Anything else is not text.
fn text_of(bytes: Vec<u8>) -> Result<String, Refusal> {
    decode(bytes).map(|(_, text)| text)
}

/// As [`text_of`], and whether the file started with a byte order mark.
pub(crate) fn decode(bytes: Vec<u8>) -> Result<(bool, String), Refusal> {
    let text = String::from_utf8(bytes).map_err(|_| Refusal::NotText)?;
    if text.contains('\0') {
        return Err(Refusal::NotText);
    }
    Ok(match text.strip_prefix('\u{feff}') {
        Some(rest) => (true, rest.to_owned()),
        None => (false, text),
    })
}

/// The stamp of a file that is open in the panel, or `None` when it is gone
/// or no longer passes the text checks.
pub fn stamp(path: &str) -> Option<Stamp> {
    let asked = check_text(None, path).ok()?;
    let meta = std::fs::metadata(asked).ok()?;
    meta.is_file().then(|| stamp_of(&meta))
}

/// For a link inside the file `from`: the folder the link's path is read
/// from, and the folder it must stay under. That is the tab's folder when
/// the file is below it, and the file's own folder when it is not (a file
/// picked from somewhere else).
#[cfg(windows)]
pub fn link_scope(from: &str, tab_folder: Option<&str>) -> Result<(String, String), Refusal> {
    let from = check_text(None, from)?;
    let folder = from
        .parent()
        .ok_or(Refusal::Path(folder::Refusal::NotAbsolute))?
        .to_string_lossy()
        .into_owned();
    let tab = tab_folder
        .and_then(|t| folder::check_folder_text(t).ok())
        .filter(|t| within(&from, t));
    let root = match tab {
        Some(t) => t.to_string_lossy().into_owned(),
        None => folder.clone(),
    };
    Ok((folder, root))
}

/// The Unix form of the link rule. Both folders are resolved first, as
/// [`within`] compares names as the disk gave them: a tab's folder may be
/// behind a link (`/tmp`), or typed in another case.
#[cfg(unix)]
pub fn link_scope(from: &str, tab_folder: Option<&str>) -> Result<(String, String), Refusal> {
    let asked = check_text(None, from)?;
    // A file that is gone keeps its path as text.
    let from = real(&asked).unwrap_or(asked);
    let folder = from
        .parent()
        .ok_or(Refusal::Path(folder::Refusal::NotAbsolute))?
        .to_string_lossy()
        .into_owned();
    let tab = tab_folder
        .and_then(|t| folder::check_folder_text(t).ok())
        .and_then(|t| real(&t).ok())
        .filter(|t| within(&from, t));
    let root = match tab {
        Some(t) => t.to_string_lossy().into_owned(),
        None => folder.clone(),
    };
    Ok((folder, root))
}

/// What `--md` asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocArg {
    None,
    MissingValue,
    Value { path: String, tab: Option<u32> },
}

/// Reads `--md <file>` and `--tab <id>` from the arguments after the
/// program name. The last of each wins. A `--tab` that is not a number is
/// ignored, and what follows it is read as usual: the file then opens
/// beside the tab in front.
pub fn parse_args<S: AsRef<str>>(args: &[S]) -> DocArg {
    let mut path: Option<Option<String>> = None;
    let mut tab = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_ref() {
            "--md" => {
                path = Some(args.get(i + 1).map(|v| v.as_ref().to_owned()));
                i += 1;
            }
            "--tab" => {
                tab = args.get(i + 1).and_then(|v| v.as_ref().parse::<u32>().ok());
            }
            _ => {}
        }
        i += 1;
    }
    match path {
        None => DocArg::None,
        Some(None) => DocArg::MissingValue,
        Some(Some(path)) => DocArg::Value { path, tab },
    }
}

/// What the window is told to open: a full path that passed the text
/// checks, and the tab it belongs beside (the tab in front when `None`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    pub path: String,
    pub tab: Option<u32>,
    /// The same launch opens a tab, and the file goes with that tab.
    pub new_tab: bool,
}

/// Turns `--md` into what the window opens. Text checks only: the window
/// asks for the file itself with `doc_open`, which runs every check. `cwd`
/// is the folder the command was started in, for a path with no drive.
pub fn asked(arg: &DocArg, cwd: Option<&str>) -> Result<Option<Asked>, Refusal> {
    match arg {
        DocArg::None => Ok(None),
        DocArg::MissingValue => Err(Refusal::MissingValue),
        DocArg::Value { path, tab } => Ok(Some(Asked {
            path: check_text(cwd, path)?.to_string_lossy().into_owned(),
            tab: *tab,
            new_tab: false,
        })),
    }
}

/// A file as the panel shows it. `html` is from `mdrender`: cleaned, with
/// no script, no `href` and no image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub path: String,
    /// The path for the tooltip: `path`, masked in broadcast mode.
    pub path_shown: String,
    pub name: String,
    pub kind: Kind,
    pub html: String,
    pub stamp: Stamp,
}

pub fn view(loaded: Loaded) -> View {
    let html = match loaded.kind {
        Kind::Markdown => mdrender::document(&loaded.text),
        Kind::Diagram => mdrender::diagram(&loaded.text),
    };
    View {
        name: loaded
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: loaded.path.to_string_lossy().into_owned(),
        path_shown: loaded.path.to_string_lossy().into_owned(),
        kind: loaded.kind,
        html,
        stamp: loaded.stamp,
    }
}

/// Opens the file a link in `from` names. The window sends the link's
/// `data-file` text back; it goes through the link rule again here, then
/// through every file check, and must stay under the link's folder.
pub fn open_link(from: &str, target: &str, tab_folder: Option<&str>) -> Result<Loaded, Refusal> {
    let target = mdrender::file_target(target).ok_or(Refusal::NotMarkdown)?;
    let (base, root) = link_scope(from, tab_folder)?;
    // In a file, `~` is a name like any other: a link never names the home
    // folder.
    #[cfg(unix)]
    let target = if target.starts_with('~') {
        format!("./{target}")
    } else {
        target
    };
    open(Some(&base), &target, Some(&root))
}

#[cfg(all(test, windows))]
mod tests;

#[cfg(test)]
mod pin_tests;

#[cfg(all(test, unix))]
mod unix_tests;
