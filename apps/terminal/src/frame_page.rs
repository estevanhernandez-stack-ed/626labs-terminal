//! Pins the window's own title row: `frame.rs`, `ui/frame.js`, the top of
//! `ui/index.html` and the row's rules in `ui/style.css`.
//!
//! No test here opens a window. What a window does with no title bar of
//! the system (the move, the resize at the edges, the large size) is the
//! system's and Tauri's work, and a person checks it at a real window.

use tauri::utils::config::WindowConfig;

const RUST: &str = include_str!("frame.rs");
const FRONT: &str = include_str!("front.rs");
const MAIN: &str = include_str!("main.rs");
const JS: &str = include_str!("../ui/frame.js");
const HTML: &str = include_str!("../ui/index.html");
const CSS: &str = include_str!("../ui/style.css");

fn packed(text: &str) -> String {
    text.split_whitespace().collect()
}

#[test]
fn a_window_has_no_system_title_bar_on_windows_and_keeps_it_elsewhere() {
    let mut config = WindowConfig::default();
    assert!(config.decorations);
    crate::frame::apply(&mut config);
    assert_eq!(config.decorations, !cfg!(windows));
    assert_eq!(crate::frame::OWN, cfg!(windows));
    let rust = packed(RUST);
    assert!(rust.contains("pubconstOWN:bool=cfg!(windows);"));
    assert!(rust.contains("pubfnapply(config:&mutWindowConfig){ifOWN{config.decorations=false;}}"));
    assert_eq!(rust.matches("decorations").count(), 1);
    // The config files say nothing about it: `apply` is the one place. So
    // the window keeps its title and its class for the taskbar and for a
    // capture program, and macOS keeps its own bar.
    for conf in [
        include_str!("../tauri.conf.json"),
        include_str!("../tauri.macos.conf.json"),
    ] {
        assert!(!conf.contains("decorations") && !conf.contains("titleBarStyle"));
    }
    let conf = include_str!("../tauri.conf.json");
    assert!(conf.contains("\"title\": \"Terminal 626\""));
    assert!(conf.contains("\"windowClassname\": \"Terminal626\""));
    // The window can change size: Tauri attaches its resize at the edges
    // to a window with no title bar only then. And it keeps its shadow,
    // which is the edge that a person sees.
    assert!(!conf.contains("\"shadow\"") && !conf.contains("\"resizable\""));
    let plain = WindowConfig::default();
    assert!(plain.shadow && plain.resizable);
}

#[test]
fn every_window_is_built_from_a_plan_that_passed_here() {
    let front = packed(FRONT);
    // The first window.
    assert!(front.contains(
        ".ok_or(tauri::Error::WindowNotFound)?.clone();crate::frame::apply(&mutconfig);crate::place::load(app.handle());letwanted=crate::place::set(app.handle(),&mutconfig);letbuilder=tauri::WebviewWindowBuilder::from_config(app.handle(),&config)?;"
    ));
    // Every other window: the one plan that `build_at` builds.
    assert!(front.contains(
        ".ok_or(NOT_OPENED)?.clone();crate::frame::apply(&mutconfig);ifwindows::next_is_side(&open,moved){"
    ));
    assert_eq!(front.matches("crate::frame::apply(").count(), 2);
    // Two places make a window, and each reads a plan.
    assert_eq!(front.matches("::from_config(app").count(), 2);
    assert_eq!(
        front
            .matches(".clone();crate::frame::apply(&mutconfig);")
            .count(),
        2
    );
    let main = packed(MAIN);
    let other = ["WebviewWindow", "Builder::"].concat();
    assert_eq!(main.matches(other.as_str()).count(), 0);
}

#[test]
fn each_command_acts_on_the_window_that_called_it() {
    let rust = packed(RUST);
    // Tauri gives the caller's window. No command takes a label, an app
    // handle or any other value from the page.
    for name in ["minimize", "toggle", "state", "drag", "close"] {
        let head = format!("pubfnframe_{name}(window:WebviewWindow)");
        assert_eq!(rust.matches(head.as_str()).count(), 1, "{name}");
    }
    assert_eq!(rust.matches("#[tauri::command(async)]").count(), 5);
    assert_eq!(rust.matches("pubfn").count(), 6);
    for word in [
        "AppHandle",
        "label",
        "get_webview_window",
        "Manager",
        "String",
    ] {
        assert!(!RUST.contains(word), "{word}");
    }
    assert!(rust.contains("pubfnframe_minimize(window:WebviewWindow){let_=window.minimize();}"));
    assert!(rust.contains(
        "pubfnframe_toggle(window:WebviewWindow)->bool{letlarge=window.is_maximized().unwrap_or(false);let_=iflarge{window.unmaximize()}else{window.maximize()};!large}"
    ));
    assert!(rust.contains(
        "pubfnframe_state(window:WebviewWindow)->bool{window.is_maximized().unwrap_or(false)}"
    ));
    assert!(rust.contains("pubfnframe_drag(window:WebviewWindow){let_=window.start_dragging();}"));
    // A close from the page is a request, so unsaved text still holds it.
    assert!(rust.contains("pubfnframe_close(window:WebviewWindow){let_=window.close();}"));
    assert!(!RUST.contains("destroy") && !RUST.contains("exit"));
    let main = packed(MAIN);
    assert!(main.contains(
        "frame::frame_minimize,frame::frame_toggle,frame::frame_state,frame::frame_drag,frame::frame_close,"
    ));
    assert!(main.contains(
        "tauri::WindowEvent::CloseRequested{api,..}=>{letapp=window.app_handle();ifapp.state::<edit::Closings>().of(window.label()).hold(){api.prevent_close();"
    ));
    // The page gets no permission of Tauri's own window commands.
    let grant = packed(include_str!("../capabilities/default.json"));
    assert!(grant.contains("\"permissions\":[\"core:default\"]"));
}

#[test]
fn the_top_of_the_page_is_one_block_with_the_window_buttons_last() {
    let html = packed(HTML);
    assert!(html.contains("<divclass=\"top\"id=\"top\"><headerclass=\"bar\">"));
    assert!(html.contains(
        "</nav><divclass=\"frame-buttons\"id=\"frame-buttons\"><buttontype=\"button\"class=\"frame-button\"id=\"frame-min\"tabindex=\"-1\"title=\"Minimize\"aria-label=\"Minimize\"><spanclass=\"frame-glyphg-min\"></span></button><buttontype=\"button\"class=\"frame-button\"id=\"frame-max\"tabindex=\"-1\"title=\"Maximize\"aria-label=\"Maximize\"><spanclass=\"frame-glyphg-max\"></span></button><buttontype=\"button\"class=\"frame-buttonframe-close\"id=\"frame-close\"tabindex=\"-1\"title=\"Close\"aria-label=\"Close\"><spanclass=\"frame-glyphg-close\"></span></button></div></div><divclass=\"notice\""
    ));
    assert_eq!(
        html.matches("frame-button\"").count() + html.matches("frame-buttonframe-close\"").count(),
        3
    );
    // The name row and the tabs are in the block, in this order.
    let at = |s: &str| html.find(s).unwrap_or_else(|| panic!("{s}"));
    assert!(at("id=\"top\"") < at("<headerclass=\"bar\">"));
    assert!(at("<headerclass=\"bar\">") < at("<navclass=\"tabs\"id=\"tabs\">"));
    assert!(at("<navclass=\"tabs\"id=\"tabs\">") < at("id=\"frame-buttons\""));
    assert!(at("id=\"frame-buttons\"") < at("<mainid=\"term\">"));
    // The script comes after the parts of the page that it reads.
    assert!(html.contains(
        "<scriptsrc=\"link.js\"></script><scriptsrc=\"frame.js\"></script><scriptsrc=\"carry.js\"></script>"
    ));
    assert_eq!(html.matches("frame.js").count(), 2);
}

#[test]
fn the_page_is_the_title_bar_on_windows_only() {
    let js = packed(JS);
    // The same condition as Rust's. Elsewhere the script does nothing.
    assert!(js.contains(
        "varown=/Windows/.test(navigator.userAgent);window.Frame={own:own};if(!own)return;"
    ));
    assert!(js.contains("root.classList.add(\"own-frame\");"));
    assert_eq!(js.matches("own-frame").count(), 1);
    // Six calls, to the five commands of frame.rs and to nothing else.
    assert_eq!(js.matches("invoke(").count(), 6);
    let mut seen = 0;
    for name in ["state", "toggle", "drag", "minimize", "close"] {
        let call = format!("invoke(\"frame_{name}\")");
        let n = js.matches(call.as_str()).count();
        assert_eq!(n, if name == "toggle" { 2 } else { 1 }, "{name}");
        seen += n;
    }
    assert_eq!(seen, 6);
    for word in [
        "getCurrentWindow",
        "__TAURI__.window",
        "__TAURI__.event",
        "listen(",
        "innerHTML",
        "location",
        "fetch(",
    ] {
        assert!(!JS.contains(word), "{word}");
    }
}

#[test]
fn the_empty_part_of_the_row_moves_the_window_and_a_control_keeps_its_press() {
    let js = packed(JS);
    assert!(JS.contains("var HELD = \"button, select, input, textarea, a, .tab, .closed-panel\";"));
    // The left button only. A control's own press is left alone. The
    // second press of a double press makes the window large or puts it
    // back, and any other press starts the system's move.
    assert!(js.contains(
        "top.addEventListener(\"mousedown\",function(e){if(e.button!==0||e.target.closest(HELD))return;e.preventDefault();"
    ));
    assert!(js.contains(
        "if(e.detail===2)invoke(\"frame_toggle\").then(show,none);elseinvoke(\"frame_drag\").then(none,none);});"
    ));
    assert_eq!(js.matches("addEventListener(\"mousedown\"").count(), 2);
    // A press on a window button leaves the keyboard in the tab.
    assert!(js.contains(
        "document.getElementById(\"frame-buttons\").addEventListener(\"mousedown\",function(e){e.preventDefault();});"
    ));
    assert!(js.contains(
        "document.getElementById(\"frame-min\").addEventListener(\"click\",function(){invoke(\"frame_minimize\").then(none,none);});max.addEventListener(\"click\",function(){invoke(\"frame_toggle\").then(show,none);});document.getElementById(\"frame-close\").addEventListener(\"click\",function(){invoke(\"frame_close\").then(none,none);});"
    ));
    // The middle button says what it will do, in words too.
    assert!(js.contains(
        "functionshow(large){varon=large===true;root.classList.toggle(\"frame-large\",on);max.title=on?\"Restore\":\"Maximize\";max.setAttribute(\"aria-label\",max.title);}"
    ));
    // A snap or a key of the system changes the size with no word to the
    // page: it asks after the size settles, and once at start.
    assert!(js.contains("varASK_MS=150;"));
    assert!(js.contains(
        "window.addEventListener(\"resize\",function(){if(timer!==null)clearTimeout(timer);timer=setTimeout(function(){timer=null;ask();},ASK_MS);});ask();})();"
    ));
}

#[test]
fn the_row_is_one_line_with_a_free_piece_and_the_buttons_show_only_there() {
    let css = packed(CSS);
    // Elsewhere: two rows as before, and no window buttons.
    assert!(css.contains(
        ".top{flex:00auto;display:flex;flex-direction:column;--frame-height:36px;--frame-button:46px;--frame-free:48px;--frame-hover:var(--border-2);--frame-close:#c42b1c;}.frame-buttons{display:none;}"
    ));
    assert_eq!(css.matches(".frame-buttons{").count(), 2);
    // One row: the tabs take the room and always end in a free piece, so
    // the window can be moved with any number of tabs.
    assert!(css.contains(
        "html.own-frame.top{flex-direction:row;align-items:stretch;height:var(--frame-height);"
    ));
    assert!(css.contains(
        "html.own-frame.tabs{order:1;flex:11auto;min-width:0;height:auto;border-bottom:0;padding-right:var(--frame-free);}"
    ));
    assert!(css.contains(
        "html.own-frame.bar{order:2;height:auto;padding:00.6rem;gap:0.6rem;background:transparent;border-bottom:0;}"
    ));
    assert!(css.contains("html.own-frame.bar.title{display:none;}"));
    assert!(css.contains(
        "html.own-frame.frame-buttons{order:3;flex:00auto;display:flex;align-items:stretch;}"
    ));
    // The row's line does not take a press.
    assert!(css.contains("opacity:0.6;pointer-events:none;}html.own-frame.tabs{"));
    // The buttons: the close button is red under the pointer, as on
    // Windows. No rule of the row moves or fades anything.
    assert!(css.contains(
        ".frame-button:hover{background:var(--frame-hover);}.frame-close:hover{background:var(--frame-close);color:#ffffff;}"
    ));
    let from = css.find(".top{flex:00auto;").expect("the row's rules");
    let to = css
        .find(".g-close::after{transform:rotate(-45deg);}")
        .expect("the last rule");
    let rules = &css[from..to];
    assert!(!rules.contains("transition") && !rules.contains("animation"));
    // Every rule that changes the two rows is under the class.
    assert_eq!(rules.matches("html.own-frame").count(), 12);
    assert_eq!(css.matches("html.own-frame").count(), 12);
    // With little room the tabs give way first. The controls keep their
    // size, and the Agent's link is its dot: its words are not shown, and
    // they stay in the page for a screen reader.
    assert!(css.contains(
        "html.own-frame.new-tab,html.own-frame.shell-pick{flex:00auto;}@media(max-width:1199px){html.own-frame.bar.link-label{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%);white-space:nowrap;}}"
    ));
    assert!(css.contains(".tab-list{display:flex;min-width:0;overflow-x:auto;"));
    assert_eq!(css.matches("html.frame-large").count(), 2);
}
