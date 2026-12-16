#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod pty;
mod vendor;

use pty::Sessions;
use tauri::{Manager, RunEvent, State};

#[tauri::command]
fn pty_spawn(
    app: tauri::AppHandle,
    sessions: State<'_, Sessions>,
    folder: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
) -> Result<u32, String> {
    sessions.spawn(app, folder, cols.unwrap_or(80), rows.unwrap_or(24))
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
fn pty_kill(sessions: State<'_, Sessions>, id: u32) {
    sessions.kill(id);
}

fn main() {
    let app = tauri::Builder::default()
        .manage(Sessions::default())
        .invoke_handler(tauri::generate_handler![
            pty_spawn, pty_write, pty_resize, pty_kill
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
