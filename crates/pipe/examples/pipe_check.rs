//! The stand-in programs of `scripts/pipe-check-mac.sh`: the proof of the XPC
//! transport across processes. The script makes copies of this one program,
//! signs each under another identifier, and runs them as the rendezvous, the
//! Agent, the Terminal and an impostor. It is not part of the product.
//!
//! Every mode takes the requirement texts as arguments, so the script decides
//! who trusts whom. A line on standard output says what happened.
//!
//! - `rendezvous <register> <lookup> <agent req> <terminal req> <idle s>`:
//!   the service at the two Mach names. launchd starts it.
//! - `agent <register> <agent req> <terminal req> <seconds>`: a listener that
//!   answers every Propose with a Decision, for that long.
//! - `terminal <lookup> <agent req> <terminal req>`: connects, sends one
//!   Propose and waits for its Decision. Exit 0 with `ok`, 3 with
//!   `refused <word>`, 4 with `no agent`, 5 for another error.
//! - `trick <lookup> <agent req> <terminal req> <program>`: the trick that
//!   passes the socket's look at the peer. It sends the hello, then replaces
//!   itself with `<program> idle 6`, the real Terminal, before the listener
//!   has looked.
//! - `idle <seconds>`: waits.
//! - `developer-id <team> <identifier>`: prints the requirement text that a
//!   signed build holds a program to.
//! - `job-on <label> <plist> <agent req> <terminal req>`: puts the launchd
//!   job of a rendezvous on, with this program as its program: the same code
//!   that the Agent puts its own job on with. `job-off <label> <plist>`
//!   takes it off. `job-is-on <label> <plist>` exits 0 while launchd has it.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    std::process::exit(mac::run(&std::env::args().skip(1).collect::<Vec<_>>()));
}

#[cfg(target_os = "macos")]
mod mac {
    use pipe::xpc::job::Job;
    use pipe::xpc::{connect, Door, Listener, OnConnected, OnRefused, Rendezvous, Trust};
    use pipe::{read_frame, write_frame, Message, PipeError};
    use std::io::{self, Write};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// One line, written at once: the script reads the file while this runs.
    fn say(line: &str) {
        let mut out = io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }

    fn seconds(text: &str) -> Option<Duration> {
        text.parse().ok().map(Duration::from_secs)
    }

    fn propose() -> Message {
        Message::Propose {
            id: "p1".into(),
            sender_name: "check".into(),
            sender_kind: "check".into(),
            folder: "/Users/someone/repo".into(),
            command: "true".into(),
            recipe: None,
            choices: vec!["once".into(), "deny".into()],
            expires_at_ms: 1,
            return_result: false,
        }
    }

    pub fn run(args: &[String]) -> i32 {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let done = match args.as_slice() {
            ["rendezvous", register, lookup, agent, terminal, idle] => {
                rendezvous(register, lookup, agent, terminal, idle)
            }
            ["agent", register, agent, terminal, life] => {
                self::agent(register, agent, terminal, life)
            }
            ["terminal", lookup, agent, terminal] => self::terminal(lookup, agent, terminal),
            ["trick", lookup, agent, terminal, program] => trick(lookup, agent, terminal, program),
            ["developer-id", team, identifier] => {
                match pipe::xpc::developer_id_requirement(team, identifier) {
                    Some(text) => {
                        println!("{text}");
                        Ok(0)
                    }
                    None => Ok(2),
                }
            }
            ["job-on", label, plist, agent, terminal] => {
                job(label, plist, &[agent, terminal]).and_then(|job| job.install().map(|()| 0))
            }
            ["job-off", label, plist] => {
                job(label, plist, &[]).and_then(|job| job.remove().map(|()| 0))
            }
            ["job-is-on", label, plist] => {
                job(label, plist, &[]).map(|job| i32::from(!job.is_on()))
            }
            ["idle", life] => {
                std::thread::sleep(seconds(life).unwrap_or_default());
                Ok(0)
            }
            _ => {
                say("usage: see the head of crates/pipe/examples/pipe_check.rs");
                Ok(2)
            }
        };
        done.unwrap_or_else(|e| {
            say(&format!("error {e}"));
            5
        })
    }

    /// The job of a rendezvous that is this program, with the two names
    /// under the label. `trust` is the two requirement texts, when it is put
    /// on.
    fn job(label: &str, plist: &str, trust: &[&str]) -> io::Result<Job> {
        let (register, lookup) = (format!("{label}.register"), format!("{label}.lookup"));
        let mut args = vec!["rendezvous".to_owned(), register.clone(), lookup.clone()];
        args.extend(trust.iter().map(|text| (*text).to_owned()));
        args.push("3".to_owned());
        Ok(Job {
            label: label.to_owned(),
            register,
            lookup,
            program: std::env::current_exe()?,
            args,
            plist: plist.into(),
        })
    }

    fn rendezvous(
        register: &str,
        lookup: &str,
        agent: &str,
        terminal: &str,
        idle: &str,
    ) -> io::Result<i32> {
        let trust = Trust::new(agent, terminal)?;
        let served = Rendezvous::mach(register, lookup, &trust)?;
        served.run_until_idle(seconds(idle).unwrap_or(Duration::from_secs(10)));
        Ok(0)
    }

    fn agent(register: &str, agent: &str, terminal: &str, life: &str) -> io::Result<i32> {
        let trust = Trust::new(agent, terminal)?;
        let listener = Listener::bind(Door::mach(register)?, &trust)?;
        let end = Instant::now() + Duration::from_secs(4);
        while !listener.registered() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        say(if listener.registered() {
            "registered"
        } else {
            "not registered"
        });
        let on_connected: OnConnected = Arc::new(|stream| {
            say("connected");
            std::thread::spawn(move || {
                while let Ok(message) = read_frame(&mut &*stream) {
                    if let Message::Propose { id, .. } = message {
                        say("seen propose");
                        let decision = Message::Decision {
                            id,
                            choice: "once".into(),
                        };
                        let _ = write_frame(&mut &*stream, &decision);
                    }
                }
                say("client gone");
            });
        });
        let on_refused: OnRefused = Arc::new(|word| say(&format!("refused {word}")));
        std::thread::spawn(move || listener.serve(on_connected, on_refused));
        std::thread::sleep(seconds(life).unwrap_or_default());
        Ok(0)
    }

    fn terminal(lookup: &str, agent: &str, terminal: &str) -> io::Result<i32> {
        let trust = Trust::new(agent, terminal)?;
        let stream = match connect(&Door::mach(lookup)?, &trust) {
            Ok(stream) => stream,
            Err(PipeError::Refused(word)) => {
                say(&format!("refused {word}"));
                return Ok(3);
            }
            Err(PipeError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {
                say("no agent");
                return Ok(4);
            }
            Err(e) => {
                say(&format!("error {e}"));
                return Ok(5);
            }
        };
        stream.set_read_timeout(Some(Duration::from_secs(5)));
        let sent = write_frame(&mut &*stream, &propose());
        match (sent, read_frame(&mut &*stream)) {
            (Ok(()), Ok(Message::Decision { choice, .. })) if choice == "once" => {
                say("ok");
                Ok(0)
            }
            _ => {
                say("error no decision");
                Ok(5)
            }
        }
    }

    fn trick(lookup: &str, agent: &str, terminal: &str, program: &str) -> io::Result<i32> {
        use std::os::unix::process::CommandExt;
        let trust = Trust::new(agent, terminal)?;
        let door = Door::mach(lookup)?;
        // The connect sends the hello and then waits for a welcome. The
        // listener is held up, so none comes, and this does not wait for one.
        std::thread::spawn(move || {
            let _ = connect(&door, &trust);
        });
        std::thread::sleep(Duration::from_millis(1500));
        say("trick: the hello is sent, now the real program");
        // The same process id is now the real Terminal. This returns only
        // when the program could not be started.
        Err(std::process::Command::new(program)
            .args(["idle", "6"])
            .exec())
    }
}
