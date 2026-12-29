//! The macOS menu bar. Without a menu of its own the app gets Tauri's, whose
//! Close Window takes Cmd+W, the key that closes a tab.
//!
//! Edit holds the system's own items, so the text boxes of the panel and the
//! editor cut, copy and paste as any Mac text box does. A key reaches the
//! page before the menu: a tab takes Cmd+C itself, and Cmd+V goes on to the
//! menu, whose paste the page then takes (`ui/main.js`).
//!
//! Quit and Close Window both close the window, which quits the app. Quit is
//! not the system's item, so unsaved text in an editor is asked about first
//! (`edit.rs`). Quit from the Dock and a log out do not ask.
//!
//! A connected Terminal (`connected.rs`) has one more item, "Start the
//! Agent", enabled while the link is down. It is a native item: no command
//! of the window reaches it, and a smoke run refuses it.
//!
//! Window holds "Broadcast Mode", which turns broadcast mode on or off
//! (`broadcast.rs`). It has no key of its own: Cmd+Shift+B reaches the page
//! first, and the page turns it over (`ui/keys.js`).

use tauri::menu::{IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, Wry};

const QUIT: &str = "quit";
const CLOSE_WINDOW: &str = "close-window";
const START_AGENT: &str = "start-agent";
const BROADCAST: &str = "broadcast";

/// The item, kept so the link can turn it on and off. `Menu::get` does not
/// look inside a submenu.
struct StartItem(MenuItem<Wry>);

/// The link went up or down.
pub fn link_is(app: &AppHandle, up: bool) {
    if let Some(item) = app.try_state::<StartItem>() {
        let _ = item.0.set_enabled(crate::connected::start_item_enabled(up));
    }
}

/// A smoke run, default or full. A release build has none.
fn smoke_run() -> bool {
    #[cfg(debug_assertions)]
    {
        crate::smoke::scenario().is_some()
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

pub fn build(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let name = app.package_info().name.clone();
    let about = PredefinedMenuItem::about(app, None, None)?;
    let hide = PredefinedMenuItem::hide(app, None)?;
    let hide_others = PredefinedMenuItem::hide_others(app, None)?;
    let show_all = PredefinedMenuItem::show_all(app, None)?;
    let quit = MenuItem::with_id(app, QUIT, format!("Quit {name}"), true, Some("Cmd+Q"))?;
    let lines = [
        PredefinedMenuItem::separator(app)?,
        PredefinedMenuItem::separator(app)?,
        PredefinedMenuItem::separator(app)?,
    ];
    let start = if crate::connected::here() {
        Some(MenuItem::with_id(
            app,
            START_AGENT,
            "Start the Agent",
            crate::connected::start_item_enabled(false),
            None::<&str>,
        )?)
    } else {
        None
    };
    let mut items: Vec<&dyn IsMenuItem<Wry>> =
        vec![&about, &lines[0], &hide, &hide_others, &show_all, &lines[1]];
    // Above Quit, after the last separator. The item is in the list that
    // makes the submenu: an item put into the submenu afterwards let a real
    // open event bring a quiet smoke run to the front.
    if let Some(start) = &start {
        items.push(start);
        items.push(&lines[2]);
    }
    items.push(&quit);
    let application = Submenu::with_items(app, &name, true, &items)?;
    if let Some(start) = start {
        app.manage(StartItem(start));
    }
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::maximize(app, Some("Zoom"))?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, BROADCAST, "Broadcast Mode", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, CLOSE_WINDOW, "Close Window", true, Some("Cmd+Shift+W"))?,
        ],
    )?;
    Menu::with_items(app, &[&application, &edit, &window])
}

pub fn on_event(app: &AppHandle, event: MenuEvent) {
    if event.id() == BROADCAST {
        crate::flip_broadcast(app);
        return;
    }
    if event.id() == START_AGENT {
        let up = app
            .state::<crate::agent_link::LinkState>()
            .up
            .load(std::sync::atomic::Ordering::SeqCst);
        if crate::connected::click_starts_agent(up, smoke_run()) {
            crate::agent_start::by_hand();
        }
        return;
    }
    if event.id() == QUIT || event.id() == CLOSE_WINDOW {
        match app.get_webview_window("main") {
            Some(window) => {
                let _ = window.close();
            }
            None => app.exit(0),
        }
    }
}
