//! What a build with a signing identity uses in place of the socket: the XPC
//! transport of `xpc.rs`, with the names and the trust of the product.
//!
//! `scripts/build-mac.sh` gives the compiler the team of the certificate that
//! signs the bundle (`T626_TEAM_ID`). A build with a team holds the Agent and
//! the Terminal to that team and to their signing identifiers, and it has no
//! path to the socket: a team that cannot be used gives no pipe at all. A
//! build with no team (ad hoc: a developer's build, the tests, the smoke
//! runs) has the socket and never comes here.
//!
//! The rendezvous is the Agent's own program, started by launchd with
//! [`RENDEZVOUS_ARG`]. Its job is put on when the Agent binds and taken off
//! when a person quits the Agent, so a Terminal whose Agent was quit starts
//! nothing when it looks for one.

use crate::xpc::job::Job;
use crate::xpc::{self, Door, Rendezvous, Trust};
use crate::PipeError;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The team that signs this build, when the build script named one.
const TEAM: Option<&str> = option_env!("T626_TEAM_ID");

/// The signing identifiers of the two programs: their bundle identifiers.
pub const AGENT_ID: &str = "dev.626labs.agent";
pub const TERMINAL_ID: &str = "com.626labs.terminal";

/// The rendezvous job and its two Mach names.
pub const LABEL: &str = "dev.626labs.agent.pipe";
pub const REGISTER: &str = "dev.626labs.agent.pipe.register";
pub const LOOKUP: &str = "dev.626labs.agent.pipe.lookup";
/// The argument that starts the Agent's program as the rendezvous.
pub const RENDEZVOUS_ARG: &str = "--pipe-rendezvous";
/// The job's plist, in the Agent home.
const PLIST: &str = "pipe-rendezvous.plist";
/// How long a rendezvous that holds nothing stays.
const IDLE: Duration = Duration::from_secs(20);

/// The team of a build that carries one. An empty name is no team.
pub fn team_of(given: Option<&'static str>) -> Option<&'static str> {
    given.filter(|team| !team.is_empty())
}

pub fn team() -> Option<&'static str> {
    team_of(TEAM)
}

/// Both programs under a Developer ID certificate of `team`. Fails for a
/// team that is not in its plain form.
fn trust(team: &str) -> io::Result<Trust> {
    Trust::developer_id(team, AGENT_ID, TERMINAL_ID)
}

/// The two requirement texts of [`trust`], the Agent's and the Terminal's,
/// for the release script: it asks `codesign` whether each signed program
/// meets its own.
pub fn requirements(team: &str) -> Option<(String, String)> {
    Some((
        xpc::developer_id_requirement(team, AGENT_ID)?,
        xpc::developer_id_requirement(team, TERMINAL_ID)?,
    ))
}

fn job(folder: &Path, program: PathBuf) -> Job {
    Job {
        label: LABEL.to_owned(),
        register: REGISTER.to_owned(),
        lookup: LOOKUP.to_owned(),
        program,
        args: vec![RENDEZVOUS_ARG.to_owned()],
        plist: folder.join(PLIST),
    }
}

/// The Agent's end: puts the rendezvous job on, with this program as its
/// program, and listens.
pub fn listen(folder: &Path, team: &str) -> io::Result<xpc::Listener> {
    let trust = trust(team)?;
    job(folder, std::env::current_exe()?).install()?;
    xpc::Listener::bind(Door::mach(REGISTER)?, &trust)
}

/// The Terminal's end.
pub fn connect(team: &str) -> Result<Arc<xpc::Stream>, PipeError> {
    xpc::connect(&Door::mach(LOOKUP)?, &trust(team)?)
}

/// The rendezvous, in the program that launchd started for it. Returns when
/// it holds nothing and nothing has happened for a while.
pub fn rendezvous(team: &str) -> io::Result<()> {
    Rendezvous::mach(REGISTER, LOOKUP, &trust(team)?)?.run_until_idle(IDLE);
    Ok(())
}

/// Takes the rendezvous job off and removes its plist.
pub fn off(folder: &Path) -> io::Result<()> {
    job(folder, PathBuf::new()).remove()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_named_team_makes_a_signed_build() {
        assert_eq!(team_of(None), None);
        assert_eq!(team_of(Some("")), None);
        assert_eq!(team_of(Some("ABCDE12345")), Some("ABCDE12345"));
    }

    #[test]
    fn a_team_that_is_not_plain_gives_no_trust() {
        for bad in ["abcde12345", "ABCDE1234", "ABCDE12345 ", "A\"CDE12345"] {
            assert!(trust(bad).is_err(), "{bad}");
        }
        assert!(trust("ABCDE12345").is_ok());
    }

    #[test]
    fn the_two_texts_differ_in_the_identifier_only() {
        let (agent, terminal) = requirements("ABCDE12345").unwrap();
        assert!(agent.contains("identifier \"dev.626labs.agent\""));
        assert!(terminal.contains("identifier \"com.626labs.terminal\""));
        assert_eq!(agent.replace(AGENT_ID, TERMINAL_ID), terminal);
        assert!(agent.contains("certificate leaf[subject.OU] = \"ABCDE12345\""));
        assert!(!agent.contains('\n'));
        assert_eq!(requirements("abc"), None);
    }

    #[test]
    fn the_job_is_the_agents_program_as_the_rendezvous_in_the_agent_home() {
        let job = job(
            Path::new("/Users/someone/.626labs/agent"),
            "/Applications/Terminal 626.app/Contents/Helpers/626 Labs Agent.app/Contents/MacOS/agent".into(),
        );
        assert_eq!(job.label, "dev.626labs.agent.pipe");
        assert_eq!(job.args, ["--pipe-rendezvous"]);
        assert_eq!(
            job.plist,
            Path::new("/Users/someone/.626labs/agent/pipe-rendezvous.plist")
        );
        let text = job.plist_text().unwrap();
        assert!(text.contains("<key>dev.626labs.agent.pipe.register</key>"));
        assert!(text.contains("<key>dev.626labs.agent.pipe.lookup</key>"));
    }

    /// The identifiers are the ones the bundles are signed under.
    #[test]
    fn the_identifiers_are_the_bundles_identifiers() {
        let agent = include_str!("../../../../packaging/mac/Agent.Info.plist");
        let terminal = include_str!("../../../../packaging/mac/Terminal.Info.plist");
        let named = |plist: &str, id: &str| {
            plist.replace('\r', "").contains(&format!(
                "<key>CFBundleIdentifier</key>\n\t<string>{id}</string>"
            ))
        };
        assert!(named(agent, AGENT_ID));
        assert!(named(terminal, TERMINAL_ID));
    }
}
