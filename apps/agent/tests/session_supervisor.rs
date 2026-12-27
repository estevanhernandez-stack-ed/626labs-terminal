//! Real processes through the Unix session launcher (`sessions_unix.rs`).
//!
//! This has a `main` of its own, so one program is several things: the tests,
//! the watcher (`--session-supervisor`, as the Agent's `main` answers it), a
//! stand-in Agent that a test can end with `SIGKILL`, and the two ends of a
//! restart (`wall.rs`). The Agent is never
//! started, and no `claude` is: a shell script made here stands in, always by
//! its full path in a temp folder. The only processes signalled are ones this
//! started, through the launcher's one guarded function.
//!
//! On Windows it holds one test, of the restart alone (`mod windows`).

fn main() {
    #[cfg(unix)]
    unix::main();
    #[cfg(windows)]
    windows::main();
}

#[cfg(unix)]
mod unix {
    use std::ffi::OsString;
    use std::fs;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use agent_lib::enrollment::{self, LabTransport};
    use agent_lib::identity::MachineKey;
    use agent_lib::keystore::SecretStore;
    use agent_lib::lane::{self, Lane, Parts};
    use agent_lib::machine_call::MachineTransport;
    use agent_lib::policy::Policy;
    use agent_lib::sessions::{Launch, Sessions, StartError, View};
    use agent_lib::sessions_unix::{
        signal, supervisor_main, take_reports, Target, UnixLauncher, GRACE,
    };
    use agent_lib::{report, session_inbox, wall};
    use serde_json::Value;

    const STAND_IN: &str = "--stand-in";
    /// A stand-in Agent that restarts itself and ends.
    const RESTARTING: &str = "--stand-in-restart";
    /// The folder of the restart test, for both of its processes.
    const RESTART_DIR: &str = "LABS_RESTART_TEST_DIR";

    /// The stand-in for `claude`. The file `how` in the repo says what it does.
    const FAKE: &str = r#"#!/bin/sh
held=
i=0
while [ $i -lt 200 ]; do
  [ -e /dev/fd/$i ] && held="$held $i"
  i=$((i+1))
done
echo "$held" > held
std=null
[ /dev/fd/0 -ef /dev/null ] || std=no0
[ /dev/fd/1 -ef /dev/null ] || std=no1
[ /dev/fd/2 -ef /dev/null ] || std=no2
echo "$std" > std
printf '%s\n' "$@" > args
env > env
pwd -P > cwd
how=$(cat how 2>/dev/null)
echo $$ > child
echo $PPID > watcher
case "$how" in
  exit3) echo > ready; exit 3 ;;
  hup) echo > ready; kill -HUP $$; echo > alive; exit 0 ;;
  stubborn) trap '' TERM ;;
esac
sleep 60 &
echo $! > grandchild
if [ "$how" = report ]; then
  while [ $# -gt 1 ]; do
    [ "$1" = --settings ] && settings=$2
    shift
  done
  at=hooks.Stop.0.hooks.0
  hook=$(/usr/bin/plutil -extract $at.command raw -o - "$settings")
  flag=$(/usr/bin/plutil -extract $at.args.0 raw -o - "$settings")
  id=$(/usr/bin/plutil -extract $at.args.1 raw -o - "$settings")
  printf '{"last_assistant_message":"done by the fake"}' | "$hook" "$flag" "$id" > said
  echo $? > hooked
fi
echo > ready
[ "$how" = leftover ] && exit 0
wait
"#;

    pub fn main() {
        let args: Vec<OsString> = std::env::args_os().collect();
        // The two modes of the Agent's `main`, in its order.
        if let Some(code) = supervisor_main(args.clone()) {
            std::process::exit(code);
        }
        if args.get(1).is_some_and(|a| a == session_inbox::FLAG) {
            let code = session_inbox::hook_main(std::env::args());
            std::process::exit(code.unwrap_or(2));
        }
        if args.get(1).is_some_and(|a| a == wall::AFTER_RESTART_ARG) {
            restarted(&args);
        }
        if args.get(1).is_some_and(|a| a == RESTARTING) {
            restarting(
                Path::new(&args[2]),
                Path::new(&args[3]),
                Path::new(&args[4]),
            );
        }
        if args.get(1).is_some_and(|a| a == STAND_IN) {
            stand_in(
                Path::new(&args[2]),
                Path::new(&args[3]),
                Path::new(&args[4]),
            );
        }
        run(&args);
    }

    fn run(args: &[OsString]) {
        let tests: [(&str, fn()); 12] = [
            (
                "sessions::the_child_gets_three_descriptors_a_group_of_its_own_and_the_token_only_in_its_environment",
                the_child,
            ),
            (
                "sessions::a_group_that_ignores_sigterm_is_killed_after_the_grace_time",
                stubborn,
            ),
            (
                "sessions::a_child_that_ends_by_itself_is_recorded_and_leaves_nothing",
                ends_by_itself,
            ),
            (
                "sessions::a_program_that_does_not_start_is_an_error",
                does_not_start,
            ),
            (
                "sessions::four_real_sessions_then_a_fifth_is_refused_and_stop_all_ends_every_one",
                four_then_stop_all,
            ),
            (
                "sessions::stopping_one_session_leaves_the_other_running",
                stop_one_of_two,
            ),
            (
                "sessions::dropping_the_launcher_ends_its_sessions",
                dropped_launcher,
            ),
            (
                "sessions::an_agent_killed_with_sigkill_leaves_no_session",
                dead_agent,
            ),
            (
                "wall::a_restarted_agent_builds_on_free_locks_and_its_old_sessions_end",
                restart_hands_over,
            ),
            (
                "sessions::a_watcher_asked_to_end_takes_its_group_with_it",
                watcher_asked,
            ),
            (
                "sessions::a_killed_watcher_is_noticed_and_its_group_ended",
                watcher_killed,
            ),
            (
                "session_inbox::a_reply_through_the_real_hook_is_kept_here_with_the_lane_local",
                reply_in_the_local_lane,
            ),
        ];
        let filter = args
            .iter()
            .skip(1)
            .filter_map(|a| a.to_str())
            .find(|a| !a.starts_with('-'))
            .unwrap_or("");
        if args.iter().any(|a| a == "--list") {
            tests.iter().for_each(|(name, _)| println!("{name}: test"));
            return;
        }
        // The hook finds the Agent home through HOME, and no test may see the
        // person's. Set before any other thread exists.
        let home = tempfile::tempdir().unwrap();
        std::env::set_var("HOME", home.path());

        let (mut passed, mut failed) = (0, 0);
        for (name, test) in tests.iter().filter(|(n, _)| n.contains(filter)) {
            let ok = std::panic::catch_unwind(test).is_ok();
            println!("test {name} ... {}", if ok { "ok" } else { "FAILED" });
            if ok {
                passed += 1;
            } else {
                failed += 1;
            }
        }
        println!("\ntest result: {passed} passed; {failed} failed (session processes)\n");
        drop(home);
        if failed > 0 {
            std::process::exit(101);
        }
    }

    // ---- What a test is made of.

    struct Setup {
        _dir: tempfile::TempDir,
        projects: PathBuf,
        home: PathBuf,
        claude: PathBuf,
        policy: Policy,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let top = fs::canonicalize(dir.path()).unwrap();
        let projects = top.join("Projects");
        fs::create_dir_all(&projects).unwrap();
        let claude = top.join("fake-claude");
        fs::write(&claude, FAKE).unwrap();
        fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
        let policy = Policy {
            allowed_folders: vec![projects.clone()],
            ..Policy::deny_all()
        };
        Setup {
            home: top.join("agent"),
            _dir: dir,
            projects,
            claude,
            policy,
        }
    }

    impl Setup {
        fn repo(&self, name: &str, how: &str) -> PathBuf {
            let repo = self.projects.join(name);
            fs::create_dir_all(repo.join(".git")).unwrap();
            fs::write(repo.join("how"), how).unwrap();
            repo
        }

        fn sessions(&self) -> Sessions {
            let me = std::env::current_exe().unwrap();
            Sessions::new(self.home.clone(), Box::new(UnixLauncher::new(me)))
        }

        fn start(&self, s: &Sessions, repo: &Path, hook: Option<&Path>) -> View {
            s.start_with(
                &self.policy,
                repo.to_str().unwrap(),
                "default",
                Some(&self.claude),
                "0942",
                hook,
            )
            .unwrap()
        }
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !done() {
            assert!(Instant::now() < end, "not in 30 s: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn read(repo: &Path, file: &str) -> String {
        fs::read_to_string(repo.join(file))
            .unwrap_or_default()
            .trim()
            .to_owned()
    }

    fn pid(repo: &Path, file: &str) -> libc::pid_t {
        read(repo, file).parse().unwrap()
    }

    /// Not in the process table: a process that nobody reaped still answers.
    fn gone(pid: libc::pid_t) -> bool {
        signal(Target::Process(pid), 0).is_err_and(|e| e.raw_os_error() == Some(libc::ESRCH))
    }

    /// The fake's own pid, its child's and its watcher's.
    fn three(repo: &Path) -> [libc::pid_t; 3] {
        until("the fake says it is ready", || repo.join("ready").exists());
        [
            pid(repo, "child"),
            pid(repo, "grandchild"),
            pid(repo, "watcher"),
        ]
    }

    fn all_gone(pids: &[libc::pid_t]) {
        until(&format!("{pids:?} gone"), || pids.iter().all(|p| gone(*p)));
    }

    fn ps(field: &str, pid: libc::pid_t) -> String {
        let out = Command::new("/bin/ps")
            .args(["-ww", "-o", field, "-p", &pid.to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            match entry.file_type().unwrap() {
                t if t.is_dir() => files_under(&path, out),
                t if t.is_file() => out.push(path),
                _ => {}
            }
        }
    }

    /// A descriptor at 40 or above that stays open across exec, as a careless
    /// opener would leave one.
    fn leak(open: &impl AsRawFd) -> libc::c_int {
        // SAFETY: the descriptor is open; the answer is a new one.
        let fd = unsafe { libc::fcntl(open.as_raw_fd(), libc::F_DUPFD, 40) };
        assert!(fd >= 40);
        fd
    }

    fn close(fd: libc::c_int) {
        // SAFETY: `leak` made it and nothing else holds it.
        unsafe { libc::close(fd) };
    }

    fn numbers(listing: &str) -> Vec<u32> {
        let mut all: Vec<u32> = listing
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        all.sort();
        all
    }

    // ---- The tests.

    fn the_child() {
        let s = setup();
        let repo = s.repo("repo-a", "");
        let sessions = s.sessions();

        // What the Agent holds while it runs: the pipe's socket and lock, and
        // two descriptors that were never marked to close.
        let folder = s._dir.path().join("pipe-home");
        let me = std::env::current_exe().unwrap();
        let server = pipe::transport::Server::bind(folder.to_str().unwrap(), &me).unwrap();
        let file = fs::File::open(&s.claude).unwrap();
        let socket = std::os::unix::net::UnixListener::bind(s._dir.path().join("si.sock")).unwrap();
        let leaked = [leak(&file), leak(&socket)];
        // Without the sweep they do reach a child.
        let plain = Command::new("/bin/ls").arg("/dev/fd").output().unwrap();
        let plain = numbers(&String::from_utf8_lossy(&plain.stdout));
        for fd in leaked {
            assert!(plain.contains(&(fd as u32)), "{fd} in {plain:?}");
        }

        let hook = s._dir.path().join("no-hook-here");
        let v = s.start(&sessions, &repo, Some(&hook));
        let pids = three(&repo);
        let [child, grandchild, watcher] = pids;
        leaked.into_iter().for_each(close);
        drop(server);

        // The shell asks for each number up to 199 itself and opens nothing
        // to do so.
        let fds = numbers(&read(&repo, "held"));
        println!("  descriptors the child held: {fds:?} (all three are /dev/null)");
        assert_eq!(fds, [0, 1, 2]);
        assert_eq!(read(&repo, "std"), "null");
        assert_eq!(read(&repo, "cwd"), repo.display().to_string());

        let settings = s.home.join("sessions/1/settings.json");
        let args = read(&repo, "args");
        assert_eq!(
            args.lines().collect::<Vec<_>>(),
            [
                "remote-control",
                "--spawn",
                "session",
                "--name",
                "repo-a-0942",
                "--permission-mode",
                "default",
                "--settings",
                settings.to_str().unwrap(),
            ]
        );

        // The token: in the child's environment, and nowhere else.
        let env = read(&repo, "env");
        let value = |name: &str| {
            env.lines()
                .find_map(|l| l.strip_prefix(&format!("{name}=")))
                .unwrap_or_default()
                .to_owned()
        };
        let token = value(session_inbox::TOKEN_ENV);
        assert_eq!(token.len(), 64);
        assert_eq!(
            sessions.check_drop(v.record.id, &token),
            Some(v.record.name)
        );
        assert!(!args.contains(&token));
        for p in [child, watcher] {
            let command = ps("command=", p);
            assert!(command.contains("remote-control"), "{command}");
            assert!(!command.contains(&token));
        }
        let mut written = Vec::new();
        files_under(&s.home, &mut written);
        assert!(written.len() >= 2, "{written:?}");
        for file in written {
            let text = fs::read(&file).unwrap();
            assert!(!String::from_utf8_lossy(&text).contains(&token), "{file:?}");
        }

        let home = std::env::var("HOME").unwrap();
        let start =
            format!("{home}/.local/bin:{home}/.claude/local:/opt/homebrew/bin:/usr/local/bin:");
        assert!(value("PATH").starts_with(&start), "{}", value("PATH"));

        // A session and a group of its own, with no terminal.
        // SAFETY: these only read ids.
        unsafe {
            assert_eq!(libc::getsid(child), child);
            assert_eq!(libc::getpgid(child), child);
            assert_eq!(libc::getpgid(grandchild), child);
            assert_ne!(libc::getpgid(watcher), child);
            assert_ne!(libc::getpgrp(), child);
        }
        assert_eq!(ps("tty=", child), "??");
        assert_eq!(v.record.id, 1);

        let asked = Instant::now();
        assert!(sessions.stop(v.record.id));
        println!("  stop: {} ms", asked.elapsed().as_millis());
        assert!(asked.elapsed() < GRACE, "SIGTERM was enough");
        // The Agent reaped the watcher, and the watcher reaped the child, so
        // neither is left even as a dead entry.
        assert!(gone(child) && gone(watcher), "no wait is needed");
        all_gone(&pids);
        assert!(!settings.exists());
        assert_eq!(sessions.list()[0].record.exit_code, Some(128 + 15));
    }

    fn stubborn() {
        let s = setup();
        let repo = s.repo("repo-a", "stubborn");
        let sessions = s.sessions();
        let v = s.start(&sessions, &repo, None);
        let pids = three(&repo);
        let asked = Instant::now();
        assert!(sessions.stop(v.record.id));
        let took = asked.elapsed();
        println!(
            "  stop of a group that ignores SIGTERM: {} ms",
            took.as_millis()
        );
        assert!(took >= GRACE && took < GRACE * 3, "{took:?}");
        all_gone(&pids);
        assert_eq!(sessions.list()[0].record.exit_code, Some(128 + 9));
    }

    fn ends_by_itself() {
        let s = setup();
        let sessions = s.sessions();
        let ended = |how: &str| {
            let repo = s.repo(how, how);
            let v = s.start(&sessions, &repo, None);
            until(&format!("{how} ended"), || {
                !sessions.list().iter().any(|x| x.running)
            });
            let record = sessions.list()[0].record.clone();
            assert_eq!(record.id, v.record.id);
            assert!(record.ended_at_ms.is_some());
            (repo, record.exit_code)
        };
        let (repo, code) = ended("exit3");
        assert_eq!(code, Some(3));
        all_gone(&[pid(&repo, "child"), pid(&repo, "watcher")]);

        // HUP is at its default and not blocked, though the watcher blocks it.
        let (repo, code) = ended("hup");
        assert_eq!(code, Some(128 + 1));
        assert!(!repo.join("alive").exists());

        // What the child left running ends with it.
        let (repo, code) = ended("leftover");
        assert_eq!(code, Some(0));
        all_gone(&three(&repo));
    }

    fn does_not_start() {
        let s = setup();
        let repo = s.repo("repo-a", "");
        let sessions = s.sessions();
        for claude in [s.projects.join("none"), PathBuf::from("fake-claude")] {
            let r = sessions.start(
                &s.policy,
                repo.to_str().unwrap(),
                "default",
                Some(&claude),
                "0942",
            );
            assert!(matches!(r, Err(StartError::Launch(_))), "{claude:?}: {r:?}");
        }
        assert!(sessions.list().is_empty());
        assert!(!repo.join("child").exists());
    }

    fn four_then_stop_all() {
        let s = setup();
        let sessions = s.sessions();
        let repos: Vec<PathBuf> = (0..4)
            .map(|i| s.repo(&format!("repo-{i}"), "stubborn"))
            .collect();
        for repo in &repos {
            s.start(&sessions, repo, None);
        }
        let pids: Vec<libc::pid_t> = repos.iter().flat_map(|r| three(r)).collect();
        assert_eq!(
            sessions.start(
                &s.policy,
                repos[0].to_str().unwrap(),
                "default",
                Some(&s.claude),
                "0942"
            ),
            Err(StartError::TooMany)
        );
        let asked = Instant::now();
        sessions.stop_all();
        let took = asked.elapsed();
        println!(
            "  stop all of 4 that ignore SIGTERM: {} ms",
            took.as_millis()
        );
        // One grace time for all of them, not one each.
        assert!(took >= GRACE && took < GRACE * 2, "{took:?}");
        assert_eq!(sessions.running(), 0);
        all_gone(&pids);
    }

    /// A second watcher that held the first one's pipe would make this stop
    /// wait for it.
    fn stop_one_of_two() {
        let s = setup();
        let sessions = s.sessions();
        let (a, b) = (s.repo("repo-a", ""), s.repo("repo-b", ""));
        let first = s.start(&sessions, &a, None);
        s.start(&sessions, &b, None);
        let (of_a, of_b) = (three(&a), three(&b));
        let asked = Instant::now();
        assert!(sessions.stop(first.record.id));
        assert!(asked.elapsed() < GRACE, "{:?}", asked.elapsed());
        all_gone(&of_a);
        assert_eq!(sessions.running(), 1);
        assert!(of_b.iter().all(|p| !gone(*p)));
        drop(sessions);
        all_gone(&of_b);
    }

    fn dropped_launcher() {
        let s = setup();
        let repo = s.repo("repo-a", "");
        let launcher = UnixLauncher::new(std::env::current_exe().unwrap());
        let mut process = launcher.launch(&s.claude, &[], &repo, &[]).unwrap();
        let pids = three(&repo);
        assert_eq!(process.pid() as libc::pid_t, pids[0]);
        assert_eq!(process.exit_code(), None);
        drop(launcher);
        until("the handle sees it end", || process.exit_code().is_some());
        all_gone(&pids);
    }

    /// The stand-in Agent: one session through the same code, then nothing.
    fn stand_in(repo: &Path, claude: &Path, home: &Path) -> ! {
        let me = std::env::current_exe().unwrap();
        let sessions = Sessions::new(home.to_owned(), Box::new(UnixLauncher::new(me)));
        let policy = Policy {
            allowed_folders: vec![repo.parent().unwrap().to_owned()],
            ..Policy::deny_all()
        };
        let repo = repo.to_str().unwrap();
        sessions
            .start(&policy, repo, "default", Some(claude), "0942")
            .unwrap();
        // Long enough to be killed, and no longer if the test is gone.
        std::thread::sleep(Duration::from_secs(40));
        std::process::exit(1);
    }

    fn dead_agent() {
        for how in ["", "stubborn"] {
            let s = setup();
            let repo = s.repo("repo-a", how);
            let mut agent = Command::new(std::env::current_exe().unwrap())
                .arg(STAND_IN)
                .args([&repo, &s.claude, &s.home])
                .spawn()
                .unwrap();
            let pids = three(&repo);
            assert!(pids.iter().all(|p| !gone(*p)));
            let killed = Instant::now();
            signal(Target::Process(agent.id() as libc::pid_t), libc::SIGKILL).unwrap();
            agent.wait().unwrap();
            all_gone(&pids);
            let took = killed.elapsed();
            println!(
                "  Agent killed with SIGKILL, child, grandchild and watcher gone in {} ms{}",
                took.as_millis(),
                if how.is_empty() {
                    ""
                } else {
                    " (SIGTERM ignored)"
                }
            );
            assert!(took < GRACE * 3, "{took:?}");
        }
    }

    // ---- A restart.

    fn pipe_folder(dir: &Path) -> String {
        dir.join("pipe-home").to_str().unwrap().to_owned()
    }

    /// The old process: it holds the pipe's lock and a session, restarts
    /// itself and ends a while later, stopping nothing.
    fn restarting(repo: &Path, claude: &Path, home: &Path) -> ! {
        let dir = PathBuf::from(std::env::var_os(RESTART_DIR).unwrap());
        let me = std::env::current_exe().unwrap();
        let _server = pipe::transport::Server::bind(&pipe_folder(&dir), &me).unwrap();
        let sessions = Sessions::new(home.to_owned(), Box::new(UnixLauncher::new(me.clone())));
        let policy = Policy {
            allowed_folders: vec![repo.parent().unwrap().to_owned()],
            ..Policy::deny_all()
        };
        sessions
            .start(
                &policy,
                repo.to_str().unwrap(),
                "default",
                Some(claude),
                "0942",
            )
            .unwrap();
        three(repo);
        wall::spawn_again(&me).unwrap();
        // Long enough that a new process which did not wait would be seen.
        std::thread::sleep(Duration::from_millis(700));
        fs::write(dir.join("old-ending"), "").unwrap();
        std::process::exit(0);
    }

    /// The new process, started with the arguments of a restart. It writes
    /// down what it found, then stays until the test says go.
    fn restarted(args: &[OsString]) -> ! {
        let dir = PathBuf::from(std::env::var_os(RESTART_DIR).unwrap());
        let args: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        // SAFETY: these only read ids.
        let old = unsafe { libc::getppid() };
        wall::wait_for_old(&args);
        let old_ending = dir.join("old-ending").exists();
        // Once, with no second try: the lock is free or it is not.
        let me = std::env::current_exe().unwrap();
        let bound = pipe::transport::Server::bind(&pipe_folder(&dir), &me);
        // SAFETY: these only read ids.
        let (parent, group, pid) = unsafe { (libc::getppid(), libc::getpgrp(), libc::getpid()) };
        let found = format!(
            "args {}\nold_ending {old_ending}\nbound {}\nold_gone {}\nown_group {}\npid {pid}\n",
            args[1..].join(" "),
            bound.is_ok(),
            parent != old,
            group == pid,
        );
        fs::write(dir.join("new.part"), found).unwrap();
        fs::rename(dir.join("new.part"), dir.join("new")).unwrap();
        let end = Instant::now() + Duration::from_secs(40);
        while !dir.join("go").exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::process::exit(0);
    }

    fn restart_hands_over() {
        let s = setup();
        let repo = s.repo("repo-a", "");
        let dir = s._dir.path();
        let mut old = Command::new(std::env::current_exe().unwrap())
            .arg(RESTARTING)
            .args([&repo, &s.claude, &s.home])
            .env(RESTART_DIR, dir)
            .spawn()
            .unwrap();
        let pids = three(&repo);
        until("the new process has looked", || dir.join("new").exists());
        let found = fs::read_to_string(dir.join("new")).unwrap();
        let (found, new) = found.trim_end().rsplit_once("\npid ").unwrap();
        assert_eq!(
            found.lines().collect::<Vec<_>>(),
            [
                "args --after-restart --autostart --show-status",
                "old_ending true",
                "bound true",
                "old_gone true",
                "own_group true",
            ]
        );
        assert!(old.wait().unwrap().success());
        // While the new process still runs: it holds nothing of the old
        // session's pipe.
        let new: libc::pid_t = new.parse().unwrap();
        assert!(!gone(new));
        all_gone(&pids);
        fs::write(dir.join("go"), "").unwrap();
        until("the new process ends", || gone(new));
    }

    fn watcher_asked() {
        let s = setup();
        let repo = s.repo("repo-a", "");
        let sessions = s.sessions();
        s.start(&sessions, &repo, None);
        let pids = three(&repo);
        signal(Target::Process(pids[2]), libc::SIGTERM).unwrap();
        until("it is recorded", || sessions.running() == 0);
        all_gone(&pids);
        assert_eq!(sessions.list()[0].record.exit_code, Some(128 + 15));
    }

    fn watcher_killed() {
        let s = setup();
        let repo = s.repo("repo-a", "");
        let sessions = s.sessions();
        s.start(&sessions, &repo, None);
        let pids = three(&repo);
        signal(Target::Process(pids[2]), libc::SIGKILL).unwrap();
        // `running` is the look that the 5 s watcher of lib.rs takes.
        until("it is recorded", || sessions.running() == 0);
        all_gone(&pids);
        assert_eq!(sessions.list()[0].record.exit_code, Some(128 + 9));
    }

    // ---- The local lane.

    /// A key store and a Lab that count the call and then fail, as in the
    /// tests of `lane.rs`.
    #[derive(Default)]
    struct Forbidden(AtomicUsize);

    impl Forbidden {
        fn hit(&self) -> ! {
            self.0.fetch_add(1, Ordering::SeqCst);
            panic!("a local lane reached the key store or the Lab");
        }
    }

    impl SecretStore for Forbidden {
        fn get(&self, _: &str) -> Result<Option<String>, String> {
            self.hit()
        }
        fn set(&self, _: &str, _: &str) -> Result<(), String> {
            self.hit()
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            self.hit()
        }
    }

    impl LabTransport for Forbidden {
        fn post_json(&self, _: &str, _: &Value) -> Result<(u16, Value), String> {
            self.hit()
        }
    }

    impl MachineTransport for Forbidden {
        fn call(&self, _: &str, _: &Value) -> Result<(u16, Value), String> {
            self.hit()
        }
    }

    fn reply_in_the_local_lane() {
        let mut s = setup();
        // The hook reads HOME, so the Agent home is under the temp HOME.
        let user = PathBuf::from(std::env::var_os("HOME").unwrap());
        s.home = user.join(".626labs/agent");
        fs::create_dir_all(&s.home).unwrap();
        fs::write(
            s.home.join(lane::LANE_FILE),
            r#"{"version":1,"lane":"local"}"#,
        )
        .unwrap();
        // An enrolled machine, so only the lane keeps the key unread.
        let machine = enrollment::MachineRecord {
            machine_id: "machine_1".into(),
            name: "mac".into(),
            enrolled_at_ms: 1,
        };
        enrollment::save_machine(&s.home, &machine).unwrap();
        let lane = lane::at_start(&s.home);
        assert_eq!(lane, Lane::Local);
        let spy = Arc::new(Forbidden::default());
        let dialled = Arc::clone(&spy);
        let parts = Parts {
            secrets: spy.clone(),
            lab: spy.clone(),
            dial: Arc::new(
                move |_: String, _: MachineKey| -> Arc<dyn MachineTransport> { dialled.hit() },
            ),
        };
        let flows = lane::flows(lane, &s.home, parts, None);

        // The hook's program at a path with spaces, as in the bundle.
        let helper = s
            ._dir
            .path()
            .join("Terminal 626.app/Contents/Helpers/626 Labs Agent.app/Contents/MacOS");
        fs::create_dir_all(&helper).unwrap();
        let hook = helper.join("agent");
        let me = std::env::current_exe().unwrap();
        if fs::hard_link(&me, &hook).is_err() {
            fs::copy(&me, &hook).unwrap();
        }

        let repo = s.repo("repo-a", "report");
        let sessions = s.sessions();
        let v = s.start(&sessions, &repo, Some(&hook));
        let pids = three(&repo);
        assert_eq!(read(&repo, "hooked"), "0");
        assert_eq!(read(&repo, "said"), "", "the hook prints nothing");

        let replies = take_reports(&sessions, &s.home, None, 5);
        assert_eq!(replies.len(), 1, "{replies:?}");
        assert_eq!(replies[0].name, v.record.name);
        assert_eq!(replies[0].session, v.record.id);
        let kept = report::open(&s.home, &replies[0].report).unwrap();
        assert!(format!("{}", serde_json::to_value(&kept).unwrap()).contains("done by the fake"));
        let inbox = s.home.join(session_inbox::INBOX_DIR);
        assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0);

        assert!(sessions.stop(v.record.id));
        all_gone(&pids);
        assert!(flows.line.open().is_none());
        assert_eq!(spy.0.load(Ordering::SeqCst), 0);
    }
}

/// A restart through `wall.rs` with real processes, on Windows. One program
/// is the test, the old process and the new one. The Agent is never started:
/// a pipe with a name made here stands in for the Terminal's pipe.
#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    use agent_lib::wall;
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };

    /// A stand-in Agent that restarts itself and ends.
    const RESTARTING: &str = "--stand-in-restart";
    /// The folder of the test, for both of its processes.
    const RESTART_DIR: &str = "LABS_RESTART_TEST_DIR";
    /// The id of the old process, for the new one. Only a number.
    const OLD_ID: &str = "LABS_RESTART_TEST_OLD";
    /// What the old process holds at its end. The system closes these one by
    /// one, so its end comes a while after the first one is closed.
    const HELD: usize = 200_000;

    pub fn main() {
        let args: Vec<OsString> = std::env::args_os().collect();
        if args.get(1).is_some_and(|a| a == wall::AFTER_RESTART_ARG) {
            restarted(&args);
        }
        if args.get(1).is_some_and(|a| a == RESTARTING) {
            restarting();
        }
        run(&args);
    }

    fn run(args: &[OsString]) {
        let tests: [(&str, fn()); 1] = [(
            "wall::a_restarted_process_builds_only_when_the_old_one_has_ended",
            restart_hands_over,
        )];
        let words: Vec<&str> = args.iter().skip(1).filter_map(|a| a.to_str()).collect();
        if words.contains(&"--list") {
            tests.iter().for_each(|(name, _)| println!("{name}: test"));
            return;
        }
        // `--skip <part>` and one filter, as the other test programs read them.
        let (mut skips, mut filter, mut i) = (Vec::<&str>::new(), "", 0);
        while i < words.len() {
            if words[i] == "--skip" {
                skips.extend(words.get(i + 1).copied());
                i += 1;
            } else if !words[i].starts_with('-') && filter.is_empty() {
                filter = words[i];
            }
            i += 1;
        }
        let (mut passed, mut failed) = (0, 0);
        for (name, test) in tests
            .iter()
            .filter(|(n, _)| n.contains(filter) && !skips.iter().any(|s| n.contains(s)))
        {
            let ok = std::panic::catch_unwind(test).is_ok();
            println!("test {name} ... {}", if ok { "ok" } else { "FAILED" });
            if ok {
                passed += 1;
            } else {
                failed += 1;
            }
        }
        println!("\ntest result: {passed} passed; {failed} failed (restart processes)\n");
        if failed > 0 {
            std::process::exit(101);
        }
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !done() {
            assert!(Instant::now() < end, "not in 30 s: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The pipe of one test run. The folder's name is random.
    fn pipe_name(dir: &Path) -> String {
        let run = dir.file_name().unwrap().to_string_lossy();
        format!(r"\\.\pipe\626labs-restart-test-{run}")
    }

    /// Whether the process with this id has ended. The test holds the old
    /// process open, so its id stays its own.
    fn ended(id: u32, wait_ms: u32) -> bool {
        // SAFETY: the call takes three numbers.
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, id) };
        if handle.is_null() {
            return true;
        }
        // SAFETY: the handle is open, with the right to wait, and closed here.
        unsafe {
            let ended = WaitForSingleObject(handle, wait_ms) == WAIT_OBJECT_0;
            CloseHandle(handle);
            ended
        }
    }

    /// The old process: it restarts itself, holds much and the pipe's name,
    /// and ends a while later.
    fn restarting() -> ! {
        let dir = PathBuf::from(std::env::var_os(RESTART_DIR).unwrap());
        let me = std::env::current_exe().unwrap();
        // Before any other thread exists.
        std::env::set_var(OLD_ID, std::process::id().to_string());
        wall::spawn_again(&me).unwrap();
        for _ in 0..HELD {
            // SAFETY: an event with no name and no owner. Never closed here:
            // the system closes it when this process ends.
            unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        }
        // Taken last, as the Agent takes a new one for each Terminal that
        // connects. In every run here the system closed the pipe of the
        // hand-over first and this one much later, so a new process that
        // waits only for that pipe finds the name still taken.
        let _server = pipe::transport::Server::bind(&pipe_name(&dir), &me).unwrap();
        // Long enough that a new process which did not wait would be seen.
        std::thread::sleep(Duration::from_millis(700));
        fs::write(dir.join("old-ending"), "").unwrap();
        std::process::exit(0);
    }

    /// The new process, started with the arguments of a restart. It writes
    /// down what it found, then stays until the test says go.
    fn restarted(args: &[OsString]) -> ! {
        let dir = PathBuf::from(std::env::var_os(RESTART_DIR).unwrap());
        let old: u32 = std::env::var(OLD_ID).unwrap().parse().unwrap();
        let args: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        wall::wait_for_old(&args);
        // First, with no wait: the old process has ended or it has not.
        let old_ended = ended(old, 0);
        let old_ending = dir.join("old-ending").exists();
        // Once, with no second try: the name is free or it is not.
        let me = std::env::current_exe().unwrap();
        let bound = pipe::transport::Server::bind(&pipe_name(&dir), &me);
        let found = format!(
            "args {}\nold_ending {old_ending}\nold_ended {old_ended}\nbound {}\npid {}\n",
            args[1..].join(" "),
            bound.is_ok(),
            std::process::id(),
        );
        fs::write(dir.join("new.part"), found).unwrap();
        fs::rename(dir.join("new.part"), dir.join("new")).unwrap();
        let end = Instant::now() + Duration::from_secs(40);
        while !dir.join("go").exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::process::exit(0);
    }

    fn restart_hands_over() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let mut old = Command::new(std::env::current_exe().unwrap())
            .arg(RESTARTING)
            .env(RESTART_DIR, dir)
            .spawn()
            .unwrap();
        until("the new process has looked", || dir.join("new").exists());
        let found = fs::read_to_string(dir.join("new")).unwrap();
        let (found, new) = found.trim_end().rsplit_once("\npid ").unwrap();
        assert_eq!(
            found.lines().collect::<Vec<_>>(),
            [
                "args --after-restart --autostart --show-status",
                "old_ending true",
                "old_ended true",
                "bound true",
            ]
        );
        assert!(old.wait().unwrap().success());
        fs::write(dir.join("go"), "").unwrap();
        let new: u32 = new.parse().unwrap();
        assert!(ended(new, 30_000), "the new process did not end");
    }
}
