//! Updates from the signed GitHub release, through Velopack.
//!
//! The Agent checks 2 minutes after start, then every 6 hours. It only
//! downloads: Velopack checks the package's SHA-256 against the release
//! feed, and VelopackApp (main.rs) installs a downloaded update at the next
//! start. The tray item "Restart to install" applies it at once.
//!
//! A dev build is not installed, so `UpdateManager::new` fails and nothing
//! here runs.
//!
//! Velopack is a Windows dependency. Off Windows `spawn` and
//! `restart_to_install` do nothing until item 21 of the macOS port list
//! builds the Mac updater.

#[cfg(windows)]
use std::sync::Mutex;
#[cfg(windows)]
use std::time::Duration;

use tauri::menu::MenuItem;
#[cfg(windows)]
use tauri::Manager;
use tauri::{AppHandle, Wry};
#[cfg(windows)]
use velopack::sources::GithubSource;
#[cfg(windows)]
use velopack::{UpdateCheck, UpdateManager, VelopackAsset};

#[cfg(windows)]
use crate::activity_log::{ActivityLog, Event};
#[cfg(windows)]
use crate::startup::AUTOSTART_ARG;

/// The public repo whose releases carry the signed packages.
pub const REPO_URL: &str = "https://github.com/estevanhernandez-stack-ed/626labs-terminal";
/// The tray item id.
pub const UPDATE_ID: &str = "update";
/// The tray item text while nothing is waiting.
pub const UP_TO_DATE: &str = "Up to date";
#[cfg(windows)]
const FIRST_CHECK: Duration = Duration::from_secs(120);
#[cfg(windows)]
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// The tray item, managed so the update thread can change it.
pub struct UpdateItem(pub MenuItem<Wry>);

/// The downloaded update, waiting for a restart.
#[cfg(windows)]
#[derive(Default)]
pub struct Pending(pub Mutex<Option<VelopackAsset>>);

/// Off Windows no update is ever waiting.
#[cfg(not(windows))]
#[derive(Default)]
pub struct Pending {}

/// A version from the feed, cut to digits and dots, so it is safe in the
/// tray and the log.
pub fn clean_version(raw: &str) -> String {
    raw.chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .take(20)
        .collect()
}

/// The tray text for a waiting update.
pub fn restart_label(version: &str) -> String {
    format!("Restart to install {version}")
}

/// Starts the update thread. Returns at once; does nothing on a dev build.
#[cfg(windows)]
pub fn spawn(app: &AppHandle) {
    let source = GithubSource::new(REPO_URL, None, false);
    let Ok(manager) = UpdateManager::new(source, None, None) else {
        return;
    };
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FIRST_CHECK);
        loop {
            check_once(&app, &manager);
            std::thread::sleep(EVERY);
        }
    });
}

#[cfg(windows)]
fn check_once(app: &AppHandle, manager: &UpdateManager) {
    // One update waits at a time; a later check finds the newer one after
    // the restart.
    if let Some(asset) = manager.get_update_pending_restart() {
        ready(app, asset);
        return;
    }
    let Ok(UpdateCheck::UpdateAvailable(info)) = manager.check_for_updates() else {
        return;
    };
    if manager.download_updates(&info, None).is_ok() {
        ready(app, info.TargetFullRelease.clone());
    }
}

#[cfg(windows)]
fn ready(app: &AppHandle, asset: VelopackAsset) {
    let version = clean_version(&asset.Version);
    if let Some(log) = app.try_state::<std::sync::Arc<ActivityLog>>() {
        log.record(&Event::UpdateReady(version.clone()));
    }
    if let Some(item) = app.try_state::<UpdateItem>() {
        let _ = item.0.set_text(restart_label(&version));
        let _ = item.0.set_enabled(true);
    }
    if let Some(pending) = app.try_state::<Pending>() {
        *pending.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(asset);
    }
}

/// Does nothing off Windows.
#[cfg(not(windows))]
pub fn spawn(_app: &AppHandle) {}

/// Does nothing off Windows.
#[cfg(not(windows))]
pub fn restart_to_install(_app: &AppHandle) {}

/// The tray click: applies the waiting update and restarts into the tray.
#[cfg(windows)]
pub fn restart_to_install(app: &AppHandle) {
    let Some(asset) = app
        .try_state::<Pending>()
        .and_then(|p| p.0.lock().unwrap_or_else(|e| e.into_inner()).clone())
    else {
        return;
    };
    let source = GithubSource::new(REPO_URL, None, false);
    if let Ok(manager) = UpdateManager::new(source, None, None) {
        if let Some(log) = app.try_state::<std::sync::Arc<ActivityLog>>() {
            log.record(&Event::Stopped);
        }
        // Velopack waits for this process to exit, swaps the files with no
        // window, and starts the new version in the tray.
        if manager
            .wait_exit_then_apply_updates(&asset, true, true, [AUTOSTART_ARG])
            .is_ok()
        {
            app.exit(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_feed_version_is_cut_to_digits_and_dots() {
        assert_eq!(clean_version("0.1.2"), "0.1.2");
        assert_eq!(clean_version("0.1.2-beta<b>"), "0.1.2");
        assert_eq!(clean_version("1.2.3\nstarted"), "1.2.3");
        assert_eq!(clean_version("x1.0"), "");
        assert_eq!(clean_version(&"9".repeat(50)).len(), 20);
    }

    #[test]
    fn the_tray_text_names_the_version() {
        assert_eq!(restart_label("0.1.2"), "Restart to install 0.1.2");
    }
}
