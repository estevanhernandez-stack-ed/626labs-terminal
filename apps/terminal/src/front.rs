//! When the window may come to the front.
//!
//! The Terminal brings its window forward by itself in four cases: at
//! start, at a second start (which hands its folder or file to the window
//! that runs), when the Agent sends an approval, and while an approval
//! waits (the window stays above the others).
//!
//! On air (broadcast mode on) it does none of them. The window is in a live
//! capture then, and another program has the keyboard: a game, a recorder.
//! Taking the front takes that program's keys. It is worse than a plain
//! focus change, because the framework's focus call, when Windows refuses
//! it, sends an Alt key press to whatever is in front and tries again.
//!
//! So on air the window asks for attention instead (on Windows the taskbar
//! button flashes) and stays where it is. A person's own click still brings
//! it forward. The mode at start is the one `broadcast.json` holds.

use tauri::{AppHandle, Manager};

use crate::broadcast::Broadcast;

/// The label of the one window.
pub const MAIN: &str = "main";

/// Whether the window may come forward by itself.
pub fn may_take(on_air: bool) -> bool {
    !on_air
}

fn on_air(app: &AppHandle) -> bool {
    app.try_state::<Broadcast>().is_some_and(|m| m.is_on())
}

/// Opens the window at start. `tauri.conf.json` describes it and has
/// `create: false`, so this is the only place that makes it. On air, on
/// Windows, it is shown without being made active.
pub fn open_main(app: &tauri::App) -> tauri::Result<()> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN)
        .ok_or(tauri::Error::WindowNotFound)?
        .clone();
    let builder = tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?;
    #[cfg(windows)]
    let builder = builder.focused(config.focus && may_take(on_air(app.handle())));
    builder.build()?;
    Ok(())
}

/// Brings the window to the front: restores it when minimized and gives it
/// the keyboard. With `lift` it also goes above the other windows for a
/// moment, because Windows may refuse a plain focus request from a
/// background process. On air it only asks for attention.
pub fn bring(app: &AppHandle, lift: bool) {
    // A default smoke run keeps its window out of the front.
    #[cfg(all(debug_assertions, target_os = "macos"))]
    if crate::smoke::quiet() {
        return;
    }
    let Some(w) = app.get_webview_window(MAIN) else {
        return;
    };
    if !may_take(on_air(app)) {
        let _ = w.request_user_attention(Some(tauri::UserAttentionType::Informational));
        return;
    }
    let _ = w.unminimize();
    let _ = w.show();
    if lift {
        let _ = w.set_always_on_top(true);
        let _ = w.set_always_on_top(false);
    }
    let _ = w.set_focus();
}

/// Keeps the window above the others while `waiting` is true, and lets it
/// drop back when it is false. On air it is never kept above.
pub fn keep_on_top(app: &AppHandle, waiting: bool) {
    // A default smoke run keeps its window where it is.
    #[cfg(all(debug_assertions, target_os = "macos"))]
    if crate::smoke::quiet() {
        return;
    }
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.set_always_on_top(waiting && may_take(on_air(app)));
    }
}

/// Broadcast mode was switched. Going on air, a window that an approval
/// keeps above the others drops back at once.
pub fn mode_changed(app: &AppHandle) {
    if on_air(app) {
        keep_on_top(app, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    #[test]
    fn on_air_the_window_does_not_come_forward() {
        assert!(may_take(false));
        assert!(!may_take(true));
    }

    /// The window is made in one place, so the rule at start cannot be
    /// passed by.
    #[test]
    fn the_config_does_not_make_the_window_by_itself() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        let windows = config["app"]["windows"].as_array().expect("app.windows");
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0]["label"], MAIN);
        assert_eq!(windows[0]["create"], false);
        let main = packed(include_str!("main.rs"));
        assert_eq!(main.matches("front::open_main(app)?;").count(), 1);
        let call = ["WebviewWindow", "Builder"].concat();
        for (name, src) in [
            ("main.rs", include_str!("main.rs")),
            ("agent_link.rs", include_str!("agent_link.rs")),
            ("menu.rs", include_str!("menu.rs")),
        ] {
            assert!(!src.contains(&call), "{name}");
        }
    }

    /// Every call that moves the window forward or above is in this file.
    #[test]
    fn only_this_module_moves_the_window_forward() {
        let calls = [
            ["set", "_focus("].concat(),
            ["set_always", "_on_top("].concat(),
            ["unmin", "imize("].concat(),
        ];
        for (name, src) in [
            ("main.rs", include_str!("main.rs")),
            ("agent_link.rs", include_str!("agent_link.rs")),
            ("menu.rs", include_str!("menu.rs")),
            ("broadcast.rs", include_str!("broadcast.rs")),
            ("opened.rs", include_str!("opened.rs")),
        ] {
            for call in &calls {
                assert!(!src.contains(call.as_str()), "{name}: {call}");
            }
        }
        let code = include_str!("front.rs");
        let here = packed(code.split("#[cfg(test)]").next().unwrap_or(code));
        // One focus call, behind the rule.
        assert_eq!(here.matches("w.set_focus();").count(), 1);
        assert!(here.contains("if!may_take(on_air(app)){"));
        assert!(here.contains("w.set_always_on_top(waiting&&may_take(on_air(app)));"));
    }

    /// The three places that bring the window forward, and the switch.
    #[test]
    fn the_callers_go_through_this_module() {
        let main = packed(include_str!("main.rs"));
        // A second start, and on macOS an open event.
        assert_eq!(main.matches("front::bring(app,false);").count(), 2);
        assert_eq!(main.matches("front::mode_changed(&app);").count(), 1);
        assert_eq!(main.matches("front::mode_changed(app);").count(), 1);
        let link = packed(include_str!("agent_link.rs"));
        assert_eq!(link.matches("crate::front::bring(app,true);").count(), 1);
        assert_eq!(
            link.matches("crate::front::keep_on_top(app,waiting);")
                .count(),
            1
        );
    }
}
