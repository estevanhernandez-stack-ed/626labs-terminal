use super::*;

fn labels(list: &[&str]) -> Vec<String> {
    list.iter().map(|l| (*l).to_owned()).collect()
}

fn card(tab: u32, name: &str) -> Card {
    Card {
        tab,
        name: name.to_owned(),
        folder: Some("C:\\work\\demo".to_owned()),
        agent: None,
        state: None,
        since: None,
        percent: None,
        front: false,
    }
}

fn all(_: u32) -> bool {
    true
}

#[test]
fn a_card_is_short_plain_text_and_numbers_in_range() {
    assert!(card(1, "demo").fits());
    // The name.
    assert!(!card(1, "").fits());
    assert!(!card(1, "   ").fits());
    assert!(card(1, &"n".repeat(MAX_NAME)).fits());
    assert!(!card(1, &"n".repeat(MAX_NAME + 1)).fits());
    // Characters count, not bytes.
    assert!(card(1, &"é".repeat(MAX_NAME)).fits());
    for bad in [
        "a\nb",
        "a\tb",
        "a\u{1b}[31mb",
        "a\u{0}b",
        "a\u{7f}b",
        "a\u{9b}b",
    ] {
        assert!(!card(1, bad).fits(), "{bad:?}");
    }
    // The folder.
    let with = |folder: Option<&str>| Card {
        folder: folder.map(str::to_owned),
        ..card(1, "demo")
    };
    assert!(with(None).fits());
    assert!(!with(Some("")).fits());
    assert!(with(Some(&"f".repeat(MAX_FOLDER))).fits());
    assert!(!with(Some(&"f".repeat(MAX_FOLDER + 1))).fits());
    assert!(!with(Some("C:\\work\nC:\\other")).fits());
    // The name of an agent tab is one that `agent_tab.rs` takes.
    let agent = |name: &str| Card {
        agent: Some(name.to_owned()),
        ..card(1, "demo")
    };
    assert!(agent("fix-login").fits());
    for bad in ["", "-x", "a b", "a/b", "..", &"a".repeat(41)] {
        assert!(!agent(bad).fits(), "{bad:?}");
    }
    // The percentage.
    let full = |percent: u8| Card {
        percent: Some(percent),
        ..card(1, "demo")
    };
    assert!(full(0).fits() && full(100).fits());
    assert!(!full(101).fits());
    // A time belongs to a state.
    let timed = |state: Option<State>| Card {
        state,
        since: Some(1_700_000_000_000),
        ..card(1, "demo")
    };
    assert!(timed(Some(State::Asks)).fits());
    assert!(!timed(None).fits());
    assert_eq!(MAX_CARDS, 64);
    assert_eq!(MAX_NAME, 64);
    assert_eq!(MAX_FOLDER, 400);
}

#[test]
fn a_card_has_eight_fields_and_none_for_a_session_s_text() {
    let text = serde_json::to_string(&Card {
        agent: Some("fix-login".to_owned()),
        state: Some(State::Asks),
        since: Some(5),
        percent: Some(42),
        front: true,
        ..card(7, "demo")
    })
    .unwrap();
    assert_eq!(
        text,
        r#"{"tab":7,"name":"demo","folder":"C:\\work\\demo","agent":"fix-login","state":"asks","since":5,"percent":42,"front":true}"#
    );
    // The four words of a state.
    for (state, word) in [
        (State::Working, "\"working\""),
        (State::Asks, "\"asks\""),
        (State::Done, "\"done\""),
        (State::Ended, "\"ended\""),
    ] {
        assert_eq!(serde_json::to_string(&state).unwrap(), word);
    }
    // A card with one more field is no card, and so is a state with
    // another word: a page cannot hand a title or a message through.
    let good = r#"{"tab":7,"name":"demo","folder":null,"agent":null,"state":null,"since":null,"percent":null,"front":false}"#;
    assert!(serde_json::from_str::<Card>(good).is_ok());
    for bad in [
        r#"{"tab":7,"name":"demo","folder":null,"agent":null,"state":null,"since":null,"percent":null,"front":false,"title":"x"}"#,
        r#"{"tab":7,"name":"demo","folder":null,"agent":null,"state":null,"since":null,"percent":null,"front":false,"message":"x"}"#,
        r#"{"tab":7,"name":"demo","folder":null,"agent":null,"state":"thinking","since":null,"percent":null,"front":false}"#,
        r#"{"tab":7,"name":["demo"],"folder":null,"agent":null,"state":null,"since":null,"percent":null,"front":false}"#,
        r#"{"tab":-1,"name":"demo","folder":null,"agent":null,"state":null,"since":null,"percent":null,"front":false}"#,
        r#"{"tab":7,"name":"demo","folder":null,"agent":null,"state":null,"since":null,"percent":300,"front":false}"#,
    ] {
        assert!(serde_json::from_str::<Card>(bad).is_err(), "{bad}");
    }
    // The struct names no field for a title, a message or a prompt.
    let source: String = include_str!("../desk.rs").split_whitespace().collect();
    let fields = source
        .split("pubstructCard{")
        .nth(1)
        .and_then(|s| s.split('}').next())
        .unwrap();
    assert_eq!(fields.matches("pub").count(), 8);
    for no in ["title", "message", "prompt", "text", "command", "session"] {
        assert!(!fields.contains(&format!("pub{no}")), "{no}");
    }
}

#[test]
fn a_window_s_report_holds_its_own_tabs_once_in_the_strip_s_order() {
    let desk = Desk::default();
    let open = labels(&["main"]);
    // Nothing to say changes nothing.
    assert!(!desk.report("main", vec![], all));
    assert!(desk.list("main", &open).is_empty());
    // The order is the report's.
    assert!(desk.report("main", vec![card(3, "c"), card(1, "a"), card(2, "b")], all));
    let names = |desk: &Desk| -> Vec<String> {
        desk.list("main", &open)
            .iter()
            .flat_map(|r| r.cards.iter().map(|c| c.name.clone()))
            .collect()
    };
    assert_eq!(names(&desk), ["c", "a", "b"]);
    // The same report again changes nothing.
    assert!(!desk.report("main", vec![card(3, "c"), card(1, "a"), card(2, "b")], all));
    // A tab is kept once: the first card of it.
    assert!(desk.report(
        "main",
        vec![card(1, "a"), card(1, "again"), card(2, "b")],
        all
    ));
    assert_eq!(names(&desk), ["a", "b"]);
    // A card that does not fit is dropped, and the others stay.
    assert!(desk.report("main", vec![card(1, "a\nb"), card(2, "b")], all));
    assert_eq!(names(&desk), ["b"]);
    // A tab of another window is dropped.
    assert!(
        desk.report("main", vec![card(1, "a"), card(9, "theirs")], |tab| tab
            != 9)
    );
    assert_eq!(names(&desk), ["a"]);
    // A report with no card that stays takes the window's row away.
    assert!(desk.report("main", vec![card(9, "theirs")], |tab| tab != 9));
    assert!(desk.list("main", &open).is_empty());
    assert!(!desk.report("main", vec![], all));
}

#[test]
fn a_report_has_at_most_64_cards_and_one_tab_in_front() {
    let desk = Desk::default();
    let open = labels(&["main"]);
    let many: Vec<Card> = (1..=100).map(|n| card(n, "t")).collect();
    assert!(desk.report("main", many, all));
    let rows = desk.list("main", &open);
    assert_eq!(rows[0].cards.len(), MAX_CARDS);
    assert_eq!(rows[0].cards.last().unwrap().tab, 64);
    // Only the first `MAX_CARDS` are read: a card after them is not kept
    // in the place of one that was dropped.
    let mut mixed: Vec<Card> = (1..=64).map(|n| card(n, "")).collect();
    mixed.push(card(65, "late"));
    assert!(desk.report("main", mixed, all));
    assert!(desk.list("main", &open).is_empty());
    // One tab is in front: the first card that says so.
    let front = |tab: u32| Card {
        front: true,
        ..card(tab, "t")
    };
    assert!(desk.report("main", vec![card(1, "t"), front(2), front(3)], all));
    let fronts: Vec<bool> = desk.list("main", &open)[0]
        .cards
        .iter()
        .map(|c| c.front)
        .collect();
    assert_eq!(fronts, [false, true, false]);
}

#[test]
fn the_list_has_the_asking_window_first_and_the_others_in_the_order_asked_for() {
    let desk = Desk::default();
    assert!(desk.report("main", vec![card(1, "a")], all));
    assert!(desk.report("side-2", vec![card(2, "b")], all));
    assert!(desk.report("side-1", vec![card(3, "c")], all));
    let rows = desk.list("side-2", &labels(&["side-2", "main", "side-1"]));
    let seen: Vec<(&str, &str, bool)> = rows
        .iter()
        .map(|r| (r.window.as_str(), r.title.as_str(), r.here))
        .collect();
    assert_eq!(
        seen,
        [
            ("side-2", crate::windows::side_title(2).as_str(), true),
            (
                "main",
                crate::windows::title_of("main").unwrap().as_str(),
                false
            ),
            ("side-1", crate::windows::side_title(1).as_str(), false),
        ]
    );
    // The window that asks is first, wherever the order has it, and the
    // others keep their order.
    let rows = desk.list("side-1", &labels(&["side-2", "main", "side-1"]));
    let seen: Vec<(&str, bool)> = rows.iter().map(|r| (r.window.as_str(), r.here)).collect();
    assert_eq!(seen, [("side-1", true), ("side-2", false), ("main", false)]);
    // A window that asks and has no report gets the others' rows.
    let rows = desk.list("side-5", &labels(&["side-2", "side-5", "main"]));
    let seen: Vec<(&str, bool)> = rows.iter().map(|r| (r.window.as_str(), r.here)).collect();
    assert_eq!(seen, [("side-2", false), ("main", false)]);
    // A window that is not in the order (it closed) is not in the list.
    let rows = desk.list("main", &labels(&["main"]));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].window, "main");
    // A window with no report is left out, and so is a label that is no
    // window of the Terminal.
    assert!(desk.report("stage", vec![card(4, "d")], all));
    let rows = desk.list("main", &labels(&["main", "side-3", "stage"]));
    assert_eq!(rows.len(), 1);
    // A row as the page gets it.
    assert_eq!(
        serde_json::to_string(&rows[0]).unwrap(),
        r#"{"window":"main","title":"Terminal 626","here":true,"cards":[{"tab":1,"name":"a","folder":"C:\\work\\demo","agent":null,"state":null,"since":null,"percent":null,"front":false}]}"#
    );
}

#[test]
fn a_closed_window_leaves_the_desk_and_the_desk_holds_eight_windows() {
    let desk = Desk::default();
    assert!(!desk.gone("main"));
    assert!(desk.report("main", vec![card(1, "a")], all));
    assert!(desk.has("main", 1));
    assert!(!desk.has("main", 2));
    assert!(!desk.has("side-1", 1));
    assert!(desk.gone("main"));
    assert!(!desk.gone("main"));
    assert!(!desk.has("main", 1));
    // The first window and seven side windows.
    assert_eq!(MAX_WINDOWS, 8);
    assert!(desk.report("main", vec![card(1, "a")], all));
    for n in 1..=7 {
        assert!(desk.report(&crate::windows::side_label(n), vec![card(10 + n, "s")], all));
    }
    // One more label gets no row, and a window that has one can change it.
    assert!(!desk.report("side-8", vec![card(99, "x")], all));
    assert!(!desk.has("side-8", 99));
    assert!(desk.report("side-7", vec![card(17, "new")], all));
}

/// Text with no white space.
fn packed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Text with no white space and no comment lines.
fn code(text: &str) -> String {
    text.lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace())
        .collect()
}

#[test]
fn the_commands_keep_to_the_caller_s_tabs_and_refuse_on_air() {
    let main = code(include_str!("../main.rs"));
    // A window reports only tabs that it holds now.
    assert!(main.contains(
        "cards:Vec<desk::Card>,){letlabel=window.label();if!windows::is_ours(label){return;}letopen=windows::open(&app);letheld=app.state::<windows::Windows>();letowns=|tab:u32|held.of(tab,&open).as_deref()==Some(label);ifdesk.report(label,cards,owns){tell_desk(&app);}}"
    ));
    // That something changed goes to each open window, with nothing in it.
    assert!(main.contains(
        "fntell_desk(app:&tauri::AppHandle){forlabelinwindows::open(app){let_=windows::emit_window(app,&label,desk::CHANGED,());}}"
    ));
    // On air there is no list and no card: the answer is the sentence.
    assert!(main.contains(
        "->Result<Vec<desk::Row>,String>{ifmode.is_on(){returnErr(desk::ON_AIR.to_owned());}letopen=windows::open(&app);letorder=app.state::<windows::Windows>().order(&open);Ok(desk.list(window.label(),&order))}"
    ));
    assert_eq!(ON_AIR, "The desk does not open on air.");
    // A card's click: not on air, only a tab with a card in the window that
    // holds it, and by the one rule that brings a window forward.
    assert!(main.contains(
        "tab:u32,)->bool{ifmode.is_on(){returnfalse;}letSome(to)=windows::of(&app,tab)else{returnfalse;};if!desk.has(&to,tab){returnfalse;}front::bring(&app,Some(tab),false);windows::emit_window(&app,&to,desk::GO,tab)}"
    ));
    assert_eq!(main.matches("desk::ON_AIR").count(), 1);
    assert_eq!(main.matches("desk::CHANGED").count(), 1);
    assert_eq!(main.matches("desk::GO").count(), 1);
    assert_eq!((CHANGED, GO), ("desk-changed", "desk-go"));
    // The state, the commands, and the window that goes.
    assert!(main.contains(".manage(desk::Desk::default())"));
    assert!(main.contains("tab_progress,desk_report,desk_list,desk_go,"));
    assert!(main.contains("ifapp.state::<desk::Desk>().gone(window.label()){tell_desk(app);}"));
    // The module keeps cards in memory: no file, no program, no window.
    let here = code(include_str!("../desk.rs"));
    for no in ["std::fs", "std::process", "std::env", "tauri::", "Command"] {
        assert!(!here.contains(no), "{no}");
    }
}

#[test]
fn a_card_s_name_is_never_the_title_that_a_program_set() {
    let rule = code(include_str!("../../ui/desk.js"));
    // The person's name, an agent tab's name, the folder's last part.
    assert!(rule.contains(
        "functionname(tab){if(typeoftab.name===\"string\"&&tab.name.trim()!==\"\")returnplain(tab.name,MAX_NAME);if(typeoftab.agent===\"string\"&&tab.agent!==\"\")returnplain(tab.agent,MAX_NAME);if(typeoftab.folder===\"string\"&&tab.folder!==\"\")returnplain(last(tab.folder),MAX_NAME);return\"Tab\";}"
    ));
    // Of what a program says, the module reads one thing: that it works.
    assert_eq!(rule.matches("tab.view").count(), 2);
    assert!(rule.contains("if(tab.view&&tab.view.working===true){"));
    for no in [
        "view.title",
        "rawTitle",
        ".words",
        ".what",
        "cents",
        "model",
        "innerHTML",
    ] {
        assert!(!rule.contains(no), "{no}");
    }
    // Of the session's numbers, only the percentage, as a whole number.
    assert_eq!(rule.matches("tab.meter").count(), 2);
    assert!(rule.contains(
        "varp=tab.meter?tab.meter.percent:null;varpercent=typeofp===\"number\"&&p>=0&&p<=100?Math.round(p):null;"
    ));
    // A shell that ended comes before a mark, and a mark before the work.
    assert!(rule.contains(
        "functionstate(tab){if(tab.exited)return{state:\"ended\",since:null};varmark=tab.mark;if(mark&&(mark.kind===\"asks\"||mark.kind===\"done\")){return{state:mark.kind,since:typeofmark.at===\"number\"?mark.at:null};}if(tab.view&&tab.view.working===true){"
    ));
    // The card that the page makes has Rust's eight fields, in its order.
    assert!(rule.contains(
        "return{tab:tab.id,name:name(tab),folder:folder,agent:typeoftab.agent===\"string\"&&tab.agent!==\"\"?tab.agent:null,state:s.state,since:s.since===null?null:Math.max(0,Math.floor(s.since)),percent:percent,front:tab===front,};"
    ));
    // A closed tab and a tab with no number have no card, and the report
    // stops at the limit.
    assert!(rule.contains("if(!tab||tab.closed||typeoftab.id!==\"number\")returnnull;"));
    assert!(rule.contains("varc=card(tab,front);if(c&&out.length<MAX_CARDS)out.push(c);"));
    // The limits are Rust's.
    assert!(rule.contains("varMAX_CARDS=64;varMAX_NAME=64;varMAX_FOLDER=400;"));
    assert_eq!((MAX_CARDS, MAX_NAME, MAX_FOLDER), (64, 64, 400));
    assert!(rule.contains("varMAX_FOLDERS=24;"));
    // A list from Rust is checked again: a state is one of the four words.
    assert!(
        rule.contains("(c.state===null||Object.prototype.hasOwnProperty.call(WORDS,c.state))&&")
    );
    assert!(rule.contains(
        "varWORDS={working:\"Working\",asks:\"Asksforyou\",done:\"Done\",ended:\"Ended\"};"
    ));
}

#[test]
fn the_page_reports_when_its_cards_change_and_the_desk_stays_shut_on_air() {
    let page = code(include_str!("../../ui/main.js"));
    // One look, as for the tabs that need the person. Rust hears only a
    // change, and on air it hears that there is no card.
    assert!(page.contains(
        "functiondeskLook(){varsaid=broadcast.on?[]:window.Desk.cards(tabs,active);varkey=JSON.stringify(said);if(key===deskSent)return;deskSent=key;invoke(\"desk_report\",{cards:said}).catch(function(){});}setInterval(deskLook,NEEDS_LOOK_MS);"
    ));
    assert_eq!(page.matches("\"desk_report\"").count(), 2);
    assert_eq!(page.matches("\"desk_list\"").count(), 1);
    assert_eq!(page.matches("\"desk_go\"").count(), 1);
    // On air the key shows the sentence and asks Rust for nothing.
    assert!(page.contains("varDESK_ON_AIR=\"Thedeskdoesnotopenonair.\";"));
    assert!(page.contains("functionopenDesk(){if(broadcast.on){showNotice(DESK_ON_AIR);return;}"));
    // Going on air closes an open desk, and a closed desk holds nothing.
    assert!(page.contains("window.Stage.mode(broadcast.on);if(broadcast.on)closeDesk(false);"));
    assert!(page.contains(
        "functioncloseDesk(focus){if(!deskOpen())return;deskEl.hidden=true;deskSeq+=1;deskWalk+=1;clearInterval(deskAgain);deskAgain=null;deskRows.textContent=\"\";deskSum.textContent=\"\";deskList=[];deskGit={};"
    ));
    // A list that fails closes the desk and says why.
    assert!(page.contains(
        "function(err){if(seq!==deskSeq||!deskOpen())return;closeDesk(true);showNotice(String(err));}"
    ));
    // A card of another window goes through Rust; a card of this window is
    // a tab of this page.
    assert!(page.contains(
        "functiondeskGo(row,c){closeDesk(false);if(!row.here){invoke(\"desk_go\",{tab:c.tab}).catch(function(){});return;}vartab=byId(c.tab);if(tab&&!tab.closed)activate(tab);"
    ));
    // The two events: read again, and go to a tab of this window.
    assert!(page.contains("on(\"desk-changed\",function(){if(deskOpen())readDesk(false);});"));
    assert!(page.contains(
        "on(\"desk-go\",function(event){closeDesk(false);vartab=typeofevent.payload===\"number\"?byId(event.payload):null;if(tab&&!tab.closed)activate(tab);});"
    ));
    // The branch and the count come from the Changes view's own command,
    // for what is not committed, one folder after the other.
    assert!(page.contains(
        "invoke(\"changes_list\",{folder:f.folder,agent:f.agent,scope:\"work\"}).then(next,function(){next(null);});"
    ));
    assert!(page.contains(
        "varnext=function(g){if(walk!==deskWalk||!deskOpen())return;deskGit[f.key]=g;drawDesk();deskFolders(walk,list,i+1);};"
    ));
    // Since when a session works.
    assert!(page.contains(
        "if(t.working!==true)tab.workingSince=null;elseif(typeoftab.workingSince!==\"number\")tab.workingSince=Date.now();"
    ));
    // Every text of a card is set as text.
    let desk = page
        .split("vardeskEl=")
        .nth(1)
        .and_then(|s| s.split("functiontoggleDesk").next())
        .expect("the desk's part of the page");
    for no in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        ".view",
        "rawTitle",
    ] {
        assert!(!desk.contains(no), "{no}");
    }
    assert_eq!(desk.matches("s.textContent=text;").count(), 1);
    // The key, on both platforms, and in the smoke table.
    assert!(page.contains("elseif(which===\"desk\")toggleDesk();}"));
    assert!(page.contains("functiontoggleDesk(){if(deskOpen())closeDesk(true);elseopenDesk();}"));
    let keys = code(include_str!("../../ui/keys.js"));
    assert!(keys.contains("desk:\"Ctrl+Shift+D\","));
    assert!(keys.contains("desk:\"Cmd+Shift+D\","));
    assert!(keys.contains("if(k===\"d\"&&e.shiftKey)return\"desk\";"));
    assert!(keys.contains("if(k===\"e\")return\"agent\";if(k===\"d\")return\"desk\";"));
    assert_eq!(keys.matches("return\"desk\";").count(), 2);
    let smoke = code(include_str!("../../ui/smoke.js"));
    for row in [
        "\"keydowncsDdesk\"",
        "\"keydowncsddesk\"",
        "\"keydowncd-\"",
        "\"keydowncsaD-\"",
        "\"keydowncsmD-\"",
        "\"keydownmsddesk\"",
        "\"keydownmsDdesk\"",
        "\"keydownmd-\"",
        "\"keydowncsD-\"",
        "\"keydownmscd-\"",
        "\"keydownmsad-\"",
    ] {
        assert_eq!(smoke.matches(row).count(), 1, "{row}");
    }
    // The view's place in the page, and its rule before the page's script.
    let html = packed(include_str!("../../ui/index.html"));
    assert!(html.contains(
        "<sectionclass=\"desk\"id=\"desk\"aria-label=\"Desk:everytabofeverywindow\"hidden>"
    ));
    assert!(html.contains(
        "<buttontype=\"button\"class=\"desk-btn\"id=\"desk-refresh\">Refresh</button><buttontype=\"button\"class=\"desk-btn\"id=\"desk-close\">Close</button>"
    ));
    let rule = html.find("src=\"desk.js\"").expect("the rule");
    let main = html.find("src=\"main.js\"").expect("the page");
    assert!(rule < main);
    let css = packed(include_str!("../../ui/style.css"));
    assert!(css.contains(".desk[hidden]{display:none;}"));
    assert!(css.contains(".desk-card.asks{border-left-color:var(--magenta);}"));
    assert!(css.contains(".desk-card.asks.desk-state{color:var(--magenta);font-weight:700;}"));
    assert!(css.contains(".desk-card.ended{opacity:0.6;}"));
}
