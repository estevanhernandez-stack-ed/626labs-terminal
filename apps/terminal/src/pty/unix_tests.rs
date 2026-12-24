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
