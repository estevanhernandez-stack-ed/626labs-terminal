//! Pins the tab strip that scrolls: `ui/strip.js`, its rules in
//! `ui/style.css` and its two calls in `ui/main.js`.
//!
//! The title row holds more than tabs (`frame.rs`), so tabs can run out of
//! room sooner. No tab may be out of reach then.

const JS: &str = include_str!("../ui/strip.js");
const MAIN: &str = include_str!("../ui/main.js");
const HTML: &str = include_str!("../ui/index.html");
const CSS: &str = include_str!("../ui/style.css");

fn packed(text: &str) -> String {
    text.split_whitespace().collect()
}

#[test]
fn the_strip_scrolls_sideways_with_no_scroll_bar() {
    let css = packed(CSS);
    // The tabs get narrow first, down to their least width, then the strip
    // scrolls. Up and down nothing shows.
    assert!(css.contains(
        ".tab-list{display:flex;min-width:0;overflow-x:auto;overflow-y:hidden;scrollbar-width:none;overscroll-behavior:contain;--strip-fade:28px;}.tab-list::-webkit-scrollbar{display:none;}"
    ));
    assert!(css.contains("max-width:180px;min-width:60px;"));
    // A side that hides tabs fades out, and both sides can.
    assert!(css.contains(
        ".tab-list.more-left{-webkit-mask-image:linear-gradient(toright,transparent,#000var(--strip-fade));mask-image:linear-gradient(toright,transparent,#000var(--strip-fade));}"
    ));
    assert!(css.contains(
        ".tab-list.more-right{-webkit-mask-image:linear-gradient(toleft,transparent,#000var(--strip-fade));mask-image:linear-gradient(toleft,transparent,#000var(--strip-fade));}"
    ));
    assert!(css.contains(
        ".tab-list.more-left.more-right{-webkit-mask-image:linear-gradient(toright,transparent,#000var(--strip-fade),#000calc(100%-var(--strip-fade)),transparent);mask-image:linear-gradient(toright,transparent,#000var(--strip-fade),#000calc(100%-var(--strip-fade)),transparent);}"
    ));
    // Nothing of the strip moves or fades in time: the window can be on a
    // live stream.
    let from = css
        .find(".tab-list{display:flex;")
        .expect("the strip's rules");
    let to = css.find(".tab{position:relative;").expect("the tab's rule");
    let rules = &css[from..to];
    assert!(!rules.contains("transition") && !rules.contains("animation"));
    assert!(!rules.contains(";scroll-behavior") && !rules.contains("{scroll-behavior"));
    assert_eq!(css.matches(".tab-list").count(), 5);
}

#[test]
fn a_side_that_hides_a_tab_is_marked() {
    let js = packed(JS);
    assert!(js.contains(
        "functionmarks(list){varleft=list.scrollLeft>1;varright=list.scrollLeft+list.clientWidth<list.scrollWidth-1;list.classList.toggle(\"more-left\",left);list.classList.toggle(\"more-right\",right);}"
    ));
    // After a scroll, a change of size, a new or closed tab, and a name
    // that changed, and once at start.
    assert!(js.contains("list.addEventListener(\"scroll\",function(){marks(list);});"));
    assert!(js.contains("newResizeObserver(function(){settle(list);}).observe(list);"));
    assert!(js.contains(
        "newMutationObserver(function(){marks(list);}).observe(list,{childList:true,subtree:true,characterData:true});marks(list);}"
    ));
}

#[test]
fn the_tab_in_front_comes_into_view_and_only_the_strip_moves() {
    let js = packed(JS);
    assert!(js.contains(
        "functionreveal(list,el){if(!list||!el)return;varroom=list.getBoundingClientRect();varbox=el.getBoundingClientRect();if(box.left<room.left)list.scrollLeft-=room.left-box.left;elseif(box.right>room.right)list.scrollLeft+=box.right-room.right;marks(list);}"
    ));
    // The browser's own call can move the page too, and it can run in time.
    let own = ["scroll", "IntoView"].concat();
    assert!(!JS.contains(own.as_str()) && !MAIN.contains(own.as_str()));
    assert!(!JS.contains("smooth") && !JS.contains("scrollTo("));
    // After a change of size the tab in front is in view again.
    assert!(js.contains(
        "functionsettle(list){varfront=list.querySelector(\".tab.active\");if(front)reveal(list,front);elsemarks(list);}"
    ));
    // main.js: once for the strip, and each time a tab comes to the front,
    // after its mark `active` is set.
    let main = packed(MAIN);
    assert!(main.contains("window.Strip.attach(tabList);"));
    let at = |s: &str| main.find(s).unwrap_or_else(|| panic!("{s}"));
    let start = at("functionactivate(tab){");
    let mark = at("t.tabEl.classList.toggle(\"active\",on);");
    let seen = at("window.Strip.reveal(tabList,tab.tabEl);");
    assert!(start < mark && mark < seen && seen - start < 700);
    assert_eq!(main.matches("window.Strip.").count(), 2);
}

#[test]
fn the_wheel_moves_a_strip_that_hides_tabs_and_no_other() {
    let js = packed(JS);
    // With all tabs in view the wheel is left alone. A mouse wheel turns
    // up and down, so the larger of the two moves counts.
    assert!(js.contains(
        "list.addEventListener(\"wheel\",function(e){if(list.scrollWidth<=list.clientWidth)return;varby=Math.abs(e.deltaX)>Math.abs(e.deltaY)?e.deltaX:e.deltaY;if(e.deltaMode===1)by*=LINE;elseif(e.deltaMode===2)by*=list.clientWidth;if(!by)return;e.preventDefault();list.scrollLeft+=by;},{passive:false});"
    ));
    assert!(js.contains("varLINE=30;"));
}

#[test]
fn the_script_knows_no_tab_and_asks_rust_for_nothing() {
    let js = packed(JS);
    assert!(js.ends_with("window.Strip={attach:attach,reveal:reveal};})();"));
    for word in [
        "invoke",
        "__TAURI__",
        "fetch(",
        "innerHTML",
        "setTimeout",
        "setInterval",
        "requestAnimationFrame",
        "location",
    ] {
        assert!(!JS.contains(word), "{word}");
    }
    // It loads before main.js, which calls it at once.
    let html = packed(HTML);
    assert!(html.contains("<scriptsrc=\"tear.js\"></script><scriptsrc=\"strip.js\"></script>"));
    assert_eq!(html.matches("strip.js").count(), 1);
    let at = |s: &str| html.find(s).unwrap_or_else(|| panic!("{s}"));
    assert!(at("\"strip.js\"") < at("\"main.js\""));
}
