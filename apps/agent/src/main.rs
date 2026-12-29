// Release builds run without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Velopack runs its install, update and uninstall hooks first and exits
    // when the process was started for one. It must run before anything else.
    // It also installs a downloaded update, but not at a helper's start: an
    // install stops the Agent, every Terminal window and every session.
    // Nor while the Terminal is on a live stream (`on_air.rs`).
    #[cfg(windows)]
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let profile = agent_lib::paths::profile_dir_from_env();
        velopack::VelopackApp::build()
            .on_before_uninstall_fast_callback(|_version| agent_lib::startup::remove_all())
            .set_auto_apply_on_startup(agent_lib::updater::may_apply_at_start(
                &args,
                profile.as_deref(),
            ))
            .run();
    }
    // macOS has no install or uninstall hooks. This installs a downloaded
    // update and runs before anything else too, only where the Agent updates
    // itself: never in a dev build.
    #[cfg(target_os = "macos")]
    if agent_lib::updater::state_here() == agent_lib::updater::State::On {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let profile = agent_lib::paths::profile_dir_from_env();
        velopack::VelopackApp::build()
            .set_auto_apply_on_startup(agent_lib::updater::may_apply_at_start(
                &args,
                profile.as_deref(),
            ))
            .set_args(agent_lib::updater::restart_args(args))
            .run();
    }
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
    // The step before the app goes to the Trash: take the login item away.
    #[cfg(target_os = "macos")]
    if std::env::args().nth(1).as_deref() == Some(agent_lib::startup::CLEANUP_ARG) {
        agent_lib::startup::remove_all();
        return;
    }
    agent_lib::run();
}
