//! 626 Labs Agent: a small always-on tray app.
//!
//! B4: enrollment (key in Credential Manager, code, approval). B3: the local policy (policy.json). B2: a tray icon (Status, Settings, Quit), start at login through the
//! per-user Run key, and a rotating activity log of command kinds and ids.
//! Policy, enrollment, the connection loop and the actions arrive in later
//! tasks.

pub mod activity_log;
pub mod enroll_flow;
pub mod enrollment;
pub mod identity;
pub mod paths;
pub mod policy;
pub mod startup;
pub mod tray;

use activity_log::{ActivityLog, Event, DEFAULT_KEEP, DEFAULT_MAX_BYTES};
use std::sync::Arc;

use enroll_flow::{EnrollFlow, EnrollView};
use tauri::{Manager, State, WindowEvent};

#[tauri::command]
fn enrollment_status(flow: State<'_, Arc<EnrollFlow>>) -> EnrollView {
    flow.view()
}

#[tauri::command]
fn start_enrollment(flow: State<'_, Arc<EnrollFlow>>) -> EnrollView {
    flow.start()
}

#[tauri::command]
fn reset_enrollment(flow: State<'_, Arc<EnrollFlow>>) -> EnrollView {
    flow.reset()
}

/// Starts the Agent.
pub fn run() {
    let at_login = startup::launched_at_login(std::env::args());

    tauri::Builder::default()
        // A second launch exits and brings the first instance forward.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_view(app, tray::View::Status);
        }))
        .setup(move |app| {
            if let Some(home) = paths::agent_home_dir_from_env() {
                let log = ActivityLog::new(&home.join("logs"), DEFAULT_MAX_BYTES, DEFAULT_KEEP);
                log.record(&Event::Started);
                app.manage(log);
                if let Some(profile) = std::env::var_os("USERPROFILE") {
                    // Read once at start. Only the Settings window changes it (B7).
                    let loaded = policy::load_or_create(&home, std::path::Path::new(&profile));
                    app.manage(std::sync::RwLock::new(loaded));
                }
                app.manage(EnrollFlow::new(
                    home,
                    Arc::new(identity::CredentialManager),
                    Arc::new(enrollment::HttpsLab::new(enrollment::LAB_BASE_URL)),
                ));
            }
            // Rewritten each start, so a moved install keeps starting at login.
            // A failure is not fatal: the Agent still runs this session.
            let _ = startup::enable();
            tray::build(app.handle())?;
            if !at_login {
                tray::show_view(app.handle(), tray::View::Status);
            }
            Ok(())
        })
        // Closing the window hides it; Quit in the tray ends the Agent.
        .invoke_handler(tauri::generate_handler![
            enrollment_status,
            start_enrollment,
            reset_enrollment
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running the 626 Labs Agent");
}
