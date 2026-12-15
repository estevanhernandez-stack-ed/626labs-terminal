//! The real desktop on Windows (build plan B6). Every call here comes after
//! `actions.rs` checked the sender and the path.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri_winrt_notification::Toast;

use crate::actions::Desktop;
use crate::question::{Deliver, QuestionBox, WindowAnswer};
use crate::question_toast::{QuestionToast, ToastEvent};
use crate::report_toast::ReportToasts;

/// Where an answer to a button question came from.
enum Reply {
    Toast(ToastEvent),
    Window(usize),
}

/// A new console window for the PowerShell fallback.
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

/// Opens a stored report by id in the report window.
pub type ShowReport = Arc<dyn Fn(&str) + Send + Sync>;

pub struct WindowsDesktop {
    app_id: String,
    questions: Arc<QuestionBox>,
    show_question: Arc<dyn Fn() + Send + Sync>,
    show_report: ShowReport,
    report_toasts: ReportToasts,
    show_missed: Arc<dyn Fn() + Send + Sync>,
    missed_toasts: ReportToasts,
}

impl WindowsDesktop {
    pub fn new(
        app_id: &str,
        questions: Arc<QuestionBox>,
        show_question: Box<dyn Fn() + Send + Sync>,
        show_report: ShowReport,
        show_missed: Box<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            app_id: app_id.to_owned(),
            questions,
            show_question: Arc::from(show_question),
            show_report,
            report_toasts: ReportToasts::default(),
            show_missed: Arc::from(show_missed),
            missed_toasts: ReportToasts::default(),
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
            // The window holds the text box. Once the question is in it, a
            // toast points at it too; a click on the toast brings the window
            // up. The toast goes when the question ends.
            let mut toast = None;
            let again = Arc::clone(&self.show_question);
            let show = || {
                (self.show_question)();
                toast = QuestionToast::show(&self.app_id, title, question, &[], move |e| {
                    if e == ToastEvent::Body {
                        again();
                    }
                })
                .ok();
            };
            let answer =
                self.questions
                    .ask(title, question, timeout, crate::question::TYPING_HOLD, show);
            if let Some(t) = toast {
                t.remove();
            }
            return Ok(answer);
        }
        // Buttons carry their index, never the option text, as the action.
        let deadline = Instant::now() + timeout;
        let (tx, rx) = channel::<Reply>();
        let toast_tx = tx.clone();
        let on_toast = move |e| {
            let _ = toast_tx.send(Reply::Toast(e));
        };
        let show_toast =
            || QuestionToast::show(&self.app_id, title, question, options, on_toast.clone());
        let mut toast = Some(show_toast().map_err(|e| e.to_string())?);
        let mut window = None;
        let answer = loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(Reply::Toast(ToastEvent::Button(i))) | Ok(Reply::Window(i)) => {
                    break options.get(i).cloned()
                }
                Ok(Reply::Toast(ToastEvent::Closed)) => break None,
                Ok(Reply::Toast(ToastEvent::Body)) => {
                    // Windows closed the toast. The buttons move to the window.
                    if let Some(t) = toast.take() {
                        t.remove();
                    }
                    if window.is_some() {
                        continue;
                    }
                    let window_tx = tx.clone();
                    let deliver: Deliver = Box::new(move |a| match a {
                        WindowAnswer::Choice(i) => window_tx.send(Reply::Window(i)).is_ok(),
                        WindowAnswer::Text(_) => false,
                    });
                    match self
                        .questions
                        .try_open(title, question, options.to_vec(), deliver)
                    {
                        Some(open) => {
                            window = Some(open);
                            (self.show_question)();
                        }
                        // Another question holds the window: put the toast back.
                        None => toast = show_toast().ok(),
                    }
                }
                Err(_) => break None,
            }
        };
        // The question has ended either way: no button may stay up, on a
        // toast or in the window, that answers nothing.
        if let Some(t) = toast {
            t.remove();
        }
        drop(window);
        Ok(answer)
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

    fn idle_time(&self) -> Duration {
        use windows_sys::Win32::System::SystemInformation::GetTickCount;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: info is a valid LASTINPUTINFO with cbSize set.
        if unsafe { GetLastInputInfo(&mut info) } == 0 {
            return Duration::ZERO;
        }
        // Both are milliseconds since start; the subtraction wraps as they do.
        let now = unsafe { GetTickCount() };
        Duration::from_millis(u64::from(now.wrapping_sub(info.dwTime)))
    }

    fn announce_report(&self, title: &str, body: &str, report_id: &str) -> Result<(), String> {
        let open = Arc::clone(&self.show_report);
        let id = report_id.to_owned();
        self.report_toasts
            .show(&self.app_id, title, body, move || open(&id))
            .map_err(|e| e.to_string())
    }

    fn announce_missed(&self, title: &str, body: &str) -> Result<(), String> {
        // One tag for every miss: a newer toast replaces the older one.
        let open = Arc::clone(&self.show_missed);
        self.missed_toasts
            .show_tagged(&self.app_id, title, body, Some("missed"), move || open())
            .map_err(|e| e.to_string())
    }

    fn take_missed_draft(&self) -> Option<String> {
        self.questions.take_missed_draft()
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
