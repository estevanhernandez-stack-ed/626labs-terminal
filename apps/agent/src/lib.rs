//! 626 Labs Agent: a small always-on tray app.
//!
//! B1 is the scaffold only: single instance, one hidden window. The tray,
//! policy, enrollment, connection loop and actions arrive in later tasks.

pub mod paths;

use tauri::Manager;

/// Shows and focuses the main window, if it exists.
fn focus_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Starts the Agent.
pub fn run() {
    tauri::Builder::default()
        // A second launch exits and brings the first instance forward.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            focus_main_window(app);
        }))
        .run(tauri::generate_context!())
        .expect("error while running the 626 Labs Agent");
}
