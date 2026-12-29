//! Tests only: the stream rules when more than one window is open.
//!
//! Broadcast mode is one switch for the app. Every window hears it, and a
//! new window asks for it at its start. What differs by window:
//!
//! - The first window is the one that a capture is bound to (its own class,
//!   `front.rs`). The tally file says what its tab in front does, and no
//!   other window's.
//! - Each window has its own Stage, and so its own state frame.
//! - A tab that the person takes out of a window goes to a side window,
//!   never to the first one (`windows::next_is_side`).
//! - A window that the person opens comes forward, also on air: it is the
//!   person's own act. A program's request never does (`front::bring`).

const MAIN: &str = include_str!("main.rs");
const FRONT: &str = include_str!("front.rs");
const PAGE: &str = include_str!("../ui/main.js");

/// The code of a file: no tests, no comment lines, no spaces.
fn code(text: &str) -> String {
    let text = text.split("\nmod tests {").next().unwrap_or(text);
    let text = text.split("#[cfg(test)]\nmod tests").next().unwrap_or(text);
    text.lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .flat_map(str::split_whitespace)
        .collect()
}

#[test]
fn the_switch_is_one_for_the_app_and_every_window_hears_it() {
    let main = code(MAIN);
    // One mode, kept by the app.
    assert_eq!(main.matches(".manage(broadcast_at_start())").count(), 1);
    // Both ways to switch tell every window: the event has no target.
    assert_eq!(
        main.matches("let_=app.emit(\"broadcast\",&view);").count(),
        2
    );
    assert_eq!(main.matches("\"broadcast\"").count(), 2);
    for (name, src) in [
        ("windows.rs", include_str!("windows.rs")),
        ("front.rs", FRONT),
        ("agent_link.rs", include_str!("agent_link.rs")),
        ("tab_move.rs", include_str!("tab_move.rs")),
    ] {
        assert!(!code(src).contains("\"broadcast\""), "{name}");
    }
    // A window keeps none above the others once the mode is on.
    assert_eq!(main.matches("front::mode_changed(&app);").count(), 1);
    assert!(code(FRONT)
        .contains("pubfnmode_changed(app:&AppHandle){ifon_air(app){keep_on_top(app,&[]);}}"));
    // A page hears the switch, and asks for the mode at its start: a
    // window that opens on air starts on air.
    let page = code(PAGE);
    assert_eq!(page.matches("on(\"broadcast\",").count(), 1);
    assert_eq!(
        page.matches("invoke(\"get_broadcast\").then(showBroadcast,function(){});")
            .count(),
        1
    );
    assert!(page.contains("document.body.classList.toggle(\"broadcast\",broadcast.on);"));
}

#[test]
fn the_tally_file_is_of_the_first_window_and_each_window_has_its_frame() {
    let main = code(MAIN);
    let tally = &main[main.find("fnstage_tally(").expect("tally")..];
    let tally = &tally[..tally.find("fnmain(){").expect("main")];
    let at = |needle: &str| tally.find(needle).unwrap_or_else(|| panic!("{needle}"));
    // The window is the caller, by the framework's label.
    assert!(tally.starts_with("fnstage_tally(window:tauri::WebviewWindow,"));
    // Every window's report reaches its own frame.
    let frame = "inbox.frame().report(mode.is_on(),window.label(),seen,approval::now_ms());";
    // Only the first window's report goes on to the file.
    let gate = "ifwindow.label()!=front::MAIN{return;}";
    assert!(at(frame) < at(gate));
    assert!(at(gate) < at("broadcast::tally::report("));
    assert_eq!(tally.matches("return;").count(), 1);
    assert_eq!(main.matches("broadcast::tally::report(").count(), 1);
    assert_eq!(crate::front::MAIN, "main");
    // The page of every window reports in the same way.
    assert_eq!(code(PAGE).matches("invoke(\"stage_tally\",").count(), 1);
}

#[test]
fn a_window_that_the_person_opens_comes_forward_and_a_request_does_not() {
    let front = code(FRONT);
    // The first window at an on-air start, and every program's request,
    // go through the rule.
    assert!(front.contains("builder.focused(config.focus&&may_take(on_air(app.handle())));"));
    assert!(front.contains(
        "if!may_take(on_air(app)){let_=w.request_user_attention(Some(tauri::UserAttentionType::Informational));return;}"
    ));
    // The person's own window (New window, a tab that moves) does not ask
    // the rule: the person is at the keyboard and asked for it.
    let build = &front[front.find("pubfnbuild_at(").expect("build")..];
    let build = &build[..build.find("fnwindow_for(").expect("next")];
    assert!(!build.contains("on_air") && !build.contains("may_take"));
    // It makes no focus call either: the framework's focus call can send a
    // key press to the program in front.
    assert!(!build.contains("set_focus"));
}

#[test]
fn a_tab_that_moves_goes_to_a_side_window_with_its_own_class() {
    let front = code(FRONT);
    assert!(front.contains(
        "ifwindows::next_is_side(&open,moved){letn=app.state::<Windows>().next_side(windows::sides(&open))?;config.label=windows::side_label(n);config.title=windows::side_title(n);config.window_classname=Some(windows::SIDE_CLASS.to_owned());}"
    ));
    assert_eq!(
        code(include_str!("tab_move.rs"))
            .matches("crate::front::plan_side(&app)")
            .count(),
        1
    );
    // The first window's class is the one in the config, and a side
    // window's is another, so a capture by class takes the first window
    // only.
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
    let first = config["app"]["windows"][0]["windowClassname"]
        .as_str()
        .expect("class");
    assert_ne!(first, crate::windows::SIDE_CLASS);
    assert!(crate::windows::SIDE_CLASS.starts_with(first));
    assert_ne!(
        crate::windows::side_title(1),
        config["app"]["windows"][0]["title"]
            .as_str()
            .expect("title")
    );
}
