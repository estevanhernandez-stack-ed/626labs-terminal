//! Pins the size readout: the command in `place.rs`, `ui/size.js`, its
//! label in `ui/index.html`, its rules in `ui/style.css` and the one call
//! in `ui/main.js`.
//!
//! No test here opens a window. That the label shows over a real window,
//! and that its numbers are the ones of `window.json`, is for a person to
//! check at a real window.

const RUST: &str = include_str!("place.rs");
const MAIN: &str = include_str!("main.rs");
const JS: &str = include_str!("../ui/size.js");
const PAGE: &str = include_str!("../ui/main.js");
const HTML: &str = include_str!("../ui/index.html");
const CSS: &str = include_str!("../ui/style.css");

fn packed(text: &str) -> String {
    text.split_whitespace().collect()
}

/// The code of a script: no comment lines.
fn code(source: &str) -> String {
    source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_readout_gets_the_pixels_that_the_file_keeps() {
    use crate::place::readout;
    // The size as it is: no scale, no rounding.
    assert_eq!(readout((846, 671), false), Some((846, 671)));
    assert_eq!(readout((3840, 2160), false), Some((3840, 2160)));
    // A small (minimized) window has no size to show.
    assert_eq!(readout((846, 671), true), None);
    // A size that the file would not keep is not shown either.
    assert_eq!(readout((0, 0), false), None);
    assert_eq!(readout((160, 28), false), None);
    assert_eq!(readout((846, 20000), false), None);
    let rust = packed(RUST);
    assert!(rust.contains(
        "pubfnreadout(size:(u32,u32),away:bool)->Option<(u32,u32)>{letkept=Place{x:0,y:0,width:size.0,height:size.1,maximized:false,};(!away&&kept.good()).then_some(size)}"
    ));
    // The command takes the window from the call itself and no value from
    // the page. It reads through the same look as the file's writer.
    assert!(rust.contains(
        "#[tauri::command(async)]pubfnwindow_size(window:tauri::Window)->Option<(u32,u32)>{letseen=look(&window)?;readout(seen.size,seen.away)}"
    ));
    assert_eq!(rust.matches("#[tauri::command").count(), 1);
    assert!(rust.contains("size:(size.width,size.height),"));
    assert!(rust.contains("letsize=window.inner_size().ok()?;"));
    let main = packed(MAIN);
    assert_eq!(main.matches("place::window_size,").count(), 1);
    assert!(main.contains("frame::frame_close,place::window_size,"));
    // The page gets no permission of Tauri's own window commands for it.
    let grant = packed(include_str!("../capabilities/default.json"));
    assert!(grant.contains("\"permissions\":[\"core:default\"]"));
}

#[test]
fn the_page_asks_rust_for_the_size_and_sets_text_only() {
    let js = code(JS);
    let tight = packed(&js);
    // One call, with no argument: the page names no window and no size.
    assert_eq!(js.matches("invoke(").count(), 1);
    assert!(tight.contains("invoke(\"window_size\").then(show,failed);"));
    // The page does not work the pixels out itself.
    for word in [
        "devicePixelRatio",
        "innerWidth",
        "innerHeight",
        "outerWidth",
        "clientWidth",
        "getBoundingClientRect",
        "screen.",
    ] {
        assert!(!js.contains(word), "{word}");
    }
    // Text only, through the two spans. No markup, no style, no address.
    assert_eq!(
        js.matches(".textContent=").count() + js.matches(".textContent =").count(),
        3
    );
    for word in [
        "innerHTML",
        ".style",
        "setProperty",
        "cssText",
        "fetch(",
        "://",
        "location",
    ] {
        assert!(!js.contains(word), "{word}");
    }
    assert!(tight.contains("vartext=size[0]+\"\\u00d7\"+size[1]+\"px\";"));
    assert!(tight.contains("if(!Array.isArray(size)||size.length!==2)return;"));
    // One question is out at a time, and a change in between asks once
    // more: the last size is the one shown.
    assert!(tight.contains(
        "functionask(){if(asking){again=true;return;}asking=true;invoke(\"window_size\").then(show,failed);}"
    ));
    assert!(tight.contains("functionshow(size){asking=false;if(again){again=false;ask();}"));
    assert!(tight.contains("functionfailed(){asking=false;again=false;}"));
    assert_eq!(js.matches("addEventListener(").count(), 1);
    assert!(tight.contains("window.addEventListener(\"resize\",ask);"));
}

#[test]
fn the_label_shows_for_a_change_only_and_goes_away_after_it() {
    let tight = packed(&code(JS));
    assert!(tight.contains("varSTAY_MS=1500;"));
    assert!(tight.contains("varSTART_MS=2000;"));
    // In order: remember the size, say nothing at the start, say nothing
    // when the size is the one of before, then show and start the clock.
    assert!(tight.contains(
        "varsame=text===last;last=text;if(Date.now()-started<START_MS)return;if(same&&box.hidden)return;px.textContent=text;cells.textContent=grid;box.hidden=false;if(timer!==null)clearTimeout(timer);timer=setTimeout(away,STAY_MS);}"
    ));
    assert!(tight.contains("functionaway(){timer=null;box.hidden=true;}"));
    assert_eq!(tight.matches("box.hidden=false;").count(), 1);
    assert_eq!(tight.matches("setTimeout(").count(), 1);
    assert!(!tight.contains("setInterval"));
    // The cells come from the tab in front, as whole numbers only, and a
    // label that is away stays away.
    assert!(tight.contains(
        "cells:function(cols,rows){varwhole=Number.isInteger(cols)&&Number.isInteger(rows)&&cols>0&&rows>0;grid=whole?cols+\"\\u00d7\"+rows+\"cells\":\"\";if(!box.hidden)cells.textContent=grid;},"
    ));
    let page = packed(PAGE);
    assert_eq!(page.matches("window.SizeReadout").count(), 1);
    assert!(page.contains(
        "timer=setTimeout(function(){refit(active);//Thesizereadout(size.js)showsthecellsofthetabinfront.if(active&&!active.closed)window.SizeReadout.cells(active.term.cols,active.term.rows);},50);"
    ));
}

#[test]
fn the_label_is_one_element_over_the_window_that_takes_no_click() {
    assert_eq!(HTML.matches("id=\"size-readout\"").count(), 1);
    assert!(HTML.contains(
        "<div class=\"size-readout\" id=\"size-readout\" aria-hidden=\"true\" hidden><span class=\"size-px\" id=\"size-px\"></span><span class=\"size-cells\" id=\"size-cells\"></span></div>"
    ));
    // The script comes before main.js, which calls it.
    let html = packed(HTML);
    assert!(html.contains("<scriptsrc=\"strip.js\"></script><scriptsrc=\"size.js\"></script>"));
    let at = |tag: &str| html.find(tag).expect(tag);
    assert!(at("<scriptsrc=\"size.js\">") < at("<scriptsrc=\"main.js\">"));
    assert_eq!(HTML.matches("size.js\"").count(), 1);
    let rule = CSS
        .lines()
        .find(|line| line.starts_with(".size-readout {"))
        .expect("the rule");
    for part in [
        "position: fixed;",
        "left: 50%; top: 50%; transform: translate(-50%, -50%);",
        "z-index: 60;",
        "pointer-events: none;",
        "white-space: nowrap;",
    ] {
        assert!(rule.contains(part), "{part}");
    }
    // No motion and no fade: it is there, then it is not.
    for word in ["transition", "animation", "opacity"] {
        assert!(!rule.contains(word), "{word}");
    }
    assert!(CSS.contains(".size-readout[hidden] { display: none; }"));
    assert!(CSS.contains(".size-cells:empty { display: none; }"));
    // Above the menus (40) and the Stage (20).
    assert!(CSS.contains(".tab-menu { position: fixed; z-index: 40;"));
    assert_eq!(CSS.matches("z-index: 60;").count(), 1);
}
