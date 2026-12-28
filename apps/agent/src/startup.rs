//! Start at login through the per-user Run key. No admin rights: the value
//! lives under HKEY_CURRENT_USER.
//!
//! The value is the quoted path of the running executable plus `--autostart`,
//! so a launch at login stays in the tray with no window.
//!
//! On macOS it is a LaunchAgent in the user's `Library` ([`launch_agent`]),
//! with the same two arguments.

use std::path::Path;

/// `HKCU\<RUN_KEY>` holds per-user programs to start at login.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The value name under [`RUN_KEY`].
pub const RUN_VALUE_NAME: &str = "626 Labs Agent";
/// The argument a login launch carries.
pub const AUTOSTART_ARG: &str = "--autostart";
/// The argument of a restart from the lane switch (`wall.rs`): the Status view
/// shows, so the person sees the new state.
pub const SHOW_STATUS_ARG: &str = "--show-status";
/// The argument of the uninstall step on macOS (main.rs).
#[cfg(target_os = "macos")]
pub const CLEANUP_ARG: &str = "--uninstall-cleanup";
/// The AppUserModelID toasts are sent under (the Tauri identifier).
pub const TOAST_APP_ID: &str = "dev.626labs.agent";
/// `HKCU\<APP_ID_KEY>\<TOAST_APP_ID>` names the toast sender for Windows.
pub const APP_ID_KEY: &str = r"Software\Classes\AppUserModelId";

/// Registers the toast sender's display name, so an unpackaged Agent's
/// toasts show as "626 Labs Agent". Per user, no admin rights.
#[cfg(windows)]
pub fn register_toast_app_id() -> std::io::Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let path = format!("{APP_ID_KEY}\\{TOAST_APP_ID}");
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(path)?;
    key.set_value("DisplayName", &"626 Labs Agent")
}

/// The Run key data for this executable: `"<exe>" --autostart`.
pub fn run_command(exe: &Path) -> String {
    format!("\"{}\" {AUTOSTART_ARG}", exe.display())
}

/// True when the Agent was started by the Run key at login.
pub fn launched_at_login<I: IntoIterator<Item = S>, S: AsRef<str>>(args: I) -> bool {
    args.into_iter().any(|a| a.as_ref() == AUTOSTART_ARG)
}

/// True when this start opens the Status view: every start but a login start,
/// and one that asks for it.
pub fn shows_window<S: AsRef<str>>(args: &[S]) -> bool {
    !launched_at_login(args.iter().map(AsRef::as_ref))
        || args.iter().any(|a| a.as_ref() == SHOW_STATUS_ARG)
}

/// Writes the Run key value for the current executable. Idempotent: it
/// rewrites the value, so a moved install fixes itself on the next start.
#[cfg(windows)]
pub fn enable() -> std::io::Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let exe = std::env::current_exe()?;
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
    key.set_value(RUN_VALUE_NAME, &run_command(&exe))
}

/// Removes the Run key value. Missing is fine.
#[cfg(windows)]
pub fn disable() -> std::io::Result<()> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    use winreg::RegKey;
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)?;
    match key.delete_value(RUN_VALUE_NAME) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Removes the toast sender's registration. Missing is fine.
#[cfg(windows)]
pub fn unregister_toast_app_id() -> std::io::Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let path = format!("{APP_ID_KEY}\\{TOAST_APP_ID}");
    match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// The uninstall hook: removes what the Agent wrote to the registry (the Run
/// key value, the toast sender and the Explorer menu entries). It keeps `%USERPROFILE%\.626labs\agent\`
/// and the machine key, so a reinstall resumes; Reset enrollment wipes them.
/// Errors are ignored: an uninstall must not fail on a missing value.
#[cfg(windows)]
pub fn remove_all() {
    let _ = disable();
    let _ = unregister_toast_app_id();
    crate::shell_menu::remove();
    crate::menu_package::remove();
}

/// The uninstall path on macOS: removes the LaunchAgent file, and in a signed
/// build takes the rendezvous job of the pipe off. It keeps the Agent home
/// and the machine key, as on Windows. Errors are ignored.
#[cfg(target_os = "macos")]
pub fn remove_all() {
    let _ = disable();
    pipe::transport::rendezvous_off();
}

/// Writes the LaunchAgent for this executable (a release build only). It takes
/// effect with the next login: the Agent does not call `launchctl`.
#[cfg(target_os = "macos")]
pub fn enable() -> std::io::Result<()> {
    launch_agent::enable()
}

/// Removes the LaunchAgent file (a release build only). Missing is fine.
#[cfg(target_os = "macos")]
pub fn disable() -> std::io::Result<()> {
    launch_agent::disable()
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn remove_all() {}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn enable() -> std::io::Result<()> {
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn disable() -> std::io::Result<()> {
    Ok(())
}

/// The LaunchAgent that starts the Agent at login on macOS.
///
/// The file is `~/Library/LaunchAgents/dev.626labs.agent.plist`. It is written
/// at each start from an installed bundle, so a moved app keeps starting at
/// login, and left alone when it already says the same. A debug build writes
/// and removes nothing: it would point the login item at the build folder. A
/// release build writes nothing from a place that is not installed (a build
/// folder, a download, a translocated copy), and leaves what is there. There is no `KeepAlive`, so
/// Quit stays quit, and `Aqua` keeps it out of an ssh or background session,
/// which has no menu bar. Nothing here is written through a link.
#[cfg(target_os = "macos")]
pub mod launch_agent {
    use std::fs;
    use std::io;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use super::AUTOSTART_ARG;
    use crate::{files, paths};

    /// The job's label, the Agent's identifier.
    pub const LABEL: &str = "dev.626labs.agent";
    /// The file's name in the LaunchAgents folder.
    pub const FILE_NAME: &str = "dev.626labs.agent.plist";
    /// Only a release build touches the person's login items.
    pub(super) const RELEASE: bool = !cfg!(debug_assertions);

    fn refused(word: &'static str) -> io::Error {
        io::Error::other(word)
    }

    /// The file's whole text for the program at `exe`. A path that is not
    /// absolute, not UTF-8, or holds a character that XML cannot carry (a
    /// control character, a zero byte) is refused, never changed.
    pub fn plist_text(exe: &Path) -> io::Result<String> {
        let text = exe.to_str().ok_or_else(|| refused("path"))?;
        let bad = |c: char| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}');
        if !exe.is_absolute() || text.chars().any(bad) {
            return Err(refused("path"));
        }
        let path = text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        Ok(format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{path}</string>
    <string>{AUTOSTART_ARG}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>ProcessType</key>
  <string>Interactive</string>
  <key>LimitLoadToSessionType</key>
  <string>Aqua</string>
</dict>
</plist>
"#
        ))
    }

    /// The user's LaunchAgents folder under a home folder.
    pub fn folder_in(home: &Path) -> PathBuf {
        home.join("Library").join("LaunchAgents")
    }

    /// What is at `path`, the link itself and never where it leads.
    fn look(path: &Path) -> io::Result<Option<fs::Metadata>> {
        match fs::symlink_metadata(path) {
            Ok(found) => Ok(Some(found)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Writes the file into `folder` for the program at `exe`, when `release`.
    /// A missing folder is made; one that is there keeps its mode. The file is
    /// 0600: launchd wants it the user's own and not writable by others.
    pub fn write_in(folder: &Path, exe: &Path, release: bool) -> io::Result<()> {
        if !release {
            return Ok(());
        }
        let text = plist_text(exe)?;
        match look(folder)? {
            None => files::make_dir(folder)?,
            Some(found) if found.is_dir() => {}
            Some(_) => return Err(refused("folder")),
        }
        let file = folder.join(FILE_NAME);
        if let Some(found) = look(&file)? {
            if !found.is_file() {
                return Err(refused("file"));
            }
            let kept = found.permissions().mode() & 0o022 == 0
                && found.len() == text.len() as u64
                && fs::read(&file)? == text.as_bytes();
            if kept {
                return Ok(());
            }
        }
        files::write(&file, text)
    }

    /// Removes the file from `folder`, when `release`. Missing is fine.
    pub fn remove_in(folder: &Path, release: bool) -> io::Result<()> {
        if !release {
            return Ok(());
        }
        match look(folder)? {
            None => return Ok(()),
            Some(found) if found.is_dir() => {}
            Some(_) => return Err(refused("folder")),
        }
        let file = folder.join(FILE_NAME);
        match look(&file)? {
            None => Ok(()),
            Some(found) if found.is_file() => fs::remove_file(file),
            Some(_) => Err(refused("file")),
        }
    }

    /// The real folder. The text of `HOME` is checked before any disk touch.
    /// No test calls this or the two functions below.
    fn folder() -> io::Result<PathBuf> {
        std::env::var_os(paths::PROFILE_VAR)
            .map(PathBuf::from)
            .filter(|h| h.is_absolute() && !h.as_os_str().as_encoded_bytes().starts_with(b"//"))
            .map(|h| folder_in(&h))
            .ok_or_else(|| refused("home"))
    }

    /// [`write_in`], only for a program in an installed bundle
    /// (`pipe::transport::installed_bundle`).
    pub fn enable_in(
        folder: &Path,
        exe: &Path,
        home: Option<&Path>,
        release: bool,
    ) -> io::Result<()> {
        if pipe::transport::installed_bundle(exe, home).is_none() {
            return Ok(());
        }
        write_in(folder, exe, release)
    }

    /// Points the login item at the running program.
    pub fn enable() -> io::Result<()> {
        if !RELEASE {
            return Ok(());
        }
        let exe = fs::canonicalize(std::env::current_exe()?)?;
        let home = std::env::var_os(paths::PROFILE_VAR).map(PathBuf::from);
        enable_in(&folder()?, &exe, home.as_deref(), RELEASE)
    }

    /// Takes the login item away.
    pub fn disable() -> io::Result<()> {
        if !RELEASE {
            return Ok(());
        }
        remove_in(&folder()?, RELEASE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_the_path_and_adds_the_autostart_flag() {
        let exe = Path::new(r"C:\Users\some one\AppData\Local\626labs-agent\agent.exe");
        assert_eq!(
            run_command(exe),
            r#""C:\Users\some one\AppData\Local\626labs-agent\agent.exe" --autostart"#
        );
    }

    #[test]
    fn a_login_start_shows_no_window_unless_a_restart_asks() {
        assert!(shows_window(&["agent"]));
        assert!(!shows_window(&["agent", "--autostart"]));
        assert!(shows_window(&["agent", "--autostart", "--show-status"]));
        assert!(shows_window(&[
            "agent",
            "--after-restart",
            "--autostart",
            "--show-status"
        ]));
        assert_eq!(SHOW_STATUS_ARG, "--show-status");
    }

    #[test]
    fn detects_a_login_launch() {
        assert!(launched_at_login(["agent.exe", "--autostart"]));
        assert!(!launched_at_login(["agent.exe"]));
        assert!(!launched_at_login(["agent.exe", "--autostart=no"]));
    }

    /// An uninstall leaves nothing of the Agent in Explorer's menu: not the
    /// classic entries, and not the package that Windows keeps on record.
    /// The rendezvous of the pipe is this program, started by launchd. That
    /// start and the question of the build scripts come before the update
    /// step and before the app: neither may install an update, write a login
    /// item or show an icon.
    #[test]
    fn the_rendezvous_start_comes_before_the_update_step_and_the_app() {
        let main = include_str!("main.rs").replace('\r', "");
        let first = main.find("fn main() {").unwrap();
        let rendezvous = main
            .find("Some(pipe::transport::RENDEZVOUS_ARG) => {\n            std::process::exit(pipe::transport::rendezvous_main())")
            .unwrap();
        let trust = main
            .find("Some(pipe::transport::TRUST_ARG) => {\n            println!(\"{}\", pipe::transport::trust_report());\n            return;")
            .unwrap();
        let update = main.find("velopack::VelopackApp::build()").unwrap();
        let app = main.find("agent_lib::run();").unwrap();
        assert!(first < rendezvous && rendezvous < trust && trust < update && update < app);
        // Nothing runs between the start of `main` and the two answers.
        let before = &main[first..rendezvous];
        assert!(!before.contains("agent_lib::"), "{before}");
    }

    /// Quit stays quit, and an uninstall leaves no job: both take the
    /// rendezvous job off. A restart for an update or for the lane does not,
    /// because the next Agent puts its own on.
    #[test]
    fn quit_and_the_uninstall_take_the_rendezvous_job_off() {
        let tray = include_str!("tray.rs").replace('\r', "");
        let quit = &tray[tray.find("TrayAction::Quit => {").unwrap()..];
        let quit = &quit[..quit.find("TrayAction::Ignore").unwrap()];
        let off = quit.find("pipe::transport::rendezvous_off();").unwrap();
        assert!(off < quit.find("app.exit(0);").unwrap());

        let src = include_str!("startup.rs").replace('\r', "");
        let start = src
            .find("#[cfg(target_os = \"macos\")]\npub fn remove_all()")
            .unwrap();
        let body = &src[start..start + src[start..].find("\n}\n").unwrap()];
        assert!(body.contains("pipe::transport::rendezvous_off();"));

        for file in [include_str!("wall.rs"), include_str!("updater.rs")] {
            assert!(!file.contains("rendezvous_off"));
        }
    }

    #[test]
    fn an_uninstall_removes_the_menu_entries_and_the_menu_package() {
        let src = include_str!("startup.rs").replace("\r\n", "\n");
        let start = src.find("#[cfg(windows)]\npub fn remove_all()").unwrap();
        let body = &src[start..start + src[start..].find("\n}\n").unwrap()];
        assert!(body.contains("crate::shell_menu::remove();"), "{body}");
        assert!(body.contains("crate::menu_package::remove();"), "{body}");
    }

    /// The macOS twin: the LaunchAgent is written and removed from the places
    /// that write and remove the Run key, and the real folder is reached only
    /// by a release build.
    #[test]
    fn the_login_item_is_reached_from_the_places_that_reach_the_run_key() {
        let src = include_str!("startup.rs").replace("\r\n", "\n");
        let body = |from: &str, end: &str| {
            let start = src.find(from).unwrap_or_else(|| panic!("{from}"));
            src[start..start + src[start..].find(end).unwrap()].to_owned()
        };
        for (head, call) in [
            ("pub fn remove_all()", "let _ = disable();"),
            ("pub fn enable() ->", "launch_agent::enable()"),
            ("pub fn disable() ->", "launch_agent::disable()"),
        ] {
            let mac = format!("#[cfg(target_os = \"macos\")]\n{head}");
            assert!(body(&mac, "\n}\n").contains(call), "{head}");
        }
        for head in ["    pub fn enable()", "    pub fn disable()"] {
            let wrapper = body(head, "\n    }\n");
            assert!(wrapper.contains("if !RELEASE {"), "{wrapper}");
            assert!(wrapper.contains("&folder()?"), "{wrapper}");
        }
        assert!(src.contains(&["const RELEASE: bool = !cfg!(", "debug_assertions);"].concat()));
        let lib = include_str!("lib.rs").replace("\r\n", "\n");
        assert_eq!(lib.matches("startup::enable()").count(), 1);
    }

    #[test]
    fn writes_under_the_current_user_only() {
        assert!(RUN_KEY.starts_with(r"Software\Microsoft\Windows\CurrentVersion\Run"));
        assert!(!RUN_KEY.contains("RunOnce"));
    }

    /// The LaunchAgent, in temporary folders. No test reaches the real one.
    #[cfg(target_os = "macos")]
    mod login_item {
        use crate::startup::launch_agent::*;
        use std::fs;
        use std::os::unix::fs::symlink;
        use std::os::unix::fs::PermissionsExt;
        use std::path::{Path, PathBuf};

        const EXE: &str = "/Applications/626 Labs.app/Contents/MacOS/agent";

        fn mode(path: &Path) -> u32 {
            fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
        }

        fn widen(path: &Path, to: u32) {
            fs::set_permissions(path, fs::Permissions::from_mode(to)).unwrap();
        }

        /// A temporary folder with no LaunchAgents folder in it yet.
        fn temp() -> (tempfile::TempDir, PathBuf) {
            let dir = tempfile::tempdir().unwrap();
            let folder = folder_in(dir.path());
            (dir, folder)
        }

        #[test]
        fn the_text_for_one_path_is_exactly_this() {
            let want = concat!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
                "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" ",
                "\"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
                "<plist version=\"1.0\">\n",
                "<dict>\n",
                "  <key>Label</key>\n",
                "  <string>dev.626labs.agent</string>\n",
                "  <key>ProgramArguments</key>\n",
                "  <array>\n",
                "    <string>/Applications/626 Labs.app/Contents/MacOS/agent</string>\n",
                "    <string>--autostart</string>\n",
                "  </array>\n",
                "  <key>RunAtLoad</key>\n",
                "  <true/>\n",
                "  <key>ProcessType</key>\n",
                "  <string>Interactive</string>\n",
                "  <key>LimitLoadToSessionType</key>\n",
                "  <string>Aqua</string>\n",
                "</dict>\n",
                "</plist>\n",
            );
            assert_eq!(plist_text(Path::new(EXE)).unwrap(), want);
            assert_eq!(FILE_NAME, format!("{LABEL}.plist"));
            let conf = include_str!("../tauri.conf.json");
            assert!(conf.contains(&format!("\"identifier\": \"{LABEL}\"")));
        }

        #[test]
        fn the_path_is_escaped_and_reads_back_as_it_was() {
            let exe = "/Users/someone/a & b <c> \"d\" é/agent";
            let text = plist_text(Path::new(exe)).unwrap();
            assert!(
                text.contains("<string>/Users/someone/a &amp; b &lt;c&gt; \"d\" é/agent</string>"),
                "{text}"
            );
            let (dir, folder) = temp();
            write_in(&folder, Path::new(exe), true).unwrap();
            let file = folder.join(FILE_NAME);
            let lint = std::process::Command::new("/usr/bin/plutil")
                .arg("-lint")
                .arg(&file)
                .output()
                .unwrap();
            assert!(lint.status.success(), "{lint:?}");
            let read = std::process::Command::new("/usr/bin/plutil")
                .args(["-extract", "ProgramArguments.0", "raw", "-o", "-"])
                .arg(&file)
                .output()
                .unwrap();
            assert_eq!(String::from_utf8(read.stdout).unwrap().trim_end(), exe);
            drop(dir);
        }

        #[test]
        fn a_path_that_xml_cannot_carry_is_refused() {
            for bad in [
                "/a/b\n/agent",
                "/a/b\0/agent",
                "/a/\u{7f}",
                "/a/\u{ffff}",
                "a/agent",
            ] {
                assert!(plist_text(Path::new(bad)).is_err(), "{bad:?}");
            }
            let (_dir, folder) = temp();
            assert!(write_in(&folder, Path::new("/a\n/agent"), true).is_err());
            assert!(!folder.exists());
        }

        #[test]
        fn a_write_makes_the_folder_and_an_owner_only_file_and_a_remove_takes_it() {
            let (_dir, folder) = temp();
            write_in(&folder, Path::new(EXE), true).unwrap();
            let file = folder.join(FILE_NAME);
            assert_eq!(mode(&folder), 0o700);
            assert_eq!(mode(&file), 0o600);
            remove_in(&folder, true).unwrap();
            assert!(!file.exists());
            // Missing is fine, the file and the folder both.
            remove_in(&folder, true).unwrap();
            remove_in(&folder.join("none"), true).unwrap();
        }

        #[test]
        fn a_folder_that_is_there_keeps_its_mode() {
            let (_dir, folder) = temp();
            fs::create_dir_all(&folder).unwrap();
            widen(&folder, 0o755);
            write_in(&folder, Path::new(EXE), true).unwrap();
            assert_eq!(mode(&folder), 0o755);
        }

        #[test]
        fn a_moved_program_is_written_again_and_the_same_one_is_left_alone() {
            let (_dir, folder) = temp();
            let file = folder.join(FILE_NAME);
            write_in(&folder, Path::new(EXE), true).unwrap();
            // A write would fail on a file that cannot be written.
            widen(&file, 0o400);
            write_in(&folder, Path::new(EXE), true).unwrap();
            widen(&file, 0o600);
            write_in(&folder, Path::new("/Users/someone/moved/agent"), true).unwrap();
            let text = fs::read_to_string(&file).unwrap();
            assert!(text.contains("/Users/someone/moved/agent"), "{text}");
            // One that others can write is narrowed, though the text is the same.
            widen(&file, 0o666);
            write_in(&folder, Path::new("/Users/someone/moved/agent"), true).unwrap();
            assert_eq!(mode(&file), 0o600);
        }

        #[test]
        fn a_link_at_the_folder_or_the_file_is_refused() {
            let (dir, folder) = temp();
            let real = dir.path().join("real");
            fs::create_dir(&real).unwrap();
            fs::write(real.join(FILE_NAME), "keep").unwrap();
            fs::create_dir(dir.path().join("Library")).unwrap();
            symlink(&real, &folder).unwrap();
            assert!(write_in(&folder, Path::new(EXE), true).is_err());
            assert!(remove_in(&folder, true).is_err());
            assert_eq!(fs::read_to_string(real.join(FILE_NAME)).unwrap(), "keep");

            fs::remove_file(&folder).unwrap();
            fs::create_dir(&folder).unwrap();
            let file = folder.join(FILE_NAME);
            symlink(real.join(FILE_NAME), &file).unwrap();
            assert!(write_in(&folder, Path::new(EXE), true).is_err());
            assert!(remove_in(&folder, true).is_err());
            assert!(fs::symlink_metadata(&file).unwrap().is_symlink());
            assert_eq!(fs::read_to_string(real.join(FILE_NAME)).unwrap(), "keep");
        }

        #[test]
        fn only_an_installed_bundle_gets_a_login_item() {
            let (_dir, folder) = temp();
            let home = Some(Path::new("/Users/someone"));
            let helper = "Contents/Helpers/626 Labs Agent.app/Contents/MacOS/agent";
            for app in [
                "/Users/someone/repo/target/package-mac/Terminal 626.app",
                "/private/var/folders/ab/T/AppTranslocation/1/d/Terminal 626.app",
                "/Users/someone/Downloads/Terminal 626.app",
            ] {
                let exe = format!("{app}/{helper}");
                enable_in(&folder, Path::new(&exe), home, true).unwrap();
                assert!(!folder.exists(), "{exe}");
            }
            let build = Path::new("/Users/someone/repo/target/release/agent");
            enable_in(&folder, build, home, true).unwrap();
            assert!(!folder.exists());
            let installed = format!("/Applications/Terminal 626.app/{helper}");
            enable_in(&folder, Path::new(&installed), home, true).unwrap();
            let text = fs::read_to_string(folder.join(FILE_NAME)).unwrap();
            assert!(text.contains(&installed), "{text}");
        }

        /// The tests are a debug build, so this is what a debug Agent does.
        #[cfg(debug_assertions)]
        #[test]
        fn a_debug_build_writes_nothing_and_removes_nothing() {
            let (_dir, folder) = temp();
            write_in(&folder, Path::new(EXE), RELEASE).unwrap();
            assert!(!folder.exists());
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(FILE_NAME), "keep").unwrap();
            remove_in(&folder, RELEASE).unwrap();
            assert!(folder.join(FILE_NAME).exists());
        }
    }
}
