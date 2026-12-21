//! The package that puts "Open in 626 Terminal" on the Windows 11 menu.
//!
//! The Windows 11 right-click menu shows a command only from a class that a
//! package names. `menu.msix` is that package: a signed manifest with no
//! program in it. It names `shellext.dll` and `terminal.exe` in a folder
//! given at registration, and that folder is the one this Agent runs from.
//!
//! The Agent registers the package for the current user at each start, when
//! the one on record is missing, of another version or for another folder.
//! No admin rights are needed. The uninstall hook removes it. Nothing here
//! comes from the Lab: the only variable part is the folder of this exe.
//!
//! Windows decides where the entry shows. On the newest menu it lands in the
//! "App extensions" submenu, and the user can move it to the main menu in
//! Settings > Personalization > Context menu. The package format has no
//! entry for a drive, so `shell_menu` keeps the classic entry for drives,
//! and keeps all three classic entries when the package cannot register.

use std::path::{Path, PathBuf};

/// The package's family name: its name and a hash of its publisher. It is
/// the same on every machine, and Windows finds the package by it.
pub const FAMILY_NAME: &str = "626Labs.Agent_njazqfm92dpar";
/// The package file, beside this exe.
pub const PACKAGE_FILE: &str = "menu.msix";
/// The files the package names, beside this exe.
pub const NAMED_FILES: [&str; 2] = ["shellext.dll", "terminal.exe"];

/// A package version: four numbers.
pub type Version = [u16; 4];

/// The package this install wants on record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub version: Version,
    /// The folder of this exe, which holds the package and the files it names.
    pub folder: PathBuf,
}

/// The package Windows has on record for this user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub version: Version,
    /// The folder given when it was registered.
    pub folder: String,
    /// The name that removes it.
    pub full_name: String,
}

/// What to do at an Agent start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Nothing,
    Register,
    Remove,
}

/// The package version for an app version: `0.13.0` is `0.13.0.0`. The
/// release puts the same version in the manifest. `None` for anything that
/// is not three numbers.
pub fn package_version(app: &str) -> Option<Version> {
    let mut parts = app.split('.');
    let mut version = [0u16; 4];
    for slot in version.iter_mut().take(3) {
        let part = parts.next()?;
        // An empty part has no digit to refuse, and then does not parse.
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    parts.next().is_none().then_some(version)
}

/// The package to want for an install in `folder`: only when the package
/// file and both files it names are there. Without them a registration
/// would put an entry in the menu that starts nothing.
pub fn wanted_in(folder: &Path, app_version: &str) -> Option<Wanted> {
    let all_there = std::iter::once(PACKAGE_FILE)
        .chain(NAMED_FILES)
        .all(|file| folder.join(file).is_file());
    all_there.then(|| Wanted {
        version: package_version(app_version).unwrap_or_default(),
        folder: folder.to_path_buf(),
    })
}

/// Two spellings of one folder: Windows ignores letter case, and a trailing
/// backslash changes nothing.
fn same_folder(a: &Path, b: &str) -> bool {
    fn plain(text: &str) -> String {
        text.trim_end_matches(['\\', '/']).to_lowercase()
    }
    a.to_str().is_some_and(|a| plain(a) == plain(b))
}

/// Register when there is none on record, or the one on record is of
/// another version (an update, or a step back) or for another folder (a
/// moved install). Remove when this install has no package to offer.
pub fn decide(wanted: Option<&Wanted>, found: Option<&Found>) -> Action {
    match (wanted, found) {
        (None, None) => Action::Nothing,
        (None, Some(_)) => Action::Remove,
        (Some(_), None) => Action::Register,
        (Some(wanted), Some(found)) => {
            if wanted.version == found.version && same_folder(&wanted.folder, &found.folder) {
                Action::Nothing
            } else {
                Action::Register
            }
        }
    }
}

/// Whether the package serves the menu after `action` ran, which tells the
/// caller the classic entries to keep. `done` says that the step with
/// Windows passed. A registration that failed still leaves a working entry
/// when an older package is on record for this same folder: it names the
/// same files. Any other failure leaves none.
pub fn serves_after(
    action: Action,
    done: bool,
    wanted: Option<&Wanted>,
    found: Option<&Found>,
) -> bool {
    match action {
        Action::Nothing => found.is_some(),
        Action::Register => {
            done || matches!((wanted, found), (Some(w), Some(f)) if same_folder(&w.folder, &f.folder))
        }
        Action::Remove => false,
    }
}

/// Registers the wanted package. Windows refuses a package that is on record
/// for another folder in the same version ("already installed with a
/// different external location"), and no option lifts that. So when the
/// first try fails and the one on record is for another folder, that one is
/// removed and the registration runs once more. A failure with this folder on
/// record gets no second try: the older package still serves the menu.
pub fn register_over(
    wanted: &Wanted,
    found: Option<&Found>,
    register: impl Fn(&Wanted) -> bool,
    remove: impl Fn(&str) -> bool,
) -> bool {
    if register(wanted) {
        return true;
    }
    let Some(other) = found.filter(|f| !same_folder(&wanted.folder, &f.folder)) else {
        return false;
    };
    remove(&other.full_name) && register(wanted)
}

/// A `file:` address for a full path on a drive: `C:\a b\c` is
/// `file:///C:/a%20b/c`. Windows takes the package and its folder as
/// addresses. `None` for a path that is not `X:\...`: a network or device
/// path is never registered.
pub fn file_uri(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    let bytes = text.as_bytes();
    let on_a_drive =
        bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    if !on_a_drive {
        return None;
    }
    let mut uri = format!("file:///{}:", bytes[0] as char);
    for part in text[2..].split('\\') {
        if part.is_empty() {
            continue;
        }
        if part == "." || part == ".." {
            return None;
        }
        uri.push('/');
        for byte in part.bytes() {
            let plain = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~');
            if plain {
                uri.push(byte as char);
            } else {
                uri.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    Some(uri)
}

/// Why a step with Windows failed. No text from Windows is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failed(pub i32);

#[cfg(windows)]
mod deployment {
    use super::{Failed, Found, Wanted, FAMILY_NAME, PACKAGE_FILE};
    use windows::core::HSTRING;
    use windows::Foundation::Uri;
    use windows::Management::Deployment::{AddPackageOptions, PackageManager};

    impl From<windows::core::Error> for Failed {
        fn from(error: windows::core::Error) -> Self {
            Failed(error.code().0)
        }
    }

    /// The package on record for the current user. An empty user id means
    /// the current user, and needs no admin rights.
    pub fn find() -> Result<Option<Found>, Failed> {
        let manager = PackageManager::new()?;
        let packages = manager.FindPackagesByUserSecurityIdPackageFamilyName(
            &HSTRING::new(),
            &HSTRING::from(FAMILY_NAME),
        )?;
        let Some(package) = packages.into_iter().next() else {
            return Ok(None);
        };
        let id = package.Id()?;
        let v = id.Version()?;
        Ok(Some(Found {
            version: [v.Major, v.Minor, v.Build, v.Revision],
            // Empty for a package that was registered with no folder.
            folder: package
                .EffectiveExternalPath()
                .map(|p| p.to_string())
                .unwrap_or_default(),
            full_name: id.FullName()?.to_string(),
        }))
    }

    /// Registers the package beside this exe, with this exe's folder as the
    /// place of the files it names. Windows checks the package's signature.
    pub fn register(wanted: &Wanted) -> Result<(), Failed> {
        let no_address = Failed(0);
        let package = super::file_uri(&wanted.folder.join(PACKAGE_FILE)).ok_or(no_address)?;
        let folder = super::file_uri(&wanted.folder).ok_or(no_address)?;
        let options = AddPackageOptions::new()?;
        options.SetExternalLocationUri(&Uri::CreateUri(&HSTRING::from(folder))?)?;
        // An update that steps back to an older release must also register.
        options.SetForceUpdateFromAnyVersion(true)?;
        let result = PackageManager::new()?
            .AddPackageByUriAsync(&Uri::CreateUri(&HSTRING::from(package))?, &options)?
            .join()?;
        result.ExtendedErrorCode()?.ok()?;
        Ok(())
    }

    pub fn remove(full_name: &str) -> Result<(), Failed> {
        let result = PackageManager::new()?
            .RemovePackageAsync(&HSTRING::from(full_name))?
            .join()?;
        result.ExtendedErrorCode()?.ok()?;
        Ok(())
    }
}

/// The package this install offers: the files beside this exe.
#[cfg(windows)]
fn wanted() -> Option<Wanted> {
    let exe = std::env::current_exe().ok()?;
    wanted_in(exe.parent()?, env!("CARGO_PKG_VERSION"))
}

/// Run at each Agent start, off the main thread: a registration can take
/// seconds. Returns whether the package is on record at the end, so the
/// caller knows which classic entries to keep. A failure is never fatal: the
/// classic entries then carry the menu.
#[cfg(windows)]
pub fn sync() -> bool {
    let wanted = wanted();
    // Not found and "could not ask" both lead to one try at registering.
    let found = deployment::find().ok().flatten();
    let action = decide(wanted.as_ref(), found.as_ref());
    // No forced close of the package's host process: a registration that
    // meets a busy host fails, and the next start tries again.
    let done = match action {
        Action::Nothing => true,
        Action::Register => wanted.as_ref().is_some_and(|w| {
            register_over(
                w,
                found.as_ref(),
                |w| deployment::register(w).is_ok(),
                |full_name| deployment::remove(full_name).is_ok(),
            )
        }),
        Action::Remove => found
            .as_ref()
            .is_some_and(|f| deployment::remove(&f.full_name).is_ok()),
    };
    serves_after(action, done, wanted.as_ref(), found.as_ref())
}

/// The uninstall hook's part. Errors are ignored.
#[cfg(windows)]
pub fn remove() {
    if let Ok(Some(found)) = deployment::find() {
        let _ = deployment::remove(&found.full_name);
    }
}

#[cfg(not(windows))]
pub fn sync() -> bool {
    false
}

#[cfg(not(windows))]
pub fn remove() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(version: Version, folder: &str) -> Wanted {
        Wanted {
            version,
            folder: PathBuf::from(folder),
        }
    }

    fn found(version: Version, folder: &str) -> Found {
        Found {
            version,
            folder: folder.to_owned(),
            full_name: "626Labs.Agent_0.13.0.0_x64__njazqfm92dpar".to_owned(),
        }
    }

    const HOME: &str = r"C:\Users\some one\AppData\Local\626Labs.Agent\current";

    #[test]
    fn an_app_version_becomes_a_four_part_package_version() {
        assert_eq!(package_version("0.13.0"), Some([0, 13, 0, 0]));
        assert_eq!(package_version("1.2.3"), Some([1, 2, 3, 0]));
        assert_eq!(package_version("10.0.65535"), Some([10, 0, 65535, 0]));
    }

    #[test]
    fn a_version_that_is_not_three_numbers_is_refused() {
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "1..3",
            "1.2.",
            "-1.2.3",
            "1.2.3-rc1",
            "1.2.65536",
            "+1.2.3",
            " 1.2.3",
        ] {
            assert_eq!(package_version(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn no_package_on_record_means_register() {
        let w = wanted([0, 13, 0, 0], HOME);
        assert_eq!(decide(Some(&w), None), Action::Register);
    }

    #[test]
    fn the_same_version_in_the_same_folder_means_nothing() {
        let w = wanted([0, 13, 0, 0], HOME);
        assert_eq!(
            decide(Some(&w), Some(&found([0, 13, 0, 0], HOME))),
            Action::Nothing
        );
    }

    #[test]
    fn another_spelling_of_the_folder_is_the_same_folder() {
        let w = wanted([0, 13, 0, 0], HOME);
        for same in [
            HOME.to_uppercase(),
            HOME.to_lowercase(),
            format!("{HOME}\\"),
        ] {
            assert_eq!(
                decide(Some(&w), Some(&found([0, 13, 0, 0], &same))),
                Action::Nothing,
                "{same}"
            );
        }
    }

    #[test]
    fn another_version_means_register_up_or_down() {
        let w = wanted([0, 13, 0, 0], HOME);
        for other in [
            [0, 12, 0, 0],
            [0, 14, 0, 0],
            [0, 13, 1, 0],
            [0, 13, 0, 1],
            [1, 13, 0, 0],
        ] {
            assert_eq!(
                decide(Some(&w), Some(&found(other, HOME))),
                Action::Register,
                "{other:?}"
            );
        }
    }

    #[test]
    fn another_folder_means_register() {
        let w = wanted([0, 13, 0, 0], HOME);
        for other in [
            r"D:\apps\626Labs.Agent\current",
            r"C:\Users\some one\AppData\Local\626Labs.Agent\current2",
            r"C:\Users\some one\AppData\Local\626Labs.Agent",
            "",
        ] {
            assert_eq!(
                decide(Some(&w), Some(&found([0, 13, 0, 0], other))),
                Action::Register,
                "{other:?}"
            );
        }
    }

    #[test]
    fn an_install_with_no_package_removes_the_one_on_record() {
        assert_eq!(
            decide(None, Some(&found([0, 13, 0, 0], HOME))),
            Action::Remove
        );
        assert_eq!(decide(None, None), Action::Nothing);
    }

    #[test]
    fn a_package_is_wanted_only_with_all_three_files() {
        let folder = std::env::temp_dir().join(format!("menu package {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let files = [PACKAGE_FILE, NAMED_FILES[0], NAMED_FILES[1]];
        for file in files {
            std::fs::write(folder.join(file), b"x").unwrap();
        }
        assert_eq!(
            wanted_in(&folder, "0.13.0"),
            Some(Wanted {
                version: [0, 13, 0, 0],
                folder: folder.clone()
            })
        );
        for missing in files {
            std::fs::remove_file(folder.join(missing)).unwrap();
            assert_eq!(wanted_in(&folder, "0.13.0"), None, "without {missing}");
            std::fs::write(folder.join(missing), b"x").unwrap();
        }
        // A folder with the right name is not the file.
        std::fs::remove_file(folder.join(PACKAGE_FILE)).unwrap();
        std::fs::create_dir(folder.join(PACKAGE_FILE)).unwrap();
        assert_eq!(wanted_in(&folder, "0.13.0"), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_package_serves_the_menu_after_a_registration_that_passed() {
        let w = wanted([0, 13, 0, 0], HOME);
        assert!(serves_after(Action::Register, true, Some(&w), None));
        let old = found([0, 12, 0, 0], r"D:\old\current");
        assert!(serves_after(Action::Register, true, Some(&w), Some(&old)));
    }

    #[test]
    fn a_failed_registration_serves_only_through_an_older_one_for_this_folder() {
        let w = wanted([0, 13, 0, 0], HOME);
        // Nothing on record: the classic entries must carry the menu.
        assert!(!serves_after(Action::Register, false, Some(&w), None));
        // An older package for this folder names the same files.
        let same = found([0, 12, 0, 0], &HOME.to_uppercase());
        assert!(serves_after(Action::Register, false, Some(&w), Some(&same)));
        // One for another folder points at files that are gone.
        let moved = found([0, 12, 0, 0], r"D:\old\current");
        assert!(!serves_after(
            Action::Register,
            false,
            Some(&w),
            Some(&moved)
        ));
    }

    /// Runs `register_over` with a registration that gives `answers` in
    /// order and a removal that gives `removal`. Returns the result and the
    /// calls made.
    fn run_register_over(
        found: Option<&Found>,
        answers: &[bool],
        removal: bool,
    ) -> (bool, Vec<String>) {
        let calls = std::cell::RefCell::new(Vec::new());
        let tries = std::cell::Cell::new(0);
        let w = wanted([0, 13, 0, 0], HOME);
        let result = register_over(
            &w,
            found,
            |asked| {
                assert_eq!(asked, &w);
                calls.borrow_mut().push("register".to_owned());
                let n = tries.get();
                tries.set(n + 1);
                answers[n]
            },
            |full_name| {
                calls.borrow_mut().push(format!("remove {full_name}"));
                removal
            },
        );
        (result, calls.into_inner())
    }

    const ELSEWHERE: &str = r"D:\portable\626";
    const REMOVE: &str = "remove 626Labs.Agent_0.13.0.0_x64__njazqfm92dpar";

    #[test]
    fn a_registration_that_passes_removes_nothing() {
        let other = found([0, 13, 0, 0], ELSEWHERE);
        for on_record in [None, Some(&other)] {
            let (result, calls) = run_register_over(on_record, &[true], true);
            assert!(result);
            assert_eq!(calls, ["register"]);
        }
    }

    #[test]
    fn a_refusal_with_another_folder_on_record_removes_it_and_tries_once_more() {
        let other = found([0, 13, 0, 0], ELSEWHERE);
        let (result, calls) = run_register_over(Some(&other), &[false, true], true);
        assert!(result);
        assert_eq!(calls, ["register", REMOVE, "register"]);

        // The second try can fail too. There is no third.
        let (result, calls) = run_register_over(Some(&other), &[false, false], true);
        assert!(!result);
        assert_eq!(calls, ["register", REMOVE, "register"]);
    }

    #[test]
    fn a_package_with_no_folder_on_record_is_another_folder() {
        let bare = found([0, 13, 0, 0], "");
        let (result, calls) = run_register_over(Some(&bare), &[false, true], true);
        assert!(result);
        assert_eq!(calls, ["register", REMOVE, "register"]);
    }

    #[test]
    fn a_removal_that_fails_ends_the_try() {
        let other = found([0, 13, 0, 0], ELSEWHERE);
        let (result, calls) = run_register_over(Some(&other), &[false], false);
        assert!(!result);
        assert_eq!(calls, ["register", REMOVE]);
    }

    #[test]
    fn a_refusal_with_this_folder_or_none_on_record_removes_nothing() {
        // An older package for this folder still serves the menu: it stays.
        let older = found([0, 12, 0, 0], HOME);
        let spelled = found([0, 12, 0, 0], &format!("{}\\", HOME.to_uppercase()));
        for on_record in [None, Some(&older), Some(&spelled)] {
            let (result, calls) = run_register_over(on_record, &[false], true);
            assert!(!result);
            assert_eq!(calls, ["register"]);
        }
    }

    #[test]
    fn the_start_registers_through_the_second_try() {
        let source = include_str!("menu_package.rs");
        let code = source.split("\nmod tests {").next().unwrap();
        let plain: String = code.split_whitespace().collect();
        assert_eq!(plain.matches("register_over(").count(), 2);
        assert!(plain.contains(
            "register_over(w,found.as_ref(),|w|deployment::register(w).is_ok(),|full_name|deployment::remove(full_name).is_ok(),)"
        ));
        assert_eq!(plain.matches("deployment::register(").count(), 1);
    }

    #[test]
    fn nothing_to_do_serves_when_a_package_is_on_record() {
        let w = wanted([0, 13, 0, 0], HOME);
        let f = found([0, 13, 0, 0], HOME);
        assert!(serves_after(Action::Nothing, true, Some(&w), Some(&f)));
        assert!(!serves_after(Action::Nothing, true, None, None));
    }

    #[test]
    fn a_removal_never_serves_the_menu() {
        let f = found([0, 13, 0, 0], HOME);
        assert!(!serves_after(Action::Remove, true, None, Some(&f)));
        assert!(!serves_after(Action::Remove, false, None, Some(&f)));
    }

    #[test]
    fn a_path_on_a_drive_becomes_a_file_address() {
        for (path, uri) in [
            (
                r"C:\Users\some one\AppData\Local\626Labs.Agent\current\menu.msix",
                "file:///C:/Users/some%20one/AppData/Local/626Labs.Agent/current/menu.msix",
            ),
            (r"D:\apps\current", "file:///D:/apps/current"),
            (r"D:\apps\current\", "file:///D:/apps/current"),
            (r"C:\a#b\c?d\e%f\g&h", "file:///C:/a%23b/c%3Fd/e%25f/g%26h"),
            (r"C:\Users\José\x", "file:///C:/Users/Jos%C3%A9/x"),
            (r"C:\", "file:///C:"),
        ] {
            assert_eq!(file_uri(Path::new(path)).as_deref(), Some(uri), "{path}");
        }
    }

    #[test]
    fn a_network_device_or_relative_path_gets_no_address() {
        for bad in [
            r"\\server\share\current",
            r"\\?\C:\apps\current",
            r"\\.\pipe\x",
            r"current\menu.msix",
            r"ab\current",
            r"1:\apps\current",
            r"C:current",
            r"C:/apps/current",
            r"C:\apps\..\current",
            r"C:\apps\.\current",
            "",
        ] {
            assert_eq!(file_uri(Path::new(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn the_names_are_the_ones_the_release_and_the_manifest_use() {
        let manifest = include_str!("../../../packaging/menu/AppxManifest.xml");
        let family_name = FAMILY_NAME.split('_').next().unwrap();
        assert!(manifest.contains(&format!(r#"Name="{family_name}""#)));
        assert!(manifest.contains(&format!(r#"Path="{}""#, NAMED_FILES[0])));
        assert!(manifest.contains(&format!(r#"Executable="{}""#, NAMED_FILES[1])));
        let release = include_str!("../../../scripts/build-release.ps1");
        for file in std::iter::once(PACKAGE_FILE).chain(NAMED_FILES) {
            assert!(release.contains(&format!("'{file}'")), "{file}");
        }
    }

    /// Asks this machine's own package record, and changes nothing. Run by
    /// hand: `cargo test -p agent --lib asking_windows -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore = "reads this machine's package record"]
    fn asking_windows_for_the_package_works_without_admin_rights() {
        let found = deployment::find().expect("Windows answers");
        if let Some(found) = found {
            assert!(found.full_name.starts_with("626Labs.Agent_"), "{found:?}");
        }
    }
}
