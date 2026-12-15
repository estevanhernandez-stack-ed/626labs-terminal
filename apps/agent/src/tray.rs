//! The tray icon: Status, Reports, Settings, the update item and Quit.
//!
//! Status and Settings open the one main window at that view. Closing the
//! window hides it; the Agent keeps running in the tray until Quit.

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Runtime};

use crate::updater;

use std::sync::Arc;

use crate::activity_log::{ActivityLog, Event};

/// Menu item ids.
pub const STATUS_ID: &str = "status";
pub const SETTINGS_ID: &str = "settings";
pub const REPORTS_ID: &str = "reports";
pub const QUIT_ID: &str = "quit";

/// The views of the main window, selected by the URL hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Status,
    Settings,
    /// The kept reports.
    Reports,
    /// A free-text question waiting for an answer.
    Question,
}

impl View {
    pub fn hash(self) -> &'static str {
        match self {
            View::Status => "status",
            View::Settings => "settings",
            View::Reports => "reports",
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
    Quit,
    Ignore,
}

pub fn action_for(menu_id: &str) -> TrayAction {
    match menu_id {
        STATUS_ID => TrayAction::Show(View::Status),
        SETTINGS_ID => TrayAction::Show(View::Settings),
        REPORTS_ID => TrayAction::Show(View::Reports),
        updater::UPDATE_ID => TrayAction::Update,
        QUIT_ID => TrayAction::Quit,
        _ => TrayAction::Ignore,
    }
}

/// Shows the main window at `view` and brings it forward.
pub fn show_view<R: Runtime>(app: &AppHandle<R>, view: View) {
    if let Some(window) = app.get_webview_window("main") {
        // The hash is one of two fixed words, never outside input.
        let _ = window.eval(format!("window.location.hash = '{}';", view.hash()));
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

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, STATUS_ID, "Status", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, SETTINGS_ID, "Settings", true, None::<&str>)?;
    let reports = MenuItem::with_id(app, REPORTS_ID, "Reports", true, None::<&str>)?;
    // Disabled until an update is downloaded (updater.rs).
    let update = MenuItem::with_id(
        app,
        updater::UPDATE_ID,
        updater::UP_TO_DATE,
        false,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, QUIT_ID, "Quit", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[&status, &reports, &settings, &update, &separator, &quit],
    )?;
    app.manage(updater::UpdateItem(update));

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("626 Labs Agent")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match action_for(event.id.as_ref()) {
            TrayAction::Show(view) => show_view(app, view),
            TrayAction::Update => updater::restart_to_install(app),
            TrayAction::Quit => {
                if let Some(log) = app.try_state::<Arc<ActivityLog>>() {
                    log.record(&Event::Stopped);
                }
                app.exit(0);
            }
            TrayAction::Ignore => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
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
        assert_eq!(action_for("quit"), TrayAction::Quit);
        assert_eq!(action_for("update"), TrayAction::Update);
        assert_eq!(action_for("anything else"), TrayAction::Ignore);
    }

    #[test]
    fn view_hashes_are_fixed_words() {
        for view in [View::Status, View::Settings, View::Reports, View::Question] {
            assert!(view.hash().bytes().all(|b| b.is_ascii_lowercase()));
        }
    }
}
