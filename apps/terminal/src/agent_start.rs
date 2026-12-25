//! The two starts after which the Terminal starts the Agent (macOS).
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

use std::process::Command;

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
    let installed = !cfg!(debug_assertions) && pipe::transport::running_installed().is_some();
    let first_run = std::env::var_os("VELOPACK_FIRSTRUN").is_some();
    let start = choose(args, first_run, installed);
    if start == Start::Nothing {
        return false;
    }
    // The program directly, with one fixed argument and no shell.
    let child = pipe::transport::sibling_exe("agent.exe")
        .and_then(|exe| Command::new(exe).arg("--autostart").spawn());
    if let Ok(mut child) = child {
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
