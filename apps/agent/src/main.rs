// Release builds run without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Velopack runs its install, update and uninstall hooks first and exits
    // when the process was started for one. It must run before anything else.
    #[cfg(windows)]
    velopack::VelopackApp::build()
        .on_before_uninstall_fast_callback(|_version| agent_lib::startup::remove_all())
        .run();
    agent_lib::run();
}
