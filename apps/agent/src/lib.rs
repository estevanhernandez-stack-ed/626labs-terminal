//! 626 Labs Agent: a small always-on tray app.
//!
//! B5: the connection loop (signed polls, heartbeat, backoff, finished ids).
//! B4: enrollment (key in Credential Manager, code, approval). B3: the local
//! policy (policy.json). B2: a tray icon (Status, Settings, Quit), start at
//! login through the per-user Run key, and a rotating activity log of command
//! kinds and ids. The four actions arrive in B6; until then every command is
//! refused.

pub mod activity_log;
pub mod connection;
pub mod enroll_flow;
pub mod enrollment;
pub mod identity;
pub mod machine_call;
pub mod paths;
pub mod policy;
pub mod startup;
pub mod tray;

use activity_log::{ActivityLog, Event, DEFAULT_KEEP, DEFAULT_MAX_BYTES};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use connection::{Connection, ConnectionView, Finished, RefuseAll, Timing};
use enroll_flow::{EnrollFlow, EnrollView};
use identity::KeyStore;
use tauri::{AppHandle, Manager, State, WindowEvent};

/// The running connection for the enrolled machine, if any.
#[derive(Default)]
pub struct ConnectionSlot(Mutex<Option<Arc<Connection>>>);

impl ConnectionSlot {
    fn view(&self) -> ConnectionView {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .map_or(ConnectionView::Stopped, |c| c.view())
    }

    fn stop(&self) {
        if let Some(c) = self.0.lock().unwrap().take() {
            c.stop();
        }
    }
}

/// Starts the connection when both the machine id and the key are present.
/// Any earlier connection is stopped first, so there is one per machine.
fn connect(app: &AppHandle, home: &Path) {
    let slot = app.state::<ConnectionSlot>();
    slot.stop();
    let (Some(machine), Ok(Some(key))) = (
        enrollment::load_machine(home),
        identity::CredentialManager.load(),
    ) else {
        tray::set_status(app, "Not enrolled");
        return;
    };
    let transport = Arc::new(machine_call::HttpsMachine::new(
        enrollment::LAB_BASE_URL,
        machine.machine_id,
        key,
    ));
    let log = app
        .try_state::<Arc<ActivityLog>>()
        .map(|l| Arc::clone(l.inner()));
    let handle = app.clone();
    let c = Connection::new(
        transport,
        Arc::new(RefuseAll),
        log,
        Finished::load(home),
        Timing::default(),
        Some(Box::new(move |v: &ConnectionView| {
            tray::set_status(&handle, v.label())
        })),
    );
    c.start();
    *slot.0.lock().unwrap() = Some(c);
}

#[tauri::command]
fn connection_status(slot: State<'_, ConnectionSlot>) -> ConnectionView {
    slot.view()
}

#[tauri::command]
fn enrollment_status(flow: State<'_, Arc<EnrollFlow>>) -> EnrollView {
    flow.view()
}

#[tauri::command]
fn start_enrollment(flow: State<'_, Arc<EnrollFlow>>) -> EnrollView {
    flow.start()
}

#[tauri::command]
fn reset_enrollment(
    flow: State<'_, Arc<EnrollFlow>>,
    slot: State<'_, ConnectionSlot>,
    app: AppHandle,
) -> EnrollView {
    // Stop using the key before it is wiped.
    slot.stop();
    tray::set_status(&app, "Not enrolled");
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
            app.manage(ConnectionSlot::default());
            let mut connect_home: Option<PathBuf> = None;
            if let Some(home) = paths::agent_home_dir_from_env() {
                let log = Arc::new(ActivityLog::new(
                    &home.join("logs"),
                    DEFAULT_MAX_BYTES,
                    DEFAULT_KEEP,
                ));
                log.record(&Event::Started);
                app.manage(log);
                if let Some(profile) = std::env::var_os("USERPROFILE") {
                    // Read once at start. Only the Settings window changes it (B7).
                    let loaded = policy::load_or_create(&home, std::path::Path::new(&profile));
                    app.manage(std::sync::RwLock::new(loaded));
                }
                let flow = EnrollFlow::new(
                    home.clone(),
                    Arc::new(identity::CredentialManager),
                    Arc::new(enrollment::HttpsLab::new(enrollment::LAB_BASE_URL)),
                );
                let (handle, hook_home) = (app.handle().clone(), home.clone());
                flow.set_on_enrolled(Box::new(move || connect(&handle, &hook_home)));
                app.manage(flow);
                connect_home = Some(home);
            }
            // Rewritten each start, so a moved install keeps starting at login.
            // A failure is not fatal: the Agent still runs this session.
            let _ = startup::enable();
            tray::build(app.handle())?;
            match connect_home {
                Some(home) => connect(app.handle(), &home),
                None => tray::set_status(app.handle(), "Not enrolled"),
            }
            if !at_login {
                tray::show_view(app.handle(), tray::View::Status);
            }
            Ok(())
        })
        // Closing the window hides it; Quit in the tray ends the Agent.
        .invoke_handler(tauri::generate_handler![
            enrollment_status,
            start_enrollment,
            reset_enrollment,
            connection_status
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
