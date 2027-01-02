//! Quiet tabs: on a live stream the front tab moves only for the person, and
//! the window's own lines show no private text. The rules are in the page
//! (`ui/main.js`, `ui/doc.js`), and these pins hold them.
//!
//! - A tab that a program asked for (a request of the Agent, a second start
//!   of the program) opens behind the front tab, with a mark.
//! - A file of `--md` for a tab that is not in front waits for the person.
//! - The front tab does not close by itself: the tab beside it would come
//!   to the front.
//! - The list of closed tabs, the notice line, the line of a shell that did
//!   not start and the confirm of a web address are masked or hold fixed
//!   words. (The Markdown panel's status line shows fixed words of Rust
//!   only: `Refusal::message` in `doc.rs`.)

/// The text with no white space, so a pin does not depend on the layout.
fn packed(text: &str) -> String {
    text.split_whitespace().collect()
}

fn page() -> String {
    packed(include_str!("../ui/main.js"))
}

/// May this tab take the front: yes for the person's own action, with the
/// mode off, or with no tab in front.
#[test]
fn only_the_person_moves_the_front_tab_on_air() {
    assert!(page().contains(
        "functionmayTakeFront(onAir,byPerson,hasFront){returnbyPerson||!onAir||!hasFront;}"
    ));
}

#[test]
fn a_new_tab_asks_the_rule_before_it_takes_the_front() {
    let js = page();
    assert!(js.contains(
        "varbyPerson=!(opts&&opts.byProgram);if(mayTakeFront(broadcast.on,byPerson,active!==null))activate(tab);elseopenBehind(tab);"
    ));
    // Behind: the pane has its size, shows nothing, and the tab has a mark.
    assert!(js.contains(
        "functionopenBehind(tab){tab.pane.classList.add(\"behind\");if(tab.bar&&tab.bar.pending)markWaiting(tab,\"asks\",\"Asksforyou\",\"request\");elsemarkWaiting(tab,\"done\",\"Openedbehind\",\"opened\");}"
    ));
    assert!(js.contains("t.pane.classList.remove(\"behind\");"));
    assert!(packed(include_str!("../ui/style.css")).contains(
        "#term.pane.behind{visibility:hidden;opacity:0;z-index:-1;pointer-events:none;}"
    ));
}

/// Every call that makes a tab is listed here. A new one has to say whether
/// the person asked for it.
#[test]
fn each_way_to_a_new_tab_says_who_asked() {
    let js = page();
    // A second start, and the Agent's `OpenTab`.
    assert!(js.contains(
        "on(\"open-tab\",function(event){startTab=newTab(event.payload.folder,{byProgram:true});});"
    ));
    // A request of the Agent: the approval bar, and a timed run.
    assert!(js.contains(
        "listen(\"approval-open\",function(event){varp=event.payload;newTab(p.folder,{adopt:p.tab,bar:p.bar,nonce:p.nonce,host:p.host,byProgram:true,});}),"
    ));
    assert_eq!(js.matches("byProgram:true").count(), 2);
    // The person: the key and the + button, Resume, and the first tab.
    assert!(js.contains("if(which===\"new\")newTab(null);"));
    assert!(js.contains(
        "document.getElementById(\"new-tab\").addEventListener(\"click\",function(){newTab(null);});"
    ));
    assert!(js.contains("newTab(res.folder,{adopt:res.id,host:res.host});"));
    assert!(js.contains("varfirst=r[4]?arrive(r[4]):newTab(info.folder||null);"));
    // A tab that the person moved to this window (`move_page.rs`).
    assert!(js.contains("returnnewTab(carry.folder||null,{adopt:moved.tab,"));
    // The tabs of the last run are the person's, as the first tab is, and
    // so is the one tab that stands in when none of them could come back
    // (`reopen.rs`).
    assert!(js.contains(
        "returnnewTab(null,{reopen:i,role:kept?kept.role:null,name:kept?kept.name:null});"
    ));
    assert!(js.contains("if(tabs.length===1)newTab(null);"));
    // The person: the menu of the + button, and a new agent tab, after the
    // person gave its name (`agent_tab.rs`).
    assert!(js.contains(
        "{label:\"Newtab\",key:window.Keys.hint(\"new\"),enabled:true,run:function(){newTab(null);},}"
    ));
    assert!(js.contains("end();newTab(String(place),{agent:name});"));
    // The smoke run's own, and the function itself.
    assert!(js.contains("returnnewTab(folder||null,opts);"));
    assert_eq!(js.matches("newTab(").count(), 13);
}

#[test]
fn a_file_for_a_tab_behind_waits_for_the_person() {
    let js = page();
    assert!(js.contains(
        "if(tab!==active){if(!mayTakeFront(broadcast.on,false,active!==null)){holdDoc(tab,p.path);return;}activate(tab);}window.DocPanel.open(tab,p.path,null);"
    ));
    assert!(js.contains(
        "functionholdDoc(tab,path){tab.heldDoc=path;if(tab.mark===null||tab.mark.what===\"opened\"){markWaiting(tab,\"done\",\"Afilewaits\",\"opened\");}}"
    ));
    assert!(js.contains(
        "if(tab.heldDoc){varheld=tab.heldDoc;tab.heldDoc=null;window.DocPanel.open(tab,held,null);}}"
    ));
    // A session that works does not take the mark of a waiting file away.
    assert!(js.contains(
        "if(t.working===true&&tab.mark!==null&&!tab.heldDoc)attention(tab,\"working\");"
    ));
    // And a bell is not held back by a mark that only says "opened". Nor is
    // the word of a session's own hook (`tab_state.rs`).
    assert!(js.contains("if(signal!==\"working\"&&mark&&mark.what===\"opened\")mark=null;"));
}

/// A request that ended or ran no longer asks.
#[test]
fn a_request_that_no_longer_waits_stops_asking() {
    assert!(page().contains(
        "if(!bar.pending&&tab.mark&&tab.mark.what===\"request\"){markWaiting(tab,\"done\",\"Openedbehind\",\"opened\");}"
    ));
}

/// An ended request closes its tab after a count. On air that does not
/// happen to the tab in front, at the start of the count or during it.
#[test]
fn the_front_tab_does_not_close_by_itself_on_air() {
    let js = page();
    assert!(js.contains("functionholdsFront(tab){returnbroadcast.on&&active===tab;}"));
    assert!(js.contains(
        "functionstartAutoClose(tab){if(tab.autoClose!==null||tab.closed||!tab.bar)return;if(holdsFront(tab))return;"
    ));
    assert!(js.contains(
        "if(holdsFront(tab)||!shouldAutoClose(bar.state,tab.touched,tabs.length)){stopAutoClose(tab);return;}"
    ));
    // The count is the only caller that closes a tab with no person.
    assert_eq!(js.matches("closeTab(tab);").count(), 2);
}

/// The one line that the window itself writes into a tab.
#[test]
fn a_shell_that_did_not_start_says_so_through_the_mask_on_air() {
    let js = page();
    assert!(js.contains(
        "varline=\"Couldnotstartashell:\"+err;if(!broadcast.on){term.write(line+\"\\r\\n\");return;}invoke(\"mask_for_display\",{texts:[line]}).then(function(r){term.write(r[0]+\"\\r\\n\");},function(){term.write(\"Couldnotstartashell.\\r\\n\");});"
    ));
    // Every other error text goes to the notice line, which is masked.
    assert_eq!(js.matches("+err").count(), 3);
    assert!(js.contains("showNotice(\"Broadcastmodecouldnotchange:\"+err);"));
    assert!(js.contains("showNotice(\"Theterminalcouldnotstart:\"+err);"));
}

#[test]
fn the_closed_list_is_masked_before_it_leaves_rust() {
    let main = packed(include_str!("main.rs"));
    assert!(main.contains(
        "letlist=resumes.with(|s|(s.closed(&|t|sessions.is_open(t)),false)).unwrap_or_default();mode.closed(list)}"
    ));
    assert_eq!(main.matches("s.closed(").count(), 1);
    // A toggle takes the old rows away and asks again.
    assert!(page().contains("if(broadcast.on)closedList.textContent=\"\";refreshClosed();"));
}

#[test]
fn the_notice_line_is_masked_on_air() {
    let js = page();
    assert!(js.contains(
        "varseq=++noticeSeq;if(!broadcast.on){notice.textContent=noticeText;return;}notice.textContent=\"\\u2022\\u2022\\u2022\";invoke(\"mask_for_display\",{texts:[noticeText]})"
    ));
    assert!(js.contains("if(seq===noticeSeq)notice.textContent=r[0];"));
    assert!(js.contains(
        "functionshowNotice(message){noticeText=String(message);paintNotice();notice.hidden=false;}"
    ));
    // The three writes above are the only ones, and a toggle draws it again.
    assert_eq!(js.matches("notice.textContent=").count(), 3);
    assert!(js.contains("if(!notice.hidden)paintNotice();"));
}

#[test]
fn the_web_confirm_shows_no_address_on_air() {
    let doc = packed(include_str!("../ui/doc.js"));
    assert!(doc.contains(
        "functionpaintWeb(doc){if(!doc.web)return;varonAir=document.body.classList.contains(\"broadcast\");doc.webHost.textContent=onAir?WEB_ON_AIR:doc.web.host;doc.webAddress.textContent=onAir?\"\":doc.web.address;}"
    ));
    assert!(doc.contains("varWEB_ON_AIR=\"Theaddressishiddenwhilebroadcastmodeison.\";"));
    // Those two lines are written there, and emptied when the confirm goes.
    assert_eq!(doc.matches("webHost.textContent=").count(), 2);
    assert_eq!(doc.matches("webAddress.textContent=").count(), 2);
    // A toggle changes a confirm that is already open.
    assert!(doc.contains("if(tab.doc)paintWeb(tab.doc);"));
}
