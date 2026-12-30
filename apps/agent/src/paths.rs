//! Where the Agent keeps its files.
//!
//! Files live under `%USERPROFILE%\.626labs\agent\` (`~/.626labs/agent` on
//! Unix), never AppData. A packaged
//! (MSIX) app gets AppData writes redirected to a private virtual store, so the
//! files would not be where the owner or the other tools look.

use std::path::{Path, PathBuf};

/// Folder under the user profile that holds all 626 Labs files.
pub const LABS_DIR: &str = ".626labs";
/// Folder under [`LABS_DIR`] that holds the Agent's files.
pub const AGENT_DIR: &str = "agent";

/// The environment variable that names the user's profile folder.
#[cfg(windows)]
pub const PROFILE_VAR: &str = "USERPROFILE";
/// The environment variable that names the user's profile folder.
#[cfg(not(windows))]
pub const PROFILE_VAR: &str = "HOME";

/// Returns `<user_profile>/.626labs/agent`.
///
/// Pure: takes the profile path as a value so tests do not touch the environment.
pub fn agent_home_dir(user_profile: &Path) -> PathBuf {
    user_profile.join(LABS_DIR).join(AGENT_DIR)
}

/// Reads [`PROFILE_VAR`] and returns the profile folder, or `None` if unset or empty.
pub fn profile_dir_from_env() -> Option<PathBuf> {
    std::env::var_os(PROFILE_VAR)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The Agent home folder of [`profile_dir_from_env`].
pub fn agent_home_dir_from_env() -> Option<PathBuf> {
    profile_dir_from_env().map(|profile| agent_home_dir(&profile))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_expected_folder_under_the_profile() {
        let home = agent_home_dir(Path::new(r"C:\Users\someone"));
        assert_eq!(
            home,
            Path::new(r"C:\Users\someone")
                .join(".626labs")
                .join("agent")
        );
        assert!(home.ends_with(Path::new(".626labs").join("agent")));
    }

    #[test]
    fn never_resolves_under_appdata() {
        let home = agent_home_dir(Path::new(r"C:\Users\someone"));
        let lowered = home.to_string_lossy().to_lowercase();
        assert!(!lowered.contains("appdata"));
        assert!(!lowered.contains("roaming"));
        assert!(!lowered.contains("packages"));
    }

    #[cfg(unix)]
    #[test]
    fn on_unix_the_profile_is_the_home_folder() {
        assert_eq!(PROFILE_VAR, "HOME");
        assert_eq!(
            agent_home_dir(Path::new("/Users/someone")),
            Path::new("/Users/someone/.626labs/agent")
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_pipe_uses_the_same_folder() {
        let home = Path::new("/Users/someone");
        assert_eq!(pipe::transport::folder_in(home), agent_home_dir(home));
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_profile_is_userprofile() {
        assert_eq!(PROFILE_VAR, "USERPROFILE");
    }

    #[test]
    fn stays_under_the_given_profile() {
        let profile = Path::new(r"D:\Profiles\esteban");
        assert!(agent_home_dir(profile).starts_with(profile));
    }
}
