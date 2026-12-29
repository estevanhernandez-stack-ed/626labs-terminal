//! Pins for a link that a program prints in a tab (`ui/link.js`): tests
//! only.
//!
//! Claude Code prints its sign-in address as a terminal link (OSC 8). The
//! bundled xterm.js handles a click on such a link by itself: a system box,
//! then `window.open`, which this window has not, so nothing opened. The
//! window now gives xterm its own handler, and that handler opens nothing:
//! it asks Rust for the checked address and its host (`web.rs`), and the
//! tab's confirm shows them. "Open" in the confirm is the one place that
//! asks for the browser.

const LINK: &str = include_str!("../ui/link.js");
const MAIN: &str = include_str!("../ui/main.js");
const CSS: &str = include_str!("../ui/style.css");
const HTML: &str = include_str!("../ui/index.html");

fn packed(text: &str) -> String {
    text.split_whitespace().collect()
}

#[test]
fn a_click_on_a_tab_s_link_asks_and_opens_nothing() {
    let main = packed(MAIN);
    // xterm gets the window's handler, so its own (a system box, then a new
    // window) never runs.
    assert!(main.contains(
        "window.TabLink.attach(tab,host,invoke);term.options.linkHandler={activate:function(e,uri){window.TabLink.ask(tab,uri);},};"
    ));
    assert_eq!(main.matches("linkHandler").count(), 1);
    let vendor = include_str!("../ui/vendor/xterm.js");
    assert!(vendor.contains("rawOptions.linkHandler"));
    let js = packed(LINK);
    // The click sends the address to the check, which has no effect.
    assert!(js.contains(
        "functionask(tab,address){varl=tab.link;if(!l||typeofaddress!==\"string\")return;varseq=++l.seq;invoke(\"doc_web\",{address:address}).then(function(web){if(tab.closed||seq!==l.seq)return;l.web={address:web.address,host:web.host,at:Date.now()};show(l,ASK,true);},"
    ));
    // A refused address shows Rust's sentence and no Open.
    assert!(js.contains(
        "function(err){if(tab.closed||seq!==l.seq)return;l.web=null;show(l,String(err),false);});}"
    ));
    assert!(js.contains("l.open.hidden=!canOpen;l.box.hidden=false;l.cancel.focus();}"));
}

#[test]
fn open_in_the_confirm_is_the_one_place_that_asks_for_the_browser() {
    let js = packed(LINK);
    assert_eq!(js.matches("doc_web_open").count(), 1);
    // Not in the first half second, and with the address that Rust gave.
    assert!(js.contains(
        "functiongo(tab){varl=tab.link;varweb=l.web;if(!web||Date.now()-web.at<GUARD_MS)return;close(tab,true);invoke(\"doc_web_open\",{address:web.address}).then("
    ));
    assert!(js.contains("varGUARD_MS=500;"));
    assert_eq!(js.matches("go(tab)").count(), 2);
    assert!(js.contains("open.addEventListener(\"click\",function(){go(tab);});"));
    // The window script asks for the browser nowhere.
    assert!(!packed(MAIN).contains("doc_web"));
    // Nothing here navigates, writes markup or reads the address apart.
    for word in [
        "innerHTML",
        "insertAdjacentHTML",
        "outerHTML",
        "window.open",
        "location.",
        ".href",
        "eval(",
        "fetch(",
        "https://",
        "http://",
    ] {
        assert!(!js.contains(word), "{word}");
    }
    // Every text is set as text.
    assert_eq!(js.matches(".textContent=").count(), 6);
}

#[test]
fn the_confirm_shows_no_address_on_air_and_goes_with_the_mode() {
    let js = packed(LINK);
    assert!(js.contains(
        "varonAir=document.body.classList.contains(\"broadcast\");l.askEl.textContent=ask;l.hostEl.textContent=!l.web?\"\":onAir?ON_AIR:l.web.host;l.addressEl.textContent=!l.web||onAir?\"\":l.web.address;"
    ));
    assert!(js.contains(
        "functionclose(tab,refocus){varl=tab.link;if(!l)return;l.seq+=1;l.web=null;l.box.hidden=true;l.hostEl.textContent=\"\";l.addressEl.textContent=\"\";"
    ));
    let main = packed(MAIN);
    assert!(main.contains("tabs.forEach(function(t){window.TabLink.close(t,false);});"));
    // Escape and Cancel take it away, and its keys do not reach the shell.
    assert!(js.contains(
        "box.addEventListener(\"keydown\",function(e){e.stopPropagation();if(e.key!==\"Escape\")return;e.preventDefault();close(tab,true);});"
    ));
    assert!(js.contains("cancel.addEventListener(\"click\",function(){close(tab,true);});"));
}

#[test]
fn the_page_loads_the_link_script_before_the_window_script_and_draws_it_over_the_stage() {
    let html = packed(HTML);
    assert_eq!(html.matches("<scriptsrc=\"link.js\"></script>").count(), 1);
    assert!(html.find("link.js").unwrap() < html.find("\"main.js\"").unwrap());
    let css = packed(CSS);
    assert!(css.contains(
        ".tab-link{position:absolute;left:0;right:0;top:0;z-index:30;font-family:var(--font-display);}"
    ));
    // The Stage's layer is under it.
    assert!(css.contains(".stage{position:absolute;inset:0;z-index:20;pointer-events:none;"));
}
