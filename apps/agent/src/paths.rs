//! Where the Agent keeps its files.
//!
//! Files live under `%USERPROFILE%\.626labs\agent\`, never AppData. A packaged
//! (MSIX) app gets AppData writes redirected to a private virtual store, so the
//! files would not be where the owner or the other tools look.

use std::path::{Path, PathBuf};

/// Folder under the user profile that holds all 626 Labs files.
pub const LABS_DIR: &str = ".626labs";
/// Folder under [`LABS_DIR`] that holds the Agent's files.
pub const AGENT_DIR: &str = "agent";

/// Returns `<user_profile>/.626labs/agent`.
///
/// Pure: takes the profile path as a value so tests do not touch the environment.
pub fn agent_home_dir(user_profile: &Path) -> PathBuf {
    user_profile.join(LABS_DIR).join(AGENT_DIR)
}

/// Reads `USERPROFILE` and returns the Agent home folder, or `None` if unset or empty.
pub fn agent_home_dir_from_env() -> Option<PathBuf> {
    let profile = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty())?;
    Some(agent_home_dir(Path::new(&profile)))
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

    #[test]
    fn stays_under_the_given_profile() {
        let profile = Path::new(r"D:\Profiles\esteban");
        assert!(agent_home_dir(profile).starts_with(profile));
    }
}
