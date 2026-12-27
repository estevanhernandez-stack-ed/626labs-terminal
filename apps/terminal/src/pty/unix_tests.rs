//! Tests of the Unix side of `pty.rs`. They have a file of their own
//! because a test in `dll.rs` counts the places in `pty.rs` that open a
//! console.

use super::*;
use std::fs;
use std::sync::mpsc::{self, Receiver};

const UTF8: &str = "en_US.UTF-8";

fn ids(shells: &[Shell]) -> Vec<&'static str> {
    shells.iter().map(|s| s.id).collect()
}

fn shell(id: &'static str) -> Shell {
    Shell {
        id,
        label: "x",
        path: PathBuf::from(format!("/x/{id}")),
    }
}

fn tempfile_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "terminal-test-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn fake(dir: &Path, name: &str) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let file = dir.join(name);
    fs::write(&file, b"").unwrap();
    file
}

#[test]
fn all_four_shells_are_listed_from_their_folders() {
    let t = tempfile_dir("unix-all");
    let (bin, brew, local) = (t.join("bin"), t.join("brew"), t.join("local"));
    fake(&bin, "zsh");
    fake(&bin, "bash");
    let fish = fake(&brew, "fish");
    fake(&local, "fish");
    let pwsh = fake(&t.join("on path"), "pwsh");
    let path = format!("relative:/nowhere::{}", t.join("on path").display());
    let got = list_shells(&bin, &[&brew, &local], Some(&path));
    assert_eq!(ids(&got), ["zsh", "bash", "fish", "pwsh"]);
    assert_eq!(got[0].path, bin.join("zsh"));
    assert_eq!(got[1].path, bin.join("bash"));
    // The fixed folders come before PATH, in their order.
    assert_eq!(got[2].path, fish);
    assert_eq!(got[3].path, pwsh);
    assert_eq!(got[3].label, "PowerShell 7");
}

#[test]
fn only_the_shells_that_are_there_are_listed() {
    let t = tempfile_dir("unix-some");
    let (bin, local) = (t.join("bin"), t.join("local"));
    fake(&bin, "bash");
    fake(&local, "pwsh");
    // zsh and bash come from `bin` alone, never from PATH.
    fake(&local, "zsh");
    let got = list_shells(&bin, &[&local], Some(local.to_str().unwrap()));
    assert_eq!(ids(&got), ["bash", "pwsh"]);
    // A folder is no shell, and a relative PATH part is not read.
    fs::create_dir_all(t.join("dirs").join("fish")).unwrap();
    let got = list_shells(&t.join("none"), &[&t.join("dirs")], Some(".:bin"));
    assert!(got.is_empty());
    assert!(list_shells(&t.join("none"), &[], None).is_empty());
}

#[test]
fn the_login_shell_is_the_default_else_zsh_else_the_first() {
    let t = tempfile_dir("unix-default");
    let (bin, brew) = (t.join("bin"), t.join("brew"));
    fake(&bin, "zsh");
    fake(&bin, "bash");
    let fish = fake(&brew, "fish");
    let all = list_shells(&bin, &[&brew], None);
    let got = |login: Option<&str>| ids(&default_first(all.clone(), login));
    assert_eq!(got(fish.to_str()), ["fish", "zsh", "bash"]);
    assert_eq!(got(bin.join("bash").to_str()), ["bash", "zsh", "fish"]);
    // A link to a listed shell is that shell.
    let link = t.join("my-shell");
    std::os::unix::fs::symlink(&fish, &link).unwrap();
    assert_eq!(got(link.to_str()), ["fish", "zsh", "bash"]);
    // A shell that is not listed, or no value: zsh.
    let other = fake(&t.join("other"), "fish");
    for login in [other.to_str(), Some("fish"), Some(""), None] {
        assert_eq!(got(login), ["zsh", "bash", "fish"], "{login:?}");
    }
    // No zsh: the first one.
    fs::remove_file(bin.join("zsh")).unwrap();
    let rest = list_shells(&bin, &[&brew], None);
    assert_eq!(ids(&default_first(rest, None)), ["bash", "fish"]);
}

#[test]
fn a_shell_is_picked_by_listed_id_only() {
    let shells = vec![shell("bash")];
    assert_eq!(
        pick_shell(&shells, Some("bash")),
        Ok(shells[0].path.clone())
    );
    assert!(pick_shell(&shells, Some("zsh")).is_err());
    assert!(pick_shell(&shells, Some("/bin/sh")).is_err());
    assert_eq!(pick_shell(&shells, None), Ok(shells[0].path.clone()));
    assert_eq!(pick_shell(&[], None), Ok(PathBuf::from("/bin/zsh")));
}

#[test]
fn the_approval_shell_is_zsh_else_bash_never_fish_or_pwsh() {
    let pick = |names: &[&'static str]| {
        let shells: Vec<Shell> = names.iter().map(|n| shell(n)).collect();
        pick_approval_shell(&shells)
    };
    assert_eq!(pick(&["pwsh", "fish", "bash", "zsh"]), Some("zsh"));
    assert_eq!(pick(&["pwsh", "fish", "bash"]), Some("bash"));
    assert_eq!(pick(&["pwsh", "fish"]), None);
    assert_eq!(pick(&[]), None);
}

#[test]
fn each_shell_starts_as_a_login_shell() {
    for (shell, login) in [
        ("/bin/zsh", "-l"),
        ("/bin/bash", "-l"),
        ("/opt/homebrew/bin/fish", "-l"),
        ("/usr/local/bin/pwsh", "-Login"),
    ] {
        let extra = [OsString::from("-c"), OsString::from("x")];
        let cmd = shell_command(Path::new(shell), Path::new("/"), &extra, &[]);
        let want: Vec<OsString> = [shell, login, "-c", "x"]
            .iter()
            .map(OsString::from)
            .collect();
        assert_eq!(cmd.get_argv(), &want);
    }
}

/// Only a tab whose recipe returns its result differs: a plain tab and an
/// approval tab have the program, arguments and environment they had. A bash
/// result tab is no login shell; its init file reads the login files.
#[test]
fn a_tab_with_no_result_starts_as_before() {
    let command =
        |shell: &str, args: &[OsString]| shell_command(Path::new(shell), Path::new("/"), args, &[]);
    let argv = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
    let zsh = command("/bin/zsh", &approval_args("zsh"));
    assert_eq!(
        zsh.get_argv(),
        &argv(&["/bin/zsh", "-l", "-o", "INTERACTIVE_COMMENTS"])
    );
    let bash = command("/bin/bash", &approval_args("bash"));
    assert_eq!(bash.get_argv(), &argv(&["/bin/bash", "-l"]));
    for cmd in [zsh, bash, command("/bin/zsh", &[])] {
        for name in ["ZDOTDIR", "__LAB626_ZDOTDIR", "PROMPT_COMMAND"] {
            let same = cmd.get_env(name).map(|v| v.to_owned()) == std::env::var_os(name);
            assert!(same, "{name}");
        }
    }
    let report = command("/bin/bash", &argv(&["--init-file", "/x/init.bash"]));
    assert_eq!(
        report.get_argv(),
        &argv(&["/bin/bash", "--init-file", "/x/init.bash"])
    );
}

#[test]
fn a_tab_has_the_terminal_names_and_none_of_another_mac_terminal() {
    let mut cmd = CommandBuilder::new("/bin/sh");
    for name in UNIX_OTHER_TERMINAL_NAMES {
        cmd.env(name, "from another terminal");
    }
    cmd.env("TERM", "dumb");
    cmd.env("KEPT", "as it was");
    unix_environment(&mut cmd);
    for name in [
        "TERM_SESSION_ID",
        "ITERM_SESSION_ID",
        "ITERM_PROFILE",
        "LC_TERMINAL",
        "LC_TERMINAL_VERSION",
    ] {
        assert_eq!(cmd.get_env(name), None, "{name}");
    }
    let get = |name: &str| cmd.get_env(name).and_then(|v| v.to_str());
    assert_eq!(get("TERM"), Some("xterm-256color"));
    assert_eq!(get("KEPT"), Some("as it was"));

    let real = shell_command(Path::new("/bin/sh"), Path::new("/"), &[], &[]);
    let get = |name: &str| real.get_env(name).and_then(|v| v.to_str());
    assert_eq!(get("TERM"), Some("xterm-256color"));
    assert_eq!(get("TERM_PROGRAM"), Some(TERM_PROGRAM));
    assert_eq!(get("TERM_PROGRAM_VERSION"), Some(env!("CARGO_PKG_VERSION")));
    assert_eq!(get("COLORTERM"), Some("truecolor"));
}

#[test]
fn lang_is_set_only_when_lang_and_lc_all_are_both_unset() {
    let lang = |lang: Option<&str>, all: Option<&str>| {
        let mut cmd = CommandBuilder::new("/bin/sh");
        for (name, value) in [("LANG", lang), ("LC_ALL", all)] {
            match value {
                Some(v) => cmd.env(name, v),
                None => cmd.env_remove(name),
            }
        }
        unix_environment(&mut cmd);
        cmd.get_env("LANG")
            .map(|v| v.to_string_lossy().into_owned())
    };
    assert_eq!(lang(None, None).as_deref(), Some(UTF8));
    assert_eq!(
        lang(Some("de_DE.UTF-8"), None).as_deref(),
        Some("de_DE.UTF-8")
    );
    assert_eq!(lang(None, Some("C")), None);
}

/// The other variables reach the shell as they are.
#[test]
fn the_rest_of_the_environment_reaches_the_shell_unchanged() {
    let changed: Vec<&str> = TERMINAL_NAMES
        .iter()
        .map(|(name, _)| *name)
        .chain(OTHER_TERMINAL_NAMES)
        .chain(UNIX_OTHER_TERMINAL_NAMES)
        .chain(["TERM", "LANG"])
        .collect();
    let rest = |cmd: &CommandBuilder| -> Vec<(String, String)> {
        let mut all: Vec<(String, String)> = cmd
            .iter_full_env_as_str()
            .filter(|(name, _)| !changed.contains(name))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        all.sort();
        all
    };
    let base = rest(&CommandBuilder::new("/bin/sh"));
    let ours = rest(&shell_command(
        Path::new("/bin/sh"),
        Path::new("/"),
        &[],
        &[],
    ));
    // A value can be a secret, so no value goes in a message.
    assert!(ours == base, "the environment changed");
}

/// A tab on a real pty that runs `/bin/sh -c <script>`, with an
/// empty HOME, and its output as it comes.
fn tab(tag: &str, script: &str) -> (Tab, Receiver<Vec<u8>>) {
    let home = tempfile_dir(tag);
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("a pty opens");
    let args = [OsString::from("-c"), OsString::from(script)];
    let env = [(OsString::from("HOME"), home.clone().into_os_string())];
    let cmd = shell_command(Path::new("/bin/sh"), &home, &args, &env);
    let child = pair.slave.spawn_command(cmd).expect("sh starts");
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().unwrap();
    let writer = pair.master.take_writer().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let tab = Tab {
        master: pair.master,
        writer,
        child,
    };
    (tab, rx)
}

fn read_until(rx: &Receiver<Vec<u8>>, done: &dyn Fn(&str) -> bool) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    let (mut seen, mut pending) = (String::new(), Vec::new());
    while !done(&seen) {
        assert!(Instant::now() < deadline, "not seen in {seen:?}");
        if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(50)) {
            pending.extend_from_slice(&chunk);
            seen.push_str(&decode_chunk(&mut pending));
        }
    }
    seen
}

fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 sends nothing; the call only asks.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

fn gone_within_two_seconds(pid: u32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    while alive(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    !alive(pid)
}

#[test]
fn a_pty_round_trip_reads_the_output_and_sees_the_exit() {
    let (mut tab, rx) = tab("unix-echo", "printf 626");
    read_until(&rx, &|seen| seen.contains("626"));
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = tab.child.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "no exit");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success());
}

#[test]
fn a_closed_tab_s_shell_is_gone() {
    let (tab, _rx) = tab("unix-kill", "sleep 30");
    let pid = tab.child.process_id().unwrap();
    let sessions = Sessions::default();
    sessions.tabs.lock().unwrap().insert(1, tab);
    assert!(alive(pid));
    sessions.kill(1);
    assert!(!sessions.is_open(1));
    assert!(gone_within_two_seconds(pid));
}

/// The whole group ends, and a process that ignores SIGHUP is
/// killed.
#[test]
fn closing_every_tab_ends_each_group_even_when_it_ignores_the_hangup() {
    let sessions = Sessions::default();
    let mut pids = Vec::new();
    let mut outputs = Vec::new();
    for (id, script) in [
        (1, "sleep 30 & echo pid=$! .; wait"),
        (2, "trap '' HUP; sleep 30 & echo pid=$! .; wait"),
    ] {
        let (tab, rx) = tab(&format!("unix-group-{id}"), script);
        let seen = read_until(&rx, &|seen| seen.contains(" ."));
        let child = seen.split("pid=").nth(1).unwrap();
        let child: u32 = child.split(' ').next().unwrap().parse().unwrap();
        pids.extend([tab.child.process_id().unwrap(), child]);
        outputs.push(rx);
        sessions.tabs.lock().unwrap().insert(id, tab);
    }
    sessions.kill_all();
    for pid in pids {
        assert!(gone_within_two_seconds(pid), "{pid} lives");
    }
}

// ---- Approval tabs: what reaches the shell of one (approval.rs,
// agent_link.rs).

use crate::agent_link::send_line;
use crate::approval::{check_command, Machine, ProposeIn, ProposeOutcome, Reason};
use std::sync::Arc;

const NOW: u64 = 1_000;
const TAB: u32 = 7;

/// Every write to a tab's pty, one entry for each call.
struct Counted {
    writes: Arc<Mutex<Vec<Vec<u8>>>>,
    inner: Box<dyn Write + Send>,
}

impl Write for Counted {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.writes.lock().unwrap().push(buf[..n].to_vec());
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// An approval tab whose "shell" keeps every byte that reaches its pty. The
/// pty is raw, so a byte with no line end shows too.
struct Recorder {
    sessions: Sessions,
    writes: Arc<Mutex<Vec<Vec<u8>>>>,
    got: PathBuf,
    _output: Receiver<Vec<u8>>,
}

impl Recorder {
    fn new(tag: &str) -> Recorder {
        let got = tempfile_dir(&format!("{tag}-got")).join("got");
        let script = format!(
            "stty raw -echo; : > '{0}'; printf ready; exec cat -u >> '{0}'",
            got.display()
        );
        let (mut tab, output) = tab(tag, &script);
        read_until(&output, &|seen| seen.contains("ready"));
        let writes = Arc::new(Mutex::new(Vec::new()));
        tab.writer = Box::new(Counted {
            writes: Arc::clone(&writes),
            inner: tab.writer,
        });
        let sessions = Sessions::default();
        sessions.tabs.lock().unwrap().insert(TAB, tab);
        Recorder {
            sessions,
            writes,
            got,
            _output: output,
        }
    }

    fn writes(&self) -> Vec<Vec<u8>> {
        self.writes.lock().unwrap().clone()
    }

    /// Nothing was written, and after 300 ms nothing has arrived.
    fn stays_empty(&self) {
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(self.writes(), Vec::<Vec<u8>>::new());
        assert_eq!(fs::read(&self.got).unwrap(), b"");
    }

    /// Exactly `line`, written in one call.
    fn holds_one_write_of(&self, line: &[u8]) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while fs::read(&self.got).unwrap().len() < line.len() {
            assert!(Instant::now() < deadline, "the line did not arrive");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(fs::read(&self.got).unwrap(), line);
        assert_eq!(self.writes(), [line.to_vec()]);
    }
}

fn folder_text() -> String {
    std::env::temp_dir().to_string_lossy().into_owned()
}

fn propose(m: &mut Machine, id: &str, command: &str) -> ProposeOutcome {
    m.on_propose(ProposeIn {
        id: id.into(),
        sender_name: "Lab".into(),
        sender_kind: "agent".into(),
        folder: folder_text(),
        command: command.into(),
        recipe: None,
        choices: vec!["once".into()],
        expires_at_ms: 10_000,
        return_result: false,
    })
}

/// What `agent_link` asks for on a RunApproved.
fn run_approved(m: &mut Machine, id: &str, command: &str) -> Option<(u32, String)> {
    m.on_run_approved(id, &folder_text(), command, NOW, false)
}

#[test]
fn nothing_reaches_the_pty_before_the_approval() {
    let rec = Recorder::new("approve");
    let command = "  npm   test  --grep \"~ ! x\"  ";
    let mut m = Machine::default();
    assert!(matches!(
        propose(&mut m, "a", command),
        ProposeOutcome::Accepted { .. }
    ));
    m.bind_tab("a", TAB);
    rec.stays_empty();
    // The Agent's word alone runs nothing.
    assert_eq!(run_approved(&mut m, "a", command), None);
    m.decide("a", "once", NOW).unwrap();
    rec.stays_empty();
    let (tab, approved) = run_approved(&mut m, "a", command).unwrap();
    send_line(&rec.sessions, tab, &approved).unwrap();
    rec.holds_one_write_of(format!("{command}\r").as_bytes());
    // A second RunApproved hands out nothing.
    assert_eq!(run_approved(&mut m, "a", command), None);
    rec.sessions.kill(TAB);
}

#[test]
fn a_withdrawn_denied_or_refused_request_writes_nothing() {
    for (tag, how) in [
        ("withdraw", "withdraw"),
        ("deny", "deny"),
        ("phone", "phone"),
        ("lineend", "printf a\nprintf b"),
        ("return", "printf a\r"),
        ("tabkey", "ls appro\t"),
    ] {
        let rec = Recorder::new(tag);
        let mut m = Machine::default();
        let command = match how {
            "withdraw" | "deny" | "phone" => "npm test",
            bad => bad,
        };
        let outcome = propose(&mut m, "a", command);
        m.bind_tab("a", TAB);
        match how {
            "withdraw" => {
                m.decide("a", "once", NOW).unwrap();
                assert!(m.on_withdraw("a"));
            }
            "deny" => {
                m.decide("a", "deny", NOW).unwrap();
            }
            "phone" => assert!(m.on_phone_decision("a", "deny", NOW)),
            _ => {
                assert!(matches!(outcome, ProposeOutcome::Refused(_)), "{how:?}");
                assert!(m
                    .on_timed_run("t", &folder_text(), command, "x", false)
                    .is_none());
            }
        }
        assert_eq!(run_approved(&mut m, "a", command), None, "{how:?}");
        rec.stays_empty();
        // The tab ends: the shell goes first, so what the pty's writer
        // sends as it is dropped reaches no one.
        rec.sessions.kill(TAB);
        assert_eq!(fs::read(&rec.got).unwrap(), b"", "{how:?}");
        assert!(rec.writes().is_empty(), "{how:?}");
    }
}

#[test]
fn a_timed_run_writes_its_line_once_after_the_grant() {
    let mut m = Machine::default();
    // The grant comes first; only then is there a tab.
    assert!(m
        .on_timed_run("t", &folder_text(), "npm test", "Tests", false)
        .is_some());
    let rec = Recorder::new("timed");
    m.bind_tab("t", TAB);
    rec.stays_empty();
    send_line(&rec.sessions, TAB, "npm test").unwrap();
    rec.holds_one_write_of(b"npm test\r");
    // The same id is no second run.
    assert!(m
        .on_timed_run("t", &folder_text(), "npm test", "Tests", false)
        .is_none());
    rec.sessions.kill(TAB);
}

#[test]
fn the_approval_shell_of_this_mac_is_bin_zsh() {
    let id = approval_shell_here().expect("a shell");
    assert_eq!(
        pick_shell(&shells_here(), Some(id)),
        Ok(PathBuf::from("/bin/zsh"))
    );
}

/// A real shell on a pty with an empty HOME of its own.
struct Real {
    sessions: Sessions,
    home: PathBuf,
    output: Receiver<Vec<u8>>,
}

impl Real {
    fn new(tag: &str, mut cmd: CommandBuilder, home: PathBuf) -> Real {
        // Nothing of the person who runs the test: no start file, no history.
        for name in ["ENV", "BASH_ENV", "HISTFILE", "XDG_CONFIG_HOME"] {
            cmd.env_remove(name);
        }
        cmd.env("HOME", &home);
        cmd.env("ZDOTDIR", &home);
        cmd.cwd(&home);
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("a pty opens");
        let child = pair.slave.spawn_command(cmd).expect(tag);
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let writer = pair.master.take_writer().unwrap();
        let (tx, output) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let sessions = Sessions::default();
        sessions.tabs.lock().unwrap().insert(
            TAB,
            Tab {
                master: pair.master,
                writer,
                child,
            },
        );
        Real {
            sessions,
            home,
            output,
        }
    }

    /// zsh or bash with no start file, after `before` in `/bin/sh`.
    fn bare(tag: &str, shell: &str, before: &str) -> Real {
        let flags = if shell.ends_with("zsh") {
            "-f -i"
        } else {
            "--noprofile --norc -i"
        };
        let mut cmd = CommandBuilder::new("/bin/sh");
        cmd.args(["-c", &format!("{before} exec {shell} {flags}")]);
        unix_environment(&mut cmd);
        Real::new(tag, cmd, tempfile_dir(tag))
    }

    fn write(&self, command: &str) {
        send_line(&self.sessions, TAB, command).unwrap();
    }

    /// Waits for the file, reading the shell's output so it can go on.
    fn file(&self, name: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let text = fs::read_to_string(self.home.join(name)).unwrap_or_default();
            if !text.is_empty() {
                std::thread::sleep(Duration::from_millis(200));
                return fs::read_to_string(self.home.join(name)).unwrap();
            }
            assert!(Instant::now() < deadline, "no {name}");
            let _ = self.output.recv_timeout(Duration::from_millis(20));
        }
    }

    fn prompt(&self) {
        read_until(&self.output, &|seen| {
            seen.contains("% ") || seen.contains("$ ")
        });
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        self.sessions.kill(TAB);
    }
}

/// The carriage return of the one write is Enter: the line runs once, also
/// when it is written before the first prompt, as a timed run is.
#[test]
fn zsh_and_bash_run_a_written_line_once() {
    for (tag, shell) in [("once-zsh", "/bin/zsh"), ("once-bash", "/bin/bash")] {
        for at_a_prompt in [false, true] {
            let real = Real::bare(tag, shell, "");
            if at_a_prompt {
                real.prompt();
            }
            real.write("echo 626-ok | tee -a ran");
            assert_eq!(real.file("ran"), "626-ok\n", "{shell} {at_a_prompt}");
        }
    }
}

/// As a tab starts: a login shell with the start files. The text arrives as
/// it was written.
#[test]
fn a_login_shell_gets_the_approved_text_unchanged() {
    for (tag, shell) in [("login-zsh", "/bin/zsh"), ("login-bash", "/bin/bash")] {
        let home = tempfile_dir(tag);
        fs::write(home.join(".zshrc"), "PS1='% '\n").unwrap();
        fs::write(home.join(".bash_profile"), "PS1='$ '\n").unwrap();
        let cmd = shell_command(Path::new(shell), &home, &[], &[]);
        let real = Real::new(tag, cmd, home);
        let text = "\u{e9}\u{65e5}\u{2014} ! x != y \"q\" $((6*2)) {a,b} *";
        real.write(&format!("printf %s '{text}' > got"));
        assert_eq!(real.file("got"), text, "{shell}");
    }
}

/// The shell of an approval tab reads a `#` as a comment, as the person at
/// the bar does. A zsh with no such option runs what follows.
#[test]
fn a_comment_in_an_approved_line_is_not_run() {
    for (tag, shell, id, runs_it) in [
        ("hash-zsh", "/bin/zsh", "zsh", false),
        ("hash-bash", "/bin/bash", "bash", false),
        ("hash-plain-zsh", "/bin/zsh", "", true),
    ] {
        let home = tempfile_dir(tag);
        fs::write(home.join(".zshrc"), "PS1='% '\n").unwrap();
        fs::write(home.join(".bash_profile"), "PS1='$ '\n").unwrap();
        let cmd = shell_command(Path::new(shell), &home, &approval_args(id), &[]);
        let real = Real::new(tag, cmd, home);
        real.write("echo ok > ran # ; touch after");
        real.file("ran");
        real.write("echo end > end");
        real.file("end");
        assert_eq!(real.home.join("after").exists(), runs_it, "{shell} {id:?}");
    }
}

/// Why `check_command` has a Unix rule: what these shells do with such a
/// line, when it is written as an approved one is.
#[test]
fn a_unix_shell_changes_the_lines_that_the_gate_refuses() {
    for (tag, shell) in [("hazard-zsh", "/bin/zsh"), ("hazard-bash", "/bin/bash")] {
        // A tab completes a file's name into the line.
        let real = Real::bare(tag, shell, "");
        fs::write(real.home.join("approve-626-file"), "").unwrap();
        real.prompt();
        real.write("echo appro\t> got");
        assert_eq!(real.file("got"), "approve-626-file\n", "{shell}");

        // `!!` is the line before.
        real.write("echo first > one");
        real.file("one");
        real.write("echo second !! > two");
        assert_eq!(real.file("two"), "second echo first\n", "{shell}");

        // Written before the shell reads, a line over the limit loses its end
        // and its Enter. The next Enter runs what is left.
        let real = Real::bare(&format!("{tag}-long"), shell, "sleep 1;");
        let start = "touch cut-ran; : ";
        real.write(&format!("{start}{}", "a".repeat(1024 - start.len())));
        std::thread::sleep(Duration::from_secs(2));
        assert!(!real.home.join("cut-ran").exists(), "{shell}");
        real.write("");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !real.home.join("cut-ran").exists() {
            assert!(Instant::now() < deadline, "{shell}: nothing ran");
            let _ = real.output.recv_timeout(Duration::from_millis(20));
        }

        // At the limit it runs whole.
        let real = Real::bare(&format!("{tag}-fits"), shell, "sleep 1;");
        let start = "echo whole > ran; : ";
        real.write(&format!("{start}{}", "a".repeat(1023 - start.len())));
        assert_eq!(real.file("ran"), "whole\n", "{shell}");
    }
}

// ---- A recipe's values, typed into an approval tab ------------------------
//
// The Agent renders each line of `tests/unix-quoting-cases.json` (a test
// there holds the table to `recipes::render`). Here each line is written to a
// real shell as an approved one is, and the program must get the values byte
// for byte, as two arguments, with no command of their own run.

#[derive(serde::Deserialize)]
struct QuotedCase {
    a: String,
    b: String,
    line: String,
}

/// The count of the arguments, then their bytes in hex, each ended by a zero.
const DUMPER: &str = "#!/bin/sh\n{ printf '%s\\n' \"$#\"; printf '%s\\0' \"$@\" | /usr/bin/xxd -p | /usr/bin/tr -d '\\n'; echo; } >> out\n";

/// An interactive shell of an approval tab, with no start file and no history.
fn quoting_tab(tag: &str, shell: &str, id: &str) -> Real {
    use std::os::unix::fs::PermissionsExt;
    let flags = if id == "zsh" {
        "-f -i"
    } else {
        "--noprofile --norc -i"
    };
    let extra: Vec<String> = approval_args(id)
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let script = format!(
        "unset INPUTRC; export HISTFILE=/dev/null LC_ALL=en_US.UTF-8; exec {shell} {flags} {}",
        extra.join(" ")
    );
    let mut cmd = CommandBuilder::new("/bin/sh");
    cmd.args(["-c", &script]);
    unix_environment(&mut cmd);
    let home = tempfile_dir(tag);
    let dump = home.join("dump");
    fs::write(&dump, DUMPER).unwrap();
    fs::set_permissions(&dump, fs::Permissions::from_mode(0o755)).unwrap();
    let real = Real::new(tag, cmd, home);
    real.prompt();
    real
}

/// The arguments that the next run of the dumper got.
fn dumped(real: &Real, line: &str) -> Vec<Vec<u8>> {
    let out = real.home.join("out");
    let deadline = Instant::now() + Duration::from_secs(20);
    let text = loop {
        let text = fs::read_to_string(&out).unwrap_or_default();
        if text.matches('\n').count() == 2 {
            break text;
        }
        assert!(Instant::now() < deadline, "nothing ran for {line:?}");
        let _ = real.output.recv_timeout(Duration::from_millis(5));
    };
    fs::remove_file(&out).unwrap();
    let (count, hex) = text.split_once('\n').unwrap();
    let bytes: Vec<u8> = (0..hex.trim_end().len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut args: Vec<Vec<u8>> = bytes.split(|b| *b == 0).map(<[u8]>::to_vec).collect();
    args.pop();
    assert_eq!(args.len(), count.parse::<usize>().unwrap(), "{line:?}");
    args
}

fn every_case_arrives_unchanged(real: &Real, what: &str) {
    let table: Vec<QuotedCase> =
        serde_json::from_str(include_str!("../../../agent/tests/unix-quoting-cases.json")).unwrap();
    assert!(table.len() > 50);
    for case in table {
        send_line(&real.sessions, TAB, &case.line).unwrap();
        let got = dumped(real, &case.line);
        assert_eq!(
            got,
            [case.a.into_bytes(), case.b.into_bytes()],
            "{what}: {:?}",
            case.line
        );
        assert!(
            !real.home.join("CANARY").exists(),
            "{what}: {:?}",
            case.line
        );
    }
}

#[test]
fn a_quoted_value_typed_into_an_approval_tab_arrives_unchanged() {
    for (tag, shell, id) in [
        ("quote-zsh", "/bin/zsh", "zsh"),
        ("quote-bash", "/bin/bash", "bash"),
    ] {
        every_case_arrives_unchanged(&quoting_tab(tag, shell, id), shell);
    }
}

/// What a person's start files may set: options that change how words are
/// read, global aliases, and widgets that act on typed keys.
#[test]
fn a_quoted_value_arrives_unchanged_under_a_person_s_shell_settings() {
    for (tag, shell, id, setup) in [
        (
            "set-zsh",
            "/bin/zsh",
            "zsh",
            &[
                "setopt rcquotes globsubst shwordsplit ignorebraces extendedglob magicequalsubst",
                "alias -g G='; touch CANARY' Q=changed",
                "autoload -Uz url-quote-magic bracketed-paste-magic",
                "zle -N self-insert url-quote-magic",
                "zle -N bracketed-paste bracketed-paste-magic",
                "bindkey ' ' magic-space",
            ][..],
        ),
        (
            "set-bash",
            "/bin/bash",
            "bash",
            &[
                "shopt -s expand_aliases extglob nullglob dotglob nocaseglob",
                "set -H -o braceexpand",
                "alias G='touch CANARY' Q=changed",
                "bind 'set show-all-if-ambiguous on'",
                "bind 'Space: magic-space'",
            ][..],
        ),
    ] {
        let real = quoting_tab(tag, shell, id);
        for line in setup {
            send_line(&real.sessions, TAB, line).unwrap();
        }
        every_case_arrives_unchanged(&real, shell);
    }
}

/// What the rules do not cover: a global alias of the person changes a word
/// that stands with no quotes, in a command the sender proposed or in the
/// words of a recipe. The bar shows the word, not what it stands for. A
/// quoted value is never such a word.
#[test]
fn a_global_alias_changes_an_unquoted_word_and_not_a_quoted_one() {
    let real = quoting_tab("alias-zsh", "/bin/zsh", "zsh");
    send_line(&real.sessions, TAB, "alias -g Q=changed").unwrap();
    let line = "./dump Q 'Q'";
    send_line(&real.sessions, TAB, line).unwrap();
    assert_eq!(dumped(&real, line), [&b"changed"[..], b"Q"]);
}

/// The value that moves the cursor where a byte above 127 is a key: U+00A0 is
/// the bytes C2 A0, and C2 is then Meta-B.
const META_PAYLOAD: &str = "./dump 'x\u{a0}\u{a0}\u{a0}touch CANARY #'";

#[test]
fn a_line_that_a_meta_key_binding_would_change_is_refused_before_a_shell() {
    assert_eq!(check_command(META_PAYLOAD), Err(Reason::BadCommand));
}

/// Why only ASCII is typed. This writes past the gate on purpose: with
/// `bindkey -m` in zsh, or `convert-meta` in bash, the payload moves the
/// cursor, the rest of the value lands before the opening quote, and it runs.
/// The canary is a file in the test's own temp home.
#[test]
fn why_only_ascii_is_typed_a_meta_key_runs_part_of_a_quoted_value() {
    for (tag, shell, id, setup) in [
        ("meta-zsh", "/bin/zsh", "zsh", "bindkey -m 2> /dev/null"),
        (
            "meta-bash",
            "/bin/bash",
            "bash",
            "bind 'set convert-meta on'",
        ),
    ] {
        let real = quoting_tab(tag, shell, id);
        send_line(&real.sessions, TAB, setup).unwrap();
        send_line(&real.sessions, TAB, META_PAYLOAD).unwrap();
        let canary = real.home.join("CANARY");
        let deadline = Instant::now() + Duration::from_secs(20);
        while !canary.exists() {
            assert!(Instant::now() < deadline, "{shell}: the value did not run");
            let _ = real.output.recv_timeout(Duration::from_millis(5));
        }
    }
}

fn single_quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// Lines that type every printable ASCII character, and every pair of them,
/// inside a quoted value and outside quotes, each with the arguments that
/// the program must get.
fn every_printable_line() -> Vec<(String, Vec<String>)> {
    let printable: Vec<char> = (' '..='~').collect();
    assert_eq!(printable.len(), 95);
    let mut lines = Vec::new();
    for &c in &printable {
        let (twice, once) = (format!("a{c}{c}b"), c.to_string());
        let line = format!("./dump {} {}", single_quoted(&twice), single_quoted(&once));
        lines.push((line, vec![twice, once]));
        // Outside quotes a character that the shell reads as syntax has a
        // backslash before it.
        let typed = if c.is_ascii_alphanumeric() || "%+,-./:@_]".contains(c) {
            c.to_string()
        } else {
            format!("\\{c}")
        };
        let line = format!("./dump x{typed}{typed}y {typed}");
        lines.push((line, vec![format!("x{c}{c}y"), c.to_string()]));
    }
    // What the gate allows of `!`, and the characters that need no backslash
    // inside a word.
    for (line, args) in [
        ("./dump ! x!", ["!", "x!"]),
        ("./dump 'a! b' '!='", ["a! b", "!="]),
        ("./dump x^~#={}y a=~b", ["x^~#={}y", "a=~b"]),
    ] {
        lines.push((line.to_owned(), args.map(str::to_owned).to_vec()));
    }
    // Every pair, so that no sequence of two keys is left out. A `!` stands
    // only before what the gate allows after it.
    let mut pairs = String::new();
    for &a in &printable {
        for &b in &printable {
            if a == '!' && !" =(".contains(b) {
                continue;
            }
            pairs.extend([a, b, ' ']);
            if pairs.len() >= 600 {
                let value = std::mem::take(&mut pairs);
                let line = format!("./dump {} z", single_quoted(&value));
                lines.push((line, vec![value, "z".to_owned()]));
            }
        }
    }
    let line = format!("./dump {} z", single_quoted(&pairs));
    lines.push((line, vec![pairs, "z".to_owned()]));
    lines
}

#[test]
fn every_printable_ascii_character_arrives_unchanged_under_each_key_map() {
    // The gate takes every line but those that pair a `!` with a character
    // that history reads.
    let (lines, refused): (Vec<_>, Vec<_>) = every_printable_line()
        .into_iter()
        .partition(|(line, _)| check_command(line).is_ok());
    let refused: Vec<&str> = refused.iter().map(|(line, _)| line.as_str()).collect();
    assert_eq!(refused, [r"./dump 'a!!b' '!'", r"./dump x\!\!y \!"]);
    assert!(lines.len() > 200, "{}", lines.len());
    std::thread::scope(|scope| {
        for (tag, shell, id, setup) in [
            ("ascii-zsh", "/bin/zsh", "zsh", "bindkey -e"),
            ("ascii-zsh-vi", "/bin/zsh", "zsh", "bindkey -v"),
            (
                "ascii-zsh-meta",
                "/bin/zsh",
                "zsh",
                "bindkey -m 2> /dev/null",
            ),
            (
                "ascii-zsh-magic",
                "/bin/zsh",
                "zsh",
                "bindkey ' ' magic-space",
            ),
            ("ascii-bash", "/bin/bash", "bash", "set -o emacs"),
            ("ascii-bash-vi", "/bin/bash", "bash", "set -o vi"),
            (
                "ascii-bash-meta",
                "/bin/bash",
                "bash",
                "bind 'set convert-meta on'",
            ),
            (
                "ascii-bash-magic",
                "/bin/bash",
                "bash",
                "bind 'Space: magic-space'",
            ),
        ] {
            let lines = &lines;
            scope.spawn(move || {
                let real = quoting_tab(tag, shell, id);
                send_line(&real.sessions, TAB, setup).unwrap();
                for (line, args) in lines {
                    send_line(&real.sessions, TAB, line).unwrap();
                    let wanted: Vec<Vec<u8>> =
                        args.iter().map(|a| a.clone().into_bytes()).collect();
                    assert_eq!(dumped(&real, line), wanted, "{tag}: {line:?}");
                }
            });
        }
    });
}

// ---- The result marks of a zsh or bash tab (shell_report/unix.rs), on the
// real shells of the Mac. HOME is a temp folder with start files that the
// test makes, HISTFILE is /dev/null and nothing else of the person's
// environment reaches the shell.

use crate::shell_report::{self, unix::Init};

const MARK: &str = "\x1b]6262;";

/// One real shell on a real pty, in `Sessions` as a tab of the program is.
struct ResultShell {
    sessions: Sessions,
    rx: Receiver<Vec<u8>>,
    raw: String,
    pending: Vec<u8>,
    home: PathBuf,
    nonce: String,
    /// The folder of the start files; none for a plain tab.
    start_files: Option<PathBuf>,
}

impl ResultShell {
    /// `reporting` starts the shell as a result tab does, else as a plain
    /// approval tab. `theirs` is the Terminal's own `ZDOTDIR`.
    fn start(shell: &str, home: &Path, reporting: bool, theirs: Option<PathBuf>) -> ResultShell {
        let nonce = shell_report::new_nonce().unwrap();
        let init: Option<Init> = reporting.then(|| {
            let theirs = theirs.map(PathBuf::into_os_string);
            shell_report::unix::start(shell, &nonce, &std::env::temp_dir(), theirs).unwrap()
        });
        let args = init
            .as_ref()
            .map(|i| i.args.clone())
            .unwrap_or_else(|| approval_args(shell));
        let mut env: Vec<(OsString, OsString)> = vec![
            ("HOME".into(), home.into()),
            ("HISTFILE".into(), "/dev/null".into()),
            ("PATH".into(), "/usr/bin:/bin".into()),
        ];
        env.extend(init.iter().flat_map(|i| i.env.clone()));
        let path = PathBuf::from("/bin").join(shell);
        let mut cmd = shell_command(&path, home, &args, &env);
        let keep: Vec<&str> = TERMINAL_NAMES
            .iter()
            .map(|(name, _)| *name)
            .chain(["TERM", "LANG"])
            .collect();
        let drop: Vec<OsString> = cmd
            .iter_full_env_as_str()
            .map(|(name, _)| OsString::from(name))
            .filter(|name| !keep.iter().any(|k| name == k))
            .filter(|name| !env.iter().any(|(k, _)| name == k))
            .collect();
        for name in drop {
            cmd.env_remove(name);
        }
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("a pty opens");
        let child = pair.slave.spawn_command(cmd).expect("the shell starts");
        std::mem::drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let writer = pair.master.take_writer().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let sessions = Sessions::default();
        sessions.tabs.lock().unwrap().insert(
            TAB,
            Tab {
                master: pair.master,
                writer,
                child,
            },
        );
        let start_files = init.map(|i| {
            let path = i.dir.path().to_owned();
            sessions.inits.lock().unwrap().insert(TAB, i.dir);
            path
        });
        ResultShell {
            sessions,
            rx,
            raw: String::new(),
            pending: Vec::new(),
            home: home.to_owned(),
            nonce,
            start_files,
        }
    }

    fn until(&mut self, what: &str, done: &dyn Fn(&str) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done(&self.raw) {
            assert!(Instant::now() < deadline, "no {what} in {:?}", self.raw);
            if let Ok(chunk) = self.rx.recv_timeout(Duration::from_millis(50)) {
                self.pending.extend_from_slice(&chunk);
                let text = decode_chunk(&mut self.pending);
                self.raw.push_str(&text);
            }
        }
    }

    fn prompt(&mut self) {
        self.until("prompt", &|raw| {
            raw.rsplit(MARK).next().unwrap().contains("ready> ")
        });
    }

    fn type_line(&self, line: &str) {
        send_line(&self.sessions, TAB, line).unwrap();
    }

    /// The marks that the page takes: those with the tab's nonce, without it,
    /// and what came after each one up to the next.
    fn marks(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for (i, part) in self.raw.split(MARK).enumerate().skip(1) {
            let (body, after) = part
                .split_once('\x07')
                .unwrap_or_else(|| panic!("mark {i} has no end"));
            let ours = body.split(';').nth(1) == Some(self.nonce.as_str());
            if ours {
                out.push((
                    body.replace(&format!(";{}", self.nonce), ""),
                    after.to_owned(),
                ));
            } else if let Some(last) = out.last_mut() {
                last.1.push_str(after);
            }
        }
        out
    }

    /// Types one line and waits for its end mark and the next prompt. Answers
    /// the exit code and the text between the two marks.
    fn run(&mut self, line: &str, interrupt: bool) -> (i64, String) {
        let before = self.marks().len();
        self.type_line(line);
        if interrupt {
            let start = format!("{MARK}C;{}", self.nonce);
            let want = self.raw.matches(&start).count() + 1;
            self.until("start mark", &|raw| raw.matches(&start).count() >= want);
            std::thread::sleep(Duration::from_millis(300));
            self.sessions.write(TAB, b"\x03").unwrap();
        }
        let end = format!("{MARK}D;{};", self.nonce);
        let want = self.raw.matches(&end).count() + 1;
        self.until("end mark", &|raw| raw.matches(&end).count() >= want);
        self.prompt();
        let marks = self.marks();
        let new = &marks[before..];
        assert_eq!(new.len(), 2, "{line}: {:?}", self.raw);
        assert_eq!(new[0].0, "C", "{line}");
        let code = new[1].0.strip_prefix("D;").expect("an end mark");
        (code.parse().unwrap(), new[0].1.clone())
    }

    fn log(&self) -> String {
        fs::read_to_string(self.home.join("log")).unwrap_or_default()
    }

    /// Ends the tab; its start files go with it.
    fn end(self) {
        self.sessions.kill(TAB);
        if let Some(dir) = self.start_files {
            assert!(!dir.exists(), "the start files are still there");
        }
    }
}

/// Start files of a zsh user in `dot`: each says that it ran and what
/// `ZDOTDIR` it saw, and `.zshrc` adds hooks of its own and strict options.
fn zsh_files(dot: &Path) {
    fs::create_dir_all(dot).unwrap();
    for name in ["zshenv", "zprofile", "zshrc", "zlogin"] {
        let mut text = format!("print -r -- \"{name} zdotdir=${{ZDOTDIR-unset}}\" >> $HOME/log\n");
        if name == "zshrc" {
            text.push_str(
                "print -r -- \"history=$HISTFILE\" >> $HOME/log\n\
                 HISTFILE=/dev/null\n\
                 PS1='ready> '\n\
                 export MARKER_626=theirs\n\
                 precmd() { print -r -- \"their precmd $?\" >> $HOME/log; false }\n\
                 their_preexec() { print -r -- \"their preexec\" >> $HOME/log }\n\
                 their_hook() { false }\n\
                 precmd_functions+=(their_hook)\n\
                 preexec_functions+=(their_preexec)\n\
                 setopt nounset allexport\n",
            );
        }
        fs::write(dot.join(format!(".{name}")), text).unwrap();
    }
}

fn bash_files(home: &Path) {
    fs::write(
        home.join(".bash_profile"),
        "echo bash_profile >> $HOME/log\n\
         HISTFILE=/dev/null\n\
         PS1='ready> '\n\
         export MARKER_626=theirs\n\
         PROMPT_COMMAND='echo \"their prompt command $?\" >> $HOME/log;'\n\
         trap 'echo \"their debug\" >> $HOME/log' DEBUG\n\
         set -u -a\n",
    )
    .unwrap();
}

/// What no result tab may miss: the person's files and hooks ran, a forged
/// mark is nothing, and no program gets the nonce.
fn check_a_result_tab(tab: &mut ResultShell) {
    let (code, output) = tab.run("printf 'fine-%s\\n' $MARKER_626", false);
    assert_eq!(code, 0);
    assert!(output.contains("fine-theirs\r\n"), "{output:?}");
    assert!(!output.contains("ready>"), "{output:?}");
    assert_eq!(tab.run("false", false).0, 1);

    // A mark with no nonce and one with another nonce do not end the result.
    let (code, output) = tab.run(
        "printf '\\033]6262;D;;9\\007\\033]6262;D;%032d;9\\007' 0; printf 'forged-%s\\n' 626",
        false,
    );
    assert_eq!(code, 0);
    assert!(output.contains("forged-626"), "{output:?}");

    let (code, output) = tab.run(
        "/usr/bin/env; sh -c 'echo \"[${__lab626_nonce-unset}]\"'; ps -o command= -p $$",
        false,
    );
    assert_eq!(code, 0);
    assert!(output.contains("[unset]"), "{output:?}");
    assert!(output.contains("MARKER_626=theirs"), "{output:?}");
    assert!(!output.contains(&tab.nonce), "a program saw the nonce");
    assert!(!output.contains("__LAB626"), "{output:?}");
}

fn check_the_exit_codes(tab: &mut ResultShell) {
    for (line, code) in [
        ("no-such-command-626", 127),
        ("sh -c 'kill -TERM $$'", 143),
        // The shell's own `$?`: the last command of a pipeline.
        ("printf 'x\\n' | false", 1),
        ("false | printf 'x\\n'", 0),
        ("sh -c 'exit 3'", 3),
    ] {
        assert_eq!(tab.run(line, false).0, code, "{line}");
    }
    assert_eq!(tab.run("sleep 30", true).0, 130);
    let (code, output) = tab.run("printf 'no line end'", false);
    assert_eq!(code, 0);
    assert!(output.contains("no line end"), "{output:?}");
    // A blank line leaves no mark.
    let marks = tab.marks().len();
    tab.type_line("");
    assert_eq!(tab.run("true", false).0, 0);
    assert_eq!(tab.marks().len(), marks + 2);
}

/// The start files are read once, the first one is gone, and the person's
/// hooks ran and saw the command's `$?`.
fn check_zsh(tab: &mut ResultShell, seen: &str, history: &Path) {
    let start_files = tab.start_files.clone().unwrap();
    assert!(!start_files.join(".zshenv").exists(), "the nonce's file");
    let log = tab.log();
    for name in ["zshenv", "zprofile", "zshrc", "zlogin"] {
        let line = format!("{name} zdotdir={seen}\n");
        assert_eq!(log.matches(&line).count(), 1, "{line} in {log}");
    }
    let history = format!("history={}\n", history.display());
    assert!(log.contains(&history), "{history} in {log}");
    assert!(log.contains("their preexec\n"), "{log}");
    assert!(log.contains("their precmd 1\n"), "{log}");
}

fn check_bash(tab: &ResultShell) {
    let log = tab.log();
    assert_eq!(log.matches("bash_profile\n").count(), 1, "{log}");
    assert!(log.contains("their debug\n"), "{log}");
    assert!(log.contains("their prompt command 1\n"), "{log}");
}

#[test]
fn real_shells_zsh_reports_a_result() {
    let home = tempfile_dir("report-zsh");
    zsh_files(&home);
    let mut tab = ResultShell::start("zsh", &home, true, None);
    // Typed before the first prompt, as an approved line is.
    assert_eq!(tab.run("false", false).0, 1);
    check_a_result_tab(&mut tab);
    check_zsh(&mut tab, "unset", &home.join(".zsh_history"));
    tab.end();
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn real_shells_bash_reports_a_result() {
    let home = tempfile_dir("report-bash");
    bash_files(&home);
    let mut tab = ResultShell::start("bash", &home, true, None);
    assert_eq!(tab.run("false", false).0, 1);
    check_a_result_tab(&mut tab);
    check_bash(&tab);
    tab.end();
    fs::remove_dir_all(&home).unwrap();
}

/// The whole matrix. Run it with
/// `cargo test -p terminal real_shells -- --ignored --nocapture`.
#[test]
#[ignore = "starts many real shells"]
fn real_shells_report_the_start_and_the_exit_code() {
    for shell in ["zsh", "bash"] {
        let home = tempfile_dir(&format!("report-all-{shell}"));
        match shell {
            "zsh" => zsh_files(&home),
            _ => bash_files(&home),
        }
        let mut tab = ResultShell::start(shell, &home, true, None);
        tab.prompt();
        assert!(tab.marks().is_empty(), "a mark from a start file");
        check_a_result_tab(&mut tab);
        check_the_exit_codes(&mut tab);
        match shell {
            "zsh" => check_zsh(&mut tab, "unset", &home.join(".zsh_history")),
            _ => check_bash(&tab),
        }
        println!("== {shell}: files, hooks, forged marks, nonce, exit codes ok");
        for (mark, _) in tab.marks() {
            print!(" {mark}");
        }
        println!();
        tab.end();

        // The same files, no init: no hook and no mark.
        let mut plain = ResultShell::start(shell, &home, false, None);
        plain.prompt();
        plain.type_line("type __lab626_hooks __lab626_debug; printf 'plain-%s\\n' $MARKER_626");
        plain.until("output", &|raw| raw.contains("plain-theirs\r\n"));
        assert!(plain.raw.contains("not found"), "{:?}", plain.raw);
        assert!(!plain.raw.contains(MARK), "{:?}", plain.raw);
        println!("== {shell}: a plain tab has no hooks and no marks");
        plain.end();
        fs::remove_dir_all(&home).unwrap();
    }

    // A .zshenv that moves ZDOTDIR: the later files come from there.
    let home = tempfile_dir("report-moved");
    let dot = home.join("dot");
    zsh_files(&dot);
    fs::write(
        home.join(".zshenv"),
        "print -r -- moved >> $HOME/log\nZDOTDIR=$HOME/dot\n",
    )
    .unwrap();
    let mut tab = ResultShell::start("zsh", &home, true, None);
    tab.prompt();
    let (code, output) = tab.run(
        "echo \"[$ZDOTDIR]\"; sh -c 'echo \"<${ZDOTDIR-unset}>\"'",
        false,
    );
    assert_eq!(code, 0);
    assert!(
        output.contains(&format!("[{}]", dot.display())),
        "{output:?}"
    );
    assert!(output.contains("<unset>"), "{output:?}");
    let log = tab.log();
    for name in ["moved\n", "zprofile ", "zshrc ", "zlogin "] {
        assert_eq!(log.matches(name).count(), 1, "{name} in {log}");
    }
    assert!(!log.contains("zshenv "), "{log}");
    assert!(log.contains(&format!("history={}", dot.join(".zsh_history").display())));
    println!("== zsh: ZDOTDIR moved by .zshenv is honoured");
    tab.end();
    fs::remove_dir_all(&home).unwrap();

    // The Terminal's own ZDOTDIR reaches the person's files and stays.
    let home = tempfile_dir("report-outer");
    let outer = home.join("outer");
    zsh_files(&outer);
    let mut tab = ResultShell::start("zsh", &home, true, Some(outer.clone()));
    tab.prompt();
    let (_, output) = tab.run("sh -c 'echo \"<$ZDOTDIR>\"'", false);
    assert!(
        output.contains(&format!("<{}>", outer.display())),
        "{output:?}"
    );
    check_zsh_files_saw(&tab, &outer);
    println!("== zsh: the Terminal's ZDOTDIR is honoured");
    tab.end();
    fs::remove_dir_all(&home).unwrap();
}

fn check_zsh_files_saw(tab: &ResultShell, dot: &Path) {
    let log = tab.log();
    for name in ["zshenv", "zprofile", "zshrc", "zlogin"] {
        let line = format!("{name} zdotdir={}\n", dot.display());
        assert_eq!(log.matches(&line).count(), 1, "{line} in {log}");
    }
}

// ---- The line that Resume writes (resume.rs, `tab_resume` in main.rs).

/// The shell of a resume tab, with no start file, and a `claude` of the
/// test's own as the only one on PATH. No real `claude` can start.
fn resume_tab(tag: &str, shell: &str, id: &str) -> Real {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile_dir(tag);
    let bin = home.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let fake = bin.join("claude");
    fs::write(&fake, DUMPER.replace("out\n", "\"$HOME/out\"\n")).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let flags = if id == "zsh" {
        "-f -i"
    } else {
        "--noprofile --norc -i"
    };
    let extra: Vec<String> = approval_args(id)
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let script = format!(
        "unset INPUTRC; export HISTFILE=/dev/null PATH='{}:/usr/bin:/bin'; exec {shell} {flags} {}",
        bin.display(),
        extra.join(" ")
    );
    let mut cmd = CommandBuilder::new("/bin/sh");
    cmd.args(["-c", &script]);
    unix_environment(&mut cmd);
    Real::new(tag, cmd, home)
}

#[test]
fn the_resume_line_reaches_claude_as_its_own_arguments_in_one_write() {
    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
    for (tag, shell, id) in [
        ("resume-zsh", "/bin/zsh", "zsh"),
        ("resume-bash", "/bin/bash", "bash"),
    ] {
        let real = resume_tab(tag, shell, id);
        // Before the line is sent: the `claude` this shell finds is the fake.
        real.write("command -v claude > which");
        let fake = real.home.join("bin").join("claude");
        assert_eq!(real.file("which"), format!("{}\n", fake.display()));

        let writes = Arc::new(Mutex::new(Vec::new()));
        {
            let mut tabs = real.sessions.tabs.lock().unwrap();
            let tab = tabs.get_mut(&TAB).unwrap();
            let inner = std::mem::replace(&mut tab.writer, Box::new(std::io::sink()));
            tab.writer = Box::new(Counted {
                writes: Arc::clone(&writes),
                inner,
            });
        }
        let line = crate::resume::resume_command(ID, Some("plan")).unwrap();
        send_line(&real.sessions, TAB, &line).unwrap();
        let want: Vec<Vec<u8>> = ["--resume", ID, "--permission-mode", "plan"]
            .iter()
            .map(|a| a.as_bytes().to_vec())
            .collect();
        assert_eq!(dumped(&real, &line), want, "{shell}");
        assert_eq!(
            *writes.lock().unwrap(),
            [format!("{line}\r").into_bytes()],
            "{shell}"
        );
    }
}
