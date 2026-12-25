// Release builds run without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Velopack runs its install, update and uninstall hooks first and exits
    // when the process was started for one. It must run before anything else.
    #[cfg(windows)]
    velopack::VelopackApp::build()
        .on_before_uninstall_fast_callback(|_version| agent_lib::startup::remove_all())
        .run();
    // The Agent starts itself once for each session, as its watcher: it runs
    // `claude`, ends it when the Agent is gone, and does nothing else.
    #[cfg(unix)]
    if let Some(code) = agent_lib::sessions_unix::supervisor_main(std::env::args_os()) {
        std::process::exit(code);
    }
    // A session's Stop hook starts agent.exe with --session-report: drop the
    // reply in the inbox and exit, with no window and no tray icon.
    if let Some(code) = agent_lib::session_inbox::hook_main(std::env::args()) {
        std::process::exit(code);
    }
    agent_lib::run();
}
