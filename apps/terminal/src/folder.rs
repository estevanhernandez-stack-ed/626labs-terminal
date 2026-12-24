//! The `--dir` argument and the folder checks. The text is checked before any
//! disk touch, with the same rules as the Agent's `check_path_text`; only then
//! must the folder exist and be a directory.

use std::path::PathBuf;

const MAX_PATH_CHARS: usize = 1024;

/// The environment variable that names the user's profile folder.
#[cfg(windows)]
pub const PROFILE_VAR: &str = "USERPROFILE";
/// The environment variable that names the user's profile folder.
#[cfg(not(windows))]
pub const PROFILE_VAR: &str = "HOME";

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
    ReservedName,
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
            Refusal::NotAbsolute => "The folder must be a full path such as C:\\Projects.",
            Refusal::NotFound => "That folder does not exist.",
            Refusal::NotADirectory => "That path is not a folder.",
            Refusal::MissingValue => "--dir needs a folder.",
        }
    }
}

fn is_reserved(component: &str) -> bool {
    let stem = component.split('.').next().unwrap_or("");
    let stem = stem.trim_end_matches([' ', '.']);
    RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem))
}

/// The text-only checks. No filesystem access.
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

/// Text checks first, then the folder must exist and be a directory.
pub fn check_folder(raw: &str) -> Result<PathBuf, Refusal> {
    let path = check_folder_text(raw)?;
    match std::fs::metadata(&path) {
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

    #[cfg(windows)] // mac-port item 5: Windows path form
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
