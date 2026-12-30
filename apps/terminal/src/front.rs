//! When the window may come to the front.
//!
//! The Terminal brings its window forward by itself in four cases: at
//! start, at a second start (which hands its folder or file to the window
//! that runs), when the Agent sends an approval, and while an approval
//! waits (the window stays above the others).
//!
//! The window that comes forward is the one that holds the tab in question
//! (an approval's tab), or the one that the person used last (a second
//! start). A window stays above the others only while a request waits in
//! one of its own tabs (`windows.rs` knows which tab is in which window).
//!
//! This module also makes every window: the first one at start, and a side
//! window when the person asks for one. A side window has its own label,
//! title and window class, so a capture of the first window never takes a
//! side window for it.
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
use crate::windows::{self, Windows};

/// The label of the first window.
pub const MAIN: &str = "main";
/// What the person reads when a window did not open.
pub const NOT_OPENED: &str = "The window could not open.";

/// Whether the window may come forward by itself.
pub fn may_take(on_air: bool) -> bool {
    !on_air
}

fn on_air(app: &AppHandle) -> bool {
    app.try_state::<Broadcast>().is_some_and(|m| m.is_on())
}

/// Opens the window at start. `tauri.conf.json` describes it and has
/// `create: false`, so this is the only place that makes it. On air, on
/// Windows, it is shown without being made active. It opens where the
/// first window was in the last run, at that size (`place.rs`).
pub fn open_main(app: &tauri::App) -> tauri::Result<()> {
    let mut config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN)
        .ok_or(tauri::Error::WindowNotFound)?
        .clone();
    crate::frame::apply(&mut config);
    crate::place::load(app.handle());
    let wanted = crate::place::set(app.handle(), &mut config);
    let builder = tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?;
    #[cfg(windows)]
    let builder = builder.focused(config.focus && may_take(on_air(app.handle())));
    let window = builder.build()?;
    crate::place::settle(&window, wanted);
    Ok(())
}

/// Opens one more window, for the person's own key or menu item. It is a
/// side window, with its own label, title and window class. With no first
/// window open (the person closed it), it is the first window again, so a
/// capture that is bound to it has its window back, at the place and size
/// that the first window had.
///
/// Not from a command that runs on the main thread: making a window there
/// hangs on Windows.
pub fn open_more(app: &AppHandle) -> Result<String, String> {
    let config = plan_more(app)?;
    build_more(app, config)
}

/// The next window, not made yet: its label, title and class. A tab that
/// moves keeps its carry for that label before the window is there
/// (`tab_move.rs`).
pub fn plan_more(app: &AppHandle) -> Result<tauri::utils::config::WindowConfig, String> {
    plan(app, false)
}

/// The window for a tab that moves: a side window, also when no first
/// window is open. The first window is the one that a capture is bound to,
/// so a tab that the person takes out of a window never lands on a stream
/// by itself.
pub fn plan_side(app: &AppHandle) -> Result<tauri::utils::config::WindowConfig, String> {
    plan(app, true)
}

fn plan(app: &AppHandle, moved: bool) -> Result<tauri::utils::config::WindowConfig, String> {
    let open = windows::open(app);
    let mut config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN)
        .ok_or(NOT_OPENED)?
        .clone();
    crate::frame::apply(&mut config);
    if windows::next_is_side(&open, moved) {
        let n = app.state::<Windows>().next_side(windows::sides(&open))?;
        config.label = windows::side_label(n);
        config.title = windows::side_title(n);
        config.window_classname = Some(windows::SIDE_CLASS.to_owned());
    } else {
        let _ = crate::place::set(app, &mut config);
    }
    Ok(config)
}

/// Makes the window of a plan. Gives its label.
pub fn build_more(
    app: &AppHandle,
    config: tauri::utils::config::WindowConfig,
) -> Result<String, String> {
    build_at(app, config, None)
}

/// Makes the window of a plan. With `at`, the point of the desktop where
/// the person dropped a tab, the window opens with its title bar under
/// that point. It is made hidden and shown in its place, so it does not
/// jump. With no screen at the point, it opens where any window does.
pub fn build_at(
    app: &AppHandle,
    mut config: tauri::utils::config::WindowConfig,
    at: Option<(f64, f64)>,
) -> Result<String, String> {
    if at.is_some() {
        config.visible = false;
    }
    let window = tauri::WebviewWindowBuilder::from_config(app, &config)
        .and_then(|builder| builder.build())
        .map_err(|_| NOT_OPENED.to_owned())?;
    if let Some(at) = at {
        if let Some((x, y)) = spot(app, &window, at) {
            let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
        }
        let _ = window.show();
    }
    Ok(config.label)
}

/// The corner for a window at a drop point, on the screen of that point.
fn spot(app: &AppHandle, window: &tauri::WebviewWindow, at: (f64, f64)) -> Option<(i32, i32)> {
    let screen = app.monitor_from_point(at.0, at.1).ok().flatten()?;
    let area = screen.work_area();
    let size = window.outer_size().ok()?;
    let size = windows::scaled(
        (size.width, size.height),
        window.scale_factor().unwrap_or(1.0),
        screen.scale_factor(),
    );
    Some(windows::place(
        at,
        (
            area.position.x,
            area.position.y,
            area.size.width,
            area.size.height,
        ),
        size,
        screen.scale_factor(),
    ))
}

/// The window to bring forward: the one that holds `tab`, or with no tab
/// the one that the person used last. Before any page listens it is the
/// first window.
fn window_for(app: &AppHandle, tab: Option<u32>) -> Option<tauri::WebviewWindow> {
    let label = tab
        .and_then(|tab| windows::of(app, tab))
        .or_else(|| windows::front(app))
        .unwrap_or_else(|| MAIN.to_owned());
    app.get_webview_window(&label)
}

/// True when this window is the one on top at a point of the desktop, so
/// a tab that is let go there is let go on it and not on a window of
/// another program that covers it.
#[cfg(windows)]
fn on_top_at(w: &tauri::WebviewWindow, at: (f64, f64)) -> bool {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetAncestor, WindowFromPoint, GA_ROOT};
    let Ok(own) = w.hwnd() else {
        return false;
    };
    let point = POINT {
        x: at.0 as i32,
        y: at.1 as i32,
    };
    // SAFETY: both calls take plain values and give a handle or null.
    let top = unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) };
    !top.is_null() && top as isize == own.0 as isize
}

/// Other systems give no window at a point through the framework: the
/// window's own place decides.
#[cfg(not(windows))]
fn on_top_at(_w: &tauri::WebviewWindow, _at: (f64, f64)) -> bool {
    true
}

/// The window that a tab let go at `at` joins: another window of the
/// Terminal, in view and on top there, with the point in the band of its
/// title bar and tab strip (`windows::in_band`). With none the tab gets a
/// new window. Rust reads every place itself; a page gives none.
pub fn join_at(app: &AppHandle, at: (f64, f64), from: &str) -> Option<String> {
    let places: Vec<windows::Place> = windows::open(app)
        .into_iter()
        .filter(|label| label != from)
        .filter_map(|label| {
            let w = app.get_webview_window(&label)?;
            if w.is_minimized().unwrap_or(true) || !w.is_visible().unwrap_or(false) {
                return None;
            }
            if !on_top_at(&w, at) {
                return None;
            }
            let at_window = w.outer_position().ok()?;
            let size = w.outer_size().ok()?;
            Some(windows::Place {
                label,
                x: f64::from(at_window.x),
                y: f64::from(at_window.y),
                w: f64::from(size.width),
                h: f64::from(size.height),
                scale: w.scale_factor().unwrap_or(1.0),
            })
        })
        .collect();
    app.state::<Windows>().pick(at, &places, from)
}

/// Brings a window to the front: restores it when minimized and gives it
/// the keyboard. With `lift` it also goes above the other windows for a
/// moment, because Windows may refuse a plain focus request from a
/// background process. On air it only asks for attention.
pub fn bring(app: &AppHandle, tab: Option<u32>, lift: bool) {
    // A default smoke run keeps its window out of the front.
    #[cfg(all(debug_assertions, target_os = "macos"))]
    if crate::smoke::quiet() {
        return;
    }
    let Some(w) = window_for(app, tab) else {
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

/// Keeps a window above the others while a request waits in one of its
/// tabs, and lets it drop back when none does. `tabs` are the tabs with a
/// request that waits. On air no window is kept above.
pub fn keep_on_top(app: &AppHandle, tabs: &[u32]) {
    // A default smoke run keeps its window where it is.
    #[cfg(all(debug_assertions, target_os = "macos"))]
    if crate::smoke::quiet() {
        return;
    }
    let Some(held) = app.try_state::<Windows>() else {
        return;
    };
    for label in windows::open(app) {
        let waiting = held.held(&label, tabs);
        if let Some(w) = app.get_webview_window(&label) {
            let _ = w.set_always_on_top(waiting && may_take(on_air(app)));
        }
    }
}

/// Broadcast mode was switched. Going on air, a window that an approval
/// keeps above the others drops back at once.
pub fn mode_changed(app: &AppHandle) {
    if on_air(app) {
        keep_on_top(app, &[]);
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
        // Only the window that holds a waiting tab stays above, and the
        // window that comes forward is the one of the tab in question.
        assert!(here.contains(
            "forlabelinwindows::open(app){letwaiting=held.held(&label,tabs);ifletSome(w)=app.get_webview_window(&label){"
        ));
        assert!(here.contains(
            "letlabel=tab.and_then(|tab|windows::of(app,tab)).or_else(||windows::front(app)).unwrap_or_else(||MAIN.to_owned());app.get_webview_window(&label)"
        ));
        assert!(here.contains("letSome(w)=window_for(app,tab)else{return;};"));
    }

    /// The three places that bring the window forward, and the switch.
    #[test]
    fn the_callers_go_through_this_module() {
        let main = packed(include_str!("main.rs"));
        // A second start, and on macOS an open event.
        assert_eq!(main.matches("front::bring(app,None,false);").count(), 2);
        assert_eq!(main.matches("front::mode_changed(&app);").count(), 1);
        assert_eq!(main.matches("front::mode_changed(app);").count(), 1);
        let link = packed(include_str!("agent_link.rs"));
        // The window of the approval's tab comes forward, and only a
        // window with a tab that waits stays above.
        assert_eq!(
            link.matches("crate::front::bring(app,tab,true);").count(),
            1
        );
        assert_eq!(
            link.matches("show_window(app,Some(spawned.id));").count(),
            1
        );
        assert_eq!(
            link.matches("crate::front::keep_on_top(app,&waiting);")
                .count(),
            1
        );
        assert!(link.contains(".map(|m|m.waiting_tabs())"));
    }

    /// Every window is made in this file: the first one at start, and one
    /// more by the person's own command, which is the only caller.
    #[test]
    fn a_side_window_is_made_here_with_its_own_label_title_and_class() {
        let code = include_str!("front.rs");
        let here = packed(code.split("#[cfg(test)]").next().unwrap_or(code));
        let call = ["WebviewWindow", "Builder::from_config("].concat();
        assert_eq!(here.matches(&call).count(), 2);
        assert!(here.contains(
            "ifwindows::next_is_side(&open,moved){letn=app.state::<Windows>().next_side(windows::sides(&open))?;config.label=windows::side_label(n);config.title=windows::side_title(n);config.window_classname=Some(windows::SIDE_CLASS.to_owned());}"
        ));
        let main = packed(include_str!("main.rs"));
        let open = ["front::open", "_more("].concat();
        assert_eq!(main.matches(&open).count(), 1);
        // One more window is planned and then built. A tab that moves keeps
        // its carry for the planned label before the window is there.
        assert!(here.contains(
            "pubfnopen_more(app:&AppHandle)->Result<String,String>{letconfig=plan_more(app)?;build_more(app,config)}"
        ));
        assert!(here.contains(
            &[
                "ifat.is_some(){config.visible=false;}letwindow=tauri::",
                &call,
                "app,&config)"
            ]
            .concat()
        ));
        // A plain new window can be the first window again. The window of
        // a tab that moves is a side window, always.
        assert!(here.contains(
            "pubfnplan_more(app:&AppHandle)->Result<tauri::utils::config::WindowConfig,String>{plan(app,false)}"
        ));
        assert!(here.contains(
            "pubfnplan_side(app:&AppHandle)->Result<tauri::utils::config::WindowConfig,String>{plan(app,true)}"
        ));
        assert_eq!(here.matches("plan(app,").count(), 2);
        let moves = packed(include_str!("tab_move.rs"));
        assert_eq!(moves.matches("crate::front::plan_side(&app)").count(), 1);
        assert!(!moves.contains("plan_more("));
        assert_eq!(main.matches("plan_side(").count(), 0);
        // A plain new window opens where any window does.
        assert!(here.contains(
            "pubfnbuild_more(app:&AppHandle,config:tauri::utils::config::WindowConfig,)->Result<String,String>{build_at(app,config,None)}"
        ));
        assert!(main.contains(
            "#[tauri::command(async)]fnwindow_new(app:tauri::AppHandle)->Result<(),String>{front::open_more(&app).map(|_|())}"
        ));
        for (name, src) in [
            ("agent_link.rs", include_str!("agent_link.rs")),
            ("menu.rs", include_str!("menu.rs")),
            ("stage_inbox.rs", include_str!("stage_inbox.rs")),
            ("pty.rs", include_str!("pty.rs")),
            ("windows.rs", include_str!("windows.rs")),
        ] {
            assert!(!src.contains(&open), "{name}");
        }
        // The page asks only from the person's key or menu item.
        let page = packed(include_str!("../ui/main.js"));
        assert_eq!(page.matches("window_new").count(), 1);
        assert!(page.contains(
            "functionnewWindow(){invoke(\"window_new\").then(null,function(err){showNotice(String(err));});}"
        ));
        // The capability covers the first window and the side windows.
        let cap: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).expect("capability");
        assert_eq!(cap["windows"], serde_json::json!(["main", "side-*"]));
        assert_eq!(cap["permissions"], serde_json::json!(["core:default"]));
    }
}
