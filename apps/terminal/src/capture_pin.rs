//! Pins on the capture identity of the Terminal's window on Windows.
//!
//! A capture program such as OBS finds a window by three strings: its
//! title, its window class and the name of its program. When one of them
//! changes in an update, a capture that runs loses the window, and the
//! person must bind it again by hand, perhaps while live.
//!
//! The identity is:
//!
//! - title `Terminal 626` (it was `626 Labs Terminal` up to 0.17.0),
//! - class `Terminal626` (it was the framework's `Tauri Window` up to
//!   0.19.0, which every Tauri app has, the Agent's hidden window too, so a
//!   capture that fell back to the class could take another app's window),
//! - program `terminal.exe`.
//!
//! A change to one of them is a break for every capture. It needs the
//! owner's word and a line in the release notes. These tests only read
//! files.

const CONFIG: &str = include_str!("../tauri.conf.json");
const MANIFEST: &str = include_str!("../Cargo.toml");
const PAGE: &str = include_str!("../ui/index.html");

/// The title of the window, at start and for as long as it runs.
const TITLE: &str = "Terminal 626";
/// The window class on Windows.
const CLASS: &str = "Terminal626";
/// The class every Tauri app gets when it names none.
const FRAMEWORK_CLASS: &str = "Tauri Window";

fn windows() -> Vec<serde_json::Value> {
    let config: serde_json::Value = serde_json::from_str(CONFIG).expect("tauri.conf.json");
    config["app"]["windows"]
        .as_array()
        .expect("app.windows")
        .clone()
}

#[test]
fn the_app_has_one_window_with_the_pinned_title_and_class() {
    let windows = windows();
    assert_eq!(windows.len(), 1);
    let w = &windows[0];
    assert_eq!(w["label"], "main");
    assert_eq!(w["title"], TITLE);
    assert_eq!(w["windowClassname"], CLASS);
}

#[test]
fn the_class_is_the_terminals_own() {
    assert_ne!(CLASS, FRAMEWORK_CLASS);
    // The Agent's window keeps the framework's class, so the two differ.
    let agent = include_str!("../../agent/tauri.conf.json");
    assert!(!agent.contains(CLASS));
}

#[test]
fn the_program_is_terminal_exe() {
    let name = MANIFEST
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("name"))
        .expect("a package name");
    assert_eq!(name, r#"name = "terminal""#);
    // No second program name and no renamed one.
    assert!(!MANIFEST.contains("[[bin]]"));
    let pack = include_str!("../../../scripts/build-release.ps1");
    assert!(pack.contains("target/package/release/terminal.exe"));
}

/// Nothing changes the title while the window runs: a tab's name is drawn
/// in the page, not in the title bar's text.
#[test]
fn no_code_sets_the_title_at_run_time() {
    assert!(PAGE.contains(&format!("<title>{TITLE}</title>")));
    let rust_call = ["set", "_title("].concat();
    for (name, src) in [
        ("main.rs", include_str!("main.rs")),
        ("agent_link.rs", include_str!("agent_link.rs")),
        ("title.rs", include_str!("title.rs")),
        ("broadcast.rs", include_str!("broadcast.rs")),
        ("menu.rs", include_str!("menu.rs")),
    ] {
        assert!(!src.contains(&rust_call), "{name}");
    }
    let js_call = ["set", "Title("].concat();
    let js_field = ["document", ".title"].concat();
    for (name, src) in [
        ("main.js", include_str!("../ui/main.js")),
        ("doc.js", include_str!("../ui/doc.js")),
        ("edit.js", include_str!("../ui/edit.js")),
        ("tabmenu.js", include_str!("../ui/tabmenu.js")),
        ("keys.js", include_str!("../ui/keys.js")),
        ("stage.js", include_str!("../ui/stage.js")),
    ] {
        assert!(!src.contains(&js_call), "{name}");
        assert!(!src.contains(&js_field), "{name}");
    }
}
