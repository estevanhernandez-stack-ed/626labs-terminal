//! The tray icon: Status, Missed (with the open count), Sessions (with the
//! running count), Stop all
//! sessions, Reports, Recipes, Settings, the lane and its switch, the update
//! item and Quit.
//!
//! Status and Settings open the one main window at that view. Closing the
//! window hides it; the Agent keeps running in the tray until Quit.
//!
//! On macOS this is the menu bar item, with the same menu. Its icon is a
//! template (black with alpha), so the system tints it for the bar. A left
//! click opens the menu on both.

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Runtime};

use crate::updater;

use std::sync::Arc;

use crate::activity_log::{ActivityLog, Event};
use crate::lane::{self, Shown};

/// Menu item ids.
pub const STATUS_ID: &str = "status";
pub const SETTINGS_ID: &str = "settings";
pub const REPORTS_ID: &str = "reports";
pub const SESSIONS_ID: &str = "sessions";
pub const RECIPES_ID: &str = "recipes";
pub const TIMED_ID: &str = "timed";
pub const PHONES_ID: &str = "phones";
pub const MISSED_ID: &str = "missed";
pub const STOP_SESSIONS_ID: &str = "stop-sessions";
pub const QUIT_ID: &str = "quit";
/// The line that says the lane. It is never clickable.
pub const LANE_STATE_ID: &str = "lane-state";
/// The switch: a person's click is one of the two ways to it (`wall.rs`).
pub const LANE_SWITCH_ID: &str = "lane-switch";

/// The views of the main window, selected by the URL hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Status,
    Settings,
    /// The kept reports.
    Reports,
    /// Named recipes, written on this machine only.
    Recipes,
    /// Timed approvals: what may run without a prompt, and until when.
    Timed,
    /// The phones that may answer for a person at this machine.
    Phones,
    /// Remote Control sessions started here.
    Sessions,
    /// Questions and approval prompts nobody answered in time.
    Missed,
    /// A free-text question waiting for an answer.
    Question,
}

impl View {
    pub fn hash(self) -> &'static str {
        match self {
            View::Status => "status",
            View::Settings => "settings",
            View::Reports => "reports",
            View::Recipes => "recipes",
            View::Timed => "timed",
            View::Phones => "phones",
            View::Sessions => "sessions",
            View::Missed => "missed",
            View::Question => "question",
        }
    }
}

/// What a tray menu click does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Show(View),
    /// Apply a downloaded update and restart.
    Update,
    StopSessions,
    /// Put the wall up, or ask about taking it down.
    LaneSwitch,
    Quit,
    Ignore,
}

pub fn action_for(menu_id: &str) -> TrayAction {
    match menu_id {
        STATUS_ID => TrayAction::Show(View::Status),
        SETTINGS_ID => TrayAction::Show(View::Settings),
        REPORTS_ID => TrayAction::Show(View::Reports),
        RECIPES_ID => TrayAction::Show(View::Recipes),
        TIMED_ID => TrayAction::Show(View::Timed),
        PHONES_ID => TrayAction::Show(View::Phones),
        SESSIONS_ID => TrayAction::Show(View::Sessions),
        MISSED_ID => TrayAction::Show(View::Missed),
        STOP_SESSIONS_ID => TrayAction::StopSessions,
        updater::UPDATE_ID => TrayAction::Update,
        LANE_SWITCH_ID => TrayAction::LaneSwitch,
        QUIT_ID => TrayAction::Quit,
        _ => TrayAction::Ignore,
    }
}

/// Shows the main window at `view` and brings it forward.
pub fn show_view<R: Runtime>(app: &AppHandle<R>, view: View) {
    if let Some(window) = app.get_webview_window("main") {
        // The hash is one of two fixed words, never outside input.
        let _ = window.eval(format!("window.location.hash = '{}';", view.hash()));
        // A hidden app (Cmd+H) shows no window until the app is shown.
        #[cfg(target_os = "macos")]
        let _ = app.show();
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Puts the connection state in the tray tooltip.
pub fn set_status<R: Runtime>(app: &AppHandle<R>, label: &str) {
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_tooltip(Some(format!("626 Labs Agent: {label}")));
    }
}

/// The tray's Missed item, so the count stays true.
pub struct MissedItem(MenuItem<tauri::Wry>);

pub fn missed_label(open: usize) -> String {
    match open {
        0 => "Missed".to_owned(),
        n => format!("Missed ({n})"),
    }
}

/// Shows how many missed prompts still wait.
pub fn set_missed<R: Runtime>(app: &AppHandle<R>, open: usize) {
    if let Some(item) = app.try_state::<MissedItem>() {
        let _ = item.0.set_text(missed_label(open));
    }
}

/// The tray's Sessions items, so the count stays true.
pub struct SessionItems {
    view: MenuItem<tauri::Wry>,
    stop: MenuItem<tauri::Wry>,
}

pub fn sessions_label(running: usize) -> String {
    match running {
        0 => "Sessions".to_owned(),
        n => format!("Sessions ({n} running)"),
    }
}

/// Shows the running count on the tray item; Stop all is on only when
/// something runs.
pub fn set_sessions<R: Runtime>(app: &AppHandle<R>, running: usize) {
    if let Some(items) = app.try_state::<SessionItems>() {
        let _ = items.view.set_text(sessions_label(running));
        let _ = items.stop.set_enabled(running > 0);
    }
}

/// The two lane items: their texts and whether the switch can be clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaneMenu {
    pub state: &'static str,
    pub switch: &'static str,
    pub on: bool,
}

/// The menu's words for each state. The Status view takes the same switch,
/// and the same state line but for the local lane (`wall.rs`). The switch
/// says only what it does: the state line and the question say the rest.
pub fn lane_menu(shown: Shown) -> LaneMenu {
    const DOWN: &str = "Take the wall down…";
    let (state, switch, on) = match shown {
        Shown::Lab => ("Lab connection: on", "Put the wall up", true),
        Shown::Local => ("Wall up: local only", DOWN, true),
        Shown::Ask => ("Not connected yet", "Choose in Status…", true),
        Shown::Damaged => ("Wall up: local only (lane file damaged)", DOWN, false),
    };
    LaneMenu { state, switch, on }
}

/// The tray's lane items, so they follow the first-run choice.
pub struct LaneItems {
    state: MenuItem<tauri::Wry>,
    switch: MenuItem<tauri::Wry>,
}

pub fn set_lane<R: Runtime>(app: &AppHandle<R>, shown: Shown) {
    if let Some(items) = app.try_state::<LaneItems>() {
        let words = lane_menu(shown);
        let _ = items.state.set_text(words.state);
        let _ = items.switch.set_text(words.switch);
        let _ = items.switch.set_enabled(words.on);
    }
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, STATUS_ID, "Status", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, SETTINGS_ID, "Settings", true, None::<&str>)?;
    let reports = MenuItem::with_id(app, REPORTS_ID, "Reports", true, None::<&str>)?;
    let recipes = MenuItem::with_id(app, RECIPES_ID, "Recipes", true, None::<&str>)?;
    let timed = MenuItem::with_id(app, TIMED_ID, "Timed approvals", true, None::<&str>)?;
    let phones = MenuItem::with_id(app, PHONES_ID, "Phones", true, None::<&str>)?;
    let sessions = MenuItem::with_id(app, SESSIONS_ID, sessions_label(0), true, None::<&str>)?;
    let missed = MenuItem::with_id(app, MISSED_ID, missed_label(0), true, None::<&str>)?;
    let stop_sessions = MenuItem::with_id(
        app,
        STOP_SESSIONS_ID,
        "Stop all sessions",
        false,
        None::<&str>,
    )?;
    // With no Agent home there is no switch, and a click does nothing.
    let shown = app
        .try_state::<Arc<lane::Switch>>()
        .map_or(Shown::Ask, |s| s.shown(app.state::<lane::Chooser>().view()));
    let words = lane_menu(shown);
    let lane_state = MenuItem::with_id(app, LANE_STATE_ID, words.state, false, None::<&str>)?;
    let lane_switch = MenuItem::with_id(app, LANE_SWITCH_ID, words.switch, words.on, None::<&str>)?;
    // Disabled until an update is downloaded (updater.rs).
    let update = MenuItem::with_id(
        app,
        updater::UPDATE_ID,
        updater::idle_label(),
        false,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, QUIT_ID, "Quit", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[
            &status,
            &missed,
            &sessions,
            &stop_sessions,
            &reports,
            &recipes,
            &timed,
            &phones,
            &settings,
            &lane_state,
            &lane_switch,
            &update,
            &separator,
            &quit,
        ],
    )?;
    #[cfg(all(debug_assertions, target_os = "macos"))]
    crate::smoke::built_menu(&menu)?;
    app.manage(updater::UpdateItem(update));
    app.manage(MissedItem(missed));
    app.manage(LaneItems {
        state: lane_state,
        switch: lane_switch,
    });
    app.manage(SessionItems {
        view: sessions,
        stop: stop_sessions,
    });

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("626 Labs Agent")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match action_for(event.id.as_ref()) {
            TrayAction::Show(view) => show_view(app, view),
            TrayAction::Update => updater::restart_to_install(app),
            // A click in the native menu, so a person's.
            TrayAction::LaneSwitch => crate::wall::press(app, lane::Click::Switch),
            TrayAction::StopSessions => {
                if let Some(s) = app.try_state::<Arc<crate::sessions::Sessions>>() {
                    s.stop_all();
                }
                set_sessions(app, 0);
            }
            TrayAction::Quit => {
                // The job would end them anyway; this also closes their records.
                if let Some(s) = app.try_state::<Arc<crate::sessions::Sessions>>() {
                    s.stop_all();
                }
                if let Some(log) = app.try_state::<Arc<ActivityLog>>() {
                    log.record(&Event::Stopped);
                }
                // Quit stays quit: a Terminal that looks for an Agent after
                // this finds no rendezvous, and launchd starts nothing.
                #[cfg(target_os = "macos")]
                pipe::transport::rendezvous_off();
                app.exit(0);
            }
            TrayAction::Ignore => {}
        });
    #[cfg(not(target_os = "macos"))]
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    // 36 px for the bar's 18 points.
    #[cfg(target_os = "macos")]
    {
        tray = tray
            .icon(tauri::include_image!("icons/tray-template@2x.png"))
            .icon_as_template(true);
    }
    tray.build(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_each_menu_item() {
        assert_eq!(action_for("status"), TrayAction::Show(View::Status));
        assert_eq!(action_for("settings"), TrayAction::Show(View::Settings));
        assert_eq!(action_for("reports"), TrayAction::Show(View::Reports));
        assert_eq!(action_for("recipes"), TrayAction::Show(View::Recipes));
        assert_eq!(action_for("timed"), TrayAction::Show(View::Timed));
        assert_eq!(action_for("sessions"), TrayAction::Show(View::Sessions));
        assert_eq!(action_for("missed"), TrayAction::Show(View::Missed));
        assert_eq!(action_for("stop-sessions"), TrayAction::StopSessions);
        assert_eq!(action_for("quit"), TrayAction::Quit);
        assert_eq!(action_for("update"), TrayAction::Update);
        assert_eq!(action_for("lane-switch"), TrayAction::LaneSwitch);
        // The lane line is never an action.
        assert_eq!(action_for("lane-state"), TrayAction::Ignore);
        assert_eq!(action_for("anything else"), TrayAction::Ignore);
    }

    #[test]
    fn the_missed_item_shows_the_open_count() {
        assert_eq!(missed_label(0), "Missed");
        assert_eq!(missed_label(3), "Missed (3)");
    }

    #[test]
    fn the_sessions_item_shows_the_running_count() {
        assert_eq!(sessions_label(0), "Sessions");
        assert_eq!(sessions_label(2), "Sessions (2 running)");
    }

    /// Both platforms build their menu from this one list, in this order.
    #[test]
    fn the_menu_is_one_list_for_every_platform() {
        let src = include_str!("tray.rs").replace("\r\n", "\n");
        let code = &src[..src.find("\nmod tests {").unwrap()];
        assert_eq!(code.matches("Menu::with_items(").count(), 1);
        let start = code.find("Menu::with_items(").unwrap();
        let list = &code[start..start + code[start..].find("\n    )?;").unwrap()];
        let names: Vec<&str> = list
            .lines()
            .filter_map(|l| l.trim().strip_prefix('&')?.strip_suffix(','))
            .collect();
        assert_eq!(
            names,
            [
                "status",
                "missed",
                "sessions",
                "stop_sessions",
                "reports",
                "recipes",
                "timed",
                "phones",
                "settings",
                "lane_state",
                "lane_switch",
                "update",
                "separator",
                "quit",
            ]
        );
    }

    #[test]
    fn the_lane_items_say_each_of_the_four_states() {
        let down = "Take the wall down…";
        for (shown, state, switch, on) in [
            (Shown::Lab, "Lab connection: on", "Put the wall up", true),
            (Shown::Local, "Wall up: local only", down, true),
            (Shown::Ask, "Not connected yet", "Choose in Status…", true),
            (
                Shown::Damaged,
                "Wall up: local only (lane file damaged)",
                down,
                false,
            ),
        ] {
            assert_eq!(lane_menu(shown), LaneMenu { state, switch, on });
        }
        assert_eq!(
            (LANE_STATE_ID, LANE_SWITCH_ID),
            ("lane-state", "lane-switch")
        );
        // The line is built disabled.
        let src = include_str!("tray.rs").replace("\r\n", "\n");
        assert!(src.contains("MenuItem::with_id(app, LANE_STATE_ID, words.state, false,"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_menu_bar_icons_are_black_with_alpha() {
        for (icon, side) in [
            (tauri::include_image!("icons/tray-template.png"), 18),
            (tauri::include_image!("icons/tray-template@2x.png"), 36),
        ] {
            assert_eq!((icon.width(), icon.height()), (side, side));
            let pixels: Vec<&[u8]> = icon.rgba().chunks(4).collect();
            assert!(pixels.iter().all(|p| p[..3] == [0, 0, 0]));
            // Clear in the corner and solid in the middle: a dot, not a square.
            assert_eq!(pixels[0][3], 0);
            assert_eq!(pixels[(side * (side / 2) + side / 2) as usize][3], 255);
        }
    }

    #[test]
    fn view_hashes_are_fixed_words() {
        for view in [
            View::Status,
            View::Settings,
            View::Reports,
            View::Recipes,
            View::Timed,
            View::Phones,
            View::Sessions,
            View::Missed,
            View::Question,
        ] {
            assert!(view.hash().bytes().all(|b| b.is_ascii_lowercase()));
        }
    }
}
