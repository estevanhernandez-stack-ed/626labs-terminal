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

    #[test]
    fn writes_under_the_current_user_only() {
        assert!(RUN_KEY.starts_with(r"Software\Microsoft\Windows\CurrentVersion\Run"));
        assert!(!RUN_KEY.contains("RunOnce"));
    }
}
