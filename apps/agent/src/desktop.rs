//! The real desktop on Windows (build plan B6). Every call here comes after
//! `actions.rs` checked the sender and the path.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::Duration;

use tauri_winrt_notification::{Scenario, Toast, ToastDismissalReason};

use crate::actions::Desktop;
use crate::question::QuestionBox;

/// A new console window for the PowerShell fallback.
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

pub struct WindowsDesktop {
    app_id: String,
    questions: Arc<QuestionBox>,
    show_question: Box<dyn Fn() + Send + Sync>,
}

impl WindowsDesktop {
    pub fn new(
        app_id: &str,
        questions: Arc<QuestionBox>,
        show_question: Box<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            app_id: app_id.to_owned(),
            questions,
            show_question,
        }
    }
}

/// VS Code's own executable: the per-user install first, then the machine one.
fn vscode_exe() -> Option<PathBuf> {
    let candidates = [
        std::env::var_os("LOCALAPPDATA")
            .map(|d| PathBuf::from(d).join(r"Programs\Microsoft VS Code\Code.exe")),
        std::env::var_os("ProgramFiles")
            .map(|d| PathBuf::from(d).join(r"Microsoft VS Code\Code.exe")),
    ];
    candidates.into_iter().flatten().find(|p| p.is_file())
}

impl Desktop for WindowsDesktop {
    fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        // The toast crate sets text through the XML DOM, so it stays plain text.
        Toast::new(&self.app_id)
            .title(title)
            .text1(body)
            .show()
            .map_err(|e| e.to_string())
    }

    fn ask(
        &self,
        title: &str,
        question: &str,
        options: &[String],
        timeout: Duration,
    ) -> Result<Option<String>, String> {
        if options.is_empty() {
            let show = || (self.show_question)();
            return Ok(self.questions.ask(title, question, timeout, show));
        }
        // Buttons carry their index, never the option text, as the action.
        let (tx, rx) = channel::<Option<usize>>();
        let dismissed = tx.clone();
        let mut toast = Toast::new(&self.app_id)
            .title(title)
            .text1(question)
            .scenario(Scenario::Reminder);
        for (i, option) in options.iter().enumerate() {
            toast = toast.add_button(option, &format!("option{i}"));
        }
        toast
            .on_activated(move |action| {
                // A click on the body (no action) is not an answer.
                if let Some(i) = action
                    .and_then(|a| a.strip_prefix("option").map(str::to_owned))
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let _ = tx.send(Some(i));
                }
                Ok(())
            })
            .on_dismissed(move |reason| {
                if reason == Some(ToastDismissalReason::UserCanceled) {
                    let _ = dismissed.send(None);
                }
                Ok(())
            })
            .show()
            .map_err(|e| e.to_string())?;
        Ok(match rx.recv_timeout(timeout) {
            Ok(Some(i)) => options.get(i).cloned(),
            _ => None,
        })
    }

    fn open_default(&self, file: &Path) -> Result<(), String> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let verb = wide(std::ffi::OsStr::new("open"));
        let target = wide(file.as_os_str());
        // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call.
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        // ShellExecuteW reports success as a value above 32.
        if result as usize > 32 {
            Ok(())
        } else {
            Err(format!("ShellExecute returned {}", result as usize))
        }
    }

    fn open_in_vscode(&self, file: &Path, line: Option<u32>) -> Result<(), String> {
        let exe = vscode_exe().ok_or("VS Code is not installed")?;
        let mut cmd = Process::new(exe);
        // The path is one argument to Code.exe itself: no shell, no .cmd.
        match line {
            Some(l) => cmd.arg("--goto").arg(format!("{}:{l}", file.display())),
            None => cmd.arg(file),
        };
        cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
    }

    fn open_terminal(&self, folder: &Path) -> Result<(), String> {
        // The folder is the working directory, never text on a command line,
        // so Windows Terminal's own parsing (`;` starts a new tab) never sees it.
        let wt = Process::new("wt.exe")
            .args(["-d", "."])
            .current_dir(folder)
            .spawn();
        if wt.is_ok() {
            return Ok(());
        }
        Process::new("powershell.exe")
            .args(["-NoExit", "-NoLogo"])
            .current_dir(folder)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}
