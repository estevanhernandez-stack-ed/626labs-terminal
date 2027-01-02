//! Pins for a tab that moves to a new window: tests only.
//!
//! The steps and their rules are in `windows.rs`, the commands in
//! `tab_move.rs`, the carry in `ui/carry.js`, and the page's part in
//! `ui/main.js`. The move is the person's own act: one item of the tab
//! menu starts it, and no event, no key and no program does.

const MAIN: &str = include_str!("../ui/main.js");
const CARRY: &str = include_str!("../ui/carry.js");
const HTML: &str = include_str!("../ui/index.html");
const TEAR: &str = include_str!("../ui/tear.js");
const COMMANDS: &str = include_str!("tab_move.rs");

fn packed(text: &str) -> String {
    text.split_whitespace().collect()
}

#[test]
fn the_menu_item_and_a_drag_are_the_ways_to_start_a_move() {
    let main = packed(MAIN);
    assert!(main.contains(
        "{label:\"Movetonewwindow\",key:\"\",enabled:mayMove(tab),run:function(){moveOut(tab);},}"
    ));
    // The menu item, the item for each other window, a tab dragged out,
    // and the function itself.
    assert_eq!(main.matches("moveOut(").count(), 4);
    assert_eq!(main.matches("moveOut(tab,true);").count(), 1);
    assert_eq!(main.matches("moveOut(tab,false,t.label);").count(), 1);
    // The last tab stays, and so does a tab with a request that waits, a
    // tab with unsaved text, a tab whose shell ended and a tab on its way.
    assert!(main.contains(
        "functionmovable(tab){return(tab.id!==null&&!tab.closed&&!tab.exited&&tab.moving!==true&&!(tab.bar&&tab.bar.pending)&&!window.DocPanel.unsaved(tab));}"
    ));
    assert!(main.contains("functionmayMove(tab){returntabs.length>1&&movable(tab);}"));
    // Into a window that is open, a window's only tab may go too.
    assert!(main.contains("functionmayJoin(tab){returntargets.length>0&&movable(tab);}"));
    assert!(main.contains(
        "functionmoveOut(tab,dropped,to){varinto=typeofto===\"string\"?to:null;varmay=into!==null?mayJoin(tab):mayMove(tab)||(dropped===true&&mayJoin(tab));if(!may)return;tab.moving=true;invoke(\"tab_move_hold\",{id:tab.id,dropped:dropped===true,to:into}).then(null,function(err){tab.moving=false;showNotice(String(err));});}"
    ));
    // Each command of the move has one caller in the page.
    for name in [
        "tab_move_hold",
        "tab_move_cancel",
        "tab_move_out",
        "tab_move_done",
        "tab_move_targets",
    ] {
        assert_eq!(
            main.matches(&format!("invoke(\"{name}\"")).count(),
            1,
            "{name}"
        );
    }
    // A page asks for a tab at its start, and when it is told that a tab
    // of another window comes.
    assert_eq!(main.matches("invoke(\"tab_claim\"").count(), 2);
    for (name, src) in [
        ("carry.js", CARRY),
        ("doc.js", include_str!("../ui/doc.js")),
        ("stage.js", include_str!("../ui/stage.js")),
        ("link.js", include_str!("../ui/link.js")),
        ("tabmenu.js", include_str!("../ui/tabmenu.js")),
        ("tear.js", TEAR),
    ] {
        assert!(
            !src.contains("tab_move") && !src.contains("tab_claim"),
            "{name}"
        );
    }
}

/// A tab that is dragged out of the strip moves like the menu item's tab.
/// The file that reads the drag calls nothing: it asks whether the tab can
/// move, and says when it was let go off the strip.
#[test]
fn a_drag_out_of_the_strip_is_read_in_one_file_that_calls_nothing() {
    let code = TEAR
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for word in [
        "invoke",
        "__TAURI__",
        "fetch(",
        "screenX",
        "screenY",
        "innerHTML",
        "location",
    ] {
        assert!(!code.contains(word), "{word}");
    }
    let tear = packed(&code);
    assert!(tear.contains("varSTART=6;varAWAY=24;"));
    assert!(tear.contains("window.TabTear={attach:attach,away:away,START:START,AWAY:AWAY};"));
    // Off the strip: out of the window, or far above or below the strip.
    assert!(tear.contains(
        "functionaway(p,strip,view){return(p.x<0||p.y<0||p.x>view.w||p.y>view.h||p.y<strip.top-AWAY||p.y>strip.bottom+AWAY);}"
    ));
    // The main button only, one drag at a time, and not on the close button.
    assert!(tear.contains("if(now||e.button!==0||e.isPrimary===false)return;"));
    assert!(tear.contains("if(e.target&&e.target.closest&&e.target.closest(\"button\"))return;"));
    // A press that does not move far is a click.
    assert!(tear.contains(
        "if(!d.moved&&Math.abs(e.clientX-d.x)+Math.abs(e.clientY-d.y)<START)return;d.moved=true;el.classList.toggle(\"tearing\",off(e)&&may());"
    ));
    // The tab goes only when it is let go off the strip and can move.
    assert!(tear.contains("stop();if(d.moved&&off(e)&&may()){dropped=true;drop();}"));
    // The click that the browser sends after a drop does not reach the
    // tab, and a press with no click before it keeps nothing.
    assert!(tear.contains(
        "window.addEventListener(\"click\",function(e){if(!dropped)return;dropped=false;e.preventDefault();e.stopPropagation();},true);window.addEventListener(\"pointerdown\",function(){dropped=false;},true);"
    ));
    assert_eq!(tear.matches("dropped=true;").count(), 1);
    assert_eq!(tear.matches("drop()").count(), 1);
    // A drag that is cut short moves nothing.
    assert!(tear.contains(
        "el.addEventListener(\"pointercancel\",function(){if(now&&now.el===el)stop();});el.addEventListener(\"lostpointercapture\",function(){if(now&&now.el===el)stop();});"
    ));
    assert!(tear.contains(
        "window.addEventListener(\"keydown\",function(e){if(!now||e.key!==\"Escape\")return;e.preventDefault();e.stopPropagation();stop();},true);window.addEventListener(\"blur\",stop);"
    ));
    // The page gives the tab its drag, with the same rule as the menu item.
    let main = packed(MAIN);
    assert!(main.contains(
        "window.TabTear.attach(tabEl,tabList,function(){returnmayMove(tab)||mayJoin(tab);},function(){moveOut(tab,true);});"
    ));
    assert_eq!(main.matches("TabTear").count(), 1);
    let html = packed(HTML);
    let at = |needle: &str| html.find(needle).unwrap_or_else(|| panic!("{needle}"));
    assert!(at("<scriptsrc=\"tear.js\">") < at("<scriptsrc=\"main.js\">"));
    assert!(packed(include_str!("../ui/style.css")).contains(
        ".tab.tearing{outline:2pxdashedvar(--cyan);outline-offset:-3px;cursor:grabbing;}"
    ));
    // A tab that stays after a drag (a refused move, a window's only tab)
    // must take the next drag: its words cannot be selected, and the web
    // view's own drag does not start on it.
    assert!(packed(include_str!("../ui/style.css")).contains(
        "border-bottom:2pxsolidtransparent;user-select:none;-webkit-user-select:none;}.tab.active{"
    ));
    assert!(packed(TEAR)
        .contains("el.addEventListener(\"dragstart\",function(e){e.preventDefault();});"));
}

/// The page says only that the tab was dropped. Rust reads where the
/// pointer is, and puts the new window there.
#[test]
fn rust_reads_the_place_of_a_drop_and_the_page_gives_none() {
    let code = COMMANDS.split("\nmod tests {").next().unwrap_or(COMMANDS);
    let code = packed(code);
    let hold = &code[code.find("pubfntab_move_hold(").expect("hold")..];
    let hold = &hold[..hold.find("pubfntab_move_cancel(").expect("cancel")];
    assert!(hold.contains("id:u32,dropped:Option<bool>,to:Option<String>,)->Result<(),String>{"));
    assert!(
        hold.contains("letat=(dropped==Some(true)).then(||app.cursor_position().ok()).flatten();")
    );
    assert!(hold.contains("ifletSome(at)=at{held.dropped(id,&label,(at.x,at.y));}"));
    let call = ["cursor", "_position("].concat();
    assert_eq!(code.matches(&call).count(), 1);
    for (name, src) in [
        ("main.rs", include_str!("main.rs")),
        ("front.rs", include_str!("front.rs")),
        ("windows.rs", include_str!("windows.rs")),
        ("pty.rs", include_str!("pty.rs")),
    ] {
        assert!(!src.contains(&call), "{name}");
    }
    // The point is read before the carry gives the tab its window.
    let out = &code[code.find("pubfntab_move_out(").expect("out")..];
    let out = &out[..out.find("pubfntab_claim(").expect("claim")];
    let at = |needle: &str| out.find(needle).unwrap_or_else(|| panic!("{needle}"));
    assert!(at("letat=held.drop_point(id,&from);") < at("held.carry(id,&from,&to,carry)?;"));
    // No number of the page is a place: the commands take the tab's
    // number, the flag and the carry, and the carry has no place.
    assert!(!code.contains("f64"));
    let windows = include_str!("windows.rs");
    let carry = &windows[windows.find("pub struct Carry {").expect("carry")..];
    let carry = &carry[..carry.find("\n}").expect("end")];
    // The struct and its nine parts.
    assert_eq!(carry.matches("pub ").count(), 10);
    for word in ["f64", "f32", "i32", "i64"] {
        assert!(!carry.contains(word), "{word}");
    }
    // The window is made hidden, put in its place, and then shown.
    let front = include_str!("front.rs");
    let front = packed(front.split("#[cfg(test)]").next().unwrap_or(front));
    assert!(front.contains(
        "pubfnbuild_at(app:&AppHandle,mutconfig:tauri::utils::config::WindowConfig,at:Option<(f64,f64)>,)->Result<String,String>{ifat.is_some(){config.visible=false;}"
    ));
    assert!(front.contains(
        "ifletSome(at)=at{ifletSome((x,y))=spot(app,&window,at){let_=window.set_position(tauri::PhysicalPosition::new(x,y));}let_=window.show();}Ok(config.label)}"
    ));
    assert!(front.contains(
        "letscreen=app.monitor_from_point(at.0,at.1).ok().flatten()?;letarea=screen.work_area();"
    ));
    assert!(front.contains(
        "letsize=windows::scaled((size.width,size.height),window.scale_factor().unwrap_or(1.0),screen.scale_factor(),);Some(windows::place(at,(area.position.x,area.position.y,area.size.width,area.size.height,),size,screen.scale_factor(),))"
    ));
}

/// Rejoin: a tab goes into a window that is open, by a drop on that
/// window's tab strip or by the menu item that names it.
#[test]
fn a_tab_goes_into_another_window_by_a_drop_or_the_menu() {
    let code = COMMANDS.split("\nmod tests {").next().unwrap_or(COMMANDS);
    let code: String = code
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .flat_map(str::split_whitespace)
        .collect();
    // Where the tab goes is found by Rust: for a drop from the place of
    // the pointer, for the menu item from a label that is checked here and
    // again in the hold.
    assert!(code.contains(
        "letinto=match(at,to){(Some(at),_)=>crate::front::join_at(&app,(at.x,at.y),&label),(None,Some(to))=>{if!windows::is_ours(&to){returnErr(windows::NO_TARGET.to_owned());}Some(to)}(None,None)=>None,};"
    ));
    assert!(code.contains(
        "letjoins=into.is_some();letturn=held.hold_for(id,&label,&open,into.as_deref(),||{let_=app.emit_to(label.as_str(),\"tab-held\",Held{id,joins});})?;"
    ));
    assert_eq!(code.matches("join_at(").count(), 1);
    // The carry for an open window: no window is planned or built. The
    // window's page is told, and the tab is back when that fails.
    let out = &code[code.find("pubfntab_move_out(").expect("out")..];
    let out = &out[..out.find("pubfntab_move_targets(").expect("targets")];
    let at = |needle: &str| out.find(needle).unwrap_or_else(|| panic!("{needle}"));
    let into = "ifletSome(to)=held.target(id,&from){ifletErr(why)=held.carry(id,&from,&to,carry){release(&app,id,Some(&from),None);returnErr(why.to_owned());}ifapp.emit_to(to.as_str(),\"tab-arrives\",()).is_err(){held.back(id,&from,&to);release(&app,id,Some(&from),None);returnErr(windows::NO_TARGET.to_owned());}crate::front::bring(&app,Some(id),false);returnOk(());}";
    assert!(at("if!carry.fits(){") < at(into));
    assert!(at(into) < at("crate::front::plan_side(&app)"));
    assert_eq!(out.matches("\"tab-arrives\"").count(), 1);
    assert_eq!(out.matches("plan_side(").count(), 1);
    assert_eq!(out.matches("build_at(").count(), 1);
    // The list for the menu: the other windows whose pages listen.
    assert!(code.contains(
        "held.targets(window.label(),&windows::open(&app)).into_iter().map(|(label,title)|Target{label,title}).collect()"
    ));
    // A window in view and on top at the point, never the one that lets
    // the tab go. Rust reads each place; a page gives none.
    let front = include_str!("front.rs");
    let front: String = front
        .split("\nmod tests {")
        .next()
        .unwrap_or(front)
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .flat_map(str::split_whitespace)
        .collect();
    let join = &front[front.find("pubfnjoin_at(").expect("join")..];
    let join = &join[..join.find("pubfnbring(").expect("bring")];
    for part in [
        ".filter(|label|label!=from)",
        "ifw.is_minimized().unwrap_or(true)||!w.is_visible().unwrap_or(false){returnNone;}",
        "if!on_top_at(&w,at){returnNone;}",
        "app.state::<Windows>().pick(at,&places,from)",
    ] {
        assert!(join.contains(part), "{part}");
    }
    assert!(front.contains(
        "lettop=unsafe{GetAncestor(WindowFromPoint(point),GA_ROOT)};!top.is_null()&&topasisize==own.0asisize"
    ));
    // The page: one item for each window of Rust's list, the list asked
    // for again when it can have changed, and a tab that comes is asked
    // for as at a start.
    let main = packed(MAIN);
    assert!(main.contains(
        "targets.map(function(t){return{label:\"Moveto\"+t.title,key:\"\",enabled:mayJoin(tab),run:function(){moveOut(tab,false,t.label);},};})"
    ));
    assert!(main.contains(
        "functionrefreshTargets(){invoke(\"tab_move_targets\").then(function(list){targets=Array.isArray(list)?list:[];},function(){targets=[];});}"
    ));
    assert!(main.contains(
        "on(\"tab-arrives\",function(){invoke(\"tab_claim\").then(function(moved){if(moved)arrive(moved);},function(){});});window.addEventListener(\"focus\",refreshTargets);tabList.addEventListener(\"pointerdown\",refreshTargets,true);refreshTargets();"
    ));
    // A title from the list is drawn as text by the menu, never as markup.
    assert_eq!(main.matches("t.title").count(), 1);
    assert_eq!(main.matches("t.label").count(), 1);
}

#[test]
fn the_screen_is_read_after_the_hold_and_the_tab_goes_only_on_a_yes() {
    let main = packed(MAIN);
    // Only a tab that this page put on its way acts on the event.
    assert!(main.contains(
        "on(\"tab-held\",function(event){moveHeld(event.payload.id,event.payload.joins===true);});"
    ));
    assert!(main.contains(
        "functionmoveHeld(id,joins){vartab=byId(id);if(!tab||tab.moving!==true)return;window.TabCarry.make(tab,window.DocPanel.path(tab),function(carry){if(tab.closed)return;"
    ));
    // No carry, text that became unsaved, or the last tab: the hold ends
    // and the tab stays.
    assert!(main.contains(
        "varonly=tabs.length<2&&joins!==true;if(!carry||window.DocPanel.unsaved(tab)||only){tab.moving=false;invoke(\"tab_move_cancel\",{id:tab.id});showNotice(carry&&only?ONLY_TAB:\"Thetabcouldnotmove.Itstayshere.\");return;}"
    ));
    // The tab leaves this page only when Rust made the window, and its
    // shell is not ended.
    assert!(main.contains(
        "invoke(\"tab_move_out\",{id:tab.id,carry:carry}).then(function(){endTab(tab,true);},function(err){tab.moving=false;showNotice(String(err));});"
    ));
    assert!(main.contains(
        "if(tab.id!==null&&moved!==true){invoke(\"pty_kill\",{id:tab.id}).then(refreshClosed,refreshClosed);}"
    ));
    assert_eq!(main.matches("endTab(tab,true)").count(), 1);
    assert_eq!(main.matches("pty_kill").count(), 2);
}

#[test]
fn the_new_page_draws_the_screen_before_it_takes_the_output() {
    let main = packed(MAIN);
    // The claim is part of the start, and a failed claim is a plain start.
    assert!(main.contains(
        "varclaimed=invoke(\"tab_claim\").then(null,function(){returnnull;});varfacesOrLate=Promise.race(["
    ));
    assert!(main.contains(
        "Promise.all([invoke(\"pty_shells\"),invoke(\"startup_info\"),facesOrLate,platformReady,claimed,]).then("
    ));
    assert!(main.contains("varfirst=r[4]?arrive(r[4]):newTab(info.folder||null);"));
    assert!(main.contains(
        "functionarrive(moved){varcarry=moved.carry;returnnewTab(carry.folder||null,{adopt:moved.tab,host:moved.host,bar:moved.bar||null,carried:carry,});}"
    ));
    // It is the person's tab: no `byProgram`, so it is in front.
    // Three: the function, the tab of a new window, and a tab that comes
    // into an open window.
    assert_eq!(main.matches("arrive(").count(), 3);
    // The waiting output of the page is not written here: Rust sends what
    // it kept after the screen.
    assert!(main
        .contains("if(opts.carried){settle(tab,opts.carried);returntab;}pending=pending.filter("));
    let settle = &main[main.find("functionsettle(tab,carry){").expect("settle")..];
    let settle = &settle[..settle.find("functionnewWindow(){").expect("newWindow")];
    let at = |needle: &str| settle.find(needle).unwrap_or_else(|| panic!("{needle}"));
    assert!(at("touch(tab);") < at("window.TabCarry.draw(tab,carry,function(){"));
    assert!(at("window.TabCarry.draw(tab,carry,function(){") < at("refit(tab);"));
    assert!(at("refit(tab);") < at("invoke(\"tab_move_done\",{id:tab.id});"));
    // Rust sends what it kept on this call: the page's listeners are there
    // first, and the call is made also when one of them failed.
    assert!(settle.contains(
        "varstands=function(){invoke(\"tab_move_done\",{id:tab.id});};Promise.all(listening).then(stands,stands);"
    ));
    assert!(main.contains("varlistening=[];functionon(name,fn){listening.push(listen(name,fn));}"));
    assert!(settle.contains("if(carry.role)window.Stage.cast(tab,carry.role);"));
    assert!(settle.contains("if(carry.doc)window.DocPanel.open(tab,carry.doc,tab.folder||null);"));
    // The title goes through the same rule as a title that a program sets.
    assert!(
        settle.contains("invoke(\"tab_title\",{raw:tab.rawTitle,folder:tab.folder,tab:tab.id})")
    );
}

#[test]
fn the_carry_is_made_by_the_bundled_addon_inside_the_limit() {
    let carry = packed(CARRY);
    assert!(carry.contains("varSOURCE=\"vendor/addon-serialize.js\";"));
    // The limit is the one of Rust.
    assert_eq!(crate::windows::MAX_SCREEN, 4_000_000);
    assert!(carry.contains("varMAX_SCREEN=4000000;"));
    assert!(carry.contains("varSCROLLBACK=[null,200,0];"));
    assert!(carry.contains("if(bytes(text)<=MAX_SCREEN)returntext;"));
    assert!(carry.contains("functionbytes(text){returnnewTextEncoder().encode(text).length;}"));
    // The screen is read when xterm has all that it was given.
    assert!(carry.contains(
        "tab.term.write(\"\",function(){varscreen=null;try{screen=screenOf(tab.term,rest(tab));}"
    ));
    assert!(carry.contains(
        "vartext=addon.serialize(SCROLLBACK[i]===null?{}:{scrollback:SCROLLBACK[i]})+tail;"
    ));
    assert!(carry.contains(
        "done({screen:screen,cols:tab.term.cols,rows:tab.term.rows,folder:tab.folder||\"\",title:tab.rawTitle?String(tab.rawTitle).slice(0,TITLE):null,role:tab.role||null,doc:doc||null,name:tab.name||null,agent:tab.agent||null,});"
    ));
    // The addon is given back after each use.
    assert!(carry.contains("}finally{addon.dispose();}"));
    // In the new page: the size it had, then the text.
    assert!(carry.contains(
        "functiondraw(tab,carry,done){try{tab.term.resize(carry.cols,carry.rows);}catch(e){/*thepage'sownsizeholds*/}tab.term.write(String(carry.screen),done);}"
    ));
    // It talks to no one: no call to Rust, no event, no storage, no markup.
    for word in [
        "invoke",
        "__TAURI__",
        "localStorage",
        "sessionStorage",
        "innerHTML",
        "eval(",
        "fetch(",
        "postMessage",
    ] {
        assert!(!CARRY.contains(word), "{word}");
    }
    assert_eq!(CARRY.matches("createElement(").count(), 1);
    assert!(carry.contains("vars=document.createElement(\"script\");s.src=SOURCE;"));
    // The script loads before the window's own, after the link confirm.
    let html = packed(HTML);
    assert_eq!(html.matches("<scriptsrc=\"carry.js\"></script>").count(), 1);
    assert!(html.find("\"link.js\"").unwrap() < html.find("\"carry.js\"").unwrap());
    assert!(html.find("\"carry.js\"").unwrap() < html.find("\"main.js\"").unwrap());
    // The addon itself loads only when a tab moves.
    assert!(!HTML.contains("addon-serialize"));
    // The panel says which file it shows, and none while it is hidden.
    let doc = packed(include_str!("../ui/doc.js"));
    assert!(doc.contains(
        "path:function(tab){returntab.doc&&tab.doc.view&&tab.doc.shown?tab.doc.view.path:null;},"
    ));
}

/// The addon leaves out the form of the mouse reports, a hidden cursor and
/// the cursor's shape. A full-screen program would misread the mouse after
/// a move, so the page follows the sequences that set them.
#[test]
fn what_the_addon_leaves_out_is_followed_and_written_after_the_screen() {
    let carry = packed(CARRY);
    let main = packed(MAIN);
    // Each tab is watched from the start, and in one place.
    assert_eq!(main.matches("window.TabCarry.watch(tab);").count(), 1);
    assert!(
        main.find("window.TabCarry.watch(tab);").unwrap()
            < main.find("window.DocPanel.attach(tab);").unwrap()
    );
    assert!(carry.contains("window.TabCarry={watch:watch,make:make,draw:draw};"));
    assert!(carry.contains("varseen={hidden:false,mouse:null,shape:null};tab.carrySeen=seen;"));
    // Every handler gives false: xterm still handles the sequence itself.
    assert_eq!(carry.matches("registerCsiHandler(").count(), 4);
    assert_eq!(carry.matches("registerEscHandler(").count(), 1);
    // The two mode handlers share one function body.
    assert_eq!(carry.matches("returnfalse;").count(), 4);
    assert!(!carry.contains("returntrue"));
    assert!(carry.contains(
        "parser.registerCsiHandler({prefix:\"?\",final:\"h\"},mode(true));parser.registerCsiHandler({prefix:\"?\",final:\"l\"},mode(false));"
    ));
    assert!(carry.contains("if(params[i]===25)seen.hidden=!on;"));
    assert!(
        carry.contains("elseif(params[i]===1006||params[i]===1016)seen.mouse=on?params[i]:null;")
    );
    assert!(carry.contains(
        "parser.registerCsiHandler({intermediates:\"\",final:\"q\"},function(params){varn=params.length?params[0]:1;seen.shape=n>=1&&n<=6?n:null;returnfalse;});"
    ));
    assert!(CARRY.contains("{ intermediates: \" \", final: \"q\" }"));
    assert!(carry.contains(
        "parser.registerCsiHandler({intermediates:\"!\",final:\"p\"},function(){seen.hidden=false;seen.shape=null;returnfalse;});"
    ));
    assert!(carry.contains(
        "parser.registerEscHandler({final:\"c\"},function(){seen.shape=null;seen.mouse=null;returnfalse;});"
    ));
    // Only numbers that the handlers checked go into the text.
    assert!(carry.contains(
        "return((seen.mouse?ESC+\"[?\"+seen.mouse+\"h\":\"\")+(seen.shape?ESC+\"[\"+seen.shape+\"q\":\"\")+(seen.hidden?ESC+\"[?25l\":\"\"));"
    ));
    assert!(CARRY.contains("var ESC = \"\\x1b\";"));
    // The addon writes none of the three: the day it does, this part goes.
    let addon = include_str!("../ui/vendor/addon-serialize.js");
    for absent in ["?1006", "?1016", "?25l", " q"] {
        assert!(!addon.contains(absent), "{absent}");
    }
    // xterm.js sets them as the handlers read them.
    let xterm = include_str!("../ui/vendor/xterm.js");
    assert!(xterm.contains("case 1006:this._coreMouseService.activeEncoding=\"SGR\";"));
    assert!(xterm.contains("case 1016:this._coreMouseService.activeEncoding=\"SGR_PIXELS\";"));
    assert!(
        xterm.contains("case 1006:case 1016:this._coreMouseService.activeEncoding=\"DEFAULT\";")
    );
    assert!(xterm.contains("softReset(e){return this._coreService.isCursorHidden=!1,"));
    // A full reset in xterm.js 6 does not show the cursor again: only the
    // soft reset, the mode itself and a new terminal do.
    assert_eq!(xterm.matches("isCursorHidden=!1").count(), 3);
    assert!(xterm.contains("case 25:this._coreService.isCursorHidden=!1;"));
    assert!(xterm.contains("this.isCursorInitialized=!1,this.isCursorHidden=!1,"));
}

#[test]
fn each_command_acts_for_the_window_that_called_it() {
    let code = packed(COMMANDS);
    // Step 1: the shell is there, no request holds the tab, then the hold,
    // told to the asking window from inside it.
    let hold = &code[code.find("pubfntab_move_hold(").expect("hold")..];
    let hold = &hold[..hold.find("pubfntab_move_cancel(").expect("cancel")];
    let at = |needle: &str| hold.find(needle).unwrap_or_else(|| panic!("{needle}"));
    assert!(at("if!sessions.is_open(id){returnErr(ENDED.to_owned());}") < at("m.holds_tab(id)"));
    assert!(at("m.holds_tab(id)") < at("held.hold_for(id,&label,&open,into.as_deref(),||{"));
    // A reason of the approvals ends the call with its sentence.
    assert!(hold.contains(
        "letwhy=approvals.0.lock().ok().and_then(|m|m.holds_tab(id));ifletSome(why)=why{returnErr(why.to_owned());}"
    ));
    assert!(hold.contains("letlabel=window.label().to_owned();"));
    assert!(hold.contains(
        "letturn=held.hold_for(id,&label,&open,into.as_deref(),||{let_=app.emit_to(label.as_str(),\"tab-held\",Held{id,joins});})?;"
    ));
    // A hold with no carry ends by itself.
    assert!(hold.contains(
        "std::thread::sleep(Duration::from_millis(windows::HOLD_MS));release(&app,id,None,Some(turn));"
    ));
    assert_eq!(crate::windows::HOLD_MS, 10_000);
    assert!(code.contains(
        "pubfntab_move_cancel(app:AppHandle,window:WebviewWindow,id:u32){release(&app,id,Some(window.label()),None);}"
    ));
    // Step 2: only the window that holds the tab; the carry inside its
    // limits; the carry kept before the window is made.
    let out = &code[code.find("pubfntab_move_out(").expect("out")..];
    let out = &out[..out.find("pubfntab_claim(").expect("claim")];
    let at = |needle: &str| out.find(needle).unwrap_or_else(|| panic!("{needle}"));
    // Not on the main thread: making a window there hangs on Windows.
    assert!(code.contains("#[tauri::command(async)]pubfntab_move_out("));
    assert_eq!(code.matches("#[tauri::command(async)]").count(), 1);
    assert!(
        at("if!held.held_by(id,&from){returnErr(windows::NOT_HELD.to_owned());}")
            < at("if!carry.fits(){")
    );
    assert!(at("if!carry.fits(){") < at("crate::front::plan_side(&app)"));
    assert!(at("crate::front::plan_side(&app)") < at("held.carry(id,&from,&to,carry)?;"));
    assert!(at("held.carry(id,&from,&to,carry)?;") < at("crate::front::build_at(&app,config,at)"));
    // No window: the tab is in its old window again, with what was kept.
    assert!(out.contains("ifletErr(why)=crate::front::build_at(&app,config,at){"));
    assert!(out.contains(
        "held.back(id,&from,&to);release(&app,id,Some(&from),None);returnErr(why);}Ok(())}"
    ));
    assert!(out.contains("letfrom=window.label().to_owned();"));
    // Steps 3 and 4: the label is the caller's own.
    assert!(code.contains("let(tab,carry)=held.claim(window.label())?;"));
    assert!(code.contains("letbar=approvals.0.lock().ok().and_then(|m|m.bar_of(tab));"));
    assert!(code.contains(
        "letlabel=window.label().to_owned();app.state::<Windows>().arrived(id,&label,|event,value|{let_=app.emit_to(label.as_str(),event,value);});"
    ));
    // Every send of this file names one window.
    assert_eq!(code.matches("emit_to(").count(), 4);
    assert!(!code.contains("app.emit("));
    // A page names the tab. One command takes a label: the hold, for the
    // menu item that names an open window. That label came from Rust's
    // list, and it is checked before the hold and inside it.
    for bad in ["to:String", "from:String", "window:String"] {
        assert!(!code.contains(bad), "{bad}");
    }
    assert_eq!(code.matches("to:Option<String>").count(), 1);
    assert_eq!(code.matches(":Option<String>").count(), 1);
    // The one label that goes out: in the list for the menu.
    assert_eq!(code.matches("label:String").count(), 1);
    // The six commands are in the list, and a window is planned and built
    // for a move in this file only.
    let main = packed(include_str!("main.rs"));
    assert!(main.contains(
        "window_new,tab_move::tab_move_hold,tab_move::tab_move_cancel,tab_move::tab_move_out,tab_move::tab_claim,tab_move::tab_move_done,tab_move::tab_move_targets])"
    ));
    for (name, src) in [
        ("main.rs", include_str!("main.rs")),
        ("agent_link.rs", include_str!("agent_link.rs")),
        ("pty.rs", include_str!("pty.rs")),
        ("stage_inbox.rs", include_str!("stage_inbox.rs")),
        ("windows.rs", include_str!("windows.rs")),
    ] {
        assert!(
            !src.contains("plan_more(")
                && !src.contains("plan_side(")
                && !src.contains("build_more("),
            "{name}"
        );
        assert!(
            !src.contains(".hold(id") && !src.contains("held.carry("),
            "{name}"
        );
    }
}
