//! The `--dir` argument and the folder checks. The text is checked before any
//! disk touch, with the same rules as the Agent's `check_path_text`; only then
//! must the folder exist and be a directory.
//!
//! The text rules have one form for Windows paths and one for Unix paths. On
//! macOS a folder must also be on a local file system, as a share mounted
//! under `/Volumes` looks like any other folder in its text.

use std::path::PathBuf;

const MAX_PATH_CHARS: usize = 1024;

/// The environment variable that names the user's profile folder.
#[cfg(windows)]
pub const PROFILE_VAR: &str = "USERPROFILE";
/// The environment variable that names the user's profile folder.
#[cfg(not(windows))]
pub const PROFILE_VAR: &str = "HOME";

#[cfg(windows)]
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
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
    NotFound,
    NotADirectory,
    MissingValue,
}

impl Refusal {
    /// Plain text for the window. Never holds the folder text itself.
    pub fn message(&self) -> &'static str {
        match self {
            Refusal::EmptyPath => "The folder is empty.",
            Refusal::PathTooLong => "The folder path is too long.",
            Refusal::ControlCharacters => "The folder path has control characters.",
            Refusal::NetworkPath => "Network folders are not allowed.",
            Refusal::DevicePath => "Device paths are not allowed.",
            Refusal::ReservedName => "The folder path has a reserved device name.",
            Refusal::AlternateStream => "The folder path has a colon in a name.",
            Refusal::ParentReference => "The folder path has a parent (..) part.",
            #[cfg(windows)]
            Refusal::NotAbsolute => "The folder must be a full path such as C:\\Projects.",
            #[cfg(not(windows))]
            Refusal::NotAbsolute => "The folder must be a full path such as /Users/you/Projects.",
            Refusal::NotFound => "That folder does not exist.",
            Refusal::NotADirectory => "That path is not a folder.",
            Refusal::MissingValue => "--dir needs a folder.",
        }
    }
}

#[cfg(windows)]
fn is_reserved(component: &str) -> bool {
    let stem = component.split('.').next().unwrap_or("");
    let stem = stem.trim_end_matches([' ', '.']);
    RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem))
}

/// The text-only checks. No filesystem access.
#[cfg(windows)]
pub fn check_folder_text(raw: &str) -> Result<PathBuf, Refusal> {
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
    let bytes = unified.as_bytes();
    if !(bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\')
    {
        return Err(Refusal::NotAbsolute);
    }
    for part in unified[3..].split('\\').filter(|p| !p.is_empty()) {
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

/// Names at the top of a Mac's disk that are not folders: they tell the
/// system how to look up what follows. `/.nofollow/Users/x` opens the same
/// folder as `/Users/x`, and the disk gives the long form back as it is.
#[cfg(unix)]
const LOOKUP_PREFIXES: [&str; 4] = [".file", ".nofollow", ".resolve", ".vol"];

/// The text-only checks of a Unix path. No filesystem access. `~` is never
/// expanded here, so a path that starts with it is not a full path. The
/// Agent's `check_path_text` has the same rules.
#[cfg(unix)]
pub fn check_folder_text(raw: &str) -> Result<PathBuf, Refusal> {
    if raw.trim().is_empty() {
        return Err(Refusal::EmptyPath);
    }
    if raw.chars().count() > MAX_PATH_CHARS {
        return Err(Refusal::PathTooLong);
    }
    if raw.chars().any(|c| c.is_control()) {
        return Err(Refusal::ControlCharacters);
    }
    if !raw.starts_with('/') {
        return Err(Refusal::NotAbsolute);
    }
    if raw.starts_with("//") {
        return Err(Refusal::NetworkPath);
    }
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
fn mount_flags(path: &std::path::Path) -> Option<u32> {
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
pub(crate) fn on_local_disk(path: &std::path::Path) -> bool {
    mount_flags(path).is_some_and(is_local)
}

/// Text checks first, then the folder must exist and be a directory. On macOS
/// it must also be on a local file system.
pub fn check_folder(raw: &str) -> Result<PathBuf, Refusal> {
    let path = check_folder_text(raw)?;
    match std::fs::metadata(&path) {
        #[cfg(target_os = "macos")]
        Ok(meta) if meta.is_dir() && !on_local_disk(&path) => Err(Refusal::NetworkPath),
        Ok(meta) if meta.is_dir() => Ok(path),
        Ok(_) => Err(Refusal::NotADirectory),
        Err(_) => Err(Refusal::NotFound),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirArg {
    None,
    Value(String),
    MissingValue,
}

/// Explorer's menu starts the Terminal with `--dir "%V"`. For a drive that
/// is `--dir "C:\"`, and Windows reads the backslash and the closing quote
/// as a quote character: the value arrives as `C:"`. Only that exact shape
/// (a letter, a colon, one quote) is put back to `C:\`. Every other value
/// stays as it came, and goes through the folder checks.
pub fn repair_drive_root(value: &str) -> String {
    let b = value.as_bytes();
    if b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'"' {
        format!("{}:\\", &value[..1])
    } else {
        value.to_owned()
    }
}

/// Reads the arguments after the program name. Only `--dir <folder>` counts;
/// anything else is ignored. The last `--dir` wins.
pub fn parse_args<S: AsRef<str>>(args: &[S]) -> DirArg {
    let mut out = DirArg::None;
    let mut i = 0;
    while i < args.len() {
        if args[i].as_ref() == "--dir" {
            match args.get(i + 1) {
                Some(v) => {
                    out = DirArg::Value(repair_drive_root(v.as_ref()));
                    i += 1;
                }
                None => out = DirArg::MissingValue,
            }
        }
        i += 1;
    }
    out
}

/// Turns the parsed argument into a checked folder: `Ok(None)` when there is
/// no `--dir`.
pub fn resolve(arg: &DirArg) -> Result<Option<PathBuf>, Refusal> {
    match arg {
        DirArg::None => Ok(None),
        DirArg::MissingValue => Err(Refusal::MissingValue),
        DirArg::Value(v) => check_folder(v).map(Some),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_from_explorers_menu_is_put_back() {
        // What `--dir "C:\"` becomes on the way in.
        assert_eq!(parse_args(&["--dir", "C:\""]), DirArg::Value("C:\\".into()));
        assert_eq!(repair_drive_root("d:\""), "d:\\");
        #[cfg(windows)]
        assert!(check_folder_text(&repair_drive_root("C:\"")).is_ok());
        // Nothing else is changed.
        for other in [
            "C:\\Users\\me\"",
            "\"",
            "C:",
            "C:\"\"",
            "1:\"",
            "CC:\"",
            "C:\\\"",
            "\\\\h\\s\"",
        ] {
            assert_eq!(repair_drive_root(other), other, "{other:?}");
        }
    }

    #[test]
    fn no_arguments_means_no_dir() {
        assert_eq!(parse_args::<&str>(&[]), DirArg::None);
    }

    #[test]
    fn dir_with_a_value() {
        assert_eq!(
            parse_args(&["--dir", r"C:\Projects"]),
            DirArg::Value(r"C:\Projects".into())
        );
    }

    #[test]
    fn dir_without_a_value() {
        assert_eq!(parse_args(&["--dir"]), DirArg::MissingValue);
        assert_eq!(parse_args(&["--x", "--dir"]), DirArg::MissingValue);
    }

    #[test]
    fn unknown_arguments_are_ignored() {
        assert_eq!(parse_args(&["--bogus", "x", "-d", "y"]), DirArg::None);
        assert_eq!(
            parse_args(&["--bogus", "--dir", r"C:\a", "extra"]),
            DirArg::Value(r"C:\a".into())
        );
    }

    #[cfg(windows)]
    #[test]
    fn refuses_every_bad_path_shape_by_text() {
        let cases: &[(&str, Refusal)] = &[
            ("", Refusal::EmptyPath),
            ("   ", Refusal::EmptyPath),
            (r"\\server\share\x", Refusal::NetworkPath),
            ("//server/share/x", Refusal::NetworkPath),
            (r"\\?\C:\Users\x", Refusal::DevicePath),
            (r"\\?\UNC\server\share", Refusal::DevicePath),
            (r"\\.\pipe\x", Refusal::DevicePath),
            (r"\\.\PhysicalDrive0", Refusal::DevicePath),
            (r"\??\C:\x", Refusal::DevicePath),
            (r"C:\Projects\CON", Refusal::ReservedName),
            (r"C:\Projects\nul.txt", Refusal::ReservedName),
            (r"C:\Projects\com1 .log", Refusal::ReservedName),
            (r"C:\Projects\LPT9", Refusal::ReservedName),
            (r"C:\Projects\a:secret", Refusal::AlternateStream),
            (r"C:\Projects\a::$DATA", Refusal::AlternateStream),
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
            assert_eq!(check_folder_text(raw).as_ref().err(), Some(want), "{raw:?}");
        }
        assert_eq!(
            check_folder_text(&format!(r"C:\{}", "a".repeat(1100))),
            Err(Refusal::PathTooLong)
        );
        assert_eq!(
            check_folder_text("C:/Projects/x"),
            Ok(PathBuf::from(r"C:\Projects\x"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn refuses_every_bad_unix_path_shape_by_text() {
        let cases: &[(&str, Refusal)] = &[
            ("", Refusal::EmptyPath),
            ("   ", Refusal::EmptyPath),
            ("/Users/someone/a\nb", Refusal::ControlCharacters),
            ("/Users/someone/a\u{0}b", Refusal::ControlCharacters),
            ("Projects/x", Refusal::NotAbsolute),
            ("./x", Refusal::NotAbsolute),
            ("../x", Refusal::NotAbsolute),
            ("~", Refusal::NotAbsolute),
            ("~/x", Refusal::NotAbsolute),
            ("~someone/x", Refusal::NotAbsolute),
            (r"C:\Projects", Refusal::NotAbsolute),
            (r"\\server\share", Refusal::NotAbsolute),
            ("//server/share/x", Refusal::NetworkPath),
            ("///Users/someone", Refusal::NetworkPath),
            ("/Users/someone/../other", Refusal::ParentReference),
            ("/Users/someone/..", Refusal::ParentReference),
            ("/dev", Refusal::DevicePath),
            ("/dev/", Refusal::DevicePath),
            ("/dev/x", Refusal::DevicePath),
            ("/DEV/fd", Refusal::DevicePath),
            ("/./dev/fd", Refusal::DevicePath),
            ("/proc", Refusal::DevicePath),
            ("/proc/self", Refusal::DevicePath),
        ];
        for (raw, want) in cases {
            assert_eq!(check_folder_text(raw).as_ref().err(), Some(want), "{raw:?}");
        }
        assert_eq!(
            check_folder_text(&format!("/{}", "a".repeat(MAX_PATH_CHARS))),
            Err(Refusal::PathTooLong)
        );
        for good in [
            "/",
            "/Users/someone/Projects",
            "/Users/someone/Projects/",
            "/Users//someone///x",
            "/devices",
            "/procedures/a",
            "/Users/someone/dev/proc",
            "/Users/someone/a..b/...",
            // Names a Windows path may not have are plain names here.
            "/Users/someone/CON/a:b",
        ] {
            assert_eq!(check_folder_text(good), Ok(PathBuf::from(good)), "{good}");
        }
        let longest = format!("/{}", "a".repeat(MAX_PATH_CHARS - 1));
        assert!(check_folder_text(&longest).is_ok());
    }

    /// The Agent's `check_path_text` runs the same table, so the two apps
    /// cannot drift apart.
    #[cfg(unix)]
    #[test]
    fn the_shared_unix_path_table_holds() {
        let rows: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../../agent/tests/unix-path-cases.json")).unwrap();
        assert!(rows.len() >= 40, "{}", rows.len());
        for row in rows {
            let mut raw = row["path"].as_str().unwrap().to_owned();
            raw.push_str(&"a".repeat(row["pad"].as_u64().unwrap_or(0) as usize));
            let word = match check_folder_text(&raw) {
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

    #[cfg(unix)]
    #[test]
    fn a_unix_text_refusal_never_touches_the_disk() {
        // Neither folder exists, yet the answer is the text rule.
        assert_eq!(
            check_folder("//nowhere-host/share"),
            Err(Refusal::NetworkPath)
        );
        assert_eq!(check_folder("/dev/no-such"), Err(Refusal::DevicePath));
        assert_eq!(check_folder("/no-such-626/dir"), Err(Refusal::NotFound));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_followed_to_its_folder() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("terminal-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("real")).unwrap();
        std::fs::write(dir.join("file"), b"x").unwrap();
        for (to, link) in [("real", "good"), ("file", "flat"), ("gone", "broken")] {
            symlink(dir.join(to), dir.join(link)).unwrap();
        }
        let check = |name: &str| check_folder(dir.join(name).to_str().unwrap());
        assert_eq!(check("good"), Ok(dir.join("good")));
        assert_eq!(check("flat"), Err(Refusal::NotADirectory));
        assert_eq!(check("broken"), Err(Refusal::NotFound));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // No network share exists where the tests run, so the flag test is a
    // function of the flags alone.
    #[cfg(target_os = "macos")]
    #[test]
    fn only_a_local_file_system_is_taken() {
        let local = libc::MNT_LOCAL as u32;
        assert!(is_local(local));
        assert!(is_local(local | libc::MNT_RDONLY as u32));
        assert!(!is_local(0));
        assert!(!is_local(!local));
        assert!(mount_flags(&std::env::temp_dir()).is_some_and(is_local));
        assert_eq!(mount_flags(std::path::Path::new("/no-such-626")), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_full_path_message_shows_a_mac_folder() {
        assert_eq!(
            Refusal::NotAbsolute.message(),
            "The folder must be a full path such as /Users/you/Projects."
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_text_refusal_never_touches_the_disk() {
        // The folder does not exist, yet the answer is the text rule, not NotFound.
        assert_eq!(
            check_folder(r"\\nowhere-host\share"),
            Err(Refusal::NetworkPath)
        );
        assert_eq!(check_folder(r"Q:\no-such\CON"), Err(Refusal::ReservedName));
        assert_eq!(check_folder(r"Q:\no-such\dir"), Err(Refusal::NotFound));
    }

    #[test]
    fn a_folder_must_exist_and_be_a_directory() {
        let dir = std::env::temp_dir().join(format!("terminal-folder-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(check_folder(dir.to_str().unwrap()), Ok(dir.clone()));
        assert_eq!(
            check_folder(file.to_str().unwrap()),
            Err(Refusal::NotADirectory)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn resolve_maps_a_unix_argument() {
        assert_eq!(resolve(&DirArg::None), Ok(None));
        assert_eq!(resolve(&DirArg::MissingValue), Err(Refusal::MissingValue));
        assert_eq!(
            resolve(&DirArg::Value("//h/s".into())),
            Err(Refusal::NetworkPath)
        );
        assert_eq!(
            resolve(&DirArg::Value("/".into())),
            Ok(Some(PathBuf::from("/")))
        );
    }

    #[cfg(windows)]
    #[test]
    fn resolve_maps_the_parsed_argument() {
        assert_eq!(resolve(&DirArg::None), Ok(None));
        assert_eq!(resolve(&DirArg::MissingValue), Err(Refusal::MissingValue));
        assert_eq!(
            resolve(&DirArg::Value(r"\\h\s".into())),
            Err(Refusal::NetworkPath)
        );
    }
}
