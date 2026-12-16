#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent_link;
mod approval;
mod folder;
mod pty;
mod vendor;

use pty::{Sessions, ShellInfo, Spawned};
use serde::Serialize;
use tauri::{Emitter, Manager, RunEvent, State};

/// What the first launch asked for: a checked folder, or a message.
#[derive(Clone, Serialize, Default)]
struct Startup {
    folder: Option<String>,
    message: Option<String>,
}

#[derive(Clone, Serialize)]
struct OpenTab {
    folder: String,
}

#[derive(Clone, Serialize)]
struct Notice {
    message: String,
}

fn startup_from(args: &[String]) -> Startup {
    match folder::resolve(&folder::parse_args(args)) {
        Ok(Some(p)) => Startup {
            folder: Some(p.to_string_lossy().into_owned()),
            message: None,
        },
        Ok(None) => Startup::default(),
        Err(r) => Startup {
            folder: None,
            message: Some(r.message().to_owned()),
        },
    }
}

#[tauri::command]
fn startup_info(startup: State<'_, Startup>) -> Startup {
    startup.inner().clone()
}

#[tauri::command]
fn agent_link_status(link: State<'_, agent_link::LinkState>) -> bool {
    link.up.load(std::sync::atomic::Ordering::SeqCst)
}

#[tauri::command]
fn pty_shells() -> Vec<ShellInfo> {
    pty::shell_infos()
}

#[tauri::command]
fn close_window(window: tauri::WebviewWindow) {
    let _ = window.close();
}

#[tauri::command]
fn pty_spawn(
    app: tauri::AppHandle,
    sessions: State<'_, Sessions>,
    folder: Option<String>,
    shell: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
) -> Result<Spawned, String> {
    sessions.spawn(app, folder, shell, cols.unwrap_or(80), rows.unwrap_or(24))
}

#[tauri::command]
fn pty_write(sessions: State<'_, Sessions>, id: u32, data: String) -> Result<(), String> {
    sessions.write(id, data.as_bytes())
}

#[tauri::command]
fn pty_resize(sessions: State<'_, Sessions>, id: u32, cols: u16, rows: u16) -> Result<(), String> {
    sessions.resize(id, cols, rows)
}

#[tauri::command]
fn pty_kill(
    app: tauri::AppHandle,
    sessions: State<'_, Sessions>,
    approvals: State<'_, approval::Approvals>,
    id: u32,
) {
    sessions.kill(id);
    // A proposal waiting on this tab can no longer run.
    let changed = approvals
        .0
        .lock()
        .map(|mut m| m.on_tab_closed(id))
        .unwrap_or_default();
    agent_link::emit_states(&app, &changed);
}

/// The person's answer to an approval bar. The decision logic is in
/// `approval.rs`; this only sends the Decision it returns.
#[tauri::command]
fn approval_decide(
    app: tauri::AppHandle,
    approvals: State<'_, approval::Approvals>,
    link: State<'_, agent_link::LinkState>,
    id: String,
    choice: String,
) -> Result<(), String> {
    let result = approval_decide_inner(&approvals, &link, &id, &choice);
    agent_link::emit_states(&app, std::slice::from_ref(&id));
    result
}

#[cfg(windows)]
fn approval_decide_inner(
    approvals: &approval::Approvals,
    link: &agent_link::LinkState,
    id: &str,
    choice: &str,
) -> Result<(), String> {
    let stream = link
        .stream
        .lock()
        .map_err(|_| "link unavailable".to_owned())?
        .clone()
        .ok_or_else(|| "The Agent is not connected.".to_owned())?;
    approval::decide_and_send(approvals, id, choice, approval::now_ms(), &mut &*stream)
}

#[cfg(not(windows))]
fn approval_decide_inner(
    _approvals: &approval::Approvals,
    _link: &agent_link::LinkState,
    _id: &str,
    _choice: &str,
) -> Result<(), String> {
    Err("The Agent is not connected.".to_owned())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let app = tauri::Builder::default()
        // A second launch exits and brings this window forward; with --dir it
        // opens a tab there, after the same checks.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
            let args: Vec<String> = argv.into_iter().skip(1).collect();
            let s = startup_from(&args);
            if let Some(folder) = s.folder {
                let _ = app.emit("open-tab", OpenTab { folder });
            } else if let Some(message) = s.message {
                let _ = app.emit("terminal-notice", Notice { message });
            }
        }))
        .manage(Sessions::default())
        .manage(agent_link::LinkState::default())
        .manage(approval::Approvals::default())
        .setup(|app| {
            let state = app.state::<agent_link::LinkState>().inner().clone();
            agent_link::start(app.handle().clone(), state);
            agent_link::start_ticker(app.handle().clone());
            Ok(())
        })
        .manage(startup_from(&args))
        .invoke_handler(tauri::generate_handler![
            pty_spawn,
            pty_write,
            pty_resize,
            pty_kill,
            pty_shells,
            startup_info,
            agent_link_status,
            approval_decide,
            close_window
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                window.app_handle().state::<Sessions>().kill_all();
            }
        })
        .build(tauri::generate_context!())
        .expect("the terminal window could not be built");
    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            handle.state::<Sessions>().kill_all();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_from_args() {
        let none = startup_from(&[]);
        assert!(none.folder.is_none() && none.message.is_none());
        let missing = startup_from(&["--dir".to_owned()]);
        assert!(missing.folder.is_none() && missing.message.is_some());
        let bad = startup_from(&["--dir".to_owned(), r"\\h\s".to_owned()]);
        assert!(bad.folder.is_none() && bad.message.is_some());
        let tmp = std::env::temp_dir();
        let ok = startup_from(&["--dir".to_owned(), tmp.to_string_lossy().into_owned()]);
        assert_eq!(ok.folder.as_deref(), tmp.to_str());
    }
}
