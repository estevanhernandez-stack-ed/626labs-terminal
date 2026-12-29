//! Which window a tab is in, and which window gets what belongs to no tab.
//!
//! The Terminal has its first window, `main`, and the side windows that the
//! person opens (`front.rs` makes both). Each window has its own page, and a
//! page holds its own tabs.
//!
//! A tab is in one window: the one whose page asked for its shell, or the
//! one that got a tab that a program opened. What the tab's shell prints,
//! its end and its Stage events go to that window and to no other. A page
//! listens with its own label as the target, so an event that is sent to
//! one window reaches no listener of another.
//!
//! What belongs to no tab yet (a second start, a file to show, a notice, a
//! tab for the Agent's request) goes to the window that the person used
//! last. Broadcast mode and the Agent link's state go to every window.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::front::MAIN;

/// The start of a side window's label; its number follows.
const SIDE: &str = "side-";
/// The window class of a side window on Windows. It is not the first
/// window's class, so a capture that is bound to the first window (OBS
/// binds by class and title) never takes a side window for it.
pub const SIDE_CLASS: &str = "Terminal626Side";
/// The most side windows open at once.
pub const MAX_SIDES: usize = 7;
/// What the person reads when no more windows open.
pub const FULL: &str = "No more windows. Close one first.";

/// The label of the side window with this number.
pub fn side_label(n: u32) -> String {
    format!("{SIDE}{n}")
}

/// The number of a side window's label, and nothing for any other text.
pub fn side_number(label: &str) -> Option<u32> {
    let digits = label.strip_prefix(SIDE)?;
    if digits.is_empty() || digits.len() > 6 || digits.starts_with('0') {
        return None;
    }
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// True for the label of a window of the Terminal.
pub fn is_ours(label: &str) -> bool {
    label == MAIN || side_number(label).is_some()
}

/// The title of a side window. The first window is "Terminal 626", so the
/// first side window is the second window.
pub fn side_title(n: u32) -> String {
    format!("Terminal 626 ({})", u64::from(n) + 1)
}

#[derive(Default)]
struct Inner {
    /// How many side windows were made. A number is never used twice.
    made: u32,
    /// The first window took the launch (`--dir`, `--md`).
    launched: bool,
    /// The window that the person used last.
    last: Option<String>,
    /// The windows whose pages listen.
    ready: HashSet<String>,
    /// The window of each tab.
    owners: HashMap<u32, String>,
}

/// The windows and their tabs.
#[derive(Default)]
pub struct Windows(Mutex<Inner>);

impl Windows {
    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut inner)
    }

    /// The number for one more side window, with `open` side windows there
    /// now.
    pub fn next_side(&self, open: usize) -> Result<u32, &'static str> {
        if open >= MAX_SIDES {
            return Err(FULL);
        }
        self.with(|i| {
            i.made += 1;
            Ok(i.made)
        })
    }

    /// True once, for the first window: it starts with what the launch
    /// asked for. A side window never does, and neither does a first window
    /// that the person opened again.
    pub fn takes_launch(&self, label: &str) -> bool {
        if label != MAIN {
            return false;
        }
        self.with(|i| !std::mem::replace(&mut i.launched, true))
    }

    /// The tab is in this window from here on.
    pub fn own(&self, tab: u32, label: &str) {
        self.with(|i| i.owners.insert(tab, label.to_owned()));
    }

    /// The tab's shell is gone.
    pub fn forget(&self, tab: u32) {
        self.with(|i| i.owners.remove(&tab));
    }

    /// The page of this window listens.
    pub fn ready(&self, label: &str) {
        self.with(|i| i.ready.insert(label.to_owned()));
    }

    /// The person is in this window.
    pub fn used(&self, label: &str) {
        self.with(|i| i.last = Some(label.to_owned()));
    }

    /// The window is gone. Gives its tabs, which are in no window now.
    pub fn gone(&self, label: &str) -> Vec<u32> {
        self.with(|i| {
            i.ready.remove(label);
            if i.last.as_deref() == Some(label) {
                i.last = None;
            }
            let mut tabs: Vec<u32> = i
                .owners
                .iter()
                .filter(|(_, l)| l.as_str() == label)
                .map(|(tab, _)| *tab)
                .collect();
            tabs.sort_unstable();
            for tab in &tabs {
                i.owners.remove(tab);
            }
            tabs
        })
    }

    /// The window for what belongs to no tab, out of the `open` windows: the
    /// one that the person used last, else the first window, else the side
    /// window with the lowest number. Only a window whose page listens.
    pub fn front(&self, open: &[String]) -> Option<String> {
        self.with(|i| {
            let can = |l: &str| open.iter().any(|o| o == l) && i.ready.contains(l);
            if let Some(last) = i.last.as_deref().filter(|l| can(l)) {
                return Some(last.to_owned());
            }
            if can(MAIN) {
                return Some(MAIN.to_owned());
            }
            let mut sides: Vec<(u32, &String)> = open
                .iter()
                .filter(|l| can(l))
                .filter_map(|l| side_number(l).map(|n| (n, l)))
                .collect();
            sides.sort_unstable();
            sides.first().map(|(_, l)| (*l).clone())
        })
    }

    /// The window that owns a tab. A closed window owns none (`gone`).
    pub fn owner(&self, tab: u32) -> Option<String> {
        self.with(|i| i.owners.get(&tab).cloned())
    }

    /// The window of a tab, when that window is open.
    pub fn of(&self, tab: u32, open: &[String]) -> Option<String> {
        self.with(|i| i.owners.get(&tab).filter(|l| open.contains(l)).cloned())
    }

    /// The tabs out of `tabs` that are in this window.
    pub fn held(&self, label: &str, tabs: &[u32]) -> bool {
        self.with(|i| {
            tabs.iter()
                .any(|tab| i.owners.get(tab).is_some_and(|l| l == label))
        })
    }
}

/// The labels of the Terminal's open windows, in a fixed order.
pub fn open(app: &AppHandle) -> Vec<String> {
    let mut labels: Vec<String> = app
        .webview_windows()
        .into_keys()
        .filter(|l| is_ours(l))
        .collect();
    labels.sort();
    labels
}

/// The label of the window for what belongs to no tab.
pub fn front(app: &AppHandle) -> Option<String> {
    app.try_state::<Windows>()?.front(&open(app))
}

/// The label of a tab's window.
pub fn of(app: &AppHandle, tab: u32) -> Option<String> {
    app.try_state::<Windows>()?.of(tab, &open(app))
}

/// Sends an event to the window of a tab, and to no other window. A tab in
/// no window (its window closed a moment ago) sends nothing. False only
/// when a send failed.
///
/// This runs for each piece of a shell's output, so it makes no list of
/// the open windows: a closed window owns no tab, and an event for a label
/// with no window reaches no listener.
pub fn emit_tab<S: Serialize + Clone>(app: &AppHandle, tab: u32, event: &str, payload: S) -> bool {
    let owner = app.try_state::<Windows>().and_then(|held| held.owner(tab));
    match owner {
        Some(label) => app.emit_to(label, event, payload).is_ok(),
        None => true,
    }
}

/// Sends an event to the window that the person used last.
pub fn emit_front<S: Serialize + Clone>(app: &AppHandle, event: &str, payload: S) -> bool {
    match front(app) {
        Some(label) => app.emit_to(label, event, payload).is_ok(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(list: &[&str]) -> Vec<String> {
        list.iter().map(|l| (*l).to_owned()).collect()
    }

    #[test]
    fn a_side_label_is_the_word_and_a_plain_number() {
        assert_eq!(side_label(1), "side-1");
        assert_eq!(side_number("side-1"), Some(1));
        assert_eq!(side_number("side-42"), Some(42));
        for no in [
            "main",
            "side-",
            "side-0",
            "side-01",
            "side--1",
            "side-1a",
            "side-1 ",
            " side-1",
            "Side-1",
            "side-1234567",
            "side-*",
            "",
            "side-١",
        ] {
            assert_eq!(side_number(no), None, "{no:?}");
        }
        assert!(is_ours("main"));
        assert!(is_ours("side-3"));
        assert!(!is_ours("other"));
        assert!(!is_ours("main2"));
    }

    /// OBS binds a capture by class and title. A side window shares neither
    /// with the first window.
    #[test]
    fn a_side_window_has_its_own_title_and_class() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        let first = &config["app"]["windows"][0];
        assert_eq!(first["windowClassname"], "Terminal626");
        assert_eq!(first["title"], "Terminal 626");
        assert_ne!(first["windowClassname"], SIDE_CLASS);
        assert_eq!(side_title(1), "Terminal 626 (2)");
        assert_eq!(side_title(7), "Terminal 626 (8)");
        for n in [1, 2, 99, u32::MAX] {
            assert_ne!(first["title"], side_title(n).as_str());
        }
    }

    #[test]
    fn a_number_is_used_once_and_seven_side_windows_are_the_most() {
        let w = Windows::default();
        assert_eq!(w.next_side(0), Ok(1));
        assert_eq!(w.next_side(1), Ok(2));
        // One closed: the next window still gets a new number.
        assert_eq!(w.next_side(1), Ok(3));
        assert_eq!(w.next_side(MAX_SIDES - 1), Ok(4));
        assert_eq!(w.next_side(MAX_SIDES), Err(FULL));
        assert_eq!(w.next_side(MAX_SIDES + 3), Err(FULL));
        assert_eq!(w.next_side(0), Ok(5));
    }

    #[test]
    fn the_launch_goes_to_the_first_window_once() {
        let w = Windows::default();
        assert!(!w.takes_launch("side-1"));
        assert!(w.takes_launch("main"));
        // The first window was closed and opened again: one plain tab.
        assert!(!w.takes_launch("main"));
        assert!(!w.takes_launch("side-1"));
    }

    #[test]
    fn a_tab_is_in_the_window_that_owns_it_while_that_window_is_open() {
        let w = Windows::default();
        let both = labels(&["main", "side-1"]);
        w.own(1, "main");
        w.own(2, "side-1");
        assert_eq!(w.of(1, &both).as_deref(), Some("main"));
        assert_eq!(w.of(2, &both).as_deref(), Some("side-1"));
        // A tab that nobody owns is in no window: its output goes nowhere.
        assert_eq!(w.of(3, &both), None);
        // The window closed: nothing of its tab goes to another window.
        assert_eq!(w.of(2, &labels(&["main"])), None);
        assert_eq!(w.owner(1).as_deref(), Some("main"));
        assert_eq!(w.owner(3), None);
        w.forget(1);
        assert_eq!(w.of(1, &both), None);
        assert_eq!(w.owner(1), None);
        // A move: the tab is in the other window from then on.
        w.own(2, "main");
        assert_eq!(w.of(2, &both).as_deref(), Some("main"));
    }

    #[test]
    fn a_closed_window_gives_up_its_tabs_and_no_others() {
        let w = Windows::default();
        w.own(1, "main");
        w.own(5, "side-1");
        w.own(3, "side-1");
        w.own(4, "side-2");
        w.ready("side-1");
        w.used("side-1");
        assert_eq!(w.gone("side-1"), vec![3, 5]);
        assert_eq!(w.owner(3), None);
        assert_eq!(w.owner(5), None);
        assert_eq!(w.gone("side-1"), Vec::<u32>::new());
        let open = labels(&["main", "side-2"]);
        assert_eq!(w.of(1, &open).as_deref(), Some("main"));
        assert_eq!(w.of(4, &open).as_deref(), Some("side-2"));
        // It is not the window used last any more, and it does not listen.
        w.ready("main");
        assert_eq!(
            w.front(&labels(&["main", "side-1"])).as_deref(),
            Some("main")
        );
    }

    #[test]
    fn what_belongs_to_no_tab_goes_to_the_window_used_last() {
        let w = Windows::default();
        let all = labels(&["main", "side-1", "side-2"]);
        // No page listens yet: nothing is sent, and the start holds it.
        assert_eq!(w.front(&all), None);
        w.ready("main");
        assert_eq!(w.front(&all).as_deref(), Some("main"));
        w.ready("side-2");
        w.used("side-2");
        assert_eq!(w.front(&all).as_deref(), Some("side-2"));
        // Used last, but its page does not listen yet: the first window.
        w.used("side-1");
        assert_eq!(w.front(&all).as_deref(), Some("main"));
        w.ready("side-1");
        assert_eq!(w.front(&all).as_deref(), Some("side-1"));
        // Used last, but closed: the first window, and with no first
        // window the side window with the lowest number.
        assert_eq!(
            w.front(&labels(&["main", "side-2"])).as_deref(),
            Some("main")
        );
        assert_eq!(w.front(&labels(&["side-2"])).as_deref(), Some("side-2"));
        w.ready("side-10");
        assert_eq!(
            w.front(&labels(&["side-10", "side-2"])).as_deref(),
            Some("side-2")
        );
        assert_eq!(w.front(&[]), None);
    }

    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    /// The code of a file, with no tests.
    fn code(text: &str) -> String {
        packed(text.split("\nmod tests {").next().unwrap_or(text))
    }

    /// Another window's unsaved text does not hold this window's close.
    #[test]
    fn each_window_has_its_own_close_state() {
        let all = crate::edit::Closings::default();
        all.of("main").set_unsaved(true);
        assert!(all.of("main").hold());
        assert!(!all.of("side-1").hold());
        all.of("side-1").set_unsaved(true);
        all.of("main").decided(true);
        assert!(!all.of("main").hold());
        assert!(all.of("side-1").hold());
        // A closed window leaves nothing for the next one with its label.
        all.gone("side-1");
        assert!(!all.of("side-1").hold());
    }

    /// A listener with no target hears every window's events. The page has
    /// one way to listen, and it names the page's own window.
    #[test]
    fn a_page_hears_its_own_window_only() {
        let page = packed(include_str!("../ui/main.js"));
        assert!(page.contains(
            "varHERE=tauri.webviewWindow.getCurrentWebviewWindow().label;functionlisten(name,fn){returntauri.event.listen(name,fn,{target:HERE});}"
        ));
        let call = ["event.", "listen("].concat();
        assert_eq!(page.matches(&call).count(), 1);
        for (name, src) in [
            ("clip.js", include_str!("../ui/clip.js")),
            ("code.js", include_str!("../ui/code.js")),
            ("diagram.js", include_str!("../ui/diagram.js")),
            ("doc.js", include_str!("../ui/doc.js")),
            ("edit.js", include_str!("../ui/edit.js")),
            ("gpu.js", include_str!("../ui/gpu.js")),
            ("keys.js", include_str!("../ui/keys.js")),
            ("link.js", include_str!("../ui/link.js")),
            ("paths.js", include_str!("../ui/paths.js")),
            ("quote.js", include_str!("../ui/quote.js")),
            ("stage.js", include_str!("../ui/stage.js")),
            ("tabmenu.js", include_str!("../ui/tabmenu.js")),
        ] {
            assert!(!src.contains(&call), "{name}");
            assert!(!src.contains("TAURI__.event"), "{name}");
        }
        // The twelve events that the page hears.
        assert_eq!(page.matches("on(\"").count(), 8);
        assert_eq!(page.matches("listen(\"").count(), 4);
    }

    /// The person's key for one more window, and what the smoke run walks.
    #[test]
    fn one_key_opens_a_window_and_no_shell_gets_it() {
        let keys = packed(include_str!("../ui/keys.js"));
        assert!(keys.contains("window:\"Ctrl+Shift+N\","));
        assert!(keys.contains("window:\"Cmd+N\","));
        assert!(keys.contains("if(e.shiftKey&&k===\"n\"&&!e.metaKey)return\"window\";"));
        assert!(keys.contains("if(k===\"t\")return\"new\";if(k===\"n\")return\"window\";"));
        assert_eq!(keys.matches("return\"window\";").count(), 2);
        let smoke = packed(include_str!("../ui/smoke.js"));
        for row in [
            "\"keydowncsNwindow\"",
            "\"keydowncsnwindow\"",
            "\"keydowncn-\"",
            "\"keydowncsaN-\"",
            "\"keydowncsmN-\"",
            "\"keydownmnwindow\"",
            "\"keydownmsN-\"",
            "\"keydowncsN-\"",
            "\"keydownmcn-\"",
            "\"keydownman-\"",
        ] {
            assert_eq!(smoke.matches(row).count(), 1, "{row}");
        }
        // A window action: the key stops in the page.
        let page = packed(include_str!("../ui/main.js"));
        assert!(page.contains("elseif(which===\"window\")newWindow();"));
    }

    #[test]
    fn a_tab_is_owned_before_its_shell_starts() {
        let pty = code(include_str!("pty.rs"));
        let at = |needle: &str| pty.find(needle).unwrap_or_else(|| panic!("{needle}"));
        assert_eq!(pty.matches("held.own(id,&label);").count(), 1);
        assert!(at("held.own(id,&label);") < at("spawn_command(cmd)"));
        assert!(at("held.own(id,&label);") < at("emit_tab(&app,id,\"pty-output\""));
        assert!(pty
            .contains("letlabel=owner.map(str::to_owned).or_else(||crate::windows::front(&app));"));
        // A tab that a page asks for is in that page's window.
        let main = code(include_str!("main.rs"));
        assert_eq!(
            main.matches("sessions.spawn(app.clone(),Some(window.label()),")
                .count(),
            2
        );
        assert_eq!(main.matches("sessions.spawn(").count(), 2);
        // A tab for the Agent's request is in the window used last.
        let link = code(include_str!("agent_link.rs"));
        assert_eq!(link.matches("sessions.spawn(app.clone(),None,").count(), 1);
        assert_eq!(
            link.matches("sessions.spawn_with(app.clone(),None,")
                .count(),
            1
        );
        assert_eq!(link.matches("sessions.spawn").count(), 2);
    }

    /// The two senders of this file name one window each.
    #[test]
    fn a_send_from_here_names_its_window() {
        let here = code(include_str!("windows.rs"));
        let to = ["Some(label)=>app.emit", "_to(label,event,payload).is_ok(),"].concat();
        assert_eq!(here.matches(&to).count(), 2);
        assert_eq!(here.matches(&["emit", "_to("].concat()).count(), 2);
        assert!(!here.contains(&["app.em", "it("].concat()));
        assert!(here.contains(
            &[
                "letowner=app.try_state::<Windows>().and_then(|held|held.owner(tab));matchowner{",
                &to
            ]
            .concat()
        ));
        // Not once for each piece of output.
        let body = &here[here.find("pubfnemit_tab<").expect("emit_tab")..];
        let body = &body[..body.find("pubfnemit_front<").expect("emit_front")];
        assert!(!body.contains("open(app)") && !body.contains("webview_windows"));
        assert!(here.contains(&["matchfront(app){", &to].concat()));
    }

    #[test]
    fn only_the_mode_and_the_link_go_to_every_window() {
        let send = ["app.em", "it("].concat();
        let main = code(include_str!("main.rs"));
        assert_eq!(main.matches(&send).count(), 2);
        assert_eq!(
            main.matches(&format!("{send}\"broadcast\",&view)")).count(),
            2
        );
        let link = code(include_str!("agent_link.rs"));
        assert_eq!(link.matches(&send).count(), 3);
        for name in ["agent-link", "approval-state", "agent-message"] {
            assert_eq!(link.matches(&format!("{send}\"{name}\",")).count(), 1);
        }
        for (name, src) in [
            ("pty.rs", include_str!("pty.rs")),
            ("stage_inbox.rs", include_str!("stage_inbox.rs")),
            ("stage.rs", include_str!("stage.rs")),
            ("edit.rs", include_str!("edit.rs")),
            ("doc.rs", include_str!("doc.rs")),
        ] {
            assert!(!code(src).contains(".emit("), "{name}");
        }
        // To the tab's window: its output, its end, its Stage events and
        // the bar of the request that it was opened for.
        assert!(link.contains("crate::windows::emit_tab(app,spawned.id,\"approval-open\","));
        // To the window used last: what belongs to no tab.
        assert!(link.contains("crate::windows::emit_front(app,\"terminal-notice\","));
        for name in ["open-tab", "open-doc", "terminal-notice"] {
            assert_eq!(
                main.matches(&format!("windows::emit_front(app,\"{name}\","))
                    .count(),
                1,
                "{name}"
            );
        }
        // The ask about unsaved text: to the window that is closing.
        assert_eq!(
            main.matches("app.emit_to(window.label(),\"close-asked\",());")
                .count(),
            1
        );
        assert_eq!(main.matches("emit_to(").count(), 1);
    }

    #[test]
    fn a_window_ends_its_own_tabs_and_no_others() {
        let main = code(include_str!("main.rs"));
        assert!(main.contains(
            "tauri::WindowEvent::Destroyed=>{letapp=window.app_handle();lettabs=app.state::<windows::Windows>().gone(window.label());fortabintabs{end_tab(app,&app.state::<Sessions>(),&app.state::<approval::Approvals>(),tab,);}app.state::<edit::Closings>().gone(window.label());}"
        ));
        // Every shell ends only when the app does.
        assert_eq!(main.matches("kill_all()").count(), 1);
        assert!(main.contains(
            "fnend_tab(app:&tauri::AppHandle,sessions:&Sessions,approvals:&approval::Approvals,id:u32){sessions.kill(id);app.state::<windows::Windows>().forget(id);"
        ));
        assert!(main.contains(
            "tauri::WindowEvent::Focused(true)=>{letapp=window.app_handle();app.state::<windows::Windows>().used(window.label());}"
        ));
        assert!(main.contains(
            "fnui_ready(app:tauri::AppHandle,window:tauri::WebviewWindow){app.state::<windows::Windows>().ready(window.label());"
        ));
        // Both variants of the start command (macOS has its own).
        assert_eq!(
            main.matches("if!held.takes_launch(window.label()){returnStartup::default();}")
                .count(),
            2
        );
    }

    #[test]
    fn a_window_holds_a_tab_out_of_a_list_or_none() {
        let w = Windows::default();
        w.own(1, "main");
        w.own(2, "side-1");
        assert!(w.held("main", &[1, 2]));
        assert!(w.held("side-1", &[2]));
        assert!(!w.held("side-1", &[1]));
        assert!(!w.held("main", &[]));
        assert!(!w.held("side-2", &[1, 2, 3]));
    }
}
