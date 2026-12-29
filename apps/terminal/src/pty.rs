//! Shells on ConPTY, or on a Unix pty, through portable-pty. A tab is one
//! shell. Output goes to the window as the `pty-output` event; input is only
//! what the person types.
//!
//! On Unix a shell starts as a login shell, because an app started from
//! Finder has no shell PATH. Closing a tab ends the shell and its process
//! group before the pty's writer is dropped: the writer of portable-pty
//! sends a new line and an end of input as it goes, which would run a half
//! typed line in a shell that still lives.

use crate::folder::check_folder;
use crate::host::Host;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
#[cfg(unix)]
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

#[derive(Clone, Serialize)]
struct Exited {
    id: u32,
}

#[derive(Clone, Serialize)]
pub struct Spawned {
    pub id: u32,
    pub folder: String,
    pub host: Host,
}

#[derive(Clone, Serialize)]
struct Output {
    id: u32,
    data: String,
}

struct Tab {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
}

#[derive(Default)]
pub struct Sessions {
    next: Mutex<u32>,
    tabs: Mutex<HashMap<u32, Tab>>,
    /// Each tab's stage token and the hook settings file (`stage.rs`).
    pub(crate) stage: crate::stage::Stage,
    /// The start files of each result tab, kept while its shell lives.
    #[cfg(unix)]
    inits: Mutex<HashMap<u32, crate::shell_report::unix::InitDir>>,
}

/// One shell this machine has. `id` is the only thing the window may send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shell {
    pub id: &'static str,
    pub label: &'static str,
    pub path: PathBuf,
}

#[derive(Clone, Serialize)]
pub struct ShellInfo {
    pub id: &'static str,
    pub label: &'static str,
}

/// Lists the shells found on this machine, in picker order: zsh and bash in
/// `bin` (`/bin`), then fish and PowerShell 7 in the first folder that has
/// them: `extra` (where Homebrew and installers put programs), then the
/// absolute folders of `path`. The caller passes the folders and PATH.
#[cfg(unix)]
pub fn list_shells(bin: &Path, extra: &[&Path], path: Option<&str>) -> Vec<Shell> {
    let mut out = Vec::new();
    for (id, label) in [("zsh", "zsh"), ("bash", "bash")] {
        let file = bin.join(id);
        if file.is_file() {
            out.push(Shell {
                id,
                label,
                path: file,
            });
        }
    }
    let on_path = path
        .into_iter()
        .flat_map(|p| p.split(':'))
        .map(Path::new)
        .filter(|d| d.is_absolute());
    let folders: Vec<&Path> = extra.iter().copied().chain(on_path).collect();
    for (id, label) in [("fish", "fish"), ("pwsh", "PowerShell 7")] {
        if let Some(file) = folders.iter().map(|d| d.join(id)).find(|f| f.is_file()) {
            out.push(Shell {
                id,
                label,
                path: file,
            });
        }
    }
    out
}

/// Puts the default shell first, where the picker and a tab with no shell id
/// take it: the person's login shell (the `SHELL` value) when its real file
/// is one of the list's, else zsh, else the list stays as it is.
#[cfg(unix)]
fn default_first(mut shells: Vec<Shell>, login: Option<&str>) -> Vec<Shell> {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    let login = login
        .map(Path::new)
        .filter(|p| p.is_absolute())
        .and_then(real);
    let at = login
        .and_then(|l| {
            shells
                .iter()
                .position(|s| real(&s.path).as_ref() == Some(&l))
        })
        .or_else(|| shells.iter().position(|s| s.id == "zsh"));
    if let Some(at) = at {
        let shell = shells.remove(at);
        shells.insert(0, shell);
    }
    shells
}

/// Lists the shells found on this machine, in picker order: PowerShell 7
/// (pwsh.exe on PATH, else under ProgramFiles), Windows PowerShell, Command
/// Prompt. The caller passes the PATH, ProgramFiles and SystemRoot values.
#[cfg(windows)]
pub fn list_shells(
    path: Option<&str>,
    program_files: Option<&str>,
    system_root: Option<&str>,
) -> Vec<Shell> {
    let mut out = Vec::new();
    let mut pwsh: Option<PathBuf> = None;
    if let Some(path) = path {
        for dir in path.split(';').filter(|d| !d.is_empty()) {
            let candidate = Path::new(dir).join("pwsh.exe");
            if candidate.is_file() {
                pwsh = Some(candidate);
                break;
            }
        }
    }
    if pwsh.is_none() {
        if let Some(pf) = program_files {
            let candidate = Path::new(pf).join("PowerShell").join("7").join("pwsh.exe");
            if candidate.is_file() {
                pwsh = Some(candidate);
            }
        }
    }
    if let Some(path) = pwsh {
        out.push(Shell {
            id: "pwsh",
            label: "PowerShell 7",
            path,
        });
    }
    if let Some(root) = system_root {
        let sys = Path::new(root).join("System32");
        let ps = sys
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if ps.is_file() {
            out.push(Shell {
                id: "powershell",
                label: "Windows PowerShell",
                path: ps,
            });
        }
        let cmd = sys.join("cmd.exe");
        if cmd.is_file() {
            out.push(Shell {
                id: "cmd",
                label: "Command Prompt",
                path: cmd,
            });
        }
    }
    out
}

#[cfg(unix)]
pub(crate) fn shells_here() -> Vec<Shell> {
    let shells = list_shells(
        Path::new("/bin"),
        &[Path::new("/opt/homebrew/bin"), Path::new("/usr/local/bin")],
        std::env::var("PATH").ok().as_deref(),
    );
    default_first(shells, std::env::var("SHELL").ok().as_deref())
}

#[cfg(windows)]
pub(crate) fn shells_here() -> Vec<Shell> {
    list_shells(
        std::env::var("PATH").ok().as_deref(),
        std::env::var("ProgramFiles").ok().as_deref(),
        std::env::var("SystemRoot").ok().as_deref(),
    )
}

pub fn shell_infos() -> Vec<ShellInfo> {
    shells_here()
        .into_iter()
        .map(|s| ShellInfo {
            id: s.id,
            label: s.label,
        })
        .collect()
}

#[cfg(windows)]
const LAST_SHELL: &str = "powershell.exe";
#[cfg(unix)]
const LAST_SHELL: &str = "/bin/zsh";

/// Picks a shell by id from the list only; no id means the first one found.
/// With nothing found it falls back to [`LAST_SHELL`].
fn pick_shell(shells: &[Shell], id: Option<&str>) -> Result<PathBuf, String> {
    match id {
        Some(id) => shells
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.path.clone())
            .ok_or_else(|| "unknown shell".to_owned()),
        None => Ok(shells
            .first()
            .map(|s| s.path.clone())
            .unwrap_or_else(|| PathBuf::from(LAST_SHELL))),
    }
}

/// The shell an approved or timed command runs in. The recipe quoting rule
/// holds only in PowerShell (a text value is a single-quoted literal), so
/// cmd never runs one: PowerShell 7 first, then Windows PowerShell, else
/// `None` and the caller refuses the request.
///
/// On Unix it is zsh, else bash, never fish or PowerShell 7.
pub fn pick_approval_shell(shells: &[Shell]) -> Option<&'static str> {
    #[cfg(windows)]
    let order = ["pwsh", "powershell"];
    #[cfg(unix)]
    let order = ["zsh", "bash"];
    order
        .into_iter()
        .find(|want| shells.iter().any(|s| s.id == *want))
}

/// The extra arguments of an approval or timed tab's shell, by its id. In an
/// interactive zsh a `#` starts no comment: it would run what a reader of the
/// bar takes for one. bash and PowerShell read it as a comment.
pub fn approval_args(shell: &str) -> Vec<OsString> {
    match shell {
        "zsh" => ["-o", "INTERACTIVE_COMMENTS"].map(OsString::from).to_vec(),
        _ => Vec::new(),
    }
}

/// [`pick_approval_shell`] for the shells on this machine.
pub fn approval_shell_here() -> Option<&'static str> {
    pick_approval_shell(&shells_here())
}

/// The folder a tab starts in: a checked folder, else the user profile.
fn start_folder(folder: Option<&str>) -> Result<PathBuf, String> {
    match folder {
        Some(raw) => check_folder(raw).map_err(|r| r.message().to_owned()),
        None => std::env::var_os(crate::folder::PROFILE_VAR)
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .ok_or_else(|| "no user profile folder".to_owned()),
    }
}

/// Reads a tab's output and sends it on as text, until the shell's end or a
/// receiver that is gone. A character cut by a read waits for the next one.
pub(crate) fn read_chunks<R: Read>(mut reader: R, tx: std::sync::mpsc::Sender<String>) {
    let mut raw = [0u8; 8192];
    let mut pending: Vec<u8> = Vec::new();
    loop {
        match reader.read(&mut raw) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                pending.extend_from_slice(&raw[..n]);
                let data = decode_chunk(&mut pending);
                if !data.is_empty() && tx.send(data).is_err() {
                    break;
                }
            }
        }
    }
}

/// Splits bytes into the longest valid UTF-8 prefix, lossy where bytes are
/// bad, and the incomplete tail of a character cut by the chunk edge.
fn decode_chunk(buf: &mut Vec<u8>) -> String {
    let mut out = String::new();
    loop {
        match std::str::from_utf8(buf) {
            Ok(s) => {
                out.push_str(s);
                buf.clear();
                return out;
            }
            Err(e) => {
                let good = e.valid_up_to();
                out.push_str(&String::from_utf8_lossy(&buf[..good]));
                match e.error_len() {
                    Some(n) => {
                        out.push('\u{fffd}');
                        buf.drain(..good + n);
                    }
                    None => {
                        buf.drain(..good);
                        return out;
                    }
                }
            }
        }
    }
}

/// The name a program in a tab reads to learn which terminal it is in. A
/// mod or a script tests for this text, so it does not change.
pub const TERM_PROGRAM: &str = "626labs-terminal";

/// What a tab says about its terminal, by the names that programs look
/// for. `COLORTERM` says 24-bit colour: xterm.js draws it, and the console
/// host passes it on.
const TERMINAL_NAMES: [(&str, &str); 3] = [
    ("TERM_PROGRAM", TERM_PROGRAM),
    ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION")),
    ("COLORTERM", "truecolor"),
];

/// Names that say "this is a Windows Terminal session". A Terminal that
/// was started from a Windows Terminal tab has them, and its own tabs are
/// not such a session.
const OTHER_TERMINAL_NAMES: [&str; 2] = ["WT_SESSION", "WT_PROFILE_ID"];

/// A tab names its own terminal and no other one.
fn name_the_terminal(cmd: &mut CommandBuilder) {
    for name in OTHER_TERMINAL_NAMES {
        cmd.env_remove(name);
    }
    for (name, value) in TERMINAL_NAMES {
        cmd.env(name, value);
    }
}

/// Names of macOS terminals. A program that sees one takes the tab for that
/// terminal.
#[cfg(unix)]
const UNIX_OTHER_TERMINAL_NAMES: [&str; 5] = [
    "TERM_SESSION_ID",
    "ITERM_SESSION_ID",
    "ITERM_PROFILE",
    "LC_TERMINAL",
    "LC_TERMINAL_VERSION",
];

/// What a Unix pty needs and ConPTY does not: the kind of terminal, and a
/// UTF-8 locale when the Terminal has none (an app started from Finder).
#[cfg(unix)]
fn unix_environment(cmd: &mut CommandBuilder) {
    for name in UNIX_OTHER_TERMINAL_NAMES {
        cmd.env_remove(name);
    }
    cmd.env("TERM", "xterm-256color");
    if cmd.get_env("LANG").is_none() && cmd.get_env("LC_ALL").is_none() {
        cmd.env("LANG", "en_US.UTF-8");
    }
}

/// The argument that makes a shell a login shell. It comes first: PowerShell
/// takes `-Login` in no other place.
#[cfg(unix)]
fn login_arg(shell: &Path) -> &'static str {
    if shell.file_name().is_some_and(|name| name == "pwsh") {
        "-Login"
    } else {
        "-l"
    }
}

/// The shell process for a tab. `args` is empty for every tab but one that
/// reports its result (`shell_report::shell_args`). `env` is added to the
/// Terminal's own environment: the `mdv` command's variables (`mdv.rs`).
fn shell_command(
    shell: &Path,
    dir: &Path,
    args: &[OsString],
    env: &[(OsString, OsString)],
) -> CommandBuilder {
    let mut cmd = CommandBuilder::new(shell);
    // A bash result tab takes `--init-file`, which a login shell ignores; the
    // file reads the login files itself (shell_report.bash).
    #[cfg(unix)]
    if !args.iter().any(|a| a == "--init-file") {
        cmd.arg(login_arg(shell));
    }
    cmd.args(args);
    cmd.cwd(dir);
    name_the_terminal(&mut cmd);
    #[cfg(unix)]
    unix_environment(&mut cmd);
    for (name, value) in env {
        cmd.env(name, value);
    }
    cmd
}

/// Set in a tab opened while broadcast mode is on. It is a hint for the
/// programs in the tab and for its prompt, not a guard: the mask is the
/// guard.
const ON_AIR: &str = "LABS_ON_AIR";
/// Claude Code then leaves the working folder out of its start screen.
const HIDE_CWD: &str = "CLAUDE_CODE_HIDE_CWD";

/// [`shell_command`] with what broadcast mode at the tab's start adds. A tab
/// keeps it for its life. Off air, `ON_AIR` of the Terminal's own start is
/// taken away and `HIDE_CWD` stays as the person has it.
fn tab_command(
    shell: &Path,
    dir: &Path,
    args: &[OsString],
    env: &[(OsString, OsString)],
    on_air: bool,
) -> CommandBuilder {
    let mut cmd = shell_command(shell, dir, args, env);
    // The stage names are this tab's own or none: one from the Terminal's own
    // start is taken away (`stage.rs`).
    for name in [crate::stage::TOKEN_VAR, crate::stage::SETTINGS_VAR] {
        if !env.iter().any(|(n, _)| n == name) {
            cmd.env_remove(name);
        }
    }
    if on_air {
        cmd.env(ON_AIR, "1");
        cmd.env(HIDE_CWD, "1");
    } else {
        cmd.env_remove(ON_AIR);
    }
    cmd
}

/// The arguments of a tab: a PowerShell tab opened on air with none of its
/// own gets the init that sets the short prompt (`shell_report.ps1`).
fn tab_args(shell: &Path, args: &[OsString], on_air: bool) -> Vec<OsString> {
    let powershell = shell
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s == "pwsh" || s == "powershell");
    if on_air && args.is_empty() && powershell {
        crate::shell_report::on_air_args()
    } else {
        args.to_vec()
    }
}

/// Ends the shells of closed tabs. The tabs are dropped after.
#[cfg(windows)]
fn end_tabs(tabs: impl IntoIterator<Item = Tab>) {
    for mut tab in tabs {
        let _ = tab.child.kill();
    }
}

/// How long a process group has to leave after SIGHUP.
#[cfg(unix)]
const HANGUP_WAIT: Duration = Duration::from_millis(500);

/// Sends a signal to a process group; 0 sends none and only asks. False when
/// no process of the group could be signalled.
#[cfg(unix)]
fn signal_group(group: libc::pid_t, signal: libc::c_int) -> bool {
    // SAFETY: the call takes two numbers and touches no memory.
    unsafe { libc::killpg(group, signal) == 0 }
}

/// Ends the shells of closed tabs, each with its process group and the group
/// of the job in front (a shell gives each job a group of its own): SIGHUP,
/// then SIGKILL to what still lives after [`HANGUP_WAIT`]. All tabs wait
/// together. The tabs are dropped after.
///
/// A shell that ended by itself was waited for, so its number can be another
/// process's by now: nothing is sent for such a tab.
#[cfg(unix)]
fn end_tabs(tabs: impl IntoIterator<Item = Tab>) {
    let mut tabs: Vec<Tab> = tabs.into_iter().collect();
    tabs.retain_mut(|tab| matches!(tab.child.try_wait(), Ok(None)));
    let mut groups: Vec<libc::pid_t> = tabs
        .iter()
        .flat_map(|tab| {
            let shell = tab
                .child
                .process_id()
                .and_then(|pid| libc::pid_t::try_from(pid).ok());
            [shell, tab.master.process_group_leader()]
        })
        .flatten()
        // 0 is our own group and 1 is the system's.
        .filter(|group| *group > 1)
        .collect();
    groups.sort_unstable();
    groups.dedup();
    for group in &groups {
        signal_group(*group, libc::SIGHUP);
    }
    let deadline = Instant::now() + HANGUP_WAIT;
    loop {
        // Waiting for a shell removes it, so it no longer counts as alive.
        for tab in &mut tabs {
            let _ = tab.child.try_wait();
        }
        groups.retain(|group| signal_group(*group, 0));
        if groups.is_empty() || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    for group in &groups {
        signal_group(*group, libc::SIGKILL);
    }
    // No wait without an end: the window is waiting for this.
    let deadline = Instant::now() + HANGUP_WAIT;
    while tabs
        .iter_mut()
        .any(|tab| matches!(tab.child.try_wait(), Ok(None)))
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
}

impl Sessions {
    /// `args` never comes from the window or the pipe: see `shell_command`.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        &self,
        app: AppHandle,
        owner: Option<&str>,
        folder: Option<String>,
        shell: Option<String>,
        args: &[OsString],
        cols: u16,
        rows: u16,
    ) -> Result<Spawned, String> {
        self.spawn_env(app, owner, folder, shell, args, &[], false, cols, rows)
    }

    /// [`Sessions::spawn`] for a tab that may report its result: `init` is
    /// what `shell_report` wrote for it, and `args` are its arguments, or the
    /// plain ones with no `init`.
    #[cfg(unix)]
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_with(
        &self,
        app: AppHandle,
        owner: Option<&str>,
        folder: Option<String>,
        shell: Option<String>,
        args: &[OsString],
        init: Option<crate::shell_report::unix::Init>,
        cols: u16,
        rows: u16,
    ) -> Result<Spawned, String> {
        let env = init.as_ref().map(|i| i.env.as_slice()).unwrap_or(&[]);
        let has_init = init.is_some();
        let spawned = self.spawn_env(app, owner, folder, shell, args, env, has_init, cols, rows)?;
        if let (Some(init), Ok(mut inits)) = (init, self.inits.lock()) {
            inits.insert(spawned.id, init.dir);
        }
        Ok(spawned)
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_env(
        &self,
        app: AppHandle,
        // The label of the tab's window: the one whose page asked. With
        // none it is the window that the person used last.
        owner: Option<&str>,
        folder: Option<String>,
        shell: Option<String>,
        args: &[OsString],
        env: &[(OsString, OsString)],
        // Whether `args` and `env` hold the start files of a result tab.
        #[cfg_attr(windows, allow(unused_variables))] has_init: bool,
        cols: u16,
        rows: u16,
    ) -> Result<Spawned, String> {
        let shell = pick_shell(&shells_here(), shell.as_deref())?;
        let dir = start_folder(folder.as_deref())?;
        // portable-pty asks for `conpty.dll` by name when the first console
        // opens: see dll.rs.
        crate::dll::limit()?;
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| e.to_string())?;
        let host = crate::host::seen();
        // The number comes first: the shell is told which tab it is in.
        let id = {
            let mut next = self.next.lock().map_err(|e| e.to_string())?;
            *next += 1;
            *next
        };
        // The tab's window, before its shell can print (`windows.rs`).
        if let Some(held) = app.try_state::<crate::windows::Windows>() {
            let label = owner
                .map(str::to_owned)
                .or_else(|| crate::windows::front(&app));
            if let Some(label) = label {
                held.own(id, &label);
            }
        }
        let mut set = crate::mdv::env_here(id);
        set.extend_from_slice(env);
        // The stage hook's token, and its settings file (`stage.rs`).
        set.extend(self.stage.tab_env(id));
        // Read once: the tab keeps what it started with.
        let mode = app.state::<crate::broadcast::Broadcast>().inner().clone();
        let on_air = mode.is_on();
        let args = tab_args(&shell, args, on_air);
        // A zsh or bash tab takes its short prompt from start files.
        #[cfg(unix)]
        let (args, short) = {
            let mut args = args;
            let name = shell.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let zdotdir = std::env::var_os("ZDOTDIR");
            let temp = std::env::temp_dir();
            let short = crate::shell_report::unix::on_air(name, on_air, has_init, &temp, zdotdir);
            if let Some(init) = &short {
                set.extend_from_slice(&init.env);
                // zsh takes its files from the environment; the caller's
                // arguments stay as they are.
                if name == "bash" {
                    args.extend_from_slice(&init.args);
                }
            }
            (args, short)
        };
        let cmd = tab_command(&shell, &dir, &args, &set, on_air);
        let child = pair.slave.spawn_command(cmd).map_err(|e| {
            self.stage.tokens.forget(id);
            e.to_string()
        })?;
        drop(pair.slave);
        let reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;

        self.tabs.lock().map_err(|e| e.to_string())?.insert(
            id,
            Tab {
                master: pair.master,
                writer,
                child,
            },
        );
        #[cfg(unix)]
        if let (Some(init), Ok(mut inits)) = (short, self.inits.lock()) {
            inits.insert(id, init.dir);
        }

        let watcher = app.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(300));
            let sessions = watcher.state::<Sessions>();
            let mut tabs = match sessions.tabs.lock() {
                Ok(t) => t,
                Err(_) => break,
            };
            match tabs.get_mut(&id) {
                None => break,
                Some(tab) => {
                    if matches!(tab.child.try_wait(), Ok(Some(_))) {
                        drop(tabs);
                        #[cfg(unix)]
                        sessions.forget_init(id);
                        sessions.stage.tokens.forget(id);
                        crate::windows::emit_tab(&watcher, id, "pty-exit", Exited { id });
                        break;
                    }
                }
            }
        });

        // One thread reads, one runs the output through broadcast mode's
        // mask (a quiet tab must still flush a held tail) and emits.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || read_chunks(reader, tx));
        std::thread::spawn(move || {
            crate::broadcast::pump(rx, mode, crate::broadcast::stream::Filter::new, |data| {
                crate::windows::emit_tab(&app, id, "pty-output", Output { id, data })
            });
        });
        Ok(Spawned {
            id,
            folder: dir.to_string_lossy().into_owned(),
            host,
        })
    }

    pub fn write(&self, id: u32, data: &[u8]) -> Result<(), String> {
        let mut tabs = self.tabs.lock().map_err(|e| e.to_string())?;
        let tab = tabs.get_mut(&id).ok_or("no such tab")?;
        tab.writer.write_all(data).map_err(|e| e.to_string())?;
        tab.writer.flush().map_err(|e| e.to_string())
    }

    /// The process of a tab's shell, for the smoke run (`smoke_mac.rs`).
    #[cfg(all(debug_assertions, target_os = "macos"))]
    pub fn smoke_pid(&self, id: u32) -> Option<u32> {
        self.tabs.lock().ok()?.get(&id)?.child.process_id()
    }

    pub fn resize(&self, id: u32, cols: u16, rows: u16) -> Result<(), String> {
        let tabs = self.tabs.lock().map_err(|e| e.to_string())?;
        let tab = tabs.get(&id).ok_or("no such tab")?;
        tab.master
            .resize(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| e.to_string())
    }

    /// Whether the tab still has its shell. A tab that the person closed
    /// has none.
    pub fn is_open(&self, id: u32) -> bool {
        self.tabs
            .lock()
            .map(|t| t.contains_key(&id))
            .unwrap_or(false)
    }

    pub fn kill(&self, id: u32) {
        if let Ok(mut tabs) = self.tabs.lock() {
            end_tabs(tabs.remove(&id));
        }
        self.stage.tokens.forget(id);
        #[cfg(unix)]
        self.forget_init(id);
    }

    /// Removes the start files of a tab whose shell is gone.
    #[cfg(unix)]
    fn forget_init(&self, id: u32) {
        if let Ok(mut inits) = self.inits.lock() {
            inits.remove(&id);
        }
    }

    pub fn kill_all(&self) {
        if let Ok(mut tabs) = self.tabs.lock() {
            end_tabs(tabs.drain().map(|(_, tab)| tab));
        }
        self.stage.tokens.forget_all();
        #[cfg(unix)]
        if let Ok(mut inits) = self.inits.lock() {
            inits.clear();
        }
    }
}

#[cfg(all(test, unix))]
mod unix_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use std::fs;

    #[cfg(windows)]
    fn fake_pwsh(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("pwsh.exe"), b"").unwrap();
    }

    #[cfg(windows)]
    fn fake_system(root: &Path) {
        let sys = root.join("System32");
        fs::create_dir_all(sys.join("WindowsPowerShell").join("v1.0")).unwrap();
        fs::write(
            sys.join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe"),
            b"",
        )
        .unwrap();
        fs::write(sys.join("cmd.exe"), b"").unwrap();
    }

    #[cfg(windows)]
    fn ids(shells: &[Shell]) -> Vec<&'static str> {
        shells.iter().map(|s| s.id).collect()
    }

    #[cfg(windows)]
    #[test]
    fn pwsh_on_path_wins_and_the_list_has_three() {
        let t = tempfile_dir("path");
        let bin = t.join("bin");
        fake_pwsh(&bin);
        let pf = t.join("pf");
        fake_pwsh(&pf.join("PowerShell").join("7"));
        let win = t.join("win");
        fake_system(&win);
        let path = format!("C:\\nowhere;{}", bin.display());
        let got = list_shells(
            Some(&path),
            Some(pf.to_str().unwrap()),
            Some(win.to_str().unwrap()),
        );
        assert_eq!(ids(&got), ["pwsh", "powershell", "cmd"]);
        assert_eq!(got[0].path, bin.join("pwsh.exe"));
        assert_eq!(got[0].label, "PowerShell 7");
    }

    #[cfg(windows)]
    #[test]
    fn pwsh_in_program_files_is_next() {
        let t = tempfile_dir("pf");
        let pf = t.join("pf");
        fake_pwsh(&pf.join("PowerShell").join("7"));
        let got = list_shells(Some("C:\\nowhere"), Some(pf.to_str().unwrap()), None);
        assert_eq!(ids(&got), ["pwsh"]);
        assert_eq!(
            got[0].path,
            pf.join("PowerShell").join("7").join("pwsh.exe")
        );
    }

    #[cfg(windows)]
    #[test]
    fn only_shells_that_exist_are_listed() {
        let t = tempfile_dir("none");
        let win = t.join("win");
        fake_system(&win);
        let got = list_shells(
            Some("C:\\nowhere"),
            Some(t.to_str().unwrap()),
            Some(win.to_str().unwrap()),
        );
        assert_eq!(ids(&got), ["powershell", "cmd"]);
        assert!(list_shells(None, None, None).is_empty());
        let empty = t.join("empty");
        fs::create_dir_all(&empty).unwrap();
        assert!(list_shells(None, None, Some(empty.to_str().unwrap())).is_empty());
    }

    fn shell(id: &'static str) -> Shell {
        Shell {
            id,
            label: "x",
            path: PathBuf::from(format!("C:\\x\\{id}.exe")),
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_approval_shell_is_pwsh_first_then_powershell() {
        let all = [shell("cmd"), shell("powershell"), shell("pwsh")];
        assert_eq!(pick_approval_shell(&all), Some("pwsh"));
        let no7 = [shell("cmd"), shell("powershell")];
        assert_eq!(pick_approval_shell(&no7), Some("powershell"));
    }

    #[test]
    fn the_approval_shell_is_never_cmd_and_an_empty_list_refuses() {
        assert_eq!(pick_approval_shell(&[shell("cmd")]), None);
        assert_eq!(pick_approval_shell(&[]), None);
    }

    #[test]
    fn the_shell_gets_what_the_tab_adds_to_the_environment() {
        let env = [
            (OsString::from("LABS_TERMINAL_TAB"), OsString::from("7")),
            (OsString::from("PATH"), OsString::from(r"C:\one;C:\two")),
        ];
        let cmd = shell_command(Path::new("cmd.exe"), &std::env::temp_dir(), &[], &env);
        assert_eq!(
            cmd.get_env("LABS_TERMINAL_TAB"),
            Some(std::ffi::OsStr::new("7"))
        );
        assert_eq!(
            cmd.get_env("PATH"),
            Some(std::ffi::OsStr::new(r"C:\one;C:\two"))
        );
        // With nothing added, the variable is not there (unless the test's
        // own environment has it).
        let plain = shell_command(Path::new("cmd.exe"), &std::env::temp_dir(), &[], &[]);
        assert_eq!(
            plain.get_env("LABS_TERMINAL_TAB").map(|v| v.to_owned()),
            std::env::var_os("LABS_TERMINAL_TAB")
        );
    }

    #[test]
    fn a_tab_tells_its_shell_which_terminal_it_is_in() {
        let cmd = shell_command(Path::new("cmd.exe"), &std::env::temp_dir(), &[], &[]);
        let get = |name: &str| cmd.get_env(name).and_then(|v| v.to_str());
        // The text that mods test for.
        assert_eq!(TERM_PROGRAM, "626labs-terminal");
        assert_eq!(get("TERM_PROGRAM"), Some("626labs-terminal"));
        assert_eq!(get("COLORTERM"), Some("truecolor"));
        // The Terminal's own version: three numbers.
        let version = get("TERM_PROGRAM_VERSION").expect("a version");
        assert_eq!(version, env!("CARGO_PKG_VERSION"));
        let parts: Vec<&str> = version.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.parse::<u32>().is_ok()));
    }

    /// The Terminal can start from another terminal's tab (Windows
    /// Terminal, VS Code). The tab then names its own terminal and not the
    /// one it came from.
    #[test]
    fn a_tab_does_not_pass_on_another_terminal_s_names() {
        let mut cmd = CommandBuilder::new("cmd.exe");
        cmd.env("WT_SESSION", "a session of Windows Terminal");
        cmd.env("WT_PROFILE_ID", "{a profile}");
        cmd.env("TERM_PROGRAM", "vscode");
        cmd.env("TERM_PROGRAM_VERSION", "1.99.0");
        cmd.env("COLORTERM", "8bit");
        cmd.env("KEPT", "as it was");
        name_the_terminal(&mut cmd);
        assert_eq!(cmd.get_env("WT_SESSION"), None);
        assert_eq!(cmd.get_env("WT_PROFILE_ID"), None);
        let get = |name: &str| cmd.get_env(name).and_then(|v| v.to_str());
        assert_eq!(get("TERM_PROGRAM"), Some("626labs-terminal"));
        assert_eq!(get("TERM_PROGRAM_VERSION"), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(get("COLORTERM"), Some("truecolor"));
        assert_eq!(get("KEPT"), Some("as it was"));

        // The real path, whatever started these tests.
        let real = shell_command(Path::new("cmd.exe"), &std::env::temp_dir(), &[], &[]);
        assert_eq!(real.get_env("WT_SESSION"), None);
        assert_eq!(real.get_env("WT_PROFILE_ID"), None);
    }

    /// Five names change. Every other variable reaches the shell as
    /// portable-pty gives it: the Terminal's own environment, with the
    /// values of now from the registry (PATH and the rest), so a new tab is
    /// not held to the Terminal's start.
    #[cfg(windows)]
    #[test]
    fn the_rest_of_the_environment_reaches_the_shell_unchanged() {
        let changed: Vec<String> = TERMINAL_NAMES
            .iter()
            .map(|(name, _)| *name)
            .chain(OTHER_TERMINAL_NAMES)
            .map(str::to_ascii_uppercase)
            .collect();
        assert_eq!(changed.len(), 5);
        let rest = |cmd: &CommandBuilder| -> Vec<(String, String)> {
            let mut all: Vec<(String, String)> = cmd
                .iter_full_env_as_str()
                .filter(|(name, _)| !changed.contains(&name.to_ascii_uppercase()))
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect();
            all.sort();
            all
        };
        let base = rest(&CommandBuilder::new("cmd.exe"));
        let ours = rest(&shell_command(
            Path::new("cmd.exe"),
            &std::env::temp_dir(),
            &[],
            &[],
        ));
        // Names alone go in a message: a value can be a secret.
        let names = |all: &[(String, String)]| -> Vec<String> {
            all.iter().map(|(name, _)| name.clone()).collect()
        };
        assert_eq!(names(&ours), names(&base));
        for (ours, base) in ours.iter().zip(&base) {
            assert!(ours.1 == base.1, "{} changed", ours.0);
        }
        // The shell finds its programs.
        assert!(ours
            .iter()
            .any(|(name, value)| { name.eq_ignore_ascii_case("PATH") && !value.is_empty() }));
    }

    /// What the tab adds comes last, so it is not lost, and the names of
    /// the terminal are no way to change it.
    #[test]
    fn the_names_of_the_terminal_leave_the_tab_s_own_variables() {
        let env = [
            (OsString::from("LABS_TERMINAL_TAB"), OsString::from("7")),
            (OsString::from("PATH"), OsString::from(r"C:\one;C:\two")),
        ];
        let cmd = shell_command(Path::new("cmd.exe"), &std::env::temp_dir(), &[], &env);
        let get = |name: &str| cmd.get_env(name).and_then(|v| v.to_str());
        assert_eq!(get("LABS_TERMINAL_TAB"), Some("7"));
        assert_eq!(get("PATH"), Some(r"C:\one;C:\two"));
        assert_eq!(get("TERM_PROGRAM"), Some("626labs-terminal"));
        for (name, _) in TERMINAL_NAMES {
            assert!(!OTHER_TERMINAL_NAMES.contains(&name));
            assert!(!["PATH", crate::mdv::TAB_VAR, crate::mdv::EXE_VAR].contains(&name));
        }
    }

    #[test]
    fn a_tab_opened_on_air_says_so() {
        let env = [(OsString::from("LABS_TERMINAL_TAB"), OsString::from("7"))];
        let cmd = tab_command(Path::new("cmd.exe"), &std::env::temp_dir(), &[], &env, true);
        let get = |name: &str| cmd.get_env(name).and_then(|v| v.to_str());
        assert!(get("LABS_ON_AIR") == Some("1"));
        assert!(get("CLAUDE_CODE_HIDE_CWD") == Some("1"));
        assert!(get("LABS_TERMINAL_TAB") == Some("7"));
        assert!(get("TERM_PROGRAM") == Some(TERM_PROGRAM));
    }

    /// Off air a tab gets none of the three: no variable and no short prompt.
    #[test]
    fn a_tab_opened_off_air_gets_nothing_of_it() {
        let cmd = tab_command(Path::new("cmd.exe"), &std::env::temp_dir(), &[], &[], false);
        assert!(cmd.get_env("LABS_ON_AIR").is_none());
        // The person's own value, or none. It is never printed.
        let theirs = shell_command(Path::new("cmd.exe"), &std::env::temp_dir(), &[], &[]);
        assert!(cmd.get_env("CLAUDE_CODE_HIDE_CWD") == theirs.get_env("CLAUDE_CODE_HIDE_CWD"));
        for shell in ["pwsh.exe", "powershell.exe", "cmd.exe", "zsh", "bash"] {
            assert!(tab_args(Path::new(shell), &[], false).is_empty(), "{shell}");
        }
    }

    /// On air or not, a tab gets its own stage token and, when the file was
    /// written, the path of the hook settings.
    #[test]
    fn a_tab_gets_its_stage_token_and_the_settings_path() {
        let profile = std::env::temp_dir().join(format!("626-pty-stage-{}", std::process::id()));
        std::fs::create_dir_all(&profile).unwrap();
        let stage = crate::stage::Stage::default();
        stage.start(Some(&profile), Some(&profile.join("terminal.exe")));
        let env = stage.tab_env(7);
        for on_air in [true, false] {
            let cmd = tab_command(
                Path::new("cmd.exe"),
                &std::env::temp_dir(),
                &[],
                &env,
                on_air,
            );
            let get = |name: &str| cmd.get_env(name).and_then(|v| v.to_str());
            assert!(get("LABS_STAGE_TOKEN").is_some_and(|t| stage.tokens.check(7, t)));
            assert!(get("LABS_STAGE_SETTINGS").is_some_and(|p| {
                let name = Path::new(p).file_name().and_then(|n| n.to_str());
                name.is_some_and(|n| n.starts_with("hooks-") && n.ends_with(".json"))
            }));
        }
        let _ = std::fs::remove_dir_all(&profile);
    }

    /// A tab that is given neither has neither, whatever the Terminal's own
    /// start had.
    #[test]
    fn a_tab_inherits_no_stage_name() {
        let cmd = tab_command(Path::new("cmd.exe"), &std::env::temp_dir(), &[], &[], false);
        assert!(cmd.get_env("LABS_STAGE_TOKEN").is_none());
        assert!(cmd.get_env("LABS_STAGE_SETTINGS").is_none());
    }

    /// A tab whose shell is killed has no token any more.
    #[test]
    fn a_killed_tab_s_token_is_forgotten() {
        let sessions = Sessions::default();
        let one = sessions.stage.tokens.issue(1);
        let two = sessions.stage.tokens.issue(2);
        sessions.kill(1);
        assert!(!sessions.stage.tokens.check(1, &one));
        assert!(sessions.stage.tokens.check(2, &two));
        sessions.kill_all();
        assert!(!sessions.stage.tokens.check(2, &two));
    }

    /// The shell that ends by itself, and one that could not start.
    #[test]
    fn a_tab_with_no_shell_keeps_no_token() {
        let source = include_str!("pty.rs");
        let source = source.split("mod tests {").next().unwrap();
        let packed: String = source.split_whitespace().collect();
        for once in [
            "sessions.stage.tokens.forget(id);crate::windows::emit_tab(&watcher,id,\"pty-exit\",Exited{id});",
            "spawn_command(cmd).map_err(|e|{self.stage.tokens.forget(id);e.to_string()})?;",
        ] {
            assert_eq!(packed.matches(once).count(), 1, "{once}");
        }
    }

    #[test]
    fn only_a_plain_powershell_tab_on_air_gets_the_prompt_init() {
        for shell in ["pwsh.exe", "powershell.exe", "pwsh"] {
            let got = tab_args(Path::new(shell), &[], true);
            assert!(got == crate::shell_report::on_air_args(), "{shell}");
        }
        for shell in ["cmd.exe", "zsh", "bash", "fish"] {
            assert!(tab_args(Path::new(shell), &[], true).is_empty(), "{shell}");
        }
        // A result tab's arguments already hold the init.
        let own = crate::shell_report::shell_args("00ff");
        assert!(tab_args(Path::new("pwsh.exe"), &own, true) == own);
    }

    /// The mode is read once, when the tab starts, and both helpers get it.
    #[test]
    fn a_new_tab_takes_the_mode_of_its_start() {
        let source = include_str!("pty.rs");
        let source = source.split("mod tests {").next().unwrap();
        let packed: String = source.split_whitespace().collect();
        for once in [
            "leton_air=mode.is_on();",
            "letargs=tab_args(&shell,args,on_air);",
            "letcmd=tab_command(&shell,&dir,&args,&set,on_air);",
        ] {
            assert_eq!(packed.matches(once).count(), 1, "{once}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_shell_is_picked_by_listed_id_only() {
        let shells = vec![Shell {
            id: "cmd",
            label: "Command Prompt",
            path: PathBuf::from("C:\\x\\cmd.exe"),
        }];
        assert_eq!(
            pick_shell(&shells, Some("cmd")),
            Ok(PathBuf::from("C:\\x\\cmd.exe"))
        );
        assert!(pick_shell(&shells, Some("pwsh")).is_err());
        assert!(pick_shell(&shells, Some("C:\\evil.exe")).is_err());
        assert_eq!(
            pick_shell(&shells, None),
            Ok(PathBuf::from("C:\\x\\cmd.exe"))
        );
        assert_eq!(pick_shell(&[], None), Ok(PathBuf::from("powershell.exe")));
    }

    #[test]
    fn a_character_cut_by_the_chunk_edge_waits_for_its_tail() {
        let bytes = "a\u{e9}".as_bytes(); // 61 c3 a9
        let mut buf = bytes[..2].to_vec();
        assert_eq!(decode_chunk(&mut buf), "a");
        buf.push(bytes[2]);
        assert_eq!(decode_chunk(&mut buf), "\u{e9}");
        let mut bad = vec![0x61, 0xff, 0x62];
        assert_eq!(decode_chunk(&mut bad), "a\u{fffd}b");
    }

    #[cfg(windows)]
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

    #[cfg(windows)]
    #[test]
    fn a_pty_round_trip_reads_the_echo_back() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("ConPTY opens");
        let mut cmd = CommandBuilder::new("cmd.exe");
        cmd.args(["/c", "echo 626"]);
        let mut child = pair.slave.spawn_command(cmd).expect("cmd.exe starts");
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        // ConPTY asks for the cursor position (ESC [ 6 n) and waits; xterm.js answers it in the app.
        let mut writer = pair.master.take_writer().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut seen = String::new();
        while Instant::now() < deadline && !seen.contains("626") {
            if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(200)) {
                let text = String::from_utf8_lossy(&chunk);
                if text.contains("\x1b[6n") {
                    writer.write_all(b"\x1b[1;1R").unwrap();
                }
                seen.push_str(&text);
            }
        }
        let _ = child.kill();
        assert!(seen.contains("626"), "no echo in {seen:?}");
    }

    /// What one real shell did with the typed commands.
    #[cfg(windows)]
    struct RealRun {
        raw: String,
        /// The `C` and `D` sequences with this tab's nonce, in order.
        marks: Vec<String>,
    }

    /// Starts a real shell on ConPTY with the init script and types each
    /// command as `run_in_tab` does. `before` stands in for the profile's
    /// own setup. With `at_once`, the first command is written right after
    /// the spawn, before any prompt, as a timed run does.
    #[cfg(windows)]
    fn real_run(shell: &Shell, before: &str, commands: &[&str], at_once: bool) -> RealRun {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let nonce = crate::shell_report::new_nonce().unwrap();
        let mut args = crate::shell_report::shell_args(&nonce);
        let init = args[2].to_str().unwrap().to_owned();
        // The history file of the person who runs this test stays as it is.
        args[2] =
            format!("Set-PSReadLineOption -HistorySaveStyle SaveNothing\n{before}\n{init}").into();
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("ConPTY opens");
        let cmd = shell_command(&shell.path, &std::env::temp_dir(), &args, &[]);
        let mut child = pair.slave.spawn_command(cmd).expect("the shell starts");
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let mut writer = pair.master.take_writer().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });

        let mut raw = String::new();
        let mut pending = Vec::new();
        let mut answered = 0;
        // Reads until `done`, and answers the cursor question as xterm does.
        let mut read_until = |raw: &mut String,
                              writer: &mut Box<dyn Write + Send>,
                              what: &str,
                              done: &dyn Fn(&str) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(60);
            while !done(raw) {
                assert!(Instant::now() < deadline, "no {what} in {raw:?}");
                if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(100)) {
                    pending.extend_from_slice(&chunk);
                    raw.push_str(&decode_chunk(&mut pending));
                    while raw.matches("\x1b[6n").count() > answered {
                        writer.write_all(b"\x1b[1;1R").unwrap();
                        answered += 1;
                    }
                }
            }
        };
        let end = format!("6262;D;{nonce};");
        let ready = "ready>";
        for (i, command) in commands.iter().enumerate() {
            if i > 0 || !at_once {
                read_until(&mut raw, &mut writer, "prompt", &|r| {
                    r.matches(ready).count() > i
                });
            }
            writer.write_all(format!("{command}\r").as_bytes()).unwrap();
            writer.flush().unwrap();
            read_until(&mut raw, &mut writer, "end", &|r| {
                r.matches(&end).count() > i
            });
        }
        read_until(&mut raw, &mut writer, "last prompt", &|r| {
            r.matches(ready).count() > commands.len()
        });
        let _ = child.kill();
        let marks = raw
            .split("6262;")
            .skip(1)
            .filter_map(|s| s.split('\x07').next())
            .map(|s| s.replace(&nonce, "<nonce>"))
            .collect();
        RealRun { raw, marks }
    }

    /// The real thing: PowerShell 7 and Windows PowerShell on ConPTY, with
    /// the person's own profile. Run it with
    /// `cargo test -p terminal real_shells -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore = "starts real shells with the profile of whoever runs it"]
    fn real_shells_report_the_start_and_the_exit_code() {
        // A prompt that shows what it was given, in strict mode.
        let before = "Set-StrictMode -Version Latest\n\
            $global:LASTEXITCODE = 0\n\
            function global:prompt { $q = $?; '[{0} {1}] ready>' -f $q, $global:LASTEXITCODE }";
        let commands = [
            "Write-Output 'fine'",
            "Get-Item C:\\no-such-626",
            "cmd /c exit 3",
            "cmd /c exit 0",
            "Write-Host -NoNewline 'no line end'",
            "1..200 | ForEach-Object { 'row ' + $_ }",
            "'w' * 170 + 'END'",
            "foreach ($i in 1..3) { Write-Host -NoNewline ([char]13 + $i + '0%'); Start-Sleep -m 60 }; ' done'",
        ];
        // Each command's exit code and the end of its output.
        let ends = [
            (0, "fine"),
            (1, "because it does not exist."),
            (3, ""),
            (0, ""),
            (0, "no line end"),
            (0, "row 200"),
            (0, "wEND"),
            (0, "30% done"),
        ];
        let found: Vec<Shell> = shells_here()
            .into_iter()
            .filter(|s| s.id != "cmd")
            .collect();
        assert!(!found.is_empty());
        for shell in &found {
            for at_once in [false, true] {
                let run = real_run(shell, before, &commands, at_once);
                println!(
                    "== {} (typed before the first prompt: {at_once})",
                    shell.label
                );
                for m in &run.marks {
                    println!("   {m}");
                }
                println!("   raw: {:?}", run.raw);
                // Without the cursor's place: the word, the nonce, the code.
                let got: Vec<String> = run
                    .marks
                    .iter()
                    .map(|m| {
                        let keep = if m.starts_with('C') { 2 } else { 3 };
                        m.split(';').take(keep).collect::<Vec<_>>().join(";")
                    })
                    .collect();
                let want: Vec<String> = ends
                    .iter()
                    .flat_map(|(code, _)| ["C;<nonce>".to_owned(), format!("D;<nonce>;{code}")])
                    .collect();
                assert_eq!(got, want, "{}", shell.label);
                // In order: the echo of each command is before its start
                // mark, and all of its output is between the two marks.
                let parts: Vec<&str> = run.raw.split("6262;").collect();
                for (i, (_, output)) in ends.iter().enumerate() {
                    let (during, after) = (parts[2 * i + 1], parts[2 * i + 2]);
                    assert!(during.contains(output), "{output:?} in {during:?}");
                    assert!(!during.contains("ready>"), "{during:?}");
                    assert!(
                        !during.contains("no-such-626\r\n\x1b[mGet-Item"),
                        "{during:?}"
                    );
                    assert!(after.contains("ready>"), "{after:?}");
                }
                // The person's prompt sees $? and $LASTEXITCODE as always.
                for seen in ["[True 0]", "[False 0]", "[False 3]"] {
                    assert!(run.raw.contains(seen), "{seen} in {:?}", run.raw);
                }
            }
        }
    }
}
