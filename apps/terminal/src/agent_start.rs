//! The starts of the Agent that the Terminal makes (macOS): after an update,
//! after an install, and by hand from the app menu.
//!
//! The installer and the updater open the bundle, and the bundle's program is
//! the Terminal. So the Agent, its helper app, would not run again after an
//! update, nor at all after an install:
//!
//! - The Agent restarts after an update with `--autostart`
//!   (`apps/agent/src/updater.rs`), which reaches this program. It starts the
//!   Agent and shows no window, as a restart on Windows starts in the tray.
//! - Velopack marks the first run after an install with `VELOPACK_FIRSTRUN`.
//!   The Agent is started and the Terminal opens as usual.
//!
//! Both only in a release build in an installed bundle
//! (`pipe::transport::installed_bundle`). At every other start the Terminal
//! starts no Agent.
//!
//! "Start the Agent" in the app menu (`menu.rs`) is the third start, for a
//! person whose Agent has quit. All three go through one function, and a
//! Terminal with no Agent (`connected.rs`) makes none.

use std::process::{Child, Command};

/// The program directly, with one fixed argument and no shell.
fn spawn_agent() -> std::io::Result<Child> {
    pipe::transport::sibling_exe("agent.exe")
        .and_then(|exe| Command::new(exe).arg("--autostart").spawn())
}

/// The person chose "Start the Agent". The thread collects the exit, so no
/// dead process stays behind.
pub fn by_hand() {
    if let Ok(mut child) = spawn_agent() {
        std::thread::spawn(move || child.wait());
    }
}

/// What a start does about the Agent.
#[derive(Debug, PartialEq, Eq)]
enum Start {
    Nothing,
    AgentOnly,
    AgentToo,
}

fn choose(args: &[String], first_run: bool, installed: bool) -> Start {
    if !installed {
        Start::Nothing
    } else if args.iter().any(|a| a == "--autostart") {
        Start::AgentOnly
    } else if first_run {
        Start::AgentToo
    } else {
        Start::Nothing
    }
}

/// Starts the Agent when this start calls for it. True when the program is to
/// end here, with no window.
pub fn run(args: &[String]) -> bool {
    let installed = !cfg!(debug_assertions)
        && crate::connected::here()
        && pipe::transport::running_installed().is_some();
    let first_run = std::env::var_os("VELOPACK_FIRSTRUN").is_some();
    let start = choose(args, first_run, installed);
    if start == Start::Nothing {
        return false;
    }
    if let Ok(mut child) = spawn_agent() {
        if start == Start::AgentToo {
            std::thread::spawn(move || child.wait());
        }
    }
    start == Start::AgentOnly
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_installed_bundle_starts_the_agent_after_an_update_or_an_install() {
        let none: Vec<String> = Vec::new();
        let auto = vec!["--autostart".to_owned()];
        for first_run in [false, true] {
            assert_eq!(choose(&auto, first_run, false), Start::Nothing);
            assert_eq!(choose(&none, first_run, false), Start::Nothing);
            assert_eq!(choose(&auto, first_run, true), Start::AgentOnly);
        }
        assert_eq!(choose(&none, true, true), Start::AgentToo);
        assert_eq!(choose(&none, false, true), Start::Nothing);
    }
}
