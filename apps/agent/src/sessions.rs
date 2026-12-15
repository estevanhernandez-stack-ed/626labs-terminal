//! Remote Control sessions (Remote Control spec, PR 1): the Agent starts
//! `claude remote-control --spawn session` in a repo, in a console window of
//! its own, inside a Job Object that ends it when the Agent quits.
//!
//! Only a click in the Agent window starts a session. No Lab command reaches
//! this module. Every argument is fixed or picked from a list; no shell runs.
//! `sessions.json` keeps the last starts with the repo and session names and
//! times, never a path or any session text.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::actions::plain_path;
use crate::activity_log::{ActivityLog, Event};
use crate::approval_history::now_ms;
use crate::policy::{PathKind, Policy, Refusal};

/// The permission modes the window offers. `bypassPermissions` and
/// `dontAsk` are never offered (spec decision 3).
pub const MODES: [&str; 4] = ["default", "acceptEdits", "plan", "auto"];
/// Sessions running at once.
pub const MAX_RUNNING: usize = 4;
/// Starts kept in sessions.json.
pub const KEEP: usize = 20;
const FILE: &str = "sessions.json";
const NAME_MAX: usize = 48;

/// Why a start was refused. The text goes to the window as plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartError {
    Folder(Refusal),
    NotARepo,
    NoClaude,
    BadMode,
    BadName,
    TooMany,
    Launch(String),
}

impl StartError {
    pub fn reason(&self) -> String {
        match self {
            Self::Folder(r) => r.reason().to_owned(),
            Self::NotARepo => "that folder is not a git repo".to_owned(),
            Self::NoClaude => "Claude Code is not installed for this user".to_owned(),
            Self::BadMode => "that permission mode is not offered".to_owned(),
            Self::BadName => "the session name has characters that are not allowed".to_owned(),
            Self::TooMany => format!("{MAX_RUNNING} sessions are already running; stop one first"),
            Self::Launch(e) => format!("Claude Code did not start: {e}"),
        }
    }
}

/// The folder for a session: inside an allowed folder (the openFile path
/// checks, links resolved) and holding `.git` (a folder, or a file in a git
/// worktree). Checked before any process starts.
pub fn check_folder(policy: &Policy, raw: &str) -> Result<PathBuf, StartError> {
    let folder = policy
        .check_path(raw, PathKind::Folder)
        .map_err(StartError::Folder)?;
    if folder.join(".git").exists() {
        // The plain form: it becomes the console's working folder.
        Ok(plain_path(&folder))
    } else {
        Err(StartError::NotARepo)
    }
}

/// The git repos an allowed folder holds: the folder itself and the folders
/// one level down, as plain paths (no `\\?\` prefix, which [`check_folder`]
/// refuses), for the picker.
pub fn repos_in(policy: &Policy) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in &policy.allowed_folders {
        let Ok(root) = fs::canonicalize(root) else {
            continue;
        };
        let root = plain_path(&root);
        if root.join(".git").exists() {
            out.push(root.clone());
        }
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            // A link is skipped: its target may sit outside the allowed folder.
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir && p.join(".git").exists() {
                out.push(p);
            }
        }
    }
    out.sort_by_key(|p| p.file_name().map(|n| n.to_ascii_lowercase()));
    out.dedup();
    out
}

/// `claude.exe` as a full path: the user's install first, then each
/// absolute folder on PATH. A relative PATH entry (`.`, `bin`) is skipped,
/// so a `claude.exe` in the repo folder never runs.
pub fn find_claude(user_profile: &Path, path_var: Option<OsString>) -> Option<PathBuf> {
    let own = user_profile.join(".local").join("bin").join("claude.exe");
    if own.is_file() {
        return Some(own);
    }
    let path_var = path_var?;
    std::env::split_paths(&path_var)
        .filter(|d| d.is_absolute())
        .map(|d| d.join("claude.exe"))
        .find(|p| p.is_file())
}

/// Letters, digits, `-` and `_`, 1 to 48 of them.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= NAME_MAX
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// `<repo>-<hhmm>`, with every other character in the repo name made `-`.
pub fn session_name(repo: &str, hhmm: &str) -> String {
    let mut base: String = repo
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let base_max = NAME_MAX - hhmm.len() - 1;
    base.truncate(base_max);
    let base = base.trim_matches('-');
    let base = if base.is_empty() { "session" } else { base };
    format!("{base}-{hhmm}")
}

/// The arguments after `claude.exe`. Fixed words, the checked name and a
/// mode from [`MODES`].
pub fn args(name: &str, mode: &str) -> Result<Vec<String>, StartError> {
    if !MODES.contains(&mode) {
        return Err(StartError::BadMode);
    }
    if !valid_name(name) {
        return Err(StartError::BadName);
    }
    Ok([
        "remote-control",
        "--spawn",
        "session",
        "--name",
        name,
        "--permission-mode",
        mode,
    ]
    .map(str::to_owned)
    .to_vec())
}

/// The Windows command line: the exe quoted, then the arguments. Arguments
/// are refused if they would need quoting, so no argument can split or
/// join another.
pub fn command_line(exe: &Path, args: &[String]) -> Result<String, StartError> {
    let exe = exe.to_string_lossy();
    if exe.contains('"') {
        return Err(StartError::Launch(
            "the Claude Code path has a quote".to_owned(),
        ));
    }
    let mut line = format!("\"{exe}\"");
    for a in args {
        let safe = !a.is_empty()
            && a.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_/.:".contains(c));
        if !safe {
            return Err(StartError::BadName);
        }
        line.push(' ');
        line.push_str(a);
    }
    Ok(line)
}

/// A started process.
pub trait Running: Send {
    fn pid(&self) -> u32;
    /// The exit code once the process has ended.
    fn exit_code(&mut self) -> Option<i64>;
    fn kill(&mut self);
}

/// Starts a process in its own console. The real one is [`job::JobLauncher`].
pub trait Launch: Send + Sync {
    fn launch(&self, exe: &Path, args: &[String], dir: &Path) -> io::Result<Box<dyn Running>>;
}

/// One start in sessions.json.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: u64,
    pub repo: String,
    pub name: String,
    pub mode: String,
    pub started_at_ms: u64,
    pub ended_at_ms: Option<u64>,
    pub exit_code: Option<i64>,
}

/// A session for the Sessions view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    #[serde(flatten)]
    pub record: Record,
    pub running: bool,
}

struct Live {
    id: u64,
    process: Box<dyn Running>,
}

/// The sessions this Agent started.
pub struct Sessions {
    home: PathBuf,
    launcher: Box<dyn Launch>,
    state: Mutex<State>,
    log: Option<std::sync::Arc<ActivityLog>>,
}

struct State {
    records: Vec<Record>,
    live: Vec<Live>,
}

impl Sessions {
    /// Reads sessions.json. A start still open there ended with the last
    /// run of the Agent (its job ended it): it is closed now, with no code.
    pub fn new(home: PathBuf, launcher: Box<dyn Launch>) -> Self {
        let mut records = load(&home);
        let now = now_ms();
        for r in records.iter_mut().filter(|r| r.ended_at_ms.is_none()) {
            r.ended_at_ms = Some(now);
        }
        let s = Self {
            home,
            launcher,
            state: Mutex::new(State {
                records,
                live: Vec::new(),
            }),
            log: None,
        };
        s.save();
        s
    }

    /// Records starts and ends in the activity log (names only).
    pub fn with_log(mut self, log: std::sync::Arc<ActivityLog>) -> Self {
        self.log = Some(log);
        self
    }

    fn record_ended(&self, ended: Vec<(String, i64)>) {
        if ended.is_empty() {
            return;
        }
        self.save();
        if let Some(log) = &self.log {
            for (name, code) in ended {
                log.record(&Event::SessionEnded(name, Some(code)));
            }
        }
    }

    /// Starts a session after every check passes. `hhmm` names it.
    pub fn start(
        &self,
        policy: &Policy,
        raw_folder: &str,
        mode: &str,
        claude: Option<&Path>,
        hhmm: &str,
    ) -> Result<View, StartError> {
        let folder = check_folder(policy, raw_folder)?;
        let repo = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = session_name(&repo, hhmm);
        let args = args(&name, mode)?;
        let claude = claude.ok_or(StartError::NoClaude)?;
        command_line(claude, &args)?;
        let mut st = self.state.lock().unwrap();
        let ended = reap(&mut st);
        if st.live.len() >= MAX_RUNNING {
            drop(st);
            self.record_ended(ended);
            return Err(StartError::TooMany);
        }
        let process = self
            .launcher
            .launch(claude, &args, &folder)
            .map_err(|e| StartError::Launch(e.to_string()))?;
        let id = st.records.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        let record = Record {
            id,
            repo,
            name,
            mode: mode.to_owned(),
            started_at_ms: now_ms(),
            ended_at_ms: None,
            exit_code: None,
        };
        st.records.push(record.clone());
        let over = st.records.len().saturating_sub(KEEP);
        st.records.drain(..over);
        st.live.push(Live { id, process });
        drop(st);
        self.record_ended(ended);
        self.save();
        if let Some(log) = &self.log {
            log.record(&Event::SessionStarted(record.name.clone()));
        }
        Ok(View {
            record,
            running: true,
        })
    }

    /// Newest first. Ended processes are noticed here.
    pub fn list(&self) -> Vec<View> {
        let mut st = self.state.lock().unwrap();
        let ended = reap(&mut st);
        let live: Vec<u64> = st.live.iter().map(|l| l.id).collect();
        let views = st
            .records
            .iter()
            .rev()
            .map(|r| View {
                record: r.clone(),
                running: live.contains(&r.id),
            })
            .collect();
        drop(st);
        self.record_ended(ended);
        views
    }

    pub fn running(&self) -> usize {
        let mut st = self.state.lock().unwrap();
        let ended = reap(&mut st);
        let n = st.live.len();
        drop(st);
        self.record_ended(ended);
        n
    }

    /// Ends one session. False when it is not running.
    pub fn stop(&self, id: u64) -> bool {
        let mut st = self.state.lock().unwrap();
        let Some(i) = st.live.iter().position(|l| l.id == id) else {
            return false;
        };
        st.live[i].process.kill();
        let ended = reap(&mut st);
        drop(st);
        self.record_ended(ended);
        true
    }

    pub fn stop_all(&self) {
        let mut st = self.state.lock().unwrap();
        for l in st.live.iter_mut() {
            l.process.kill();
        }
        let ended = reap(&mut st);
        drop(st);
        self.record_ended(ended);
    }

    fn save(&self) {
        let records = self.state.lock().unwrap().records.clone();
        let _ = save(&self.home, &records);
    }
}

/// Moves ended processes out of `live` and closes their records. Returns
/// the names and exit codes of those that ended.
fn reap(st: &mut State) -> Vec<(String, i64)> {
    let mut ended = Vec::new();
    st.live.retain_mut(|l| match l.process.exit_code() {
        Some(code) => {
            ended.push((l.id, code));
            false
        }
        None => true,
    });
    let now = now_ms();
    let mut out = Vec::new();
    for (id, code) in ended {
        if let Some(r) = st.records.iter_mut().find(|r| r.id == id) {
            r.ended_at_ms = Some(now);
            r.exit_code = Some(code);
            out.push((r.name.clone(), code));
        }
    }
    out
}

fn load(home: &Path) -> Vec<Record> {
    fs::read(home.join(FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save(home: &Path, records: &[Record]) -> io::Result<()> {
    fs::create_dir_all(home)?;
    let tmp = home.join(format!("{FILE}.tmp"));
    fs::write(&tmp, serde_json::to_vec_pretty(records)?)?;
    fs::rename(tmp, home.join(FILE))
}

/// Local time as `HHMM`, for session names.
#[cfg(not(windows))]
pub fn local_hhmm() -> String {
    "0000".to_owned()
}

/// Local time as `HHMM`, for session names.
#[cfg(windows)]
pub fn local_hhmm() -> String {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: GetLocalTime fills the struct it is given.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!("{:02}{:02}", t.wHour, t.wMinute)
}

#[cfg(windows)]
pub mod job {
    //! The real launcher: `CreateProcessW` with no standard handles (so the
    //! child's terminal is its new console; Rust's `Command` always passes
    //! the parent's handles, and `claude` then exits with "Workspace not
    //! trusted"), started suspended, put in a Job Object that kills every
    //! member when the Agent's handle to it closes, then resumed.

    use super::{command_line, Launch, Running};
    use std::io;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, GetExitCodeProcess, ResumeThread, TerminateProcess, WaitForSingleObject,
        CREATE_NEW_CONSOLE, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION,
        STARTUPINFOW,
    };

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().chain(Some(0)).collect()
    }

    /// One job for the Agent's life. The handle closes when the Agent
    /// exits, even after a crash, and Windows ends every session in it.
    pub struct JobLauncher {
        job: HANDLE,
    }

    // SAFETY: a job handle may be used from any thread.
    unsafe impl Send for JobLauncher {}
    unsafe impl Sync for JobLauncher {}

    impl JobLauncher {
        pub fn new() -> io::Result<Self> {
            // SAFETY: plain Win32 calls; the struct is zeroed then set.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    let e = io::Error::last_os_error();
                    CloseHandle(job);
                    return Err(e);
                }
                Ok(Self { job })
            }
        }
    }

    impl Drop for JobLauncher {
        fn drop(&mut self) {
            // SAFETY: the handle is ours; closing it ends the sessions.
            unsafe { CloseHandle(self.job) };
        }
    }

    struct Process {
        handle: HANDLE,
        pid: u32,
        code: Option<i64>,
    }

    // SAFETY: a process handle may be used from any thread.
    unsafe impl Send for Process {}

    impl Running for Process {
        fn pid(&self) -> u32 {
            self.pid
        }

        fn exit_code(&mut self) -> Option<i64> {
            if self.code.is_none() {
                // SAFETY: the handle is ours and open.
                unsafe {
                    if WaitForSingleObject(self.handle, 0) == WAIT_OBJECT_0 {
                        let mut code = 0u32;
                        GetExitCodeProcess(self.handle, &mut code);
                        self.code = Some(i64::from(code as i32));
                    }
                }
            }
            self.code
        }

        fn kill(&mut self) {
            if self.code.is_none() {
                // SAFETY: the handle is ours; the wait lets the exit land.
                unsafe {
                    TerminateProcess(self.handle, 1);
                    WaitForSingleObject(self.handle, 5_000);
                }
            }
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            // SAFETY: the handle is ours.
            unsafe { CloseHandle(self.handle) };
        }
    }

    impl Launch for JobLauncher {
        fn launch(&self, exe: &Path, args: &[String], dir: &Path) -> io::Result<Box<dyn Running>> {
            let line = command_line(exe, args)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.reason()))?;
            let app = wide(exe.as_os_str());
            let mut cmd = wide(line.as_ref());
            let dir = wide(dir.as_os_str());
            // SAFETY: every pointer is to a NUL-terminated UTF-16 buffer or a
            // zeroed struct that lives through the call. No STARTF_USESTDHANDLES.
            unsafe {
                let mut si: STARTUPINFOW = std::mem::zeroed();
                si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
                let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
                let ok = CreateProcessW(
                    app.as_ptr(),
                    cmd.as_mut_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                    CREATE_NEW_CONSOLE | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
                    std::ptr::null(),
                    dir.as_ptr(),
                    &si,
                    &mut pi,
                );
                if ok == 0 {
                    return Err(io::Error::last_os_error());
                }
                if AssignProcessToJobObject(self.job, pi.hProcess) == 0 {
                    // Never let it run outside the job.
                    let e = io::Error::last_os_error();
                    TerminateProcess(pi.hProcess, 1);
                    CloseHandle(pi.hThread);
                    CloseHandle(pi.hProcess);
                    return Err(e);
                }
                ResumeThread(pi.hThread);
                CloseHandle(pi.hThread);
                Ok(Box::new(Process {
                    handle: pi.hProcess,
                    pid: pi.dwProcessId,
                    code: None,
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[derive(Default)]
    struct FakeState {
        launched: Vec<(PathBuf, Vec<String>, PathBuf)>,
        ended: Vec<u32>,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<FakeState>>, Arc<AtomicU32>);

    struct FakeProcess {
        pid: u32,
        state: Arc<Mutex<FakeState>>,
    }

    impl Running for FakeProcess {
        fn pid(&self) -> u32 {
            self.pid
        }
        fn exit_code(&mut self) -> Option<i64> {
            self.state
                .lock()
                .unwrap()
                .ended
                .contains(&self.pid)
                .then_some(0)
        }
        fn kill(&mut self) {
            self.state.lock().unwrap().ended.push(self.pid);
        }
    }

    impl Launch for Fake {
        fn launch(&self, exe: &Path, args: &[String], dir: &Path) -> io::Result<Box<dyn Running>> {
            let pid = self.1.fetch_add(1, Ordering::SeqCst) + 100;
            self.0
                .lock()
                .unwrap()
                .launched
                .push((exe.into(), args.to_vec(), dir.into()));
            Ok(Box::new(FakeProcess {
                pid,
                state: self.0.clone(),
            }))
        }
    }

    struct Setup {
        _dir: tempfile::TempDir,
        root: PathBuf,
        home: PathBuf,
        policy: Policy,
        fake: Fake,
        sessions: Sessions,
        claude: PathBuf,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let root = plain_path(&fs::canonicalize(dir.path()).unwrap()).join("Projects");
        fs::create_dir_all(root.join("repo-a").join(".git")).unwrap();
        fs::create_dir_all(root.join("plain")).unwrap();
        let home = root.parent().unwrap().join("home");
        let mut policy = Policy::default_for(&root);
        policy.allowed_folders = vec![root.clone()];
        let fake = Fake::default();
        let sessions = Sessions::new(home.clone(), Box::new(fake.clone()));
        Setup {
            claude: root.parent().unwrap().join("claude.exe"),
            _dir: dir,
            root,
            home,
            policy,
            fake,
            sessions,
        }
    }

    fn start(s: &Setup, folder: &Path, mode: &str) -> Result<View, StartError> {
        s.sessions.start(
            &s.policy,
            &folder.display().to_string(),
            mode,
            Some(&s.claude),
            "0942",
        )
    }

    #[test]
    fn a_session_starts_in_the_repo_with_fixed_arguments() {
        let s = setup();
        let v = start(&s, &s.root.join("repo-a"), "default").unwrap();
        assert_eq!(v.record.name, "repo-a-0942");
        assert!(v.running);
        let launched = s.fake.0.lock().unwrap().launched.clone();
        assert_eq!(launched.len(), 1);
        let (exe, args, dir) = &launched[0];
        assert_eq!(exe, &s.claude);
        assert_eq!(dir, &s.root.join("repo-a"));
        assert_eq!(
            args,
            &[
                "remote-control",
                "--spawn",
                "session",
                "--name",
                "repo-a-0942",
                "--permission-mode",
                "default"
            ]
        );
    }

    #[test]
    fn bad_folders_are_refused_before_anything_starts() {
        let s = setup();
        let outside = s.root.parent().unwrap().join("elsewhere");
        fs::create_dir_all(outside.join(".git")).unwrap();
        let cases = [
            (outside.display().to_string(), "outside"),
            (s.root.join("plain").display().to_string(), "no .git"),
            (r"\\server\share\repo".to_owned(), "network"),
            (r"\\?\C:\Users".to_owned(), "verbatim"),
            (s.root.join("missing").display().to_string(), "missing"),
        ];
        for (raw, why) in cases {
            let r = s
                .sessions
                .start(&s.policy, &raw, "default", Some(&s.claude), "0942");
            assert!(r.is_err(), "{why}: {r:?}");
        }
        assert!(s.fake.0.lock().unwrap().launched.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_that_leads_outside_is_refused() {
        let s = setup();
        let outside = s.root.parent().unwrap().join("elsewhere");
        fs::create_dir_all(outside.join(".git")).unwrap();
        let link = s.root.join("sneaky");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .output()
            .unwrap();
        assert!(made.status.success());
        let r = start(&s, &link, "default");
        assert_eq!(r, Err(StartError::Folder(Refusal::ResolvesOutside)));
        assert!(s.fake.0.lock().unwrap().launched.is_empty());
        // The picker skips the junction too.
        assert!(!repos_in(&s.policy).contains(&link));
    }

    #[test]
    fn only_offered_modes_and_clean_names_pass() {
        let s = setup();
        for mode in ["bypassPermissions", "dontAsk", "", "default --x"] {
            assert_eq!(
                start(&s, &s.root.join("repo-a"), mode),
                Err(StartError::BadMode),
                "{mode}"
            );
        }
        assert!(s.fake.0.lock().unwrap().launched.is_empty());
        assert!(valid_name("repo-a_0942"));
        for bad in ["", "a b", "a;b", "a\"b", "a&b", &"x".repeat(49)] {
            assert!(!valid_name(bad), "{bad}");
        }
        assert_eq!(session_name("my repo (old)", "0942"), "my-repo--old-0942");
        assert_eq!(session_name("é", "0942"), "session-0942");
        assert!(valid_name(&session_name(&"r".repeat(200), "0942")));
    }

    #[test]
    fn the_command_line_quotes_the_exe_and_refuses_any_argument_that_needs_quotes() {
        let exe = Path::new(r"C:\Users\A B\.local\bin\claude.exe");
        let a = args("repo-0942", "plan").unwrap();
        assert_eq!(
            command_line(exe, &a).unwrap(),
            "\"C:\\Users\\A B\\.local\\bin\\claude.exe\" remote-control --spawn session --name repo-0942 --permission-mode plan"
        );
        for bad in ["a b", "a\"b", "", "a&b", "a|b", "a^b"] {
            assert!(command_line(exe, &[bad.to_owned()]).is_err(), "{bad}");
        }
        assert!(command_line(Path::new("C:\\a\"b\\claude.exe"), &a).is_err());
    }

    #[test]
    fn a_fifth_running_session_is_refused() {
        let s = setup();
        for _ in 0..MAX_RUNNING {
            start(&s, &s.root.join("repo-a"), "default").unwrap();
        }
        assert_eq!(
            start(&s, &s.root.join("repo-a"), "default"),
            Err(StartError::TooMany)
        );
        let id = s.sessions.list()[0].record.id;
        assert!(s.sessions.stop(id));
        assert!(start(&s, &s.root.join("repo-a"), "default").is_ok());
    }

    #[test]
    fn stop_and_stop_all_end_sessions_and_record_it() {
        let s = setup();
        let a = start(&s, &s.root.join("repo-a"), "default").unwrap();
        start(&s, &s.root.join("repo-a"), "plan").unwrap();
        assert!(s.sessions.stop(a.record.id));
        assert!(!s.sessions.stop(a.record.id));
        assert_eq!(s.sessions.running(), 1);
        s.sessions.stop_all();
        assert_eq!(s.sessions.running(), 0);
        let list = s.sessions.list();
        assert!(list
            .iter()
            .all(|v| !v.running && v.record.ended_at_ms.is_some()));
    }

    #[test]
    fn sessions_json_keeps_names_and_never_a_path() {
        let s = setup();
        start(&s, &s.root.join("repo-a"), "default").unwrap();
        let text = fs::read_to_string(s.home.join(FILE)).unwrap();
        assert!(text.contains("\"repo\": \"repo-a\""), "{text}");
        assert!(text.contains("\"startedAtMs\""), "{text}");
        assert!(!text.contains(&*s.root.display().to_string()), "{text}");
        assert!(!text.contains('\\'), "{text}");
        // A restart closes what the last run left open: its job ended it.
        let again = Sessions::new(s.home.clone(), Box::new(Fake::default()));
        let list = again.list();
        assert_eq!(list.len(), 1);
        assert!(!list[0].running);
        assert!(list[0].record.ended_at_ms.is_some());
    }

    #[test]
    fn starts_and_ends_reach_the_log_by_name_only() {
        let s = setup();
        let logs = s.root.parent().unwrap().join("logs");
        let log = Arc::new(ActivityLog::new(&logs, 1 << 20, 2));
        let sessions = Sessions::new(s.home.clone(), Box::new(s.fake.clone())).with_log(log);
        let v = sessions
            .start(
                &s.policy,
                &s.root.join("repo-a").display().to_string(),
                "plan",
                Some(&s.claude),
                "0942",
            )
            .unwrap();
        sessions.stop(v.record.id);
        let text: String = fs::read_dir(&logs)
            .unwrap()
            .flatten()
            .map(|e| fs::read_to_string(e.path()).unwrap())
            .collect();
        assert!(text.contains("session started repo-a-0942"), "{text}");
        assert!(text.contains("session ended repo-a-0942 0"), "{text}");
        assert!(!text.contains("Projects"), "{text}");
    }

    #[test]
    fn only_the_last_twenty_starts_are_kept() {
        let s = setup();
        for _ in 0..(KEEP + 5) {
            let v = start(&s, &s.root.join("repo-a"), "default").unwrap();
            s.sessions.stop(v.record.id);
        }
        let list = s.sessions.list();
        assert_eq!(list.len(), KEEP);
        assert_eq!(list[0].record.id, (KEEP + 5) as u64);
    }

    #[test]
    fn no_claude_means_no_start() {
        let s = setup();
        let r = s.sessions.start(
            &s.policy,
            &s.root.join("repo-a").display().to_string(),
            "default",
            None,
            "0942",
        );
        assert_eq!(r, Err(StartError::NoClaude));
    }

    #[test]
    fn claude_is_found_in_the_user_install_or_an_absolute_path_folder_only() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("profile");
        let on_path = dir.path().join("tools");
        fs::create_dir_all(&on_path).unwrap();
        fs::write(on_path.join("claude.exe"), "x").unwrap();
        let path = std::env::join_paths([PathBuf::from("."), on_path.clone()]).unwrap();
        assert_eq!(
            find_claude(&profile, Some(path)),
            Some(on_path.join("claude.exe"))
        );
        let own = profile.join(".local").join("bin");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("claude.exe"), "x").unwrap();
        assert_eq!(find_claude(&profile, None), Some(own.join("claude.exe")));
        // A relative PATH entry is never searched.
        let rel = std::env::join_paths([PathBuf::from("tools")]).unwrap();
        assert_eq!(find_claude(&dir.path().join("nobody"), Some(rel)), None);
    }

    #[test]
    fn the_picker_lists_repos_one_level_down() {
        let s = setup();
        fs::create_dir_all(s.root.join("deep").join("inner").join(".git")).unwrap();
        let names: Vec<String> = repos_in(&s.policy)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["repo-a"]);
    }

    /// The real launcher: a process in the job, its exit code, and Stop.
    #[cfg(windows)]
    #[test]
    fn the_job_launcher_runs_waits_and_kills() {
        let launcher = job::JobLauncher::new().unwrap();
        let cmd = PathBuf::from(std::env::var("ComSpec").unwrap());
        let dir = std::env::temp_dir();
        let mut quick = launcher
            .launch(&cmd, &["/c".into(), "exit".into(), "3".into()], &dir)
            .unwrap();
        let t = std::time::Instant::now();
        while quick.exit_code().is_none() && t.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(quick.exit_code(), Some(3));
        let mut slow = launcher
            .launch(
                &cmd,
                &[
                    "/c".into(),
                    "ping".into(),
                    "-n".into(),
                    "30".into(),
                    "127.0.0.1".into(),
                ],
                &dir,
            )
            .unwrap();
        assert_eq!(slow.exit_code(), None);
        slow.kill();
        assert!(slow.exit_code().is_some());
    }

    /// Closing the job (the Agent quitting) ends what is still running.
    #[cfg(windows)]
    #[test]
    fn dropping_the_launcher_ends_its_sessions() {
        let launcher = job::JobLauncher::new().unwrap();
        let cmd = PathBuf::from(std::env::var("ComSpec").unwrap());
        let mut slow = launcher
            .launch(
                &cmd,
                &[
                    "/c".into(),
                    "ping".into(),
                    "-n".into(),
                    "30".into(),
                    "127.0.0.1".into(),
                ],
                &std::env::temp_dir(),
            )
            .unwrap();
        drop(launcher);
        let t = std::time::Instant::now();
        while slow.exit_code().is_none() && t.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(slow.exit_code().is_some());
    }
}
