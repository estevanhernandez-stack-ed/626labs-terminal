//! Remote Control sessions (Remote Control spec, PR 1): the Agent starts
//! `claude remote-control --spawn session` in a repo, in a console window of
//! its own, inside a Job Object that ends it when the Agent quits. On macOS
//! there is no console and no job: `sessions_unix.rs` has that launcher.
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
        line.push(' ');
        if safe {
            line.push_str(a);
        } else if quotable_path(a) {
            // A path the Agent built (the settings file): quoted whole.
            line.push('"');
            line.push_str(a);
            line.push('"');
        } else {
            return Err(StartError::BadName);
        }
    }
    Ok(line)
}

/// An absolute path that quoting keeps as one argument: no quote, no
/// control character, no trailing backslash (it would escape the closing
/// quote), not a network or device path.
fn quotable_path(a: &str) -> bool {
    let b = a.as_bytes();
    b.len() > 3
        && b[0].is_ascii_alphabetic()
        && &b[1..3] == b":\\"
        && !a.ends_with('\\')
        && !a.chars().any(|c| c == '"' || c.is_control())
}

/// A started process.
pub trait Running: Send {
    fn pid(&self) -> u32;
    /// The exit code once the process has ended.
    fn exit_code(&mut self) -> Option<i64>;
    fn kill(&mut self);
    /// Asks it to end and does not wait, so that stopping all of them takes
    /// one grace time and not one each. [`Self::kill`] still follows.
    #[cfg(unix)]
    fn end_soon(&mut self) {}
}

/// Starts a process in its own console. The real one is [`job::JobLauncher`].
pub trait Launch: Send + Sync {
    /// `env` is added to the Agent's own environment for the child.
    fn launch(
        &self,
        exe: &Path,
        args: &[String],
        dir: &Path,
        env: &[(String, String)],
    ) -> io::Result<Box<dyn Running>>;
}

/// The folder for session settings files under the Agent home.
pub const SETTINGS_DIR: &str = "sessions";

/// The settings file for one session: a single `Stop` hook in exec form
/// (no shell) that runs this Agent in hook mode with the session id.
/// With `--settings`, Remote Control stops turning auto-compact on for the
/// session, so the file turns it back on.
pub fn hook_settings(agent_exe: &Path, id: u64) -> serde_json::Value {
    serde_json::json!({
        "autoCompactEnabled": true,
        "hooks": {
            "Stop": [{
                "hooks": [{
                    "type": "command",
                    "command": agent_exe.to_string_lossy(),
                    "args": [crate::session_inbox::FLAG, id.to_string()],
                    "timeout": 10
                }]
            }]
        }
    })
}

/// A new session token: 32 random bytes as hex.
fn new_token() -> io::Result<String> {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Equal in time that does not depend on where the strings differ.
fn same_token(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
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
    /// Started with "Send replies as reports".
    #[serde(default)]
    pub reports: bool,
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
    /// Only for a session that sends replies as reports. Never on disk.
    token: Option<String>,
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
        // Settings files from the last run belong to ended sessions.
        let _ = fs::remove_dir_all(home.join(SETTINGS_DIR));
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

    fn record_ended(&self, ended: Vec<(u64, String, i64)>) {
        if ended.is_empty() {
            return;
        }
        self.save();
        for (id, name, code) in ended {
            let _ = fs::remove_dir_all(self.settings_dir(id));
            if let Some(log) = &self.log {
                log.record(&Event::SessionEnded(name, Some(code)));
            }
        }
    }

    fn settings_dir(&self, id: u64) -> PathBuf {
        self.home.join(SETTINGS_DIR).join(id.to_string())
    }

    /// The session name when `id` is running and `token` is its token.
    pub fn check_drop(&self, id: u64, token: &str) -> Option<String> {
        let st = self.state.lock().unwrap();
        let live = st.live.iter().find(|l| l.id == id)?;
        let ok = live.token.as_deref().is_some_and(|t| same_token(t, token));
        ok.then(|| {
            st.records
                .iter()
                .find(|r| r.id == id)
                .map(|r| r.name.clone())
        })?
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
        self.start_with(policy, raw_folder, mode, claude, hhmm, None)
    }

    /// [`Self::start`], and with `report_hook` (this Agent's exe) the
    /// session sends each reply back as a report: a new token, a settings
    /// file with the Stop hook, and `--settings` on the command line.
    pub fn start_with(
        &self,
        policy: &Policy,
        raw_folder: &str,
        mode: &str,
        claude: Option<&Path>,
        hhmm: &str,
        report_hook: Option<&Path>,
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
        let id = st.records.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        let mut args = args;
        let mut env = Vec::new();
        let mut token = None;
        if let Some(exe) = report_hook {
            let fail = |e: io::Error| StartError::Launch(e.to_string());
            let t = new_token().map_err(fail)?;
            let dir = self.settings_dir(id);
            crate::files::make_dir(&dir).map_err(fail)?;
            let file = dir.join("settings.json");
            let body = serde_json::to_vec_pretty(&hook_settings(exe, id)).map_err(io::Error::other);
            crate::files::write(&file, body.map_err(fail)?).map_err(fail)?;
            args.push("--settings".to_owned());
            args.push(file.to_string_lossy().into_owned());
            env.push((crate::session_inbox::TOKEN_ENV.to_owned(), t.clone()));
            token = Some(t);
        }
        let process = match self.launcher.launch(claude, &args, &folder, &env) {
            Ok(p) => p,
            Err(e) => {
                let _ = fs::remove_dir_all(self.settings_dir(id));
                return Err(StartError::Launch(e.to_string()));
            }
        };
        let record = Record {
            id,
            repo,
            name,
            mode: mode.to_owned(),
            started_at_ms: now_ms(),
            ended_at_ms: None,
            exit_code: None,
            reports: token.is_some(),
        };
        st.records.push(record.clone());
        let over = st.records.len().saturating_sub(KEEP);
        st.records.drain(..over);
        st.live.push(Live { id, process, token });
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
        #[cfg(unix)]
        st.live.iter_mut().for_each(|l| l.process.end_soon());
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
/// the ids, names and exit codes of those that ended.
fn reap(st: &mut State) -> Vec<(u64, String, i64)> {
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
            out.push((id, r.name.clone(), code));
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
    crate::files::make_dir(home)?;
    let tmp = home.join(format!("{FILE}.tmp"));
    crate::files::write(&tmp, serde_json::to_vec_pretty(records)?)?;
    fs::rename(tmp, home.join(FILE))
}

/// Local time as `HHMM`, for session names.
#[cfg(unix)]
pub fn local_hhmm() -> String {
    // SAFETY: `localtime_r` fills the struct it is given.
    let t = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut t);
        t
    };
    format!("{:02}{:02}", t.tm_hour, t.tm_min)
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
        STARTF_USESHOWWINDOW, STARTUPINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().chain(Some(0)).collect()
    }

    /// The Agent's environment plus `extra`, as a sorted UTF-16 block.
    /// `None` (inherit as is) when there is nothing to add.
    pub(super) fn env_block(extra: &[(String, String)]) -> Option<Vec<u16>> {
        use std::os::windows::ffi::OsStrExt;
        if extra.is_empty() {
            return None;
        }
        let mut vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = std::env::vars_os()
            .filter(|(k, _)| !extra.iter().any(|(e, _)| k.eq_ignore_ascii_case(e)))
            .collect();
        vars.extend(extra.iter().map(|(k, v)| (k.into(), v.into())));
        vars.sort_by_key(|(k, _)| k.to_ascii_uppercase());
        let mut block = Vec::new();
        for (k, v) in vars {
            block.extend(k.encode_wide());
            block.push(u16::from(b'='));
            block.extend(v.encode_wide());
            block.push(0);
        }
        block.push(0);
        Some(block)
    }

    /// One job for the Agent's life. The handle closes when the Agent
    /// exits, even after a crash, and Windows ends every session in it.
    pub struct JobLauncher {
        job: HANDLE,
        /// The console does not show. Only a test asks for that.
        unseen: bool,
    }

    // SAFETY: a job handle may be used from any thread.
    unsafe impl Send for JobLauncher {}
    unsafe impl Sync for JobLauncher {}

    /// What `CreateProcessW` is told about the console's window. A session's
    /// console shows: the person answers `claude` in it. A test's console
    /// does not, so a run of the tests opens no window on the desktop of
    /// whoever runs it. No standard handles in either case.
    pub(super) fn startup(unseen: bool) -> STARTUPINFOW {
        // SAFETY: all zero is the empty value of this plain struct.
        let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        if unseen {
            si.dwFlags = STARTF_USESHOWWINDOW;
            si.wShowWindow = SW_HIDE as u16;
        }
        si
    }

    impl JobLauncher {
        pub fn new() -> io::Result<Self> {
            Self::make(false)
        }

        /// For a test: the same start in a console that does not show.
        #[cfg(test)]
        pub fn unseen() -> io::Result<Self> {
            Self::make(true)
        }

        fn make(unseen: bool) -> io::Result<Self> {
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
                Ok(Self { job, unseen })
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
        fn launch(
            &self,
            exe: &Path,
            args: &[String],
            dir: &Path,
            env: &[(String, String)],
        ) -> io::Result<Box<dyn Running>> {
            let block = env_block(env);
            let line = command_line(exe, args)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.reason()))?;
            let app = wide(exe.as_os_str());
            let mut cmd = wide(line.as_ref());
            let dir = wide(dir.as_os_str());
            // SAFETY: every pointer is to a NUL-terminated UTF-16 buffer or a
            // zeroed struct that lives through the call. No STARTF_USESTDHANDLES.
            unsafe {
                let si = startup(self.unseen);
                let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
                let ok = CreateProcessW(
                    app.as_ptr(),
                    cmd.as_mut_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                    CREATE_NEW_CONSOLE | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
                    block
                        .as_ref()
                        .map_or(std::ptr::null(), |b| b.as_ptr().cast()),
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
        envs: Vec<Vec<(String, String)>>,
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
        fn launch(
            &self,
            exe: &Path,
            args: &[String],
            dir: &Path,
            env: &[(String, String)],
        ) -> io::Result<Box<dyn Running>> {
            let pid = self.1.fetch_add(1, Ordering::SeqCst) + 100;
            let mut st = self.0.lock().unwrap();
            st.launched.push((exe.into(), args.to_vec(), dir.into()));
            st.envs.push(env.to_vec());
            drop(st);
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
    fn only_a_plain_absolute_path_is_quoted() {
        let exe = Path::new(r"C:\c.exe");
        let ok = r"C:\Users\A B\.626labs\agent\sessions\3\settings.json";
        assert_eq!(
            command_line(exe, &["--settings".into(), ok.into()]).unwrap(),
            format!("\"C:\\c.exe\" --settings \"{ok}\"")
        );
        for bad in [
            "C:\\a\\",
            "C:\\a\"b",
            "\\\\server\\share\\x",
            "\\\\?\\C:\\x",
            "relative\\x",
            "C:\\a\nb",
        ] {
            assert!(command_line(exe, &[bad.to_owned()]).is_err(), "{bad}");
        }
    }

    fn start_reports(s: &Setup) -> View {
        s.sessions
            .start_with(
                &s.policy,
                &s.root.join("repo-a").display().to_string(),
                "default",
                Some(&s.claude),
                "0942",
                Some(Path::new(r"C:\Agent\agent.exe")),
            )
            .unwrap()
    }

    #[test]
    fn replies_as_reports_add_a_hook_file_and_a_token_in_the_environment() {
        let s = setup();
        let v = start_reports(&s);
        assert!(v.record.reports);
        let st = s.fake.0.lock().unwrap();
        let args = &st.launched[0].1;
        let file = s
            .home
            .join("sessions")
            .join(v.record.id.to_string())
            .join("settings.json");
        assert_eq!(
            &args[args.len() - 2..],
            ["--settings".to_owned(), file.display().to_string()]
        );
        let env = &st.envs[0];
        assert_eq!(env.len(), 1);
        assert_eq!(env[0].0, "AGENT_REPORT_TOKEN");
        let token = env[0].1.clone();
        assert_eq!(token.len(), 64);
        drop(st);
        let body = fs::read_to_string(&file).unwrap();
        assert!(!body.contains(&token), "the token is never on disk");
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            json,
            hook_settings(Path::new(r"C:\Agent\agent.exe"), v.record.id)
        );
        let hook = &json["hooks"]["Stop"][0]["hooks"][0];
        assert_eq!(
            hook["args"],
            serde_json::json!(["--session-report", v.record.id.to_string()])
        );
        assert_eq!(json["autoCompactEnabled"], true);
        let saved = fs::read_to_string(s.home.join(FILE)).unwrap();
        assert!(!saved.contains(&token));
        assert_eq!(
            s.sessions.check_drop(v.record.id, &token),
            Some(v.record.name.clone())
        );
    }

    #[test]
    fn a_drop_passes_only_with_the_running_sessions_own_token() {
        let s = setup();
        let a = start_reports(&s);
        let b = start_reports(&s);
        let plain = start(&s, &s.root.join("repo-a"), "default").unwrap();
        let tok = |i: usize| s.fake.0.lock().unwrap().envs[i][0].1.clone();
        let (ta, tb) = (tok(0), tok(1));
        assert!(
            s.fake.0.lock().unwrap().envs[2].is_empty(),
            "no token when off"
        );
        assert_eq!(
            s.sessions.check_drop(a.record.id, &tb),
            None,
            "another session's token"
        );
        assert_eq!(s.sessions.check_drop(a.record.id, ""), None);
        assert_eq!(s.sessions.check_drop(99, &ta), None, "unknown id");
        assert_eq!(
            s.sessions.check_drop(plain.record.id, ""),
            None,
            "a session with the switch off"
        );
        assert!(s.sessions.check_drop(b.record.id, &tb).is_some());
        assert!(s.sessions.stop(a.record.id));
        assert_eq!(
            s.sessions.check_drop(a.record.id, &ta),
            None,
            "an ended session"
        );
        assert!(
            !s.home
                .join("sessions")
                .join(a.record.id.to_string())
                .exists(),
            "its file is removed"
        );
        assert!(s
            .home
            .join("sessions")
            .join(b.record.id.to_string())
            .exists());
    }

    #[test]
    fn settings_files_from_the_last_run_are_removed_at_start() {
        let s = setup();
        start_reports(&s);
        assert!(s.home.join("sessions").exists());
        let _again = Sessions::new(s.home.clone(), Box::new(Fake::default()));
        assert!(!s.home.join("sessions").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_leads_outside_is_refused() {
        let s = setup();
        let outside = s.root.parent().unwrap().join("elsewhere");
        fs::create_dir_all(outside.join(".git")).unwrap();
        let link = s.root.join("sneaky");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let r = start(&s, &link, "default");
        assert_eq!(r, Err(StartError::Folder(Refusal::ResolvesOutside)));
        assert!(s.fake.0.lock().unwrap().launched.is_empty());
        // The picker skips the link too.
        assert!(!repos_in(&s.policy).contains(&link));
    }

    #[cfg(unix)]
    #[test]
    fn a_git_worktree_counts_and_a_mac_path_is_checked_on_its_text() {
        let s = setup();
        let tree = s.root.join("tree");
        fs::create_dir_all(&tree).unwrap();
        fs::write(tree.join(".git"), "gitdir: ../repo-a/.git/worktrees/tree\n").unwrap();
        assert!(start(&s, &tree, "default").is_ok());
        let root = s.root.display().to_string();
        for (raw, why) in [
            (format!("{root}/repo-a/../repo-a"), Refusal::ParentReference),
            ("repo-a".to_owned(), Refusal::NotAbsolute),
            (format!("/{root}/repo-a"), Refusal::NetworkPath),
            ("/dev".to_owned(), Refusal::DevicePath),
        ] {
            let r = s
                .sessions
                .start(&s.policy, &raw, "default", Some(&s.claude), "0942");
            assert_eq!(r, Err(StartError::Folder(why)), "{raw}");
        }
        assert_eq!(s.fake.0.lock().unwrap().launched.len(), 1);
    }

    /// The hook is in exec form, so the bundle's path with its spaces is one
    /// value, with no quote and no shell.
    #[cfg(unix)]
    #[test]
    fn the_hook_names_the_bundled_agent_by_its_whole_path() {
        let agent = "/Applications/Terminal 626.app/Contents/Helpers/\
                     626 Labs Agent.app/Contents/MacOS/agent";
        let json = hook_settings(Path::new(agent), 7);
        let hook = &json["hooks"]["Stop"][0]["hooks"][0];
        assert_eq!(hook["command"], agent);
        assert_eq!(hook["args"], serde_json::json!(["--session-report", "7"]));
        assert_eq!(hook["type"], "command");
    }

    #[cfg(unix)]
    #[test]
    fn the_name_takes_the_local_time() {
        let t = local_hhmm();
        assert_eq!(t.len(), 4, "{t}");
        let n: u32 = t.parse().unwrap();
        assert!(n / 100 < 24 && n % 100 < 60, "{t}");
    }

    #[test]
    fn tokens_are_new_each_time_and_compared_whole() {
        assert_ne!(new_token().unwrap(), new_token().unwrap());
        assert!(same_token("abc", "abc"));
        assert!(!same_token("abc", "abd"));
        assert!(!same_token("abc", "ab"));
    }

    #[cfg(windows)]
    #[test]
    fn the_environment_block_adds_the_token_and_keeps_the_rest() {
        assert!(job::env_block(&[]).is_none());
        let block = job::env_block(&[("AGENT_REPORT_TOKEN".into(), "abc".into())]).unwrap();
        let text = String::from_utf16_lossy(&block);
        assert!(text.ends_with("\0\0"));
        let vars: Vec<&str> = text.split('\0').filter(|v| !v.is_empty()).collect();
        assert!(vars.contains(&"AGENT_REPORT_TOKEN=abc"));
        assert!(vars
            .iter()
            .any(|v| v.to_ascii_uppercase().starts_with("PATH=")));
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

    /// A session's console shows, and a test's console does not: a run of
    /// the tests opens no window. Before, each run opened three, and where
    /// Windows Terminal is the console host each one was a window with an
    /// error line that took the keyboard.
    #[cfg(windows)]
    #[test]
    fn only_a_test_starts_a_console_that_does_not_show() {
        use windows_sys::Win32::System::Threading::{STARTF_USESHOWWINDOW, STARTF_USESTDHANDLES};
        let shown = job::startup(false);
        assert_eq!(shown.cb as usize, std::mem::size_of_val(&shown));
        assert_eq!(shown.dwFlags, 0);
        let unseen = job::startup(true);
        assert_eq!(unseen.cb, shown.cb);
        assert_eq!(unseen.dwFlags, STARTF_USESHOWWINDOW);
        assert_eq!(unseen.wShowWindow, 0, "SW_HIDE");
        for si in [shown, unseen] {
            assert_eq!(si.dwFlags & STARTF_USESTDHANDLES, 0);
            assert!(si.hStdInput.is_null() && si.hStdOutput.is_null());
            assert!(si.hStdError.is_null());
        }
        // The product makes the launcher whose console shows. The other one
        // exists in a test build only, and every test that starts a real
        // process uses it.
        let text: String = include_str!("sessions.rs")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let (product, tests) = text.split_once("#[cfg(test)]modtests{").unwrap();
        assert!(product.contains("pubfnnew()->io::Result<Self>{Self::make(false)}"));
        assert!(product.contains("#[cfg(test)]pubfnunseen()->io::Result<Self>{Self::make(true)}"));
        assert_eq!(product.matches("Self::make(").count(), 2);
        assert_eq!(product.matches("letsi=startup(self.unseen);").count(), 1);
        assert_eq!(product.matches("STARTUPINFOW=").count(), 1);
        let shown_one = ["JobLauncher", "::new()"].concat();
        assert_eq!(tests.matches(&shown_one).count(), 0);
        let unseen_one = ["job::JobLauncher", "::unseen().unwrap()"].concat();
        assert_eq!(tests.matches(&unseen_one).count(), 2);
        let lib: String = include_str!("lib.rs")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        assert_eq!(lib.matches(&shown_one).count(), 1);
        assert!(!lib.contains("unseen"));
    }

    /// The real launcher: a process in the job, its exit code, and Stop.
    #[cfg(windows)]
    #[test]
    fn the_job_launcher_runs_waits_and_kills() {
        let launcher = job::JobLauncher::unseen().unwrap();
        let cmd = PathBuf::from(std::env::var("ComSpec").unwrap());
        let dir = std::env::temp_dir();
        let mut quick = launcher
            .launch(&cmd, &["/c".into(), "exit".into(), "3".into()], &dir, &[])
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
                &[],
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
        let launcher = job::JobLauncher::unseen().unwrap();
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
                &[],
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
