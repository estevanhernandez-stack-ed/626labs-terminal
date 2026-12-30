//! 626 Labs Agent: a small always-on tray app.
//!
//! B5: the connection loop (signed polls, heartbeat, backoff, finished ids).
//! B4: enrollment (key in the key store, code, approval). B3: the local
//! policy (policy.json). B2: a tray icon (Status, Settings, Quit), start at
//! login through the per-user Run key, and a rotating activity log of command
//! kinds and ids. B6: the four actions (actions.rs checks, desktop.rs acts).
//! Without a policy, or off Windows, every command is refused.

pub mod actions;
pub mod activity_log;
pub mod approval;
pub mod approval_history;
pub mod connection;
#[cfg(windows)]
pub mod desktop;
pub mod enroll_flow;
pub mod enrollment;
pub mod files;
pub mod identity;
pub mod keystore;
pub mod lane;
#[cfg(target_os = "macos")]
pub mod mac_desktop;
#[cfg(target_os = "macos")]
pub mod mac_menu;
#[cfg(target_os = "macos")]
pub mod mac_notify;
pub mod machine_call;
pub mod menu_package;
pub mod missed;
pub mod on_air;
pub mod pairing;
pub mod paths;
pub mod phone_answer;
pub mod phone_crypto;
pub mod phones;
pub mod pipe_hub;
pub mod policy;
pub mod propose;
pub mod question;
#[cfg(windows)]
pub mod question_toast;
pub mod recipes;
#[cfg(unix)]
pub mod recipes_unix;
pub mod report;
#[cfg(windows)]
pub mod report_toast;
pub mod run_result;
pub mod session_inbox;
pub mod sessions;
#[cfg(unix)]
pub mod sessions_unix;
pub mod settings;
pub mod shell_menu;
#[cfg(all(debug_assertions, target_os = "macos"))]
pub mod smoke;
pub mod startup;
pub mod timed;
pub mod tray;
pub mod updater;
pub mod wall;

use activity_log::{ActivityLog, Event, DEFAULT_KEEP, DEFAULT_MAX_BYTES};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use connection::{Connection, ConnectionView, Executor, Finished, RefuseAll, Timing};
use enroll_flow::{EnrollFlow, EnrollView};
use question::{PendingQuestion, QuestionBox};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};

/// The report the report window shows (an id checked by report::valid_id).
#[derive(Default)]
pub struct CurrentReport(Mutex<Option<String>>);

/// The report window's label. It is a second window, larger than the main one.
pub const REPORT_WINDOW: &str = "report";

/// Opens report `id` in the report window, creating the window the first
/// time.
///
/// The work runs on its own thread, never on the main thread. On Windows a
/// webview built from the main thread (a sync command, an event handler, or
/// `run_on_main_thread`) comes up blank: WebView2 never attaches (found live
/// on 0.3.0). Tauri's builder sends the work to the main thread itself and
/// waits for it.
fn open_report_window(app: &AppHandle, id: &str) {
    if !report::valid_id(id) {
        return;
    }
    if let Some(current) = app.try_state::<CurrentReport>() {
        *current.0.lock().unwrap() = Some(id.to_owned());
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        let window = match handle.get_webview_window(REPORT_WINDOW) {
            Some(w) => Some(w),
            None => WebviewWindowBuilder::new(
                &handle,
                REPORT_WINDOW,
                WebviewUrl::App("report.html".into()),
            )
            .title("626 Labs Agent: report")
            .inner_size(900.0, 700.0)
            .resizable(true)
            .build()
            .map_err(|_| {
                if let Some(log) = handle.try_state::<Arc<ActivityLog>>() {
                    log.record(&Event::ReportWindowFailed);
                }
            })
            .ok(),
        };
        if let Some(w) = window {
            // The page asks for the current report again on this event.
            let _ = w.eval("window.dispatchEvent(new Event('report-changed'));");
            // A hidden app (Cmd+H) shows no window until the app is shown.
            #[cfg(target_os = "macos")]
            let _ = handle.show();
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    });
}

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
    let lane = *app.state::<lane::Lane>();
    if !lane.may_call_lab() {
        tray::set_status(app, lane::TRAY_LOCAL);
        return;
    }
    let Some(transport) = app.try_state::<lane::Line>().and_then(|l| l.open()) else {
        let view = app.try_state::<Arc<EnrollFlow>>().map(|f| f.view());
        tray::set_status(app, enroll_flow::tray_words(view.as_ref()));
        return;
    };
    let executor = executor_for(app);
    let log = app
        .try_state::<Arc<ActivityLog>>()
        .map(|l| Arc::clone(l.inner()));
    let handle = app.clone();
    let c = Connection::new(
        lane,
        transport,
        executor,
        log,
        Finished::load(home),
        Timing::default(),
        Some(Box::new(move |v: &ConnectionView| {
            tray::set_status(&handle, v.label())
        })),
        app.try_state::<Arc<run_result::RunResults>>()
            .map(|r| Arc::clone(r.inner())),
    );
    if let Some(phones) = app.try_state::<Arc<phones::Phones>>() {
        // A phone the owner revoked in the dashboard is suspended here too.
        let phones = Arc::clone(phones.inner());
        c.set_on_heartbeat(Box::new(move |lab| phones.sync_soon(Arc::clone(lab))));
    }
    if let Some(sessions) = app.try_state::<Arc<sessions::Sessions>>() {
        // A running session often sends a command soon: keep the short poll.
        let sessions = Arc::clone(sessions.inner());
        c.set_is_busy(Box::new(move || sessions.running() > 0));
    }
    c.start();
    *slot.0.lock().unwrap() = Some(c);
}

/// The four actions when the policy loaded; otherwise refuse everything.
fn executor_for(app: &AppHandle) -> Arc<dyn Executor> {
    #[cfg(any(windows, target_os = "macos"))]
    if let Some(policy) = app.try_state::<Arc<RwLock<policy::Loaded>>>() {
        let questions = Arc::clone(app.state::<Arc<QuestionBox>>().inner());
        let handle = app.clone();
        #[cfg(windows)]
        let report_handle = app.clone();
        #[cfg(windows)]
        let missed_handle = app.clone();
        #[cfg(target_os = "macos")]
        let desktop = mac_desktop::MacDesktop::system(
            questions,
            Box::new(move || tray::show_view(&handle, tray::View::Question)),
        )
        .with_waiting(Arc::clone(app.state::<Arc<mac_notify::Waiting>>().inner()));
        #[cfg(windows)]
        let desktop = desktop::WindowsDesktop::new(
            startup::TOAST_APP_ID,
            questions,
            Box::new(move || tray::show_view(&handle, tray::View::Question)),
            Arc::new(move |id: &str| open_report_window(&report_handle, id)),
            Box::new(move || tray::show_view(&missed_handle, tray::View::Missed)),
        );
        let mut actions = actions::Actions::new(Arc::clone(policy.inner()), Arc::new(desktop));
        if let Some(m) = app.try_state::<Arc<missed::Missed>>() {
            actions = actions.with_missed(Arc::clone(m.inner()));
        }
        // The approval bar needs the Agent home (to save policy.json) and
        // the profile (for the broad-folder rule).
        let home = app.try_state::<AgentHome>().map(|h| h.0.clone());
        if let Some(home) = &home {
            actions = actions.with_reports(actions::Reports::new(home.clone()));
        }
        if let (Some(home), Some(profile)) = (home, std::env::var_os(paths::PROFILE_VAR)) {
            let log = app
                .try_state::<Arc<ActivityLog>>()
                .map(|l| Arc::clone(l.inner()));
            actions = actions.with_approvals(actions::Approvals::new(
                home.clone(),
                PathBuf::from(profile),
                log.clone(),
            ));
            // proposeCommand and runRecipe go through the Terminal's
            // approval bar over the local pipe.
            if let Some(hub) = app.try_state::<Arc<pipe_hub::PipeHub>>() {
                actions = actions.with_terminal_route(actions::TerminalRoute::new(
                    Arc::clone(hub.inner()) as Arc<dyn pipe_hub::Terminal>,
                    pipe_hub::terminal_exe_beside,
                ));
                {
                    let mut proposals = propose::Proposals::new(
                        home,
                        Arc::clone(hub.inner()) as Arc<dyn pipe_hub::Terminal>,
                        log,
                    );
                    if let Some(r) = app.try_state::<Arc<run_result::RunResults>>() {
                        proposals = proposals.with_results(Arc::clone(r.inner()));
                    }
                    if let Some(p) = app.try_state::<Arc<phone_answer::PhoneAnswers>>() {
                        proposals = proposals.with_phones(Arc::clone(p.inner()));
                    }
                    actions = actions.with_proposals(proposals);
                }
            }
        }
        return Arc::new(actions);
    }
    let _ = app;
    Arc::new(RefuseAll)
}

/// The Agent home folder, for commands that write files in it.
pub struct AgentHome(PathBuf);

#[tauri::command]
fn get_settings(policy: State<'_, Arc<RwLock<policy::Loaded>>>) -> settings::SettingsView {
    settings::view(&policy.read().unwrap())
}

/// Saves policy.json from the Settings window. The running Agent uses the
/// new policy for the next command at once.
#[tauri::command]
fn save_settings(
    change: settings::SettingsChange,
    policy: State<'_, Arc<RwLock<policy::Loaded>>>,
    home: State<'_, AgentHome>,
) -> Result<settings::SettingsView, String> {
    let profile = std::env::var_os(paths::PROFILE_VAR)
        .ok_or_else(|| format!("{} is not set", paths::PROFILE_VAR))?;
    let saved = settings::save(&home.0, &change, std::path::Path::new(&profile))?;
    let view = settings::view(&saved);
    *policy.write().unwrap() = saved;
    Ok(view)
}

/// The recipes on this machine and whether recipes.json was damaged.
#[tauri::command]
fn recipes_list(home: State<'_, AgentHome>) -> recipes::RecipesView {
    recipes::view(&home.0)
}

/// Saves recipes.json from the Recipes window. This is the ONLY writer of
/// recipes: the Lab and the pipe have no command that reaches it, so no
/// recipe can be created, changed or deleted from outside this machine.
#[tauri::command]
fn recipes_save(
    list: Vec<recipes::Recipe>,
    policy: State<'_, Arc<RwLock<policy::Loaded>>>,
    home: State<'_, AgentHome>,
    app: AppHandle,
) -> Result<recipes::RecipesView, String> {
    let saved = recipes::save(&home.0, &list, policy.read().unwrap().policy())?;
    if let Some(log) = app.try_state::<Arc<ActivityLog>>() {
        log.record(&Event::RecipesSaved(saved.len()));
    }
    Ok(recipes::RecipesView {
        recipes: saved,
        damaged: false,
    })
}

/// Checks one folder for a recipe with the same checks openTerminal uses.
/// Returns the folder in its resolved form, or the reason.
#[tauri::command]
fn recipes_check_folder(
    path: String,
    policy: State<'_, Arc<RwLock<policy::Loaded>>>,
) -> Result<String, String> {
    recipes::check_folder(policy.read().unwrap().policy(), &path)
        .map_err(|why| format!("{why} (allowed folders only)"))
}

/// The live timed approvals for the Timed approvals view. No keys.
#[tauri::command]
fn timed_list(home: State<'_, AgentHome>) -> timed::TimedView {
    timed::load(&home.0, timed::now_ms())
}

/// Revokes one timed approval from the window.
#[tauri::command]
fn timed_revoke(
    id: String,
    home: State<'_, AgentHome>,
    app: AppHandle,
) -> Result<timed::TimedView, String> {
    let now = timed::now_ms();
    if timed::revoke(&home.0, &id, now).map_err(|e| e.words().to_owned())? {
        if let Some(log) = app.try_state::<Arc<ActivityLog>>() {
            log.record(&Event::TimedRevoked(activity_log::CommandId::new(&id)));
        }
    }
    Ok(timed::load(&home.0, now))
}

/// Revokes every timed approval from the window.
#[tauri::command]
fn timed_revoke_all(
    home: State<'_, AgentHome>,
    app: AppHandle,
) -> Result<timed::TimedView, String> {
    let now = timed::now_ms();
    let ids = timed::revoke_all(&home.0, now).map_err(|e| e.words().to_owned())?;
    if let Some(log) = app.try_state::<Arc<ActivityLog>>() {
        for id in ids {
            log.record(&Event::TimedRevoked(activity_log::CommandId::new(&id)));
        }
    }
    Ok(timed::load(&home.0, now))
}

/// The paired phones for the Phones view. No keys.
#[tauri::command]
fn phones_list(phones: State<'_, Arc<phones::Phones>>) -> phones::PhonesView {
    phones.view()
}

#[tauri::command]
fn phones_remove(
    id: String,
    lane: State<'_, lane::Lane>,
    phones: State<'_, Arc<phones::Phones>>,
) -> Result<phones::PhonesView, String> {
    if !lane.may_call_lab() {
        return Err(lane::LOCAL_ONLY.into());
    }
    phones.remove(&id)?;
    Ok(phones.view())
}

#[tauri::command]
fn phones_remove_all(
    lane: State<'_, lane::Lane>,
    phones: State<'_, Arc<phones::Phones>>,
) -> Result<phones::PhonesView, String> {
    if !lane.may_call_lab() {
        return Err(lane::LOCAL_ONLY.into());
    }
    phones.remove_all()?;
    Ok(phones.view())
}

/// Pairing starts, ends and is confirmed from the Phones view only: the Lab
/// and the pipe have no command that reaches these.
#[tauri::command]
fn pair_status(flow: State<'_, Arc<pairing::PairFlow>>) -> pairing::PairView {
    flow.view()
}

#[tauri::command]
fn pair_start(flow: State<'_, Arc<pairing::PairFlow>>) -> pairing::PairView {
    flow.start()
}

#[tauri::command]
fn pair_cancel(flow: State<'_, Arc<pairing::PairFlow>>) -> pairing::PairView {
    flow.cancel()
}

#[tauri::command]
fn pair_confirm(token: u64, flow: State<'_, Arc<pairing::PairFlow>>) -> pairing::PairView {
    flow.confirm(token)
}

#[tauri::command]
fn pending_question(questions: State<'_, Arc<QuestionBox>>) -> Option<PendingQuestion> {
    questions.pending()
}

/// What the person has typed so far, kept for the Missed entry if time runs out.
#[tauri::command]
fn question_draft(questions: State<'_, Arc<QuestionBox>>, token: u64, text: String) -> bool {
    questions.draft(token, &text)
}

#[tauri::command]
fn list_missed(app: AppHandle) -> Vec<missed::View> {
    let views = app
        .try_state::<Arc<missed::Missed>>()
        .map(|m| m.list())
        .unwrap_or_default();
    tray::set_missed(
        &app,
        views
            .iter()
            .filter(|v| v.entry.state == missed::MISSED)
            .count(),
    );
    views
}

/// "Send answer" in Missed: checks the entry, then signs a late_answer call
/// to the Lab. Runs off the window's thread: the call can take seconds.
#[tauri::command(async)]
fn send_late_answer(command_id: String, text: String, app: AppHandle) -> Result<String, String> {
    let Some(m) = app.try_state::<Arc<missed::Missed>>() else {
        return Err("Missed is not available.".into());
    };
    let m = Arc::clone(m.inner());
    let lane = *app.state::<lane::Lane>();
    if !lane.may_call_lab() {
        return Err(lane::LOCAL_ONLY.into());
    }
    let clean = m
        .check_late(&command_id, &text, missed::now_ms())
        .map_err(|r| r.words().to_owned())?;
    let Some(lab) = app.try_state::<lane::Line>().and_then(|l| l.open()) else {
        return Err("This machine is not enrolled.".into());
    };
    let log = app.try_state::<Arc<ActivityLog>>();
    let id = activity_log::CommandId::new(&command_id);
    match missed::send_late(lab.as_ref(), &command_id, &clean) {
        Ok(()) => {
            m.set_state(&command_id, missed::ANSWERED);
            tray::set_missed(&app, m.open_count());
            if let Some(l) = log {
                l.record(&Event::LateAnswer(id, "sent"));
            }
            Ok("Sent. The asker reads it as a late answer.".into())
        }
        Err(words) => {
            if let Some(l) = log {
                l.record(&Event::LateAnswer(id, "refused"));
            }
            Err(words.into())
        }
    }
}

#[tauri::command]
fn dismiss_missed(command_id: String, app: AppHandle) -> bool {
    let Some(m) = app.try_state::<Arc<missed::Missed>>() else {
        return false;
    };
    let done = m.set_state(&command_id, missed::DISMISSED);
    tray::set_missed(&app, m.open_count());
    done
}

/// The person started typing: hold the free-text question open longer.
#[tauri::command]
fn question_typing(questions: State<'_, Arc<QuestionBox>>, token: u64) -> bool {
    questions.typing(token)
}

#[tauri::command]
fn answer_question(questions: State<'_, Arc<QuestionBox>>, token: u64, text: String) -> bool {
    // Kept to what the Lab's reply shows; the sender gets plain text.
    questions.answer(token, &actions::display_text(&text, 1000))
}

/// Answers a button question in the window by the button's index.
#[tauri::command]
fn choose_answer(questions: State<'_, Arc<QuestionBox>>, token: u64, index: usize) -> bool {
    questions.choose(token, index)
}

/// The last approvals for the Status view, newest first.
#[tauri::command]
fn recent_approvals(home: State<'_, AgentHome>) -> Vec<approval_history::Entry> {
    approval_history::recent(&home.0)
}

/// The kept reports for the Reports view, newest first.
#[tauri::command]
fn list_reports(home: State<'_, AgentHome>) -> Vec<report::Summary> {
    report::list(&home.0)
}

/// Opens a kept report in the report window.
#[tauri::command]
fn show_report(id: String, app: AppHandle) {
    open_report_window(&app, &id);
}

/// The report the report window should show, rendered and cleaned.
#[tauri::command]
fn current_report(
    home: State<'_, AgentHome>,
    current: State<'_, CurrentReport>,
) -> Option<report::Opened> {
    let id = current.0.lock().unwrap().clone()?;
    report::open(&home.0, &id)
}

#[tauri::command]
fn delete_report(id: String, home: State<'_, AgentHome>) {
    report::delete(&home.0, &id);
}

#[tauri::command]
fn delete_all_reports(home: State<'_, AgentHome>) {
    report::delete_all(&home.0);
}

/// A repo the Sessions view offers: its folder name and its path.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct RepoChoice {
    name: String,
    path: String,
}

/// The git repos in the allowed folders, one level down.
#[tauri::command]
fn session_repos(policy: State<'_, Arc<RwLock<policy::Loaded>>>) -> Vec<RepoChoice> {
    sessions::repos_in(policy.read().unwrap().policy())
        .into_iter()
        .map(|p| RepoChoice {
            name: p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: p.display().to_string(),
        })
        .collect()
}

#[tauri::command]
fn list_sessions(app: AppHandle) -> Vec<sessions::View> {
    let views = app
        .try_state::<Arc<sessions::Sessions>>()
        .map(|s| s.list())
        .unwrap_or_default();
    tray::set_sessions(&app, views.iter().filter(|v| v.running).count());
    views
}

/// Starts a Remote Control session. Only this window calls it: no Lab
/// command reaches sessions.rs.
#[tauri::command]
fn start_session(
    folder: String,
    mode: String,
    reports: bool,
    policy: State<'_, Arc<RwLock<policy::Loaded>>>,
    app: AppHandle,
) -> Result<sessions::View, String> {
    let s = app
        .try_state::<Arc<sessions::Sessions>>()
        .ok_or("sessions are not available on this machine")?;
    let profile = std::env::var_os(paths::PROFILE_VAR)
        .ok_or_else(|| format!("{} is not set", paths::PROFILE_VAR))?;
    #[cfg(windows)]
    let claude = sessions::find_claude(Path::new(&profile), std::env::var_os("PATH"));
    #[cfg(unix)]
    let log = app.try_state::<Arc<ActivityLog>>();
    #[cfg(unix)]
    let claude = sessions_unix::find_claude_on_disk(
        Some(Path::new(&profile)),
        std::env::var_os("PATH").as_deref(),
        log.as_ref().map(|l| l.inner().as_ref()),
    );
    // The Stop hook runs this same exe in hook mode.
    let hook = if reports {
        Some(std::env::current_exe().map_err(|_| "this Agent's path is not known")?)
    } else {
        None
    };
    let view = s
        .start_with(
            policy.read().unwrap().policy(),
            &folder,
            &mode,
            claude.as_deref(),
            &sessions::local_hhmm(),
            hook.as_deref(),
        )
        .map_err(|e| e.reason())?;
    tray::set_sessions(&app, s.running());
    Ok(view)
}

#[tauri::command]
fn stop_session(id: u64, app: AppHandle) -> bool {
    let Some(s) = app.try_state::<Arc<sessions::Sessions>>() else {
        return false;
    };
    let stopped = s.stop(id);
    tray::set_sessions(&app, s.running());
    stopped
}

#[tauri::command]
fn stop_all_sessions(app: AppHandle) {
    if let Some(s) = app.try_state::<Arc<sessions::Sessions>>() {
        s.stop_all();
    }
    tray::set_sessions(&app, 0);
}

/// Every second: show the replies that sessions dropped in the inbox. A
/// reply passes only with a running session's id and token; every file is
/// deleted once read.
#[cfg(windows)]
fn watch_inbox(app: AppHandle) {
    use session_inbox::{Refusal, ToastGate};
    let Some(home) = app.try_state::<AgentHome>().map(|h| h.0.clone()) else {
        return;
    };
    std::thread::spawn(move || {
        let toasts = report_toast::ReportToasts::default();
        let gate = ToastGate::default();
        let inbox = home.join(session_inbox::INBOX_DIR);
        // Replies left from the last run have no session to check against.
        let _ = std::fs::remove_dir_all(&inbox);
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let Some(sessions) = app.try_state::<Arc<sessions::Sessions>>() else {
                continue;
            };
            let log = app.try_state::<Arc<ActivityLog>>();
            for drop in session_inbox::take(&inbox) {
                let shown = drop.and_then(|d| {
                    let name = sessions.check_drop(d.id, &d.token).ok_or(Refusal::Token)?;
                    Ok((d, name))
                });
                let (d, name) = match shown {
                    Ok(x) => x,
                    Err(why) => {
                        if let Some(log) = &log {
                            log.record(&Event::SessionReportRefused(why.as_str()));
                        }
                        continue;
                    }
                };
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|t| t.as_millis())
                    .unwrap_or(0);
                let id = format!("session-{}", d.id);
                let stored = report::Stored {
                    id: id.clone(),
                    title: name.clone(),
                    sender_kind: "session".to_owned(),
                    sender_name: name.clone(),
                    at_ms: now as u64,
                    markdown: session_inbox::report_markdown(&d.text),
                };
                if report::save(&home, &stored).is_err() {
                    continue;
                }
                if let Some(log) = &log {
                    log.record(&Event::SessionReport(name.clone()));
                }
                if gate.allow(d.id, now) {
                    let handle = app.clone();
                    let _ = toasts.show_tagged(
                        startup::TOAST_APP_ID,
                        &format!("New reply: {name}"),
                        "From a session on this machine. Click to read it.",
                        Some(&format!("s{}", d.id)),
                        move || open_report_window(&handle, &id),
                    );
                }
            }
        }
    });
}

/// The macOS form of the pass above (`sessions_unix::take_reports`). A click
/// on the notification opens the report (`mac_notify.rs`).
#[cfg(target_os = "macos")]
fn watch_inbox(app: AppHandle) {
    let Some(home) = app.try_state::<AgentHome>().map(|h| h.0.clone()) else {
        return;
    };
    std::thread::spawn(move || {
        let notices = mac_desktop::Notices::system();
        let gate = session_inbox::ToastGate::default();
        // Replies left from the last run have no session to check against.
        let _ = std::fs::remove_dir_all(home.join(session_inbox::INBOX_DIR));
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let Some(sessions) = app.try_state::<Arc<sessions::Sessions>>() else {
                continue;
            };
            let log = app.try_state::<Arc<ActivityLog>>();
            let log = log.as_ref().map(|l| l.inner().as_ref());
            let now = approval_history::now_ms();
            for reply in sessions_unix::take_reports(&sessions, &home, log, now) {
                if gate.allow(reply.session, u128::from(now)) {
                    let _ = notices.post(&mac_desktop::Note {
                        about: mac_notify::About::Report(reply.report.clone()),
                        id: reply.report,
                        title: format!("New reply: {}", reply.name),
                        body: "From a session on this machine. Click to read it.".to_owned(),
                        sound: true,
                        category: None,
                    });
                }
            }
        }
    });
}

/// Every 5 s: notice sessions that ended on their own (logged, saved) and
/// keep the tray's count true.
/// Sets "Open in 626 Terminal" in Explorer's menu, off the main thread:
/// Windows can take seconds to register the package. The package carries the
/// entry on the Windows 11 menu, for a folder, a folder's background and a
/// Markdown file. The
/// classic entries carry the rest, and all of it when the package cannot
/// register.
fn sync_explorer_menu() {
    std::thread::spawn(|| {
        let packaged = menu_package::sync();
        shell_menu::sync(packaged);
    });
}

fn watch_sessions(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(5));
        if let Some(s) = app.try_state::<Arc<sessions::Sessions>>() {
            tray::set_sessions(&app, s.running());
        }
        if let Some(m) = app.try_state::<Arc<missed::Missed>>() {
            tray::set_missed(&app, m.open_count());
        }
        // A stream starts and ends while an update waits.
        updater::relabel(&app);
    });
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
    lane: State<'_, lane::Lane>,
    flow: State<'_, Arc<EnrollFlow>>,
    slot: State<'_, ConnectionSlot>,
    app: AppHandle,
) -> EnrollView {
    // A local machine's key and phones are not touched.
    if !lane.may_call_lab() {
        return flow.view();
    }
    // Stop using the key before it is wiped.
    slot.stop();
    // The phones were paired with the old machine id.
    app.state::<Arc<pairing::PairFlow>>().cancel();
    let _ = app.state::<Arc<phones::Phones>>().remove_all();
    tray::set_status(&app, "Not enrolled");
    flow.reset()
}

/// What the Status view says about the lane.
#[tauri::command]
fn lane_status(chooser: State<'_, lane::Chooser>) -> lane::LaneView {
    chooser.view()
}

/// The click on the first-run question. Only the main window may ask, and the
/// chooser takes it only while this process has no lane.
#[tauri::command]
fn choose_lane(
    choice: lane::Choice,
    window: tauri::WebviewWindow,
    chooser: State<'_, lane::Chooser>,
    app: AppHandle,
) -> Result<lane::LaneView, String> {
    if window.label() != "main" {
        return Err("Only the Status view can choose the lane.".into());
    }
    let view = chooser.record_choice(choice).map_err(str::to_owned)?;
    if let Some(switch) = app.try_state::<Arc<lane::Switch>>() {
        tray::set_lane(&app, switch.shown(view));
    }
    Ok(view)
}

/// What the Status view shows of the wall, and its question.
#[tauri::command]
fn wall_status(app: AppHandle) -> Option<wall::WallView> {
    wall::status(&app)
}

/// A click on the lane switch or on its question in the Status view. Only the
/// main window may ask, and the page asks only for a person's click
/// (`ui/lane.js`).
#[tauri::command]
fn switch_lane(
    click: lane::Click,
    window: tauri::WebviewWindow,
    app: AppHandle,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Only the Status view can switch the lane.".into());
    }
    wall::press(&app, click);
    Ok(())
}

/// The update question of the Status view, when it is up (`updater.rs`).
#[tauri::command]
fn update_question(app: AppHandle) -> Option<&'static str> {
    updater::question(&app)
}

/// A click on an answer of the update question. Only the main window may
/// answer, and the page asks only for a person's click (`ui/update.js`).
#[tauri::command]
fn answer_update(yes: bool, window: tauri::WebviewWindow, app: AppHandle) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Only the Status view can install an update.".into());
    }
    updater::answer(&app, yes);
    Ok(())
}

/// The real key store and the real Lab transports, made for the Lab lane
/// only. This is the one place that makes them, and start-up calls it once.
fn start_parts(lane: lane::Lane) -> lane::Parts {
    lane::wire(lane, || lane::Parts {
        secrets: keystore::system_store(),
        lab: Arc::new(enrollment::HttpsLab::new(lane, enrollment::LAB_BASE_URL)),
        dial: Arc::new(move |machine_id, key| {
            Arc::new(machine_call::HttpsMachine::new(
                lane,
                enrollment::LAB_BASE_URL,
                machine_id,
                key,
            ))
        }),
    })
}

/// True when this launch is a smoke run (`smoke.rs`), which starts as a
/// login start does. Only a debug build has one: a release build does not
/// read the variable.
#[cfg(target_os = "macos")]
fn smoke_start() -> bool {
    #[cfg(debug_assertions)]
    {
        smoke::begin()
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

/// Runs the Agent on macOS, as a menu bar app: no Dock icon.
#[cfg(target_os = "macos")]
fn run_menu_bar(builder: tauri::Builder<tauri::Wry>, at_login: bool) {
    let mut app = builder
        .menu(mac_menu::build)
        .build(tauri::generate_context!())
        .expect("error while building the 626 Labs Agent");
    // The framework activates the app at launch. A login start must not come
    // to the front, so until the launch is over it is an app that cannot be
    // activated; set-up then makes it an accessory, as a normal start is from
    // the first.
    app.set_activation_policy(if at_login {
        tauri::ActivationPolicy::Prohibited
    } else {
        tauri::ActivationPolicy::Accessory
    });
    app.run(|handle, event| match event {
        // A second open of the app's bundle comes here, not as a new process.
        tauri::RunEvent::Reopen { .. } => tray::show_view(handle, tray::View::Status),
        // The framework drops the code that `exit` was given.
        #[cfg(debug_assertions)]
        tauri::RunEvent::Exit => {
            if let Some(code) = smoke::exit_code() {
                handle.cleanup_before_exit();
                std::process::exit(code);
            }
        }
        _ => {}
    });
}

/// What clicks on notifications do (`mac_notify.rs`). The click comes on a
/// system queue, so it is handled on the main thread.
#[cfg(target_os = "macos")]
fn start_notifications(app: &AppHandle) {
    let waiting = Arc::clone(app.state::<Arc<mac_notify::Waiting>>().inner());
    let handle = app.clone();
    mac_notify::start(
        waiting,
        Box::new(move |response| {
            let app = handle.clone();
            let _ = handle.run_on_main_thread(move || on_notification(&app, &response));
        }),
    );
}

#[cfg(target_os = "macos")]
fn on_notification(app: &AppHandle, response: &mac_notify::Response) {
    let home = app.try_state::<AgentHome>().map(|h| h.0.clone());
    let exists = |id: &str| {
        home.as_deref()
            .is_some_and(|h| report::open(h, id).is_some())
    };
    let waiting = app.state::<Arc<mac_notify::Waiting>>();
    let questions = app.state::<Arc<QuestionBox>>();
    match mac_notify::respond(response, &waiting, &questions, &exists) {
        mac_notify::Route::ShowQuestion => tray::show_view(app, tray::View::Question),
        mac_notify::Route::ShowReport(id) => open_report_window(app, &id),
        mac_notify::Route::ShowMissed => tray::show_view(app, tray::View::Missed),
        // `respond` has done the answer.
        mac_notify::Route::Answer { .. } | mac_notify::Route::Nothing => {}
    }
}

/// Starts the Agent.
/// Starts the local pipe for the Terminal on its own thread. Nothing here
/// touches the network: the pipe is for this user only.
fn start_pipe(app: &tauri::App) {
    let hub = Arc::new(pipe_hub::PipeHub::new());
    app.manage(Arc::clone(&hub));
    let log = app
        .try_state::<Arc<ActivityLog>>()
        .map(|l| Arc::clone(l.inner()));
    let results = Arc::new(run_result::RunResults::new(log.clone()));
    app.manage(Arc::clone(&results));
    pipe_hub::start_server(hub, results, log);
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let show = startup::shows_window(&args);
    #[cfg(target_os = "macos")]
    let at_login = startup::launched_at_login(&args);
    // Before anything is built: a smoke run stops here unless the lane is local.
    // It starts as a login start does and shows no window.
    #[cfg(target_os = "macos")]
    let (at_login, show) = if smoke_start() {
        (true, false)
    } else {
        (at_login, show)
    };
    // A restart of the Agent: the old process is gone before anything is built.
    wall::wait_for_old(&args);

    let builder = tauri::Builder::default()
        // A second launch exits and brings the first instance forward.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // A smoke run notes the second launch and shows no window.
            #[cfg(all(debug_assertions, target_os = "macos"))]
            if smoke::second_launch() {
                return;
            }
            tray::show_view(app, tray::View::Status);
        }))
        .setup(move |app| {
            app.manage(ConnectionSlot::default());
            app.manage(CurrentReport::default());
            app.manage(Arc::new(QuestionBox::default()));
            #[cfg(target_os = "macos")]
            app.manage(Arc::new(mac_notify::Waiting::default()));
            let mut connect_home: Option<PathBuf> = None;
            if let Some(home) = paths::agent_home_dir_from_env() {
                // Before anything writes in it: the pipe takes only a folder
                // that the user alone can open. A home that is wider is
                // narrowed first.
                #[cfg(unix)]
                let _ = files::make_dir(&home);
                #[cfg(unix)]
                let _ = pipe::transport::make_home(&home);
                let log = Arc::new(ActivityLog::new(
                    &home.join("logs"),
                    DEFAULT_MAX_BYTES,
                    DEFAULT_KEEP,
                ));
                log.record(&Event::Started);
                // Sessions run in one Job Object for the Agent's life:
                // when the Agent exits, Windows ends them.
                #[cfg(windows)]
                if let Ok(launcher) = sessions::job::JobLauncher::new() {
                    let s = sessions::Sessions::new(home.clone(), Box::new(launcher))
                        .with_log(Arc::clone(&log));
                    app.manage(Arc::new(s));
                }
                // On macOS there is no job: each session has a watcher, this
                // same program, that ends it when the Agent is gone.
                #[cfg(unix)]
                if let Ok(me) = std::env::current_exe() {
                    let launcher = sessions_unix::UnixLauncher::new(me);
                    let s = sessions::Sessions::new(home.clone(), Box::new(launcher))
                        .with_log(Arc::clone(&log));
                    app.manage(Arc::new(s));
                }
                // Read once. Nothing changes it while the Agent runs.
                let lane = lane::at_start(&home);
                app.manage(lane);
                app.manage(lane::Chooser::new(lane, home.clone()));
                // Shut when the person puts the wall up: from then on nothing
                // in this process reaches the Lab.
                let shut = lane::Wall::default();
                app.manage(Arc::new(lane::Switch::new(home.clone(), shut.clone())));
                let parts = start_parts(lane).behind(&shut);
                let flows = lane::flows(lane, &home, parts, Some(Arc::clone(&log)));
                app.manage(flows.line);
                app.manage(flows.pair);
                app.manage(flows.answers);
                app.manage(flows.phones);
                app.manage(log);
                app.manage(Arc::new(missed::Missed::new(home.clone())));
                app.manage(AgentHome(home.clone()));
                if let Some(profile) = std::env::var_os(paths::PROFILE_VAR) {
                    // Read once at start. Only the Settings window changes it (B7).
                    let loaded = policy::load_or_create(&home, std::path::Path::new(&profile));
                    app.manage(Arc::new(RwLock::new(loaded)));
                }
                let flow = flows.enroll;
                let (handle, hook_home) = (app.handle().clone(), home.clone());
                flow.set_on_enrolled(Box::new(move || connect(&handle, &hook_home)));
                app.manage(flow);
                connect_home = Some(home);
            }
            // Rewritten each start, so a moved install keeps starting at login.
            // A failure is not fatal: the Agent still runs this session.
            let _ = startup::enable();
            // "Open in 626 Terminal" in Explorer's menu, also set at each
            // start. Not from a debug build: it would point the menu at the
            // build folder.
            if !cfg!(debug_assertions) {
                sync_explorer_menu();
            }
            #[cfg(windows)]
            {
                let _ = startup::register_toast_app_id();
                // A question toast from the last run has nobody to answer to.
                question_toast::clear_questions(startup::TOAST_APP_ID);
            }
            app.manage(updater::Pending::default());
            app.manage(updater::Gate::default());
            start_pipe(app);
            // A menu bar app: no Dock icon (see run_menu_bar).
            #[cfg(target_os = "macos")]
            app.handle()
                .set_activation_policy(tauri::ActivationPolicy::Accessory)?;
            tray::build(app.handle())?;
            watch_sessions(app.handle().clone());
            #[cfg(any(windows, target_os = "macos"))]
            watch_inbox(app.handle().clone());
            updater::spawn(app.handle());
            #[cfg(target_os = "macos")]
            start_notifications(app.handle());
            match connect_home {
                Some(home) => connect(app.handle(), &home),
                None => tray::set_status(app.handle(), "Not enrolled"),
            }
            if show {
                tray::show_view(app.handle(), tray::View::Status);
            }
            #[cfg(all(debug_assertions, target_os = "macos"))]
            smoke::watch(app.handle().clone());
            Ok(())
        })
        // Closing the window hides it; Quit in the tray ends the Agent.
        .invoke_handler(tauri::generate_handler![
            enrollment_status,
            start_enrollment,
            reset_enrollment,
            connection_status,
            pending_question,
            answer_question,
            question_typing,
            question_draft,
            list_missed,
            dismiss_missed,
            send_late_answer,
            choose_answer,
            recent_approvals,
            list_reports,
            show_report,
            current_report,
            delete_report,
            delete_all_reports,
            session_repos,
            list_sessions,
            start_session,
            stop_session,
            stop_all_sessions,
            get_settings,
            save_settings,
            recipes_list,
            recipes_save,
            recipes_check_folder,
            timed_list,
            timed_revoke,
            timed_revoke_all,
            phones_list,
            phones_remove,
            phones_remove_all,
            pair_status,
            pair_start,
            pair_cancel,
            pair_confirm,
            lane_status,
            choose_lane,
            wall_status,
            switch_lane,
            update_question,
            answer_update
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        });
    #[cfg(not(target_os = "macos"))]
    builder
        .run(tauri::generate_context!())
        .expect("error while running the 626 Labs Agent");
    #[cfg(target_os = "macos")]
    run_menu_bar(builder, at_login);
}

#[cfg(test)]
mod tests {
    /// A release build has no smoke run, with the variable set or not. This
    /// test is in a release build of the tests only:
    /// `cargo test -p agent --release smoke`.
    #[cfg(all(not(debug_assertions), target_os = "macos"))]
    #[test]
    fn smoke_mode_is_off_in_a_release_build() {
        let out = std::env::temp_dir().join(format!("smoke-off-{}.json", std::process::id()));
        std::env::set_var("LABS_AGENT_SMOKE_OUT", &out);
        let answer = super::smoke_start();
        std::env::remove_var("LABS_AGENT_SMOKE_OUT");
        assert!(!answer);
        assert!(!out.exists());
    }

    /// The macOS menu has no Quit, neither the system's item nor the key
    /// (see `mac_menu.rs`).
    #[test]
    fn the_macos_menu_has_no_quit() {
        let src = include_str!("mac_menu.rs").replace("\r\n", "\n");
        assert!(src.contains("PredefinedMenuItem::close_window(app, None)?"));
        for line in src.lines().filter(|l| !l.trim_start().starts_with("//")) {
            assert!(!line.contains("::quit("), "{line}");
            assert!(!line.contains("Cmd+Q"), "{line}");
        }
    }

    /// The Mac desktop starts one program, in one place, and never a shell.
    #[test]
    fn the_mac_desktop_starts_one_program_and_no_shell() {
        let src = include_str!("mac_desktop.rs").replace("\r\n", "\n");
        let code = &src[..src.find("\n#[cfg(test)]\n").unwrap()];
        assert_eq!(code.matches("Command::new").count(), 1);
        let runner = &code[code.find("impl Runner for Spawn {").unwrap()..];
        let runner = &runner[..runner.find("\n}\n").unwrap()];
        assert!(runner.contains("Command::new(call.program)"), "{runner}");
        assert!(code.contains("pub const OPEN: &str = \"/usr/bin/open\";"));
        assert_eq!(code.matches("program: OPEN,").count(), 1);
        assert_eq!(
            code.matches("program: ").count(),
            2,
            "the field and one use"
        );
        // The list of refused types names the shells; nothing else may.
        let list = code.find("pub const NEVER_TYPES").unwrap();
        let end = list + code[list..].find("];").unwrap();
        let rest = [&code[..list], &code[end..]].concat();
        for word in [
            "\"sh\"",
            "\"bash\"",
            "\"zsh\"",
            "osascript",
            "/bin/sh",
            "/bin/bash",
            "/bin/zsh",
            "\"-c\"",
        ] {
            assert!(!rest.contains(word), "{word}");
        }
    }

    /// An approval prompt comes to the front on macOS while the person may be
    /// typing elsewhere, so no button has the focus there.
    #[test]
    fn no_answer_button_is_focused_on_a_mac() {
        let src = include_str!("../ui/question.js").replace("\r\n", "\n");
        let guarded =
            "if (box.firstChild && !/^Mac/.test(navigator.platform)) box.firstChild.focus();";
        assert_eq!(src.matches(guarded).count(), 1);
        assert_eq!(src.matches("firstChild.focus()").count(), 1);
    }

    /// The lane is checked before the app, its tray, its pipe or its store
    /// exist.
    #[test]
    fn the_smoke_run_is_asked_for_before_anything_is_built() {
        let src = include_str!("lib.rs").replace("\r\n", "\n");
        let code = &src[..src.find("\nmod tests {").unwrap()];
        let run = &code[code.find("\npub fn run()").unwrap()..];
        let asked = run.find("smoke_start()").expect("the question");
        let built = run.find("tauri::Builder::default()").expect("the app");
        assert!(asked < built, "{run}");
    }

    /// A webview built from the main thread comes up blank on Windows (0.3.0
    /// shipped that way). The report window must be built off it.
    #[test]
    fn the_report_window_is_never_built_on_the_main_thread() {
        // CI checks out with CRLF line endings.
        let src = include_str!("lib.rs").replace("\r\n", "\n");
        let start = src.find("fn open_report_window").unwrap();
        let body = &src[start..start + src[start..].find("\n}\n").unwrap()];
        assert!(body.contains("std::thread::spawn"), "{body}");
        assert!(
            !body.contains(&["run_on", "_main_thread"].concat()),
            "{body}"
        );
    }

    /// Windows can take seconds to register the menu package, so that work
    /// never runs on the thread that builds the app. The classic entries
    /// are set after it, from its result.
    #[test]
    fn the_explorer_menu_is_set_off_the_main_thread_package_first() {
        let src = include_str!("lib.rs").replace("\r\n", "\n");
        let start = src.find("fn sync_explorer_menu").unwrap();
        let body = &src[start..start + src[start..].find("\n}\n").unwrap()];
        let spawn = body.find("std::thread::spawn(|| {").expect("a thread");
        let package = body
            .find("let packaged = menu_package::sync();")
            .expect("the package step");
        let classic = body
            .find("shell_menu::sync(packaged);")
            .expect("the classic step, with the package's result");
        assert!(spawn < package && package < classic, "{body}");
        // Nothing sets the menu outside that function.
        let code = &src[..src.find("\nmod tests {").unwrap()];
        assert_eq!(code.matches("menu_package::sync(").count(), 1);
        assert_eq!(code.matches("shell_menu::sync(").count(), 1);
    }

    /// A debug build would point Explorer's menu at the build folder.
    #[test]
    fn a_debug_build_never_sets_the_explorer_menu() {
        let src = include_str!("lib.rs").replace("\r\n", "\n");
        let guarded = [
            "if !cfg!(debug_assertions) {\n",
            "                sync_explorer_menu();\n",
            "            }",
        ]
        .concat();
        let code = &src[..src.find("\nmod tests {").unwrap()];
        assert_eq!(code.matches(&guarded).count(), 1);
        // The one call, and the definition.
        assert_eq!(code.matches("sync_explorer_menu()").count(), 2);
    }

    /// `proposeCommand` and `runRecipe` reach the approval bar on Windows and
    /// on macOS: nothing stands between the terminal route and the proposals,
    /// so no platform gate can take one of them away.
    #[test]
    fn both_platforms_give_the_executor_the_route_to_the_approval_bar() {
        let src = include_str!("lib.rs").replace("\r\n", "\n");
        let code: String = src[..src.find("\nmod tests {").unwrap()]
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect();
        assert_eq!(code.matches("propose::Proposals::new(").count(), 1);
        assert_eq!(code.matches("with_proposals(").count(), 1);
        assert!(code.contains(r#"#[cfg(any(windows,target_os="macos"))]ifletSome(policy)="#));
        let route = [
            "actions=actions.with_terminal_route(actions::TerminalRoute::new(",
            "Arc::clone(hub.inner())asArc<dynpipe_hub::Terminal>,",
            "pipe_hub::terminal_exe_beside,",
            "));",
            "{letmutproposals=propose::Proposals::new(",
        ]
        .concat();
        assert!(code.contains(&route));
    }
}
