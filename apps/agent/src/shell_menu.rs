//! "Open in 626 Terminal" in Explorer's right-click menu.
//!
//! Three classic menu entries under HKEY_CURRENT_USER, so no admin rights:
//! on a folder, on the background of an open folder, and on a drive. Each
//! starts `terminal.exe --dir "<folder>"`. The Terminal checks the folder as
//! it checks every `--dir` (no network or device path), and a second launch
//! opens a tab in the window that is already there.
//!
//! The Agent rewrites the entries at each start, so a moved install fixes
//! itself, and the uninstall hook removes them. Nothing here comes from the
//! Lab: the only variable part is the path of `terminal.exe` beside this
//! exe, and a path that could change the command's meaning is not written.
//!
//! On Windows 11 a classic entry shows under "Show more options" (or with
//! Shift and a right-click). The Windows 11 menu itself takes its entry from
//! a package (`menu_package`). With that package on record, only the drive's
//! classic entry stays: the package has no entry for a drive, and a classic
//! entry for a folder would show beside the package's.

use std::path::Path;

/// `HKCU\<CLASSES_KEY>` holds the current user's file-type and menu entries.
pub const CLASSES_KEY: &str = r"Software\Classes";
/// The name of our entry's key under each `shell` key.
pub const VERB: &str = "626Labs.Terminal";
/// The words in the menu.
pub const MENU_TEXT: &str = "Open in 626 Terminal";
/// Where the entry goes: a folder, a folder's background, a drive.
pub const TARGETS: [&str; 3] = [
    r"Directory\shell",
    r"Directory\Background\shell",
    r"Drive\shell",
];

/// The classic entries to keep. All three without the package. With it, only
/// the drive's.
pub fn classic_targets(packaged: bool) -> &'static [&'static str] {
    if packaged {
        &TARGETS[2..]
    } else {
        &TARGETS
    }
}

/// The command for the menu entry: `"<terminal.exe>" --dir "%V"`. Explorer
/// puts the folder in place of `%V`. `None` for a path that is not absolute,
/// or that holds a character Explorer or the command line would act on: a
/// quote, a percent sign or a control character.
pub fn menu_command(terminal: &Path) -> Option<String> {
    let text = terminal.to_str()?;
    if !terminal.is_absolute() || text.chars().any(|c| c == '"' || c == '%' || c.is_control()) {
        return None;
    }
    Some(format!("\"{text}\" --dir \"%V\""))
}

/// Writes the three entries under `classes` for `terminal`. Idempotent.
#[cfg(windows)]
pub fn write_at(classes: &str, terminal: &Path) -> std::io::Result<()> {
    write_targets(classes, terminal, &TARGETS)
}

/// Sets the entries under `classes` for `terminal`: writes the classic
/// entries to keep, and removes ours from the other places. Idempotent.
#[cfg(windows)]
pub fn set_at(classes: &str, terminal: &Path, packaged: bool) -> std::io::Result<()> {
    let keep = classic_targets(packaged);
    write_targets(classes, terminal, keep)?;
    remove_targets(classes, TARGETS.iter().filter(|t| !keep.contains(t)))
}

#[cfg(windows)]
fn write_targets(classes: &str, terminal: &Path, targets: &[&str]) -> std::io::Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let command = menu_command(terminal)
        .ok_or_else(|| std::io::Error::other("the Terminal's path cannot go in a menu command"))?;
    let icon = terminal.to_string_lossy().into_owned();
    let root = RegKey::predef(HKEY_CURRENT_USER);
    for target in targets {
        let (key, _) = root.create_subkey(format!("{classes}\\{target}\\{VERB}"))?;
        key.set_value("", &MENU_TEXT)?;
        key.set_value("Icon", &icon)?;
        let (cmd, _) = key.create_subkey("command")?;
        cmd.set_value("", &command)?;
    }
    Ok(())
}

/// Removes the three entries under `classes`. Missing is fine. Only our own
/// key goes: another program's entries beside it stay.
#[cfg(windows)]
pub fn remove_at(classes: &str) -> std::io::Result<()> {
    remove_targets(classes, TARGETS.iter())
}

#[cfg(windows)]
fn remove_targets<'a>(
    classes: &str,
    targets: impl Iterator<Item = &'a &'static str>,
) -> std::io::Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let root = RegKey::predef(HKEY_CURRENT_USER);
    let mut result = Ok(());
    for target in targets {
        match root.delete_subkey_all(format!("{classes}\\{target}\\{VERB}")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => result = Err(e),
            _ => {}
        }
    }
    result
}

/// Run at each Agent start. With `terminal.exe` beside this exe the entries
/// point at it; without it they go, so the menu never points at nothing.
/// `packaged` says that the menu package is on record for this user.
#[cfg(windows)]
pub fn sync(packaged: bool) {
    let terminal = pipe::win::sibling_exe("terminal.exe")
        .ok()
        .filter(|p| p.is_file());
    let _ = match terminal {
        Some(path) => set_at(CLASSES_KEY, &path, packaged),
        None => remove_at(CLASSES_KEY),
    };
}

/// The uninstall hook's part. Errors are ignored.
#[cfg(windows)]
pub fn remove() {
    let _ = remove_at(CLASSES_KEY);
}

#[cfg(not(windows))]
pub fn sync(_packaged: bool) {}

#[cfg(not(windows))]
pub fn remove() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)] // Explorer menu command, Windows only
    #[test]
    fn the_command_quotes_the_exe_and_the_folder() {
        let exe = Path::new(r"C:\Users\some one\AppData\Local\626Labs.Agent\current\terminal.exe");
        assert_eq!(
            menu_command(exe).as_deref(),
            Some(
                r#""C:\Users\some one\AppData\Local\626Labs.Agent\current\terminal.exe" --dir "%V""#
            )
        );
    }

    #[test]
    fn a_path_that_could_change_the_command_is_refused() {
        for bad in [
            r#"C:\a"b\terminal.exe"#,
            r"C:\a%V\terminal.exe",
            r"C:\100%\terminal.exe",
            "C:\\a\nb\\terminal.exe",
            r"terminal.exe",
            r"current\terminal.exe",
            "",
        ] {
            assert_eq!(menu_command(Path::new(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn the_entries_are_per_user_and_only_for_folders_and_drives() {
        assert_eq!(CLASSES_KEY, r"Software\Classes");
        assert_eq!(
            TARGETS,
            [
                r"Directory\shell",
                r"Directory\Background\shell",
                r"Drive\shell"
            ]
        );
        // Never on every file type.
        assert!(!TARGETS.iter().any(|t| t.starts_with('*')));
        assert!(!VERB.contains('\\'));
    }

    /// A scratch key under HKCU, removed when the test ends. Each test has
    /// a key of its own right under `Software`: with a shared parent, the
    /// test that removed it last could do so while another test made its
    /// key there, and Windows then refuses that key (error 1018).
    #[cfg(windows)]
    struct Scratch(String);

    #[cfg(windows)]
    impl Scratch {
        fn new(name: &str) -> Self {
            let path = format!(
                r"Software\626Labs.Test.shell-menu-{}-{name}",
                std::process::id()
            );
            let _ =
                winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).delete_subkey_all(&path);
            Scratch(path)
        }
        fn read(&self, sub: &str, value: &str) -> Option<String> {
            winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
                .open_subkey(format!("{}\\{sub}", self.0))
                .ok()?
                .get_value(value)
                .ok()
        }
    }

    #[cfg(windows)]
    impl Drop for Scratch {
        fn drop(&mut self) {
            let root = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
            let _ = root.delete_subkey_all(&self.0);
        }
    }

    #[cfg(windows)]
    #[test]
    fn write_makes_the_three_entries() {
        let scratch = Scratch::new("write");
        let exe = Path::new(r"C:\Apps\626Labs.Agent\current\terminal.exe");
        write_at(&scratch.0, exe).unwrap();
        for target in TARGETS {
            let key = format!("{target}\\{VERB}");
            assert_eq!(scratch.read(&key, "").as_deref(), Some(MENU_TEXT));
            assert_eq!(
                scratch.read(&key, "Icon").as_deref(),
                Some(r"C:\Apps\626Labs.Agent\current\terminal.exe")
            );
            assert_eq!(
                scratch.read(&format!("{key}\\command"), "").as_deref(),
                Some(r#""C:\Apps\626Labs.Agent\current\terminal.exe" --dir "%V""#)
            );
        }
    }

    #[test]
    fn with_the_package_only_the_drive_keeps_a_classic_entry() {
        assert_eq!(classic_targets(false), TARGETS);
        assert_eq!(classic_targets(true), [r"Drive\shell"]);
    }

    #[cfg(windows)]
    #[test]
    fn without_the_package_all_three_classic_entries_are_set() {
        let scratch = Scratch::new("set-all");
        set_at(&scratch.0, Path::new(r"C:\Apps\terminal.exe"), false).unwrap();
        for target in TARGETS {
            let key = format!("{target}\\{VERB}");
            assert_eq!(
                scratch.read(&key, "").as_deref(),
                Some(MENU_TEXT),
                "{target}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn with_the_package_the_folder_entries_go_and_the_drives_stays() {
        let scratch = Scratch::new("set-packaged");
        let exe = Path::new(r"C:\Apps\terminal.exe");
        // The state an earlier release left: all three.
        write_at(&scratch.0, exe).unwrap();
        // Another program's entry beside ours.
        let root = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
        let (other, _) = root
            .create_subkey(format!(r"{}\Directory\shell\OtherApp", scratch.0))
            .unwrap();
        other.set_value("", &"Open in Other").unwrap();

        set_at(&scratch.0, exe, true).unwrap();
        for gone in [r"Directory\shell", r"Directory\Background\shell"] {
            assert_eq!(scratch.read(&format!("{gone}\\{VERB}"), ""), None, "{gone}");
        }
        assert_eq!(
            scratch
                .read(&format!(r"Drive\shell\{VERB}\command"), "")
                .as_deref(),
            Some(r#""C:\Apps\terminal.exe" --dir "%V""#)
        );
        assert_eq!(
            scratch.read(r"Directory\shell\OtherApp", "").as_deref(),
            Some("Open in Other")
        );

        // The package went away: all three come back.
        set_at(&scratch.0, exe, false).unwrap();
        for target in TARGETS {
            let key = format!("{target}\\{VERB}");
            assert_eq!(
                scratch.read(&key, "").as_deref(),
                Some(MENU_TEXT),
                "{target}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_refused_path_sets_nothing_and_removes_nothing() {
        let scratch = Scratch::new("set-refused");
        write_at(&scratch.0, Path::new(r"C:\Apps\terminal.exe")).unwrap();
        assert!(set_at(&scratch.0, Path::new(r"C:\a%V\terminal.exe"), true).is_err());
        for target in TARGETS {
            let key = format!("{target}\\{VERB}\\command");
            assert_eq!(
                scratch.read(&key, "").as_deref(),
                Some(r#""C:\Apps\terminal.exe" --dir "%V""#),
                "{target}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_second_write_follows_a_moved_install() {
        let scratch = Scratch::new("moved");
        write_at(&scratch.0, Path::new(r"C:\Old\terminal.exe")).unwrap();
        write_at(&scratch.0, Path::new(r"D:\New\terminal.exe")).unwrap();
        let cmd = scratch.read(&format!(r"Directory\shell\{VERB}\command"), "");
        assert_eq!(cmd.as_deref(), Some(r#""D:\New\terminal.exe" --dir "%V""#));
    }

    #[cfg(windows)]
    #[test]
    fn a_refused_path_writes_nothing() {
        let scratch = Scratch::new("refused");
        assert!(write_at(&scratch.0, Path::new(r"C:\a%V\terminal.exe")).is_err());
        assert_eq!(scratch.read(&format!(r"Directory\shell\{VERB}"), ""), None);
    }

    #[cfg(windows)]
    #[test]
    fn remove_takes_our_entries_and_leaves_the_neighbours() {
        let scratch = Scratch::new("remove");
        write_at(&scratch.0, Path::new(r"C:\Apps\terminal.exe")).unwrap();
        // Another program's entry beside ours.
        let root = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
        let (other, _) = root
            .create_subkey(format!(r"{}\Directory\shell\OtherApp", scratch.0))
            .unwrap();
        other.set_value("", &"Open in Other").unwrap();

        remove_at(&scratch.0).unwrap();
        for target in TARGETS {
            assert_eq!(scratch.read(&format!("{target}\\{VERB}"), ""), None);
        }
        assert_eq!(
            scratch.read(r"Directory\shell\OtherApp", "").as_deref(),
            Some("Open in Other")
        );
        // Nothing left to remove is not an error.
        remove_at(&scratch.0).unwrap();
    }
}
