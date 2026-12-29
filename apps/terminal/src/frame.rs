//! The window's own title row.
//!
//! On Windows a window has no title bar of the system. The page's top row
//! is the title bar, as in Windows Terminal: the tabs, the new-tab
//! controls, and at the end the three window buttons (`ui/frame.js`). The
//! window keeps its title and its class, so the taskbar, Alt+Tab and a
//! capture program name it as before. On macOS a window keeps the system's
//! bar: the traffic lights and the menu belong there.
//!
//! The system still does the work. A move is the system's own move
//! (`start_dragging`), so a snap to an edge works. The edges still resize
//! (Tauri does that for a window with no title bar), and a large window
//! leaves the taskbar free (tao). A close from the page's button is a
//! close request like any other: unsaved text still holds it (`main.rs`).
//!
//! Each command acts on the window that called it. Tauri gives that window
//! to the command. The page names no window, so a page cannot reach
//! another window with these.

use tauri::utils::config::WindowConfig;
use tauri::WebviewWindow;

/// True where the page draws the title row.
pub const OWN: bool = cfg!(windows);

/// Takes the system's title bar off a window's plan, where the page draws
/// the row. Every window is built from a plan that passed here
/// (`front.rs`).
pub fn apply(config: &mut WindowConfig) {
    if OWN {
        config.decorations = false;
    }
}

/// Makes the window small, to the taskbar.
#[tauri::command(async)]
pub fn frame_minimize(window: WebviewWindow) {
    let _ = window.minimize();
}

/// Makes the window large, or puts it back. Gives true when it is large
/// after the call.
#[tauri::command(async)]
pub fn frame_toggle(window: WebviewWindow) -> bool {
    let large = window.is_maximized().unwrap_or(false);
    let _ = if large {
        window.unmaximize()
    } else {
        window.maximize()
    };
    !large
}

/// True when the window is large.
#[tauri::command(async)]
pub fn frame_state(window: WebviewWindow) -> bool {
    window.is_maximized().unwrap_or(false)
}

/// Starts the system's move of the window. The page calls it while the
/// mouse button is down on the empty part of the row.
#[tauri::command(async)]
pub fn frame_drag(window: WebviewWindow) {
    let _ = window.start_dragging();
}

/// Asks the window to close, as the system's own button does.
#[tauri::command(async)]
pub fn frame_close(window: WebviewWindow) {
    let _ = window.close();
}
