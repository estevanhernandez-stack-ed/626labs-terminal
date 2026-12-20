//! Start at login through the per-user Run key. No admin rights: the value
//! lives under HKEY_CURRENT_USER.
//!
//! The value is the quoted path of the running executable plus `--autostart`,
//! so a launch at login stays in the tray with no window.

use std::path::Path;

/// `HKCU\<RUN_KEY>` holds per-user programs to start at login.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The value name under [`RUN_KEY`].
pub const RUN_VALUE_NAME: &str = "626 Labs Agent";
/// The argument a login launch carries.
pub const AUTOSTART_ARG: &str = "--autostart";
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

#[cfg(not(windows))]
pub fn remove_all() {}

#[cfg(not(windows))]
pub fn enable() -> std::io::Result<()> {
    Ok(())
}

#[cfg(not(windows))]
pub fn disable() -> std::io::Result<()> {
    Ok(())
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
    fn detects_a_login_launch() {
        assert!(launched_at_login(["agent.exe", "--autostart"]));
        assert!(!launched_at_login(["agent.exe"]));
        assert!(!launched_at_login(["agent.exe", "--autostart=no"]));
    }

    /// An uninstall leaves nothing of the Agent in Explorer's menu: not the
    /// classic entries, and not the package that Windows keeps on record.
    #[test]
    fn an_uninstall_removes_the_menu_entries_and_the_menu_package() {
        let src = include_str!("startup.rs").replace("\r\n", "\n");
        let start = src.find("#[cfg(windows)]\npub fn remove_all()").unwrap();
        let body = &src[start..start + src[start..].find("\n}\n").unwrap()];
        assert!(body.contains("crate::shell_menu::remove();"), "{body}");
        assert!(body.contains("crate::menu_package::remove();"), "{body}");
    }

    #[test]
    fn writes_under_the_current_user_only() {
        assert!(RUN_KEY.starts_with(r"Software\Microsoft\Windows\CurrentVersion\Run"));
        assert!(!RUN_KEY.contains("RunOnce"));
    }
}
