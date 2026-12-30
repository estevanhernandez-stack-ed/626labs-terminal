//! The launchd job of the rendezvous: only a program that launchd starts can
//! hold a Mach name, so the rendezvous is a job in the user's session.
//!
//! The job is put on by the Agent at its start, from a plist in the Agent
//! home, and taken off when a person quits the Agent. It is not a login item:
//! the file is not in `~/Library/LaunchAgents`, and launchd forgets the job at
//! logout. It has no `RunAtLoad` and no `KeepAlive`. launchd starts its
//! program when a message comes to one of the two names, and the program ends
//! by itself when it holds nothing.
//!
//! `launchctl` is called by its full path with a fixed list of arguments and
//! no shell. Putting the job on takes an old one off first, so a moved app or
//! a new build never leaves a job that names the old program.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const LAUNCHCTL: &str = "/bin/launchctl";
/// How often the job is tried again while launchd still lets the old one go.
const TRIES: u32 = 20;
const BETWEEN_TRIES: Duration = Duration::from_millis(100);

fn refused(word: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, word)
}

/// One launchd job with two Mach names.
#[derive(Debug, Clone)]
pub struct Job {
    /// The job's label, in the plain form of a service name.
    pub label: String,
    /// The two Mach names.
    pub register: String,
    pub lookup: String,
    /// The program that launchd starts, by its full path, and its arguments.
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Where the plist is written. Its folder must be there.
    pub plist: PathBuf,
}

/// Text for an XML string. A character that XML cannot carry is refused,
/// never changed.
fn xml(text: &str) -> io::Result<String> {
    let bad = |c: char| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}');
    if text.chars().any(bad) {
        return Err(refused("text"));
    }
    Ok(text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;"))
}

impl Job {
    /// The whole text of the plist.
    pub fn plist_text(&self) -> io::Result<String> {
        for name in [&self.label, &self.register, &self.lookup] {
            super::service_name(name)?;
        }
        let program = self.program.to_str().ok_or_else(|| refused("path"))?;
        if !self.program.is_absolute() {
            return Err(refused("path"));
        }
        let mut arguments = format!("    <string>{}</string>\n", xml(program)?);
        for arg in &self.args {
            arguments.push_str(&format!("    <string>{}</string>\n", xml(arg)?));
        }
        let (label, register, lookup) = (&self.label, &self.register, &self.lookup);
        Ok(format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{label}</string>
  <key>ProgramArguments</key>
  <array>
{arguments}  </array>
  <key>MachServices</key>
  <dict>
    <key>{register}</key>
    <true/>
    <key>{lookup}</key>
    <true/>
  </dict>
  <key>ProcessType</key>
  <string>Background</string>
</dict>
</plist>
"#
        ))
    }

    /// The job's name for `launchctl`, in the session of this user.
    fn target(&self) -> String {
        format!("{}/{}", domain(), self.label)
    }

    /// Writes the plist (0600, never through a link) and puts the job on. An
    /// old job of the same label is taken off first.
    pub fn install(&self) -> io::Result<()> {
        let text = self.plist_text()?;
        let beside = self.plist.with_extension("plist.new");
        let _ = fs::remove_file(&beside);
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&beside)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&beside, &self.plist)?;

        let _ = launchctl(&["bootout", &self.target()]);
        let plist = self.plist.to_str().ok_or_else(|| refused("path"))?;
        // launchd lets an old job go in its own time, and refuses the new one
        // until then.
        for _ in 0..TRIES {
            if launchctl(&["bootstrap", &domain(), plist])? {
                return Ok(());
            }
            std::thread::sleep(BETWEEN_TRIES);
        }
        Err(io::Error::other("launchd did not take the job"))
    }

    /// Takes the job off and removes the plist. A job that is not on and a
    /// file that is not there are fine.
    pub fn remove(&self) -> io::Result<()> {
        super::service_name(&self.label)?;
        let _ = launchctl(&["bootout", &self.target()]);
        remove_plist(&self.plist)
    }

    /// True while launchd has the job.
    pub fn is_on(&self) -> bool {
        launchctl(&["print", &self.target()]).unwrap_or(false)
    }
}

fn remove_plist(plist: &Path) -> io::Result<()> {
    match fs::remove_file(plist) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The session of this user's windows: where a LaunchAgent runs.
fn domain() -> String {
    // SAFETY: the call takes nothing and cannot fail.
    format!("gui/{}", unsafe { libc::getuid() })
}

/// True when `launchctl` ended with success. It gets no input and its words
/// go nowhere.
fn launchctl(args: &[&str]) -> io::Result<bool> {
    Ok(Command::new(LAUNCHCTL)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?
        .success())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> Job {
        Job {
            label: "dev.626labs.agent.pipe".into(),
            register: "dev.626labs.agent.pipe.register".into(),
            lookup: "dev.626labs.agent.pipe.lookup".into(),
            program: "/Applications/Terminal 626.app/Contents/Helpers/626 Labs Agent.app/Contents/MacOS/agent".into(),
            args: vec!["--pipe-rendezvous".into()],
            plist: "/Users/someone/.626labs/agent/pipe-rendezvous.plist".into(),
        }
    }

    #[test]
    fn the_plist_names_the_program_the_two_names_and_no_start_at_login() {
        let text = job().plist_text().unwrap();
        assert!(text.contains("<key>Label</key>\n  <string>dev.626labs.agent.pipe</string>"));
        assert!(text.contains(
            "<array>\n    <string>/Applications/Terminal 626.app/Contents/Helpers/626 Labs Agent.app/Contents/MacOS/agent</string>\n    <string>--pipe-rendezvous</string>\n  </array>"
        ));
        assert!(text.contains(
            "<key>MachServices</key>\n  <dict>\n    <key>dev.626labs.agent.pipe.register</key>\n    <true/>\n    <key>dev.626labs.agent.pipe.lookup</key>\n    <true/>\n  </dict>"
        ));
        // Quit stays quit, and a login starts nothing.
        for key in ["RunAtLoad", "KeepAlive", "StartInterval", "WatchPaths"] {
            assert!(!text.contains(key), "{key}");
        }
    }

    #[test]
    fn the_system_reads_the_plist() {
        let dir = std::env::temp_dir().join(format!("626-job-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("job.plist");
        let mut odd = job();
        odd.program = "/Applications/A & B <x>/agent".into();
        odd.args = vec!["identifier \"a\" or identifier \"b\"".into()];
        fs::write(&file, odd.plist_text().unwrap()).unwrap();
        let lint = Command::new("/usr/bin/plutil")
            .arg("-lint")
            .arg(&file)
            .output()
            .unwrap();
        let read = Command::new("/usr/bin/plutil")
            .args(["-extract", "ProgramArguments", "json", "-o", "-"])
            .arg(&file)
            .output()
            .unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(lint.status.success());
        assert_eq!(
            String::from_utf8_lossy(&read.stdout),
            r#"["\/Applications\/A & B <x>\/agent","identifier \"a\" or identifier \"b\""]"#
        );
    }

    #[test]
    fn a_name_a_path_or_a_text_that_cannot_be_carried_is_refused() {
        let mut bad = job();
        bad.label = "a b".into();
        assert!(bad.plist_text().is_err());
        let mut bad = job();
        bad.lookup = "a/b".into();
        assert!(bad.plist_text().is_err());
        let mut bad = job();
        bad.program = "agent".into();
        assert!(bad.plist_text().is_err());
        let mut bad = job();
        bad.program = "/Applications/a\nb".into();
        assert!(bad.plist_text().is_err());
        let mut bad = job();
        bad.args = vec!["a\u{0}b".into()];
        assert!(bad.plist_text().is_err());
        // And `remove` asks launchctl nothing for a label that is not plain.
        let mut bad = job();
        bad.label = "x y".into();
        assert!(bad.remove().is_err());
    }

    #[test]
    fn launchctl_is_called_by_its_full_path_with_no_shell() {
        let code = include_str!("job.rs").replace('\r', "");
        let code = code.split("#[cfg(test)]").next().unwrap();
        assert_eq!(code.matches("Command::new").count(), 1);
        assert!(code.contains("const LAUNCHCTL: &str = \"/bin/launchctl\";"));
        assert!(code.contains("Command::new(LAUNCHCTL)"));
        assert!(!code.contains("/bin/sh"));
    }
}
