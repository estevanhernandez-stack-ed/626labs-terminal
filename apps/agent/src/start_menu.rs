//! "Terminal 626" in the Start menu.
//!
//! The installer makes a Start menu entry for the package's main program
//! only, and that is the Agent. So the Agent makes the Terminal's: one
//! shortcut in the user's own Programs folder, with no admin rights, to the
//! `terminal.exe` beside this exe and with no arguments.
//!
//! It is made once. A registry value holds the program it was made for, so a
//! shortcut that the person deleted, renamed or moved does not come back.
//! The uninstall hook removes the value too, so a new install makes the
//! shortcut again. A shortcut of the same name to another program stays.
//!
//! An update changes it: Velopack gives every shortcut into its folder the
//! main program's icon and app ID, and with the Agent's ID the Terminal's
//! windows would sit under the Agent's taskbar button. The next Agent start
//! puts both back.

/// The name in the Start menu.
pub const NAME: &str = "Terminal 626";
/// `HKCU\<KEY>` holds [`VALUE`].
pub const KEY: &str = r"Software\626Labs.Agent";
/// The path of the `terminal.exe` that the shortcut was made for.
pub const VALUE: &str = "StartMenuTerminal";

/// What a start does about the shortcut.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Make it, or point our own at the program's new place.
    Write,
    /// It is there and points at the Terminal: put back what an update changed.
    Keep,
    /// Not ours to touch.
    Leave,
}

/// Windows compares paths without letter case.
fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The step for a shortcut that points at `target` (`None`: no shortcut of
/// that name), with `made_for` from the registry.
pub fn step(target: Option<&str>, made_for: Option<&str>, terminal: &str) -> Step {
    let ours = |path: &str| made_for.is_some_and(|m| same(m, path));
    match target {
        // Made before and gone: the person took it away.
        None if ours(terminal) => Step::Leave,
        None => Step::Write,
        Some(t) if same(t, terminal) => Step::Keep,
        // Ours, from before the install moved.
        Some(t) if ours(t) => Step::Write,
        Some(_) => Step::Leave,
    }
}

#[cfg(windows)]
mod win {
    use super::{same, step, Step, KEY, NAME, VALUE};
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::Storage::FileSystem::GetLongPathNameW;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ, STGM_READWRITE,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::Win32::UI::Shell::{
        FOLDERID_Programs, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT,
        SLGP_RAWPATH,
    };

    /// COM for this thread, until the value is dropped. A thread that already
    /// has COM in the other form can use it too.
    pub(super) struct Com(bool);

    impl Com {
        pub(super) fn start() -> Self {
            Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    pub(super) fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    pub(super) fn text(buf: &[u16]) -> String {
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    /// `path` with no short names (`RUNNER~1`). Windows puts the long form in
    /// a shortcut, so the two sides of a comparison must both be long. A path
    /// that is gone stays as it is.
    pub(super) fn long(path: &Path) -> PathBuf {
        let mut buf = [0u16; 1024];
        let n = unsafe { GetLongPathNameW(PCWSTR(wide(path).as_ptr()), Some(&mut buf)) } as usize;
        if n == 0 || n >= buf.len() {
            return path.to_owned();
        }
        PathBuf::from(text(&buf[..n]))
    }

    /// The user's own Programs folder in the Start menu.
    fn programs() -> windows::core::Result<PathBuf> {
        unsafe {
            let raw = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None)?;
            let path = raw.to_string();
            CoTaskMemFree(Some(raw.0 as *const _));
            Ok(PathBuf::from(path?))
        }
    }

    pub(super) fn new_link() -> windows::core::Result<IShellLinkW> {
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
    }

    fn target_of(link: &IShellLinkW) -> windows::core::Result<String> {
        let mut buf = [0u16; 1024];
        unsafe { link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)? };
        Ok(text(&buf))
    }

    /// Where the shortcut at `file` points. Nothing is resolved or searched.
    pub(super) fn read(file: &Path) -> windows::core::Result<String> {
        let link = new_link()?;
        unsafe {
            link.cast::<IPersistFile>()?
                .Load(PCWSTR(wide(file).as_ptr()), STGM_READ)?;
        }
        target_of(&link)
    }

    /// A new shortcut to `terminal` that starts in `home`. Not in the
    /// program's folder: a process that stands there would hold an update up.
    pub(super) fn write(file: &Path, terminal: &Path, home: &Path) -> windows::core::Result<()> {
        let link = new_link()?;
        let exe = wide(terminal);
        unsafe {
            link.SetPath(PCWSTR(exe.as_ptr()))?;
            link.SetWorkingDirectory(PCWSTR(wide(home).as_ptr()))?;
            link.SetIconLocation(PCWSTR(exe.as_ptr()), 0)?;
            link.SetDescription(&HSTRING::from("A terminal for running coding agents"))?;
            link.cast::<IPersistFile>()?
                .Save(PCWSTR(wide(file).as_ptr()), true)
        }
    }

    /// Takes back the icon and the app ID that an update gave the shortcut.
    /// Its icon says that one was there; a person's own changes stay.
    fn repair(file: &Path, terminal: &Path, agent: &Path) -> windows::core::Result<()> {
        let link = new_link()?;
        let disk: IPersistFile = link.cast()?;
        let name = wide(file);
        unsafe {
            disk.Load(PCWSTR(name.as_ptr()), STGM_READWRITE)?;
            let (mut buf, mut index) = ([0u16; 1024], 0);
            link.GetIconLocation(&mut buf, &mut index)?;
            let icon = long(Path::new(&text(&buf)));
            if !same(&icon.to_string_lossy(), &agent.to_string_lossy()) {
                return Ok(());
            }
            link.SetIconLocation(PCWSTR(wide(terminal).as_ptr()), 0)?;
            let store: IPropertyStore = link.cast()?;
            store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::default())?;
            store.Commit()?;
            disk.Save(PCWSTR(name.as_ptr()), true)
        }
    }

    pub(super) fn made_for(key: &str) -> Option<String> {
        winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .open_subkey(key)
            .ok()?
            .get_value(VALUE)
            .ok()
    }

    fn remember(key: &str, terminal: &str) -> io::Result<()> {
        let (key, _) =
            winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey(key)?;
        key.set_value(VALUE, &terminal)
    }

    fn forget(key: &str) {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
        if let Ok(key) =
            winreg::RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(key, KEY_SET_VALUE)
        {
            let _ = key.delete_value(VALUE);
        }
    }

    /// The places that a start works with. A test has its own.
    pub(super) struct Places<'a> {
        pub folder: &'a Path,
        pub key: &'a str,
        pub home: &'a Path,
        pub agent: &'a Path,
        pub terminal: &'a Path,
    }

    pub(super) fn sync_at(p: &Places) -> io::Result<()> {
        let _com = Com::start();
        let file = p.folder.join(format!("{NAME}.lnk"));
        let (exe, agent) = (long(p.terminal), long(p.agent));
        let terminal = exe.to_string_lossy();
        // A file that cannot be read as a shortcut is not ours: an error, and
        // it stays.
        let target = match file.try_exists()? {
            true => Some(read(&file)?),
            false => None,
        };
        match step(target.as_deref(), made_for(p.key).as_deref(), &terminal) {
            Step::Write => write(&file, &exe, p.home)?,
            Step::Keep => repair(&file, &exe, &agent)?,
            Step::Leave => return Ok(()),
        }
        remember(p.key, &terminal)
    }

    /// Removes the shortcut if it points at `terminal`, and the value.
    pub(super) fn remove_at(folder: &Path, key: &str, terminal: &Path) {
        let _com = Com::start();
        let file = folder.join(format!("{NAME}.lnk"));
        if read(&file).is_ok_and(|t| same(&t, &long(terminal).to_string_lossy())) {
            let _ = std::fs::remove_file(&file);
        }
        forget(key);
    }

    /// Run at each start of an installed Agent, off the main thread. Without
    /// `terminal.exe` beside this exe there is nothing to point at. Errors
    /// are ignored: the next start tries again.
    pub fn sync() {
        let Ok(terminal) = pipe::win::sibling_exe("terminal.exe") else {
            return;
        };
        let (Ok(agent), Ok(folder), Some(home)) = (
            std::env::current_exe(),
            programs(),
            std::env::var_os(crate::paths::PROFILE_VAR),
        ) else {
            return;
        };
        if terminal.is_file() {
            let _ = sync_at(&Places {
                folder: &folder,
                key: KEY,
                home: Path::new(&home),
                agent: &agent,
                terminal: &terminal,
            });
        }
    }

    /// The uninstall hook's part. Errors are ignored.
    pub fn remove() {
        if let (Ok(terminal), Ok(folder)) = (pipe::win::sibling_exe("terminal.exe"), programs()) {
            remove_at(&folder, KEY, &terminal);
        }
    }
}

#[cfg(windows)]
pub use win::{remove, sync};

/// macOS has no Start menu.
#[cfg(not(windows))]
pub fn sync() {}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: &str = r"C:\Apps\626Labs.Agent\current\terminal.exe";
    const OLD: &str = r"D:\Old\terminal.exe";

    #[test]
    fn each_state_has_one_step() {
        for (target, made_for, want) in [
            (None, None, Step::Write),
            (None, Some(HERE), Step::Leave),
            (None, Some(OLD), Step::Write),
            (Some(HERE), None, Step::Keep),
            (Some(HERE), Some(HERE), Step::Keep),
            (Some(OLD), Some(OLD), Step::Write),
            (Some(OLD), Some(HERE), Step::Leave),
            (Some(OLD), None, Step::Leave),
        ] {
            assert_eq!(
                step(target, made_for, HERE),
                want,
                "{target:?} {made_for:?}"
            );
        }
        assert_eq!(step(Some(&HERE.to_uppercase()), None, HERE), Step::Keep);
    }

    /// Real shortcut files, in a folder of the test's own.
    #[cfg(windows)]
    mod files {
        use super::super::win::*;
        use std::io;
        use std::path::{Path, PathBuf};
        use windows::core::{Interface, PCWSTR};
        use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
        use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
        use windows::Win32::System::Com::{IPersistFile, STGM_READ, STGM_READWRITE};
        use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;

        /// A folder and a registry key of the test's own. Nothing here
        /// reaches the real Start menu.
        struct Scratch {
            dir: tempfile::TempDir,
            key: String,
        }

        impl Scratch {
            fn new(name: &str) -> Self {
                let dir = tempfile::tempdir().unwrap();
                for exe in ["agent.exe", "terminal.exe", "other.exe"] {
                    std::fs::write(dir.path().join(exe), "").unwrap();
                }
                std::fs::create_dir(dir.path().join("menu")).unwrap();
                let key = format!(
                    r"Software\626Labs.Test.start-menu-{}-{name}",
                    std::process::id()
                );
                Scratch { dir, key }
            }
            fn at(&self, name: &str) -> PathBuf {
                self.dir.path().join(name)
            }
            fn file(&self) -> PathBuf {
                self.at("menu").join("Terminal 626.lnk")
            }
            fn sync(&self, terminal: &str) -> io::Result<()> {
                sync_at(&Places {
                    folder: &self.at("menu"),
                    key: &self.key,
                    home: self.dir.path(),
                    agent: &self.at("agent.exe"),
                    terminal: &self.at(terminal),
                })
            }
            fn target(&self) -> PathBuf {
                let _com = Com::start();
                PathBuf::from(read(&self.file()).unwrap())
            }
        }

        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
                    .delete_subkey_all(&self.key);
            }
        }

        struct Seen {
            icon: String,
            app_id: String,
            folder: String,
            hotkey: u16,
        }

        fn see(file: &Path) -> Seen {
            let link = new_link().unwrap();
            let (mut icon, mut folder, mut index) = ([0u16; 1024], [0u16; 1024], 0);
            unsafe {
                link.cast::<IPersistFile>()
                    .unwrap()
                    .Load(PCWSTR(wide(file).as_ptr()), STGM_READ)
                    .unwrap();
                link.GetIconLocation(&mut icon, &mut index).unwrap();
                link.GetWorkingDirectory(&mut folder).unwrap();
                let store: IPropertyStore = link.cast().unwrap();
                Seen {
                    icon: text(&icon),
                    app_id: store.GetValue(&PKEY_AppUserModel_ID).unwrap().to_string(),
                    folder: text(&folder),
                    hotkey: link.GetHotkey().unwrap(),
                }
            }
        }

        #[test]
        fn the_first_start_makes_it_and_a_deleted_one_stays_away() {
            let s = Scratch::new("first");
            s.sync("terminal.exe").unwrap();
            assert_eq!(s.target(), long(&s.at("terminal.exe")));
            let _com = Com::start();
            let seen = see(&s.file());
            assert_eq!(Path::new(&seen.icon), long(&s.at("terminal.exe")));
            assert_eq!(long(Path::new(&seen.folder)), long(s.dir.path()));
            assert_eq!(seen.app_id, "");

            std::fs::remove_file(s.file()).unwrap();
            s.sync("terminal.exe").unwrap();
            assert!(!s.file().exists());
        }

        #[test]
        fn what_an_update_changed_is_put_back_and_a_persons_key_stays() {
            let s = Scratch::new("update");
            s.sync("terminal.exe").unwrap();
            let _com = Com::start();
            // What Velopack does to every shortcut into its folder, and a
            // shortcut key that the person set.
            let link = new_link().unwrap();
            let disk: IPersistFile = link.cast().unwrap();
            let name = wide(&s.file());
            unsafe {
                disk.Load(PCWSTR(name.as_ptr()), STGM_READWRITE).unwrap();
                link.SetHotkey(0x0654).unwrap();
                link.SetIconLocation(PCWSTR(wide(&s.at("agent.exe")).as_ptr()), 0)
                    .unwrap();
                let store: IPropertyStore = link.cast().unwrap();
                store
                    .SetValue(
                        &PKEY_AppUserModel_ID,
                        &PROPVARIANT::from("velopack.626Labs.Agent"),
                    )
                    .unwrap();
                store.Commit().unwrap();
                disk.Save(PCWSTR(name.as_ptr()), true).unwrap();
            }
            drop((disk, link));
            assert_eq!(see(&s.file()).app_id, "velopack.626Labs.Agent");

            s.sync("terminal.exe").unwrap();
            let seen = see(&s.file());
            assert_eq!(Path::new(&seen.icon), long(&s.at("terminal.exe")));
            assert_eq!(seen.app_id, "");
            assert_eq!(seen.hotkey, 0x0654);
        }

        #[test]
        fn a_moved_install_is_followed_and_another_programs_shortcut_stays() {
            let s = Scratch::new("moved");
            s.sync("other.exe").unwrap();
            s.sync("terminal.exe").unwrap();
            assert_eq!(s.target(), long(&s.at("terminal.exe")));

            let t = Scratch::new("theirs");
            {
                let _com = Com::start();
                write(&t.file(), &t.at("other.exe"), t.dir.path()).unwrap();
            }
            t.sync("terminal.exe").unwrap();
            assert_eq!(t.target(), long(&t.at("other.exe")));
            remove_at(&t.at("menu"), &t.key, &t.at("terminal.exe"));
            assert!(t.file().exists());
        }

        #[test]
        fn a_file_that_is_no_shortcut_is_left_alone() {
            let s = Scratch::new("junk");
            std::fs::write(s.file(), "not a shortcut").unwrap();
            assert!(s.sync("terminal.exe").is_err());
            remove_at(&s.at("menu"), &s.key, &s.at("terminal.exe"));
            assert_eq!(std::fs::read(s.file()).unwrap(), b"not a shortcut");
        }

        #[test]
        fn an_uninstall_removes_it_and_a_new_install_makes_it_again() {
            let s = Scratch::new("uninstall");
            s.sync("terminal.exe").unwrap();
            remove_at(&s.at("menu"), &s.key, &s.at("terminal.exe"));
            assert!(!s.file().exists());
            assert_eq!(made_for(&s.key), None);
            s.sync("terminal.exe").unwrap();
            assert!(s.file().exists());
        }
    }
}
