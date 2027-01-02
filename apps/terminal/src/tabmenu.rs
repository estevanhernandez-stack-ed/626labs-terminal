//! A right click in a shell, and the menu of a tab.
//!
//! Before this, a right click in a shell showed the web view's own menu
//! (xterm.js gets it ready), with commands that do nothing in a terminal.
//! A program that takes the mouse got the same click from xterm.js and did
//! its own thing with it, so one click did two things.
//!
//! Now `ui/main.js` handles the click, by the rule of Windows Terminal:
//!
//! - With text selected, it copies the text and clears the selection.
//! - With nothing selected, it sends the shell what Ctrl+V sends.
//! - With Shift, or from the menu key, it opens the Terminal's own menu
//!   (`ui/tabmenu.js`): Copy, Paste, Select all, Clear.
//! - When the program in the tab takes the mouse (Claude Code in fullscreen
//!   mode), the click is the program's and the Terminal adds nothing.
//!
//! The web view's menu never shows in a shell. The Markdown panel keeps it.
//!
//! This is the rule on Windows. On macOS the listener does nothing and the
//! system's own menu shows, as in every Mac terminal: its Paste fires the
//! paste event that `ui/main.js` takes. `menu.rs` is the macOS menu bar, a
//! different thing.
//!
//! A paste by the mouse does not reach a shell whose approval bar waits for
//! a decision, and a tab's menu makes no HTML.
//!
//! This module holds no code. `paste.rs` holds the tests of the keys.

#[cfg(test)]
mod tests {
    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    /// The listener is on the shell's own element, runs before xterm's and
    /// ends the event: xterm never gets the web view's menu ready, and the
    /// web view never shows it. On macOS it leaves the event alone, before
    /// anything else, so the system's menu shows there.
    #[test]
    fn a_right_click_in_a_shell_never_shows_the_web_view_s_menu() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains(
            "host.addEventListener(\"contextmenu\",function(e){if(window.Keys.isMac())return;e.preventDefault();e.stopPropagation();rightClick(tab,e);},true);"
        ));
        // Only that listener calls it, so macOS never reaches the rule.
        assert_eq!(js.matches("rightClick(tab,e)").count(), 2);
        // A right click on a tab of the strip opens the tab's menu in the
        // place of the web view's, and the field for a tab's name shows no
        // menu at all.
        assert!(js.contains(
            "tabEl.addEventListener(\"contextmenu\",function(e){e.preventDefault();tabMenu(tab,e.clientX,e.clientY);});"
        ));
        assert!(js.contains(
            "field.addEventListener(\"contextmenu\",function(e){e.preventDefault();e.stopPropagation();});"
        ));
        // The + button has a menu of its own: the two kinds of new tab.
        assert!(js.contains(
            "document.getElementById(\"new-tab\").addEventListener(\"contextmenu\",function(e){e.preventDefault();window.TabMenu.open("
        ));
        assert_eq!(js.matches("\"contextmenu\"").count(), 4);
        // The panel is not inside the shell's element, so it keeps its menu.
        let doc = packed(include_str!("../ui/doc.js"));
        assert!(!doc.contains("contextmenu"));
    }

    /// One click does one thing. The order matters: the menu first, then
    /// the program's claim on the mouse, then copy, then paste.
    #[test]
    fn a_right_click_copies_or_pastes_and_shift_opens_the_menu() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains(
            "functionrightClick(tab,e){varterm=tab.term;if(e.shiftKey||e.button!==2){tabMenu(tab,e.clientX,e.clientY);return;}if(term.modes.mouseTrackingMode!==\"none\")return;term.focus();if(term.hasSelection())copySelection(term);elseif(mousePaste(tab))pasteKey(tab);}"
        ));
    }

    /// A stray click must not put text into a shell whose command waits
    /// for a decision, nor into a shell that ended.
    #[test]
    fn a_paste_by_the_mouse_needs_a_shell_that_runs_and_no_waiting_approval() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains(
            "functionmousePaste(tab){returntab.id!==null&&!tab.exited&&!tab.closed&&!(tab.bar&&tab.bar.pending);}"
        ));
        // Both ways to paste by the mouse ask it.
        assert_eq!(js.matches("mousePaste(tab)").count(), 3);
    }

    /// Every paste of the window is the one command of `paste.rs`: the key
    /// goes to Rust with the terminal's paste mode, and Rust sends the
    /// clipboard's text or the key. The window reads no clipboard.
    #[test]
    fn every_paste_sends_the_paste_key() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains(
            "functionpasteKey(tab){attention(tab,\"touched\");touch(tab);window.Stage.person(tab,null);if(tab.id!==null&&!tab.exited){invoke(\"pty_paste_key\",{id:tab.id,bracketed:tab.term.modes.bracketedPasteMode===true,});}}"
        ));
        assert_eq!(js.matches("pty_paste_key").count(), 1);
        assert_eq!(js.matches("pasteKey(tab)").count(), 4);
        for page in [
            include_str!("../ui/main.js"),
            include_str!("../ui/tabmenu.js"),
        ] {
            assert!(!page.contains("readText"));
            assert!(!page.contains("clipboard.read"));
        }
    }

    /// The fixed items. Copy needs a selection. Clear is off while a program
    /// draws the whole screen: that screen is the program's. "Role" opens
    /// the second menu (the Stage's cast), and it holds no word of a program:
    /// the name after it is from the fixed list of `ui/stage.js`.
    #[test]
    fn the_menu_has_its_fixed_items_and_the_role_menu() {
        let js = packed(include_str!("../ui/main.js"));
        for item in [
            "{label:\"Copy\",key:\"Ctrl+Shift+C\",enabled:term.hasSelection(),run:function(){copySelection(term);},}",
            "{label:\"Paste\",key:\"Ctrl+V\",enabled:mousePaste(tab),run:function(){pasteKey(tab);},}",
            "{label:\"Selectall\",key:\"\",enabled:true,run:function(){term.selectAll();},}",
            "{label:\"Clear\",key:\"\",enabled:term.buffer.active.type!==\"alternate\",run:function(){term.clear();},}",
            "{label:\"Role:\"+window.Stage.roleName(tab),key:\"\",enabled:true,run:function(){roleMenu(tab,x,y);},}",
            "{label:\"Newwindow\",key:window.Keys.hint(\"window\"),enabled:true,run:newWindow,}",
            // The tab's own name: the item opens the field in the tab.
            "{label:tab.name?\"Renametab:\"+(tab.nameShown||tab.name):\"Namethistab\",key:\"\",enabled:true,run:function(){renameTab(tab);},}",
            "{label:\"Movetonewwindow\",key:\"\",enabled:mayMove(tab),run:function(){moveOut(tab);},}",
            // The second menu: the list's roles, then the way back to none.
            "varitems=window.Stage.roles().map(function(role){return{label:role.name,key:tab.role===role.id?\"On\":\"\",enabled:true,run:function(){showNotice(window.Stage.cast(tab,role.id));keepTabs();},};});",
            "items.push({label:\"Norole\",key:tab.role?\"\":\"On\",enabled:true,run:function(){showNotice(window.Stage.cast(tab,null));keepTabs();},});",
        ] {
            assert!(js.contains(item), "{item}");
        }
        // Copy, Paste, Select all, Clear, Role, New window, Move to new
        // window, and "No role" of the second menu. The broadcast item's
        // label is one of two fixed texts.
        // And one item for each other window that the tab can move into,
        // made from Rust's list. "New agent tab" is here and in the menu of
        // the + button, which also has "New tab".
        assert!(js.contains(
            "{label:\"Newagenttab\",key:window.Keys.hint(\"agent\"),enabled:true,run:agentTab,}"
        ));
        assert!(js.contains(
            "{label:\"Newagenttab\",key:window.Keys.hint(\"agent\"),enabled:true,run:agentTab},"
        ));
        assert_eq!(js.matches("label:\"").count(), 12);
        // The item for the tab's name has one of two labels too.
        assert_eq!(js.matches("label:").count(), 15);
        // A double click on a tab opens the same field, but not on its
        // close button.
        assert!(js.contains(
            "tabEl.addEventListener(\"dblclick\",function(e){if(e.target&&e.target.closest&&e.target.closest(\"button\"))return;renameTab(tab);});"
        ));
        assert_eq!(js.matches("renameTab(").count(), 3);
        assert_eq!(js.matches("label:\"Moveto\"+t.title,").count(), 1);
        // A role is set by the role menu, with a value of the list or null,
        // for a tab that moved here with the role it had, and for a tab of
        // the last run with the role that Rust kept for it (`reopen.rs`):
        // the Stage takes a value of its list or none.
        assert_eq!(js.matches("window.Stage.cast(").count(), 4);
        assert!(js.contains("if(carry.role)window.Stage.cast(tab,carry.role);"));
        assert!(js.contains("if(back!==null&&opts.role)window.Stage.cast(tab,opts.role);"));
        let stage = include_str!("../ui/stage.js")
            .split_whitespace()
            .collect::<String>();
        assert!(stage.contains(
            "functioncast(tab,id){varknown=Object.prototype.hasOwnProperty.call(ROLES,id);tab.role=known?id:null;"
        ));
        assert_eq!(js.matches("roleMenu(").count(), 2);
        // The window script reads a tab's role and never writes it.
        assert_eq!(js.matches(".role=").count(), js.matches(".role===").count());
        // The focus goes back to the shell, but never past a waiting bar.
        assert_eq!(
            js.matches(
                "function(){if(active===tab&&!tab.closed&&!(tab.bar&&tab.bar.pending))term.focus();}"
            )
            .count(),
            2
        );
    }

    /// The menu closes before the item runs, so a copy finds the focus in
    /// the shell. It also closes on Escape, on a press outside it, and when
    /// the window loses focus or changes size. No key of the menu reaches
    /// the shell.
    #[test]
    fn the_menu_closes_first_and_keeps_its_keys() {
        let js = packed(include_str!("../ui/tabmenu.js"));
        assert!(js.contains("b.addEventListener(\"click\",function(){close();item.run();});"));
        assert!(js.contains("if(e.key===\"Escape\"||e.key===\"Tab\"){e.preventDefault();close();}"));
        assert!(js.contains(
            "document.addEventListener(\"mousedown\",function(e){if(el&&!el.contains(e.target))close();},true);"
        ));
        assert!(js.contains("window.addEventListener(\"blur\",close);"));
        assert!(js.contains("window.addEventListener(\"resize\",close);"));
        assert!(js.contains("e.stopPropagation();});menu.addEventListener(\"contextmenu\""));
        // close() runs the caller's part once: the fields are emptied first.
        assert!(js.contains(
            "functionclose(){if(!el)return;varnode=el;vardone=after;el=null;after=null;if(node.parentNode)node.parentNode.removeChild(node);if(done)done();}"
        ));
    }

    /// The words of an item are text. Nothing in the menu makes HTML, and
    /// an off item is a disabled button, which takes no click.
    #[test]
    fn the_menu_makes_no_html() {
        let raw = include_str!("../ui/tabmenu.js");
        for banned in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "document.write",
            "eval(",
        ] {
            assert!(!raw.contains(banned), "{banned}");
        }
        let js = packed(raw);
        assert!(js.contains("label.textContent=item.label;"));
        assert!(js.contains("key.textContent=item.key;"));
        assert!(js.contains("b.disabled=!item.enabled;"));
    }

    /// The menu's script loads before the script that uses it, and the menu
    /// stays inside the window.
    #[test]
    fn the_menu_is_loaded_and_placed_in_the_window() {
        let html = packed(include_str!("../ui/index.html"));
        let keys = html
            .find("<scriptsrc=\"keys.js\"></script>")
            .expect("keys.js");
        let menu = html
            .find("<scriptsrc=\"tabmenu.js\"></script>")
            .expect("tabmenu.js");
        let main = html
            .find("<scriptsrc=\"main.js\"></script>")
            .expect("main.js");
        assert!(keys < main);
        assert!(menu < main);
        let js = packed(include_str!("../ui/tabmenu.js"));
        assert!(js.contains(
            "menu.style.left=Math.max(4,Math.min(x,window.innerWidth-menu.offsetWidth-4))+\"px\";menu.style.top=Math.max(4,Math.min(y,window.innerHeight-menu.offsetHeight-4))+\"px\";"
        ));
        let css = packed(include_str!("../ui/style.css"));
        assert!(css.contains(".tab-menu{position:fixed;z-index:40;"));
    }
}
