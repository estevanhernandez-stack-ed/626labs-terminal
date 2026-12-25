//! The Unix launcher for `sessions.rs`, and what else a session needs here:
//! finding `claude` and keeping its replies.
//!
//! Each session has a watcher between the Agent and `claude`. The watcher is
//! the Agent's own program in [`SUPERVISE_FLAG`] mode: it starts `claude` in
//! a session and process group of its own, with no terminal and `/dev/null`
//! for its three standard descriptors, and holds the read end of a pipe from
//! the Agent. That pipe closes when the Agent stops the session, quits or
//! dies, even by `SIGKILL`: the system closes it. The watcher then sends the
//! group `SIGTERM`, sends it `SIGKILL` [`GRACE`] later, and reaps `claude`.
//! Windows has one Job Object for this and ends a session at once.
//!
//! Two limits. A process that leaves the group with a `setsid` of its own is
//! not ended: macOS has no job object. And a watcher that is itself killed
//! with `SIGKILL` cleans up nothing: the Agent ends the group when it notices,
//! which it cannot do when both are killed.
//!
//! [`spawn`] is the one place that starts a process and [`signal`] is the one
//! place that signals one. Nothing here reads the lane, a key or the Lab.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::mem::MaybeUninit;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use libc::{c_int, pid_t};

use crate::activity_log::{ActivityLog, Event};
use crate::report;
use crate::session_inbox::{self, Refusal};
use crate::sessions::{Launch, Running, Sessions};

/// The argument that starts the watcher mode.
pub const SUPERVISE_FLAG: &str = "--session-supervisor";
/// From `SIGTERM` to `SIGKILL`.
pub const GRACE: Duration = Duration::from_secs(5);
/// How long a group gets to be gone after `SIGKILL`.
const SETTLE: Duration = Duration::from_secs(1);
/// How long past the above the Agent waits for a watcher.
const WATCHER_SPARE: Duration = Duration::from_secs(2);
/// How long a watcher has to say that `claude` started.
const ANSWER_WAIT: Duration = Duration::from_secs(20);
const STEP: Duration = Duration::from_millis(20);
/// The most descriptors a child is swept for.
const MAX_DESCRIPTORS: u64 = 65_536;

// ---- The one signal. Every signal of this file goes through `signal`.

/// What a signal may go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Process(pid_t),
    Group(pid_t),
}

/// The ids of the calling process that no signal may reach.
#[derive(Debug, Clone, Copy)]
struct Own {
    pid: pid_t,
    group: pid_t,
    session: pid_t,
}

impl Own {
    fn now() -> Self {
        // SAFETY: the three calls only read ids of this process.
        unsafe {
            Self {
                pid: libc::getpid(),
                group: libc::getpgrp(),
                session: libc::getsid(0),
            }
        }
    }
}

/// What `kill` may be given for `target`: nothing for 0, 1 or a negative id,
/// and nothing for this process, its group or the leader of its session.
/// `kill` reads 0 as the caller's group and -1 as every process there is.
fn kill_argument(target: Target, own: Own) -> Option<pid_t> {
    let (id, group) = match target {
        Target::Process(id) => (id, false),
        Target::Group(id) => (id, true),
    };
    if id <= 1 || id == own.pid || id == own.group || id == own.session {
        return None;
    }
    Some(if group { -id } else { id })
}

/// Sends `sig` to `target`, or refuses. 0 as `sig` sends nothing and asks
/// whether the target is there.
pub fn signal(target: Target, sig: c_int) -> io::Result<()> {
    let id = kill_argument(target, Own::now())
        .ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "refused signal target"))?;
    // SAFETY: two plain numbers, and `id` passed the rule above.
    if unsafe { libc::kill(id, sig) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

// ---- The one start.

/// Starts `program`, a full path, with its arguments as a list and no shell.
/// The child gets the caller's environment plus `env`, `/dev/null` for
/// standard error, and no other descriptor than the three.
fn spawn(
    program: &Path,
    args: &[OsString],
    env: &[(OsString, OsString)],
    dir: Option<&Path>,
    stdin: Stdio,
    stdout: Stdio,
) -> io::Result<Child> {
    // Read before the fork: the child may not ask.
    let limit = descriptor_limit();
    let mut command = Command::new(program);
    command
        .args(args)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(stdin)
        .stdout(stdout)
        .stderr(Stdio::null());
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    // SAFETY: `before_exec` makes only calls that are safe between fork and
    // exec, and allocates nothing.
    unsafe { command.pre_exec(move || before_exec(limit)) };
    command.spawn()
}

fn descriptor_limit() -> c_int {
    let mut limit = MaybeUninit::<libc::rlimit>::zeroed();
    // SAFETY: `getrlimit` fills the struct, and a zeroed one is also valid.
    let now = unsafe {
        libc::getrlimit(libc::RLIMIT_NOFILE, limit.as_mut_ptr());
        limit.assume_init().rlim_cur
    };
    now.clamp(256, MAX_DESCRIPTORS) as c_int
}

/// Runs in the child: a session and group of its own (so no controlling
/// terminal), default signals, nothing blocked, and every descriptor past the
/// three marked to close at exec, whoever opened it and however.
fn before_exec(limit: c_int) -> io::Result<()> {
    // SAFETY: plain system calls on values that live through them.
    unsafe {
        if libc::setsid() == -1 {
            return Err(io::Error::last_os_error());
        }
        for sig in 1..32 {
            if sig != libc::SIGKILL && sig != libc::SIGSTOP {
                libc::signal(sig, libc::SIG_DFL);
            }
        }
        let mut none = MaybeUninit::<libc::sigset_t>::zeroed();
        libc::sigemptyset(none.as_mut_ptr());
        libc::sigprocmask(libc::SIG_SETMASK, none.as_ptr(), std::ptr::null_mut());
        for fd in 3..limit {
            // A number with no descriptor answers an error. That is fine.
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
    }
    Ok(())
}

/// Polls `done` until it says yes or `wait` is over.
fn wait_until(wait: Duration, mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + wait;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(STEP);
    }
}

/// The exit code, or 128 plus the signal that ended it, as a shell counts.
fn exit_number(status: ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

// ---- The watcher.

/// Returns `Some(exit code)` when the process was started as a session's
/// watcher. Then the caller exits at once and the app never starts. The
/// arguments after the flag are the program and its arguments.
pub fn supervisor_main(args: impl IntoIterator<Item = OsString>) -> Option<i32> {
    let mut args = args.into_iter().skip(1);
    if args.next()?.as_os_str() != OsStr::new(SUPERVISE_FLAG) {
        return None;
    }
    let program = args.next().map(PathBuf::from).filter(|p| p.is_absolute());
    let args: Vec<OsString> = args.collect();
    Some(match program {
        Some(program) => supervise(&program, &args),
        None => {
            answer(&format!("err {}", libc::EINVAL));
            2
        }
    })
}

/// The watcher's one line to the Agent.
fn answer(line: &str) {
    let mut out = io::stdout().lock();
    // A closed pipe means the Agent is gone, which the watcher sees anyway.
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// Runs `program` until it ends by itself, the Agent's pipe closes or this
/// process is asked to end. Then nothing of its group stays.
fn supervise(program: &Path, args: &[OsString]) -> i32 {
    let (over, wait) = channel::<()>();
    // Before any other thread exists, so that they all inherit the block.
    end_on_signals(over.clone());
    let started = spawn(program, args, &[], None, Stdio::null(), Stdio::null());
    let mut child = match started {
        Ok(child) => child,
        Err(e) => {
            answer(&format!("err {}", e.raw_os_error().unwrap_or(0)));
            return 127;
        }
    };
    let pid = child.id();
    answer(&format!("ok {pid}"));
    let closed = over.clone();
    std::thread::spawn(move || {
        // The Agent writes nothing: the read ends when its end is closed.
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        let _ = closed.send(());
    });
    std::thread::spawn(move || {
        wait_for_exit(pid);
        let _ = over.send(());
    });
    let _ = wait.recv();
    end_group(&mut child)
}

/// Takes `SIGTERM`, `SIGINT` and `SIGHUP` as a request to end the session, so
/// that a person who ends a watcher does not leave `claude` behind.
fn end_on_signals(over: Sender<()>) {
    // SAFETY: the set is filled before it is read.
    let set = unsafe {
        let mut set = MaybeUninit::<libc::sigset_t>::zeroed();
        libc::sigemptyset(set.as_mut_ptr());
        for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(set.as_mut_ptr(), sig);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, set.as_ptr(), std::ptr::null_mut());
        set.assume_init()
    };
    std::thread::spawn(move || {
        let mut got = 0;
        // SAFETY: the set and the number live through the call.
        if unsafe { libc::sigwait(&set, &mut got) } == 0 {
            let _ = over.send(());
        }
    });
}

/// Waits until the child ends, and leaves it to be reaped by [`end_group`].
fn wait_for_exit(pid: u32) {
    let mut info = MaybeUninit::<libc::siginfo_t>::zeroed();
    loop {
        // SAFETY: `waitid` fills `info`, which is not read.
        let ended = unsafe {
            libc::waitid(
                libc::P_PID,
                pid as libc::id_t,
                info.as_mut_ptr(),
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        if ended == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return;
        }
    }
}

/// Ends the leader's whole group and reaps the leader. The leader is reaped as
/// soon as it ends, so that a group that still answers holds someone who runs:
/// macOS says `EPERM` for a group of only unreaped processes and `ESRCH` for
/// an empty one. While it has a member, its number cannot be given to another.
fn end_group(leader: &mut Child) -> i32 {
    let group = Target::Group(leader.id() as pid_t);
    let _ = signal(group, libc::SIGTERM);
    let mut status = None;
    let gone = wait_until(GRACE, || {
        if status.is_none() {
            status = leader.try_wait().ok().flatten();
        }
        status.is_some() && signal(group, 0).is_err()
    });
    if !gone {
        let _ = signal(group, libc::SIGKILL);
        if status.is_none() {
            status = leader.wait().ok();
        }
        wait_until(SETTLE, || signal(group, 0).is_err());
    }
    status.map_or(1, exit_number)
}

// ---- The Agent's side.

/// The Agent's end of one watcher's pipe.
type Line = Mutex<Option<ChildStdin>>;

/// The real launcher. Dropping it ends every session, as closing the job does
/// on Windows.
pub struct UnixLauncher {
    /// This Agent's own program.
    watcher: PathBuf,
    lines: Mutex<Vec<Weak<Line>>>,
}

impl UnixLauncher {
    /// `watcher` is a program whose `main` calls [`supervisor_main`] first.
    pub fn new(watcher: PathBuf) -> Self {
        Self {
            watcher,
            lines: Mutex::new(Vec::new()),
        }
    }
}

impl Drop for UnixLauncher {
    fn drop(&mut self) {
        let lines = self.lines.lock().unwrap_or_else(|e| e.into_inner());
        for line in lines.iter().filter_map(Weak::upgrade) {
            line.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
    }
}

struct Process {
    watcher: Child,
    /// `claude`, which leads its group. 0 until the watcher named it, and
    /// `signal` refuses 0.
    child: pid_t,
    line: Arc<Line>,
    code: Option<i64>,
}

impl Process {
    fn close_line(&self) {
        self.line.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    /// Reaps a watcher that has ended.
    fn look(&mut self) {
        if self.code.is_some() {
            return;
        }
        if let Ok(Some(status)) = self.watcher.try_wait() {
            // A watcher that a signal ended has cleaned up nothing.
            if status.signal().is_some() {
                let _ = signal(Target::Group(self.child), libc::SIGKILL);
            }
            self.code = Some(i64::from(exit_number(status)));
        }
    }

    /// Ends the session and waits until it is over.
    fn finish(&mut self) {
        self.close_line();
        let done = wait_until(GRACE + SETTLE + WATCHER_SPARE, || {
            self.look();
            self.code.is_some()
        });
        if !done {
            // The watcher is stuck. It is not reaped, so both numbers are ours.
            let _ = signal(Target::Group(self.child), libc::SIGKILL);
            let _ = signal(Target::Process(self.watcher.id() as pid_t), libc::SIGKILL);
            if let Ok(status) = self.watcher.wait() {
                self.code = Some(i64::from(exit_number(status)));
            }
        }
    }
}

impl Running for Process {
    fn pid(&self) -> u32 {
        self.child as u32
    }

    fn exit_code(&mut self) -> Option<i64> {
        self.look();
        self.code
    }

    fn kill(&mut self) {
        if self.code.is_none() {
            self.finish();
        }
    }

    fn end_soon(&mut self) {
        self.close_line();
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.code.is_none() {
            self.finish();
        }
    }
}

fn no_answer() -> io::Error {
    io::Error::other("the session's watcher did not answer")
}

/// `ok <pid>` when `claude` started, `err <number>` when it did not.
fn parse_answer(line: &str) -> io::Result<pid_t> {
    let number = |n: &str, least: i32| n.parse::<i32>().ok().filter(|n| *n >= least);
    match line.trim_end().split_once(' ') {
        Some(("ok", n)) => number(n, 2).ok_or_else(no_answer),
        Some(("err", n)) => Err(number(n, 1).map_or_else(no_answer, io::Error::from_raw_os_error)),
        _ => Err(no_answer()),
    }
}

fn first_answer(out: Option<ChildStdout>) -> io::Result<pid_t> {
    let out = out.ok_or_else(no_answer)?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(out.take(64)).read_line(&mut line);
        let _ = tx.send(line);
    });
    parse_answer(&rx.recv_timeout(ANSWER_WAIT).unwrap_or_default())
}

impl Launch for UnixLauncher {
    fn launch(
        &self,
        exe: &Path,
        args: &[String],
        dir: &Path,
        env: &[(String, String)],
    ) -> io::Result<Box<dyn Running>> {
        if !exe.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the Claude Code path is not a full path",
            ));
        }
        let mut all: Vec<OsString> = vec![SUPERVISE_FLAG.into(), exe.into()];
        all.extend(args.iter().map(OsString::from));
        let home = std::env::var_os(crate::paths::PROFILE_VAR).map(PathBuf::from);
        let path = child_path(home.as_deref(), std::env::var_os("PATH").as_deref());
        // The token is in `env`: memory and the two processes' environment,
        // never an argument.
        let mut vars: Vec<(OsString, OsString)> =
            env.iter().map(|(k, v)| (k.into(), v.into())).collect();
        vars.push(("PATH".into(), path));
        let mut watcher = spawn(
            &self.watcher,
            &all,
            &vars,
            Some(dir),
            Stdio::piped(),
            Stdio::piped(),
        )?;
        let line = Arc::new(Mutex::new(watcher.stdin.take()));
        let out = watcher.stdout.take();
        let mut process = Process {
            watcher,
            child: 0,
            line,
            code: None,
        };
        // On an error the drop closes the pipe and reaps the watcher.
        process.child = first_answer(out)?;
        let mut lines = self.lines.lock().unwrap_or_else(|e| e.into_inner());
        lines.retain(|l| l.strong_count() > 0);
        lines.push(Arc::downgrade(&process.line));
        Ok(Box::new(process))
    }
}

// ---- Finding `claude`.

/// The fixed places, with the word the log gives each. An Agent started from
/// Finder or at login has a short PATH, so they come first.
fn places(home: Option<&Path>) -> Vec<(PathBuf, &'static str)> {
    let mut out = Vec::new();
    if let Some(home) = home.filter(|h| h.is_absolute()) {
        out.push((home.join(".local/bin"), "home-local"));
        out.push((home.join(".claude/local"), "home-claude"));
    }
    out.push((PathBuf::from("/opt/homebrew/bin"), "homebrew"));
    out.push((PathBuf::from("/usr/local/bin"), "usr-local"));
    out
}

/// The full folders of a PATH. A relative or empty entry would mean the
/// folder the process is in, which for a session is the repo.
fn full_folders(path: Option<&OsStr>) -> Vec<PathBuf> {
    path.map(|p| std::env::split_paths(p).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.is_absolute())
        .collect()
}

/// The child's PATH: the fixed places, then the Agent's own full folders.
pub fn child_path(home: Option<&Path>, path: Option<&OsStr>) -> OsString {
    let mut dirs: Vec<PathBuf> = places(home).into_iter().map(|(d, _)| d).collect();
    dirs.extend(full_folders(path));
    let mut seen = std::collections::HashSet::new();
    // A `:` inside a name would split it into two entries.
    dirs.retain(|d| !d.as_os_str().to_string_lossy().contains(':') && seen.insert(d.clone()));
    std::env::join_paths(dirs).unwrap_or_else(|_| "/usr/bin:/bin".into())
}

/// What a path leads to: the path with its links followed, and the facts of
/// what is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub real: PathBuf,
    pub file: bool,
    pub folder: bool,
    pub owner: u32,
    pub mode: u32,
}

fn look_on_disk(path: &Path) -> Option<Seen> {
    let real = fs::canonicalize(path).ok()?;
    let meta = fs::metadata(&real).ok()?;
    Some(Seen {
        file: meta.is_file(),
        folder: meta.is_dir(),
        owner: meta.uid(),
        mode: meta.mode() & 0o7777,
        real,
    })
}

/// Only the person or root can change it.
fn only_ours(seen: &Seen, me: u32) -> bool {
    (seen.owner == me || seen.owner == 0) && seen.mode & 0o022 == 0
}

/// `folder` and every folder above it. A shared folder such as `/tmp` fails,
/// with its sticky bit or without.
fn safe_up(folder: &Path, me: u32, look: &impl Fn(&Path) -> Option<Seen>) -> bool {
    folder
        .ancestors()
        .all(|a| look(a).is_some_and(|s| s.folder && only_ours(&s, me)))
}

/// `None` when nothing is there. Else the real path, or why it is not taken.
fn judge(
    candidate: &Path,
    me: u32,
    look: &impl Fn(&Path) -> Option<Seen>,
) -> Option<Result<PathBuf, &'static str>> {
    let seen = look(candidate)?;
    let why = if !seen.file {
        "not-a-file"
    } else if seen.mode & 0o111 == 0 {
        "not-executable"
    } else if seen.owner != me && seen.owner != 0 {
        "owner"
    } else if seen.mode & 0o022 != 0 {
        "writable"
    } else {
        // The folders of the real file, and the folders of the name: whoever
        // can write either chooses what runs.
        let named_in = candidate.parent().and_then(look);
        let real_in = seen.real.parent();
        if real_in.is_some_and(|f| safe_up(f, me, look))
            && named_in.is_some_and(|f| safe_up(&f.real, me, look))
        {
            return Some(Ok(seen.real));
        }
        "folder"
    };
    Some(Err(why))
}

/// The search's answer.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Search {
    /// The real path of the first `claude` that passes.
    pub found: Option<PathBuf>,
    /// Each one before it that was there and did not pass: fixed words for
    /// the place and the reason, never a path.
    pub skipped: Vec<(&'static str, &'static str)>,
}

/// `claude` in the fixed places, then in each full folder of `path`. `me` is
/// the person's user id and `look` says what is at a path.
pub fn find_claude(
    home: Option<&Path>,
    path: Option<&OsStr>,
    me: u32,
    look: impl Fn(&Path) -> Option<Seen>,
) -> Search {
    let mut search = Search::default();
    let on_path = full_folders(path).into_iter().map(|d| (d, "path"));
    for (folder, place) in places(home).into_iter().chain(on_path) {
        match judge(&folder.join("claude"), me, &look) {
            Some(Ok(real)) => {
                search.found = Some(real);
                break;
            }
            Some(Err(why)) => search.skipped.push((place, why)),
            None => {}
        }
    }
    search
}

/// [`find_claude`] on this Mac's disk, with each skip in the log.
pub fn find_claude_on_disk(
    home: Option<&Path>,
    path: Option<&OsStr>,
    log: Option<&ActivityLog>,
) -> Option<PathBuf> {
    // SAFETY: reads the user id of this process.
    let me = unsafe { libc::getuid() };
    let search = find_claude(home, path, me, look_on_disk);
    if let Some(log) = log {
        for (place, why) in search.skipped {
            log.record(&Event::SessionClaudeSkipped(place, why));
        }
    }
    search.found
}

// ---- The replies.

/// A reply that is now a kept report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub session: u64,
    pub name: String,
    pub report: String,
}

/// One pass over the inbox: a drop with a running session's id and token
/// becomes that session's report on this machine. Nothing is sent anywhere.
pub fn take_reports(
    sessions: &Sessions,
    home: &Path,
    log: Option<&ActivityLog>,
    now_ms: u64,
) -> Vec<Reply> {
    let mut out = Vec::new();
    for drop in session_inbox::take(&home.join(session_inbox::INBOX_DIR)) {
        let checked = drop.and_then(|d| {
            let name = sessions.check_drop(d.id, &d.token).ok_or(Refusal::Token)?;
            Ok((d, name))
        });
        let (d, name) = match checked {
            Ok(x) => x,
            Err(why) => {
                if let Some(log) = log {
                    log.record(&Event::SessionReportRefused(why.as_str()));
                }
                continue;
            }
        };
        let id = format!("session-{}", d.id);
        let stored = report::Stored {
            id: id.clone(),
            title: name.clone(),
            sender_kind: "session".to_owned(),
            sender_name: name.clone(),
            at_ms: now_ms,
            markdown: session_inbox::report_markdown(&d.text),
        };
        if report::save(home, &stored).is_err() {
            continue;
        }
        if let Some(log) = log {
            log.record(&Event::SessionReport(name.clone()));
        }
        out.push(Reply {
            session: d.id,
            name,
            report: id,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signal_never_goes_to_everything_or_to_ourselves() {
        let own = Own {
            pid: 500,
            group: 400,
            session: 300,
        };
        for id in [0, 1, -1, -500, pid_t::MIN, 500, 400, 300] {
            assert_eq!(kill_argument(Target::Process(id), own), None, "{id}");
            assert_eq!(kill_argument(Target::Group(id), own), None, "group {id}");
        }
        assert_eq!(kill_argument(Target::Process(2), own), Some(2));
        assert_eq!(kill_argument(Target::Group(777), own), Some(-777));
    }

    /// Signal 0 only: a broken guard must not hurt the one who runs this.
    #[test]
    fn a_refused_target_is_an_error_before_the_system_is_asked() {
        let own = Own::now();
        for id in [0, 1, -1, own.pid, own.group, own.session] {
            for target in [Target::Process(id), Target::Group(id)] {
                let e = signal(target, 0).unwrap_err();
                assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{target:?}");
            }
        }
    }

    const ME: u32 = 501;

    fn seen(real: &str, file: bool, owner: u32, mode: u32) -> Seen {
        Seen {
            real: real.into(),
            file,
            folder: !file,
            owner,
            mode,
        }
    }

    /// A made-up disk: every folder above a file is there, owned by root and
    /// 0755, unless an entry says more.
    fn disk<'a>(entries: &'a [(&'a str, Seen)]) -> impl Fn(&Path) -> Option<Seen> + 'a {
        move |path| {
            if let Some((_, s)) = entries.iter().find(|(p, _)| Path::new(p) == path) {
                return Some(s.clone());
            }
            let above_one = entries.iter().any(|(p, s)| {
                [Path::new(p), s.real.as_path()]
                    .iter()
                    .any(|e| e.starts_with(path) && *e != path)
            });
            above_one.then(|| Seen {
                real: path.to_owned(),
                file: false,
                folder: true,
                owner: 0,
                mode: 0o755,
            })
        }
    }

    fn program(at: &str) -> (&str, Seen) {
        (at, seen(at, true, ME, 0o755))
    }

    fn search(entries: &[(&str, Seen)], path: &str) -> Search {
        find_claude(
            Some(Path::new("/Users/someone")),
            Some(OsStr::new(path)),
            ME,
            disk(entries),
        )
    }

    fn found(entries: &[(&str, Seen)], path: &str) -> Option<String> {
        search(entries, path).found.map(|p| p.display().to_string())
    }

    #[test]
    fn claude_is_looked_for_in_the_fixed_places_first_then_on_the_path() {
        let places = [
            "/Users/someone/.local/bin/claude",
            "/Users/someone/.claude/local/claude",
            "/opt/homebrew/bin/claude",
            "/usr/local/bin/claude",
            "/tools/a/claude",
            "/tools/b/claude",
        ];
        for first in 0..places.len() {
            let there: Vec<_> = places[first..].iter().map(|p| program(p)).collect();
            assert_eq!(
                found(&there, "/tools/a:/tools/b").as_deref(),
                Some(places[first])
            );
        }
        assert_eq!(found(&[], "/tools/a"), None);
        // No home: only the system places and the path.
        let there = [program(places[0]), program(places[3])];
        let none = find_claude(None, None, ME, disk(&there));
        assert_eq!(none.found, Some(places[3].into()));
    }

    #[test]
    fn a_relative_or_empty_path_entry_is_never_searched() {
        let there = [program("tools/claude"), program("claude")];
        for path in ["tools", ".", "", ":", "./tools:"] {
            assert_eq!(found(&there, path), None, "{path:?}");
        }
    }

    #[test]
    fn a_link_is_followed_and_the_real_file_is_the_one_judged_and_started() {
        let name = "/Users/someone/.local/bin/claude";
        let real = "/Users/someone/.local/share/claude/versions/9";
        let link = |owner, mode| [(name, seen(real, true, owner, mode))];
        assert_eq!(found(&link(ME, 0o755), "").as_deref(), Some(real));
        assert_eq!(found(&link(0, 0o755), "").as_deref(), Some(real));
        assert_eq!(
            search(&link(ME, 0o775), "").skipped,
            [("home-local", "writable")]
        );
    }

    #[test]
    fn a_file_or_a_folder_that_others_can_change_is_skipped_with_its_reason() {
        let at = "/tools/a/claude";
        let next = "/tools/b/claude";
        let cases = [
            (seen(at, false, ME, 0o755), "not-a-file"),
            (seen(at, true, ME, 0o644), "not-executable"),
            (seen(at, true, 502, 0o755), "owner"),
            (seen(at, true, ME, 0o775), "writable"),
            (seen(at, true, ME, 0o757), "writable"),
        ];
        for (file, why) in cases {
            let got = search(&[(at, file), program(next)], "/tools/a:/tools/b");
            assert_eq!(got.found, Some(next.into()), "{why}");
            assert_eq!(got.skipped, [("path", why)]);
        }
        // A folder on the way: another's, group or world writable, sticky.
        for bad in [
            ("/tools/a", 502, 0o755),
            ("/tools/a", ME, 0o775),
            ("/tools", ME, 0o757),
            ("/tools", 0, 0o1777),
            ("/", 0, 0o777),
        ] {
            let (folder, owner, mode) = bad;
            let entries = [program(at), (folder, seen(folder, false, owner, mode))];
            let got = search(&entries, "/tools/a");
            assert_eq!(got.found, None, "{bad:?}");
            assert_eq!(got.skipped, [("path", "folder")], "{bad:?}");
        }
        // The real file is in a safe place, but anyone can point the name
        // somewhere else.
        let entries = [
            (at, seen("/opt/safe/claude", true, ME, 0o755)),
            ("/tools/a", seen("/tools/a", false, ME, 0o777)),
        ];
        assert_eq!(search(&entries, "/tools/a").found, None);
        // The name is safe, but the real file sits in a shared folder.
        let entries = [
            (at, seen("/private/tmp/claude", true, ME, 0o755)),
            ("/private/tmp", seen("/private/tmp", false, 0, 0o1777)),
        ];
        assert_eq!(search(&entries, "/tools/a").found, None);
    }

    #[test]
    fn the_real_disk_answers_the_search() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let versions = home.join("share");
        let bin = home.join(".local/bin");
        for folder in [&versions, &bin] {
            fs::create_dir_all(folder).unwrap();
        }
        let real = versions.join("fake-claude");
        fs::write(&real, "#!/bin/sh\n").unwrap();
        let mode = |m| fs::set_permissions(&real, fs::Permissions::from_mode(m)).unwrap();
        mode(0o755);
        symlink(&real, bin.join("claude")).unwrap();
        let ask = || find_claude_on_disk(Some(home), None, None);
        assert_eq!(ask(), Some(fs::canonicalize(&real).unwrap()));
        // Past this one the search goes on to this Mac's own folders, so only
        // "not that file" can be asked.
        mode(0o775);
        let logs = home.join("logs");
        let log = ActivityLog::new(&logs, 1 << 20, 2);
        let got = find_claude_on_disk(Some(home), None, Some(&log));
        assert_ne!(got, Some(fs::canonicalize(&real).unwrap()));
        let text = fs::read_to_string(logs.join("agent.log")).unwrap();
        assert!(
            text.contains("session claude skipped home-local writable"),
            "{text}"
        );
        assert!(!text.contains('/'), "no path: {text}");
    }

    #[test]
    fn the_childs_path_is_the_fixed_places_then_the_agents_full_folders() {
        let path = child_path(
            Some(Path::new("/Users/someone")),
            Some(OsStr::new("/usr/bin:.::rel:/usr/local/bin:/bin")),
        );
        assert_eq!(
            path.to_string_lossy(),
            "/Users/someone/.local/bin:/Users/someone/.claude/local:/opt/homebrew/bin:\
             /usr/local/bin:/usr/bin:/bin"
        );
        // With no PATH there is still no empty entry, which would be the repo.
        let bare = child_path(None, None);
        assert_eq!(bare.to_string_lossy(), "/opt/homebrew/bin:/usr/local/bin");
    }

    #[test]
    fn a_watchers_answer_is_a_pid_or_an_error_number() {
        assert_eq!(parse_answer("ok 4321\n").unwrap(), 4321);
        assert_eq!(parse_answer("err 2\n").unwrap_err().raw_os_error(), Some(2));
        for bad in ["", "ok", "ok 0", "ok 1", "ok -1", "ok x", "err 0", "yes 5"] {
            let e = parse_answer(bad).unwrap_err();
            assert_eq!(e.raw_os_error(), None, "{bad:?}");
        }
    }

    /// The product code of a source file.
    fn product(text: &str) -> String {
        let text = text.replace("\r\n", "\n");
        text.split("\nmod tests {")
            .next()
            .unwrap()
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .map(|l| format!("{l}\n"))
            .collect()
    }

    fn body<'a>(code: &'a str, head: &str) -> &'a str {
        let at = code.find(head).unwrap_or_else(|| panic!("{head}"));
        &code[at..at + code[at..].find("\n}\n").unwrap()]
    }

    #[test]
    fn one_function_signals_and_one_function_starts() {
        let code = product(include_str!("sessions_unix.rs"));
        assert_eq!(code.matches("libc::kill(").count(), 1);
        let signal = body(&code, "\npub fn signal(");
        let guard = signal.find("kill_argument(").expect("the guard");
        assert!(guard < signal.find("libc::kill(").expect("the one call"));
        assert_eq!(code.matches("Command::new").count(), 1);
        let start = body(&code, "\nfn spawn(");
        assert!(start.contains("Command::new(program)"), "{start}");
        assert!(start.contains("before_exec(limit)"), "{start}");
        // Nothing goes around the two: no other way to signal, not even the
        // standard library's, and no shell.
        for word in [
            "killpg", "pkill", "killall", "raise(", ".kill()", "/bin/sh", "\"-c\"",
        ] {
            assert!(!code.contains(word), "{word}");
        }
        // And no other file of the Agent signals.
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for entry in fs::read_dir(src).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name() != Some(OsStr::new("sessions_unix.rs")) {
                let code = product(&fs::read_to_string(&path).unwrap());
                for word in ["libc::kill", "killpg"] {
                    assert!(!code.contains(word), "{path:?} {word}");
                }
            }
        }
    }

    /// A session works with the lane local: nothing on its way asks the gate,
    /// reads a key or has a line to send on.
    #[test]
    fn nothing_on_the_session_path_knows_the_lab() {
        for text in [
            include_str!("sessions.rs"),
            include_str!("sessions_unix.rs"),
            include_str!("session_inbox.rs"),
        ] {
            let code = product(text);
            for word in [
                "lane::",
                "may_call_lab",
                "keystore",
                "identity",
                "enrollment",
                "machine_call",
                "connection",
                "ureq",
            ] {
                assert!(!code.contains(word), "{word}");
            }
        }
    }

    /// `main` answers as the watcher before anything else of the Agent runs.
    #[test]
    fn main_is_the_watcher_before_anything_else() {
        let main = include_str!("main.rs").replace("\r\n", "\n");
        let watch = main
            .find("sessions_unix::supervisor_main(std::env::args_os())")
            .expect("main asks");
        for later in ["session_inbox::hook_main", "agent_lib::run()"] {
            assert!(watch < main.find(later).expect(later), "{later}");
        }
    }
}
