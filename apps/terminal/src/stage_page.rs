//! The Stage in the page (`ui/stage.js`): on air, an agent's messages show as
//! large cards over its tab. These pins hold its rules.
//!
//! - A card's text is set as text, never as markup.
//! - Off air nothing is kept and nothing is drawn, and going off air forgets
//!   every card.
//! - A tab gets its Stage with its first card. With no card for 5 minutes it
//!   says "Stand by".
//! - One key turns the Stage off and on. It goes to no shell.
//! - The person comes first: a key or a click in a tab puts the cards aside.
//! - An older card is one row: its name and one line of its text.
//! - For a stream: no text under 20px, no line under 3px, no change faster
//!   than 600ms, and only a fade with reduced motion.
//!
//! The text is masked in Rust before it comes to the page
//! (`stage_inbox.rs`). The script asks Rust for nothing.

const STAGE: &str = include_str!("../ui/stage.js");
const CSS: &str = include_str!("../ui/style.css");

/// The text with no white space, so a pin does not depend on the layout.
fn packed(text: &str) -> String {
    text.split_whitespace().collect()
}

fn page() -> String {
    packed(include_str!("../ui/main.js"))
}

/// The lines of the style sheet that hold the Stage's rules.
fn stage_rules() -> Vec<&'static str> {
    let rules: Vec<_> = CSS
        .lines()
        .filter(|line| line.trim_start().starts_with(".stage"))
        .collect();
    assert!(rules.len() >= 12);
    rules
}

/// The numbers that stand right before `unit` in `text`.
fn numbers_before(text: &str, unit: &str) -> Vec<u32> {
    text.match_indices(unit)
        .filter_map(|(at, _)| {
            let digits: String = text[..at]
                .chars()
                .rev()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.chars().rev().collect::<String>().parse().ok()
        })
        .collect()
}

#[test]
fn a_card_is_text_and_never_markup() {
    for word in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
        "createContextualFragment",
        "DOMParser",
        "srcdoc",
    ] {
        assert!(!STAGE.contains(word), "{word}");
    }
    let js = packed(STAGE);
    // The places that set words: the fixed word, the two clears, a card,
    // on the rail a word of the fixed table and the count, the word of the
    // state frame from its table, the clock of the work (digits that the
    // script makes from two times), and a role's name from its table.
    assert_eq!(js.matches(".textContent=").count(), 9);
    assert!(js.contains("s.clockEl.textContent=clockOf(s,Date.now());"));
    assert!(js.contains("c.nameEl.textContent=named?nameOf(role,c.voice):\"\";"));
    assert!(js.contains("if(s.state!==null)s.stateEl.textContent=STATES[s.state];"));
    assert!(js.contains("s.cellsEl.textContent=\"\";"));
    assert!(js.contains("if(running!==null)s.wordEl.textContent=wordOf(running.kind);"));
    assert!(js.contains("s.moreEl.textContent=s.more>0?\"+\"+s.more:\"\";"));
    assert!(js.contains("idle.textContent=\"Standby\";"));
    assert!(js.contains("s.cardsEl.textContent=\"\";"));
    assert!(js.contains("card.textEl.textContent=card.text.trim();"));
}

#[test]
fn the_script_asks_rust_for_nothing_and_opens_nothing() {
    for word in [
        "invoke",
        "__TAURI__",
        "fetch(",
        "://",
        "window.open",
        "location",
    ] {
        assert!(!STAGE.contains(word), "{word}");
    }
}

#[test]
fn off_air_nothing_is_kept_or_drawn() {
    let js = packed(STAGE);
    assert!(js.contains("functioncard(tab,p){if(!onAir||!tab||!tab.stage||!p)return;"));
    // Going on air, the Stage is on again: the key's "off" is for one show.
    assert!(js.contains(
        "functionmode(on){onAir=on===true;if(!onAir)all.forEach(forget);elsewanted=true;paintAll();}"
    ));
    assert!(js.contains("varwanted=true;"));
    assert_eq!(js.matches("wanted=").count(), 3);
    assert!(js.contains(
        "functionforget(tab){vars=tab.stage;s.cards=[];s.cardsEl.textContent=\"\";s.last=0;s.seen=false;s.cells=[];s.cellsEl.textContent=\"\";s.more=0;s.moreFailed=false;s.state=null;s.keyAt=0;s.holdUntil=0;s.heard=0;s.levels=[];s.workSince=0;s.workFor=0;if(s.shot!==null)shot(s,null,null);}"
    ));
    // The page tells the Stage of each change of the mode, once.
    let main = page();
    assert!(main.contains("if(was===broadcast.on)return;window.Stage.mode(broadcast.on);"));
    assert_eq!(main.matches("window.Stage.mode(").count(), 1);
}

#[test]
fn a_tab_gets_its_stage_with_its_first_card_and_says_stand_by_after_5_minutes() {
    let js = packed(STAGE);
    // A tab with a role does not wait for a card: it is up from the moment
    // it is on air, and it says Stand by (its last news is at 0).
    assert!(js.contains(
        "varup=onAir&&wanted&&(s.seen||roleOf(tab)!==null);s.layer.classList.toggle(\"up\",up);"
    ));
    assert!(js.contains("s.last=0;s.seen=false;"));
    assert!(js.contains("varSTAND_BY_MS=5*60*1000;"));
    assert!(js.contains("s.layer.classList.toggle(\"idle\",Date.now()-s.last>=STAND_BY_MS);"));
    assert!(js.contains(
        "shown.forEach(function(other){other.stage.last=Date.now();other.stage.seen=true;paint(other);});"
    ));
    assert_eq!(js.matches(".seen=true").count(), 1);
    // What a tab keeps is small.
    assert!(js.contains("varKEEP=3;"));
    assert!(js.contains("varMAX_CHARS=6000;"));
    assert!(js.contains("while(s.cards.length>KEEP)s.cards.shift().el.remove();"));
}

#[test]
fn a_card_goes_to_the_tab_of_its_number_only() {
    let main = page();
    assert!(main.contains(
        "on(\"stage\",function(event){varp=event.payload;if(p&&typeofp.tab===\"number\")window.Stage.card(byId(p.tab),p);});"
    ));
    assert_eq!(main.matches("window.Stage.card(").count(), 1);
    assert_eq!(main.matches("on(\"stage\"").count(), 1);
    // A tab has its layer from its start to its end.
    assert!(main.contains("tabs.push(tab);window.Stage.attach(tab,host);"));
    assert!(main.contains("window.Stage.detach(tab);tab.term.dispose();"));
}

#[test]
fn one_key_turns_the_stage_off_and_on_and_no_shell_gets_it() {
    let keys = packed(include_str!("../ui/keys.js"));
    assert!(keys.contains("stage:\"Ctrl+Shift+S\","));
    assert!(keys.contains("stage:\"Cmd+Shift+S\","));
    assert!(keys.contains(
        "if(k===\"s\"&&e.shiftKey)return\"stage\";if(k===\"s\"&&!e.shiftKey)return\"save\";"
    ));
    assert!(keys.contains("if(k===\"b\")return\"broadcast\";if(k===\"s\")return\"stage\";"));
    assert_eq!(keys.matches("return\"stage\";").count(), 2);
    // The rows of the key table that the smoke run walks.
    let smoke = packed(include_str!("../ui/smoke.js"));
    for row in [
        "\"keydowncsSstage\"",
        "\"keydowncssstage\"",
        "\"keydowncsaS-\"",
        "\"keydownmssstage\"",
        "\"keydownmsSstage\"",
    ] {
        assert_eq!(smoke.matches(row).count(), 1, "{row}");
    }
    let main = page();
    // A window action: the shell does not get the key.
    assert!(main.contains(
        "varTAB_ACTIONS=[\"new\",\"close\",\"next\",\"prev\",\"broadcast\",\"stage\",\"window\"];"
    ));
    assert!(main.contains("elseif(which===\"stage\")flipStage();"));
    assert!(main.contains("functionflipStage(){showNotice(window.Stage.flip());}"));
    // The tab menu stays as short as it was: the key is the one way.
    assert_eq!(main.matches("flipStage").count(), 2);
    // The words of the notice are fixed.
    assert!(packed(STAGE).contains(
        "functionflip(){if(!onAir)return\"TheStageshowsonaironly.\";wanted=!wanted;paintAll();returnwanted?\"TheStageison.\":\"TheStageisoff.Thetabshowsasitis.\";}"
    ));
}

#[test]
fn the_page_loads_the_stage_before_the_window_script() {
    let html = packed(include_str!("../ui/index.html"));
    assert!(html.contains(
        "<scriptsrc=\"gpu.js\"></script><scriptsrc=\"stage.js\"></script><scriptsrc=\"diagram.js\"></script>"
    ));
}

#[test]
fn the_layer_takes_no_click_and_a_card_is_opaque() {
    let css = packed(CSS);
    assert!(css.contains(".stage{position:absolute;inset:0;z-index:20;pointer-events:none;"));
    assert!(css.contains("#term.pane.term-host{position:relative;}"));
    // The ground of the Stage is opaque: the tab's text is hidden while the
    // Stage is up.
    assert!(css.contains("--veil:#091023;background-color:var(--veil);"));
    let ground = stage_rules()
        .into_iter()
        .find(|rule| rule.starts_with(".stage {"))
        .unwrap();
    assert!(!ground.contains("rgba(") && !ground.contains("transparent"));
    // The tab's text never shows through a card's words.
    assert!(css.contains("--card:#101f33;background:var(--card);"));
    assert!(css.contains("--card:#152a40;"));
    for rule in stage_rules() {
        if rule.starts_with(".stage-card") {
            assert!(
                !rule.contains("opacity:") && !rule.contains("rgba("),
                "{rule}"
            );
        }
    }
}

#[test]
fn the_stage_keeps_the_rules_of_a_stream() {
    let rules = stage_rules();
    let mut sizes = 0;
    let mut text = Vec::new();
    let mut times = 0;
    let mut lines = 0;
    for rule in &rules {
        for part in rule.split(['{', ';']) {
            let Some((name, value)) = part.split_once(':') else {
                continue;
            };
            let name = name.trim();
            // No text under 20px. It was 26px up to 0.20.0: the owner found
            // that large on the stream and asked for more text on the Stage.
            if name == "font-size" {
                sizes += 1;
                text.extend(numbers_before(value, "px"));
                assert!(
                    numbers_before(value, "px").iter().all(|n| *n >= 20),
                    "{part}"
                );
            }
            // No change of brightness faster than 600ms.
            if name == "transition" || name == "animation" {
                let ms = numbers_before(value, "ms");
                times += ms.len();
                assert!(value.trim() == "none" || !ms.is_empty(), "{part}");
                assert!(ms.iter().all(|n| *n >= 600), "{part}");
            }
            // No line under 3px.
            if name.starts_with("border") && name != "border-radius" && name != "border-color" {
                lines += 1;
                assert!(
                    numbers_before(value, "px").iter().all(|n| *n >= 3),
                    "{part}"
                );
            }
        }
    }
    assert!(
        sizes >= 3 && times >= 6 && lines >= 2,
        "{sizes} {times} {lines}"
    );
    // The sizes of the Stage's text, in the order of the sheet: an older
    // card, the newest card, the other speaker's card, a name, a new
    // speaker's name, Stand by, the
    // state's word, the clock, the rail's word and count, and a new
    // speaker's name with reduced motion.
    assert_eq!(text, [20, 24, 20, 20, 26, 48, 26, 26, 22, 20, 20]);
    // A card's room follows its text.
    let css = packed(CSS);
    assert!(css.contains("justify-content:flex-end;gap:12px;transition:opacity600msease;}"));
    assert!(css.contains("overflow:hidden;padding:12px20px14px28px;--card:#101f33;"));
    assert!(css.contains("min-height:0;padding:16px22px26px30px;font-size:24px;line-height:1.32;"));
    assert!(css.contains("position:absolute;left:30px;bottom:10px;width:56px;height:5px;"));
    // The two marks that are lines of their own.
    assert!(css.contains(
        ".stage-card::before{content:\"\";position:absolute;left:0;top:0;bottom:0;width:8px;"
    ));
    assert!(css.contains("width:56px;height:5px;"));
    // With reduced motion a card only fades, and nothing pulses.
    assert!(css.contains(
        "@media(prefers-reduced-motion:reduce){.stage-card{animation-name:stage-fade;}.stage-card.live::after{animation:none;}.stage.s-human.stage-state{animation:none;}.stage-name{transition:none;}.stage-card.intro.stage-name{font-size:20px;}.stage.s-working.stage-pulse{display:none;}}"
    ));
    assert!(css.contains("@keyframesstage-fade{from{opacity:0;}}"));
}

/// The fields of an event that the script reads: each `p.<name>`.
fn fields_read() -> Vec<String> {
    let bytes = STAGE.as_bytes();
    let mut found: Vec<String> = STAGE
        .match_indices("p.")
        .filter(|(at, _)| {
            *at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || b"_$.".contains(&bytes[at - 1]))
        })
        .map(|(at, _)| {
            STAGE[at + 2..]
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect()
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

#[test]
fn the_rail_draws_a_kind_from_a_fixed_table_and_nothing_else_of_a_call() {
    let js = packed(STAGE);
    assert!(js.contains(
        "varWORDS={read:\"Reading\",write:\"Writing\",run:\"Running\",web:\"Ontheweb\",agent:\"Agentatwork\",};"
    ));
    // A kind that is not in the table is "other", and reads "Working".
    assert!(js.contains(
        "functionkindOf(p){returnObject.prototype.hasOwnProperty.call(WORDS,p.kind)?p.kind:\"other\";}"
    ));
    assert!(js.contains("functionwordOf(kind){returnkind===\"other\"?\"Working\":WORDS[kind];}"));
    // The one class that comes from an event is that fixed kind.
    assert!(js.contains("varkind=kindOf(p);varnode=el(\"div\",\"stage-cellk-\"+kind);"));
    assert_eq!(js.matches("p.kind").count(), 2);
    // Twenty-two elements are made, and one class of them holds a kind.
    assert_eq!(js.matches("el(\"div\",").count(), 22);
    assert_eq!(js.matches("el(\"div\",\"stage").count(), 22);
    // No command, no path, no name of a tool: the script reads these fields
    // of an event and no other.
    assert_eq!(
        fields_read(),
        [
            "count",
            "event",
            "final",
            "kind",
            "messageId",
            "state",
            "text",
            "toolUseId"
        ]
    );
    // The style sheet has a shape for each kind of the table, and for "other".
    let css = packed(CSS);
    for kind in ["read", "write", "run", "web", "agent", "other"] {
        assert_eq!(
            css.matches(&format!(".stage-cell.k-{kind}{{")).count(),
            1,
            "{kind}"
        );
    }
}

#[test]
fn a_cell_dims_when_its_call_ends_and_a_failed_call_turns_magenta() {
    let js = packed(STAGE);
    assert!(js.contains(
        "c.el.classList.toggle(\"done\",c.done&&!c.failed);c.el.classList.toggle(\"failed\",c.failed);"
    ));
    // A failed call with no cell of its own marks the count.
    assert!(js.contains("}elseif(failed){s.moreFailed=s.more>0;}"));
    // A stop ends every call that still runs.
    assert!(js.contains("s.cells.forEach(function(c){c.done=true;});"));
    let css = packed(CSS);
    // To 35%, in 1.2 s: within 2 s, and not faster than 600 ms.
    assert!(css.contains(".stage-cell.done{opacity:0.35;}"));
    assert!(css.contains("transition:opacity1200msease,color700msease;"));
    assert!(css.contains(".stage-cell.failed{color:var(--magenta);}"));
    assert!(css.contains(".stage-more.failed{color:var(--magenta);}"));
}

#[test]
fn the_rail_keeps_a_few_cells_and_the_pace_is_rust_s() {
    let js = packed(STAGE);
    assert!(js.contains("varMAX_CELLS=8;"));
    assert!(js.contains("while(s.cells.length>MAX_CELLS)s.cells.shift().el.remove();"));
    assert!(js.contains(
        "if(typeofp.count!==\"number\"||!(p.count>=1))returnfalse;s.more=Math.min(Math.floor(p.count),MAX_MORE);"
    ));
    // One new cell in 800 ms for a tab; the tests are in `stage_rail.rs`.
    let rail = packed(include_str!("stage_rail.rs"));
    assert!(rail.contains("pubconstEVERY:Duration=Duration::from_millis(800);"));
    assert!(rail.contains("ifnow.saturating_duration_since(tab.cell)>=EVERY{"));
}

#[test]
fn the_frame_s_word_is_from_a_fixed_table_and_rust_chooses_it() {
    let js = packed(STAGE);
    assert!(js.contains(
        "varSTATES={working:\"Working\",waiting:\"Waiting\",human:\"Needsahuman\",done:\"Done\",};"
    ));
    // A state that is not an own key of the table changes nothing.
    assert!(js.contains(
        "if(p.event===\"frame\"){if(!Object.prototype.hasOwnProperty.call(STATES,p.state))return;turn(s,p.state);paint(tab);return;}"
    ));
    assert_eq!(js.matches("p.state").count(), 2);
    // The word and the class come from the table, never from the event.
    assert!(js.contains(
        "Object.keys(STATES).forEach(function(name){layer.classList.toggle(\"s-\"+name,s.state===name);});if(s.state!==null)s.stateEl.textContent=STATES[s.state];"
    ));
    // The word and its hold are Rust's; the tests are in `stage_frame.rs`.
    assert!(!js.contains("3000") && !js.contains("HOLD"));
    let frame = packed(include_str!("stage_frame.rs"));
    assert!(frame.contains("Some((_,since))ifnow.saturating_sub(since)<HOLD_MS=>None,"));
    // The style sheet has a colour for each word of the table.
    let css = packed(CSS);
    for (name, colour) in [
        ("working", "var(--cyan)"),
        ("waiting", "#7f8ea3"),
        ("human", "var(--magenta)"),
        ("done", "#2ee6c9"),
    ] {
        assert!(
            css.contains(&format!(".stage.s-{name}{{--state:{colour};}}")),
            "{name}"
        );
    }
    assert!(css.contains(".stage-frame{position:absolute;inset:0;border:4pxsolidtransparent;transition:border-color900msease;}"));
}

/// A word says nothing new of a tab: it brings no Stage to a tab that
/// showed none, and it ends no "Stand by".
#[test]
fn the_frame_brings_no_stage_up_and_goes_with_the_mode() {
    let js = packed(STAGE);
    let frame = &js[js.find("if(p.event===\"frame\"){").unwrap()..];
    let frame = &frame[..frame.find("return;}").unwrap()];
    assert!(!frame.contains("s.seen") && !frame.contains("s.last"));
    // The branch comes after the one gate for the mode.
    assert!(js.contains(
        "functioncard(tab,p){if(!onAir||!tab||!tab.stage||!p)return;vars=tab.stage;if(p.event===\"frame\"){"
    ));
    assert!(js.contains("s.more=0;s.moreFailed=false;s.state=null;s.keyAt=0;s.holdUntil=0;s.heard=0;s.levels=[];s.workSince=0;s.workFor=0;if(s.shot!==null)shot(s,null,null);}"));
    // With no Stage up the frame's parts are not seen: they are in the layer.
    assert!(js.contains(
        "varframe=el(\"div\",\"stage-frame\");varhead=el(\"div\",\"stage-head\");varstate=el(\"div\",\"stage-state\");varclock=el(\"div\",\"stage-clock\");varpulse=el(\"div\",\"stage-pulse\");varbeats=[];for(vari=0;i<BEATS;i++)beats.push(pulse.appendChild(el(\"div\",\"stage-beat\")));head.appendChild(state);head.appendChild(clock);head.appendChild(pulse);layer.appendChild(frame);layer.appendChild(head);"
    ));
}

/// The pulse shows that the work goes on: beside the frame's word a clock of
/// the work, and a row of bars that follows how much the tab's shell wrote in
/// each of the last seconds, so a session that hangs draws a flat line. The
/// window gives the Stage a count and nothing of the text.
#[test]
fn the_pulse_takes_a_count_of_the_tab_s_output_and_the_clock_times_the_work() {
    let js = packed(STAGE);
    let main = page();
    // One place tells the Stage of output, and it passes a length.
    assert_eq!(main.matches("Stage.heard(").count(), 1);
    assert!(main.contains("window.Stage.heard(tab,p.data.length);"));
    // Off air nothing is counted, and a count has a top.
    assert!(js.contains(
        "functionheard(tab,n){if(!onAir||!tab||!tab.stage||!(n>0))return;tab.stage.heard=Math.min(tab.stage.heard+n,MAX_HEARD);}"
    ));
    // Three writers of the count: the window's word, the look and the forget.
    assert_eq!(js.matches(".heard=").count(), 3);
    // Each look at the clock turns the count into the newest bar, and the
    // row holds a fixed number of them.
    assert!(js.contains("varBEATS=24;varLEVELS=8;"));
    assert!(js.contains(
        "functionbeat(){if(!onAir)return;all.forEach(function(tab){vars=tab.stage;s.levels.push(levelOf(s.heard));s.heard=0;while(s.levels.length>BEATS)s.levels.shift();});}"
    ));
    assert!(js.contains("functionlook(){beat();paintAll();}setInterval(look,LOOK_MS);"));
    assert!(js.contains("varLOOK_MS=1000;"));
    assert!(js.contains(
        "functionlevelOf(n){if(!(n>0))return0;returnMath.min(LEVELS,1+Math.floor(Math.log2(n)/1.5));}"
    ));
    // A bar's height is a class of a fixed list, never a number in a style.
    assert!(js.contains(
        "varlevel=i<rest?0:s.levels[i-rest];for(varl=1;l<=LEVELS;l++)node.classList.toggle(\"b\"+l,level===l);"
    ));
    assert!(!js.contains(".style") && !js.contains("setProperty") && !js.contains("cssText"));
    // The clock starts when the word turns to Working, and it runs on
    // through a question to the person; Done keeps how long the work took.
    assert!(js.contains(
        "functionturn(s,next){if(next===s.state)return;varnow=Date.now();vargoing=s.workSince>0&&(s.state===\"working\"||s.state===\"human\");if(next===\"working\"&&!going)s.workSince=now;if(next===\"done\")s.workFor=going?now-s.workSince:0;if(next===\"done\"||next===\"waiting\")s.workSince=0;s.state=next;}"
    ));
    assert!(js.contains(
        "varms=-1;if(s.state===\"working\")ms=now-s.workSince;if(s.state===\"done\"&&s.workFor>0)ms=s.workFor;if(!(ms>=0))return\"\";"
    ));
    assert!(js.contains("returnMath.min(Math.floor(all/60),999)+\":\"+(sec<10?\"0\":\"\")+sec;"));
    // Two writers of the state: the turn and the forget.
    assert_eq!(
        js.matches("s.state=").count() - js.matches("s.state==").count(),
        2
    );

    let css = packed(CSS);
    assert!(css.contains(".stage-head{flex:00auto;display:flex;align-items:center;gap:18px;}"));
    assert!(css.contains("font-size:26px;font-weight:700;letter-spacing:0.04em;font-variant-numeric:tabular-nums;color:var(--state);transition:color900msease;}"));
    assert!(css.contains(".stage-clock:empty{display:none;}"));
    // The bars show only while the word is Working, in the frame's colour.
    assert!(css.contains(".stage.s-working.stage-pulse{display:flex;}"));
    assert_eq!(css.matches(".stage-pulse{display:flex;}").count(), 1);
    assert!(css.contains(
        ".stage-beat{flex:110;min-width:3px;height:4px;border-radius:2px;background:var(--state);transition:height900msease;}"
    ));
    // One class for each height, and the highest fills the row.
    assert_eq!(css.matches(".stage-beat.b").count(), 8);
    for level in 1..=8 {
        assert!(
            css.contains(&format!(".stage-beat.b{level}{{height:")),
            "{level}"
        );
    }
    assert!(css.contains("height:46px;margin-bottom:14px;"));
    assert!(css.contains(".stage-beat.b8{height:46px;}"));
    // Aside the bars go with the cards. Under reduced motion there are none.
    assert!(css.contains(".stage.aside.stage-pulse{opacity:0;}"));
    assert!(css.contains(".stage.s-working.stage-pulse{display:none;}}"));
}

/// The person comes first. A key or a click in a tab puts the cards and the
/// rail aside, and so does a tab that needs a person: the tab shows as it
/// is, under the frame and its word. The Stage comes back with news of an
/// agent, after a plain Enter or 8 s with no key.
#[test]
fn the_stage_steps_aside_for_the_person_and_comes_back_with_news() {
    let js = packed(STAGE);
    assert!(js.contains("varASIDE_MS=8000;"));
    assert!(js.contains(
        "functionisAside(s,now){if(s.state===\"human\")returntrue;if(s.keyAt===0)returnfalse;returnnow<s.holdUntil||s.last<=s.keyAt;}"
    ));
    assert!(js.contains(
        "functionperson(tab,e){if(!onAir||!tab||!tab.stage)return;vars=tab.stage;varnow=Date.now();varsent=!!e&&e.key===\"Enter\"&&!e.shiftKey&&!e.altKey&&!e.ctrlKey&&!e.metaKey;s.keyAt=now;s.holdUntil=sent?now:now+ASIDE_MS;s.layer.classList.add(\"aside\");}"
    ));
    // The rule is asked at each paint, behind the one gate for the Stage.
    assert!(js.contains("if(!up)return;s.layer.classList.toggle(\"aside\",isAside(s,Date.now()));"));
    assert_eq!(js.matches("isAside(").count(), 2);
    // Aside forgets nothing: the two times have two writers, a key and the
    // end of the mode.
    assert_eq!(
        js.matches(".keyAt=").count() - js.matches(".keyAt==").count(),
        2
    );
    assert_eq!(js.matches(".holdUntil=").count(), 2);
    assert!(js.contains("person:person,"));

    // The page says a key that the shell gets, a click in the tab and a
    // paste. Data that goes to the shell with no key is looked at apart: it
    // also carries the terminal's own replies, which are not the person.
    let main = page();
    assert_eq!(main.matches("window.Stage.person(").count(), 4);
    assert_eq!(main.matches("window.Stage.person(tab,null);").count(), 3);
    assert!(main.contains("window.Stage.person(tab,key.domEvent);});"));
    assert!(main.contains(
        "host.addEventListener(\"mousedown\",function(){touch(tab);attention(tab,\"touched\");window.Stage.person(tab,null);});"
    ));
    // Text with no key is the person too: voice typing, an input method, an
    // on-screen keyboard. xterm says a key first and sends its data at once,
    // so the data of a key is left to the key.
    assert!(main.contains(
        "term.onData(function(data){if(!tab.keyed)window.Stage.typed(tab,data);tab.keyed=false;touch(tab);if(tab.id!==null&&!tab.exited){invoke(\"pty_write\",{id:tab.id,data:data});}});"
    ));
    assert_eq!(main.matches("Stage.typed(").count(), 1);
    assert_eq!(main.matches("tab.keyed=true;").count(), 1);
    assert_eq!(main.matches("tab.keyed=").count(), 2);
    assert!(main.contains("term.onKey(function(key){attention(tab,\"touched\");//"));
    let vendor = include_str!("../ui/vendor/xterm.js");
    assert_eq!(
        vendor.matches("this._onKey.fire({key:").count(),
        vendor
            .matches("domEvent:e}),this._showCursor(),this.coreService.triggerDataEvent(")
            .count()
    );
    assert_eq!(vendor.matches("this._onKey.fire({key:").count(), 2);
    // A reply of the terminal starts with ESC and moves nothing. Only the
    // first character's code is read.
    assert!(js.contains(
        "functiontyped(tab,data){if(typeofdata!==\"string\"||data.length===0||data.charCodeAt(0)===27)return;person(tab,null);}"
    ));
    assert!(js.contains("typed:typed,"));
    // The Stage reads the data in that one place.
    assert_eq!(js.matches("data.").count(), 2);

    // Aside the ground, the cards and the rail fade out, and the frame and
    // its word stay.
    let css = packed(CSS);
    assert!(css.contains(".stage.aside{background-color:transparent;}"));
    assert!(css.contains(
        ".stage.aside.stage-cards,.stage.aside.stage-rail,.stage.aside.stage-idle{opacity:0;}"
    ));
    assert_eq!(css.matches(".stage.aside").count(), 6);
    assert!(css.contains(
        "transition:opacity600msease,background-color600msease,visibility0slinear600ms;}"
    ));
    assert!(css.contains(
        ".stage.up{visibility:visible;opacity:1;transition:opacity600msease,background-color600msease;}"
    ));
    for rule in stage_rules() {
        let part = rule.split('{').next().unwrap().trim();
        if part == ".stage-cards" || part == ".stage-rail" || part == ".stage-idle" {
            assert!(rule.contains("transition: opacity 600ms ease;"), "{rule}");
        }
    }
}

/// The bell of the tab in front counts for the frame: the window counts
/// every bell of a tab, and a touch says that the person has seen them.
#[test]
fn the_window_counts_a_tab_s_bells_and_a_touch_sees_them() {
    let main = packed(include_str!("../ui/main.js"));
    assert_eq!(main.matches("tab.rings=").count(), 1);
    assert_eq!(main.matches("tab.seenRings=").count(), 1);
    let bell = main
        .find("tab.rings=(tab.rings+1)%1000000;attention(tab,\"bell\");")
        .unwrap();
    assert!(main[bell..].starts_with("tab.rings=(tab.rings+1)%1000000;attention(tab,\"bell\");});"));
    assert!(main.contains("if(signal===\"touched\"){"));
    let touched = &main[main.find("if(signal===\"touched\"){").unwrap()..];
    assert!(
        touched.find("tab.seenRings=tab.rings;").unwrap()
            < touched.find("if(tab.mark===null)return;").unwrap()
    );
    assert!(main.contains("attnSeq:0,rings:0,seenRings:0,role:null,"));
}

/// The role is the tab's, as a person set it in the tab menu. No event and
/// no drop can carry one: the script reads no such field, and no Rust type
/// of the Stage has one.
#[test]
fn the_role_comes_from_the_tab_and_never_from_a_drop_s_text() {
    let js = packed(STAGE);
    assert!(js.contains(
        "functionroleOf(tab){varrole=tab.role;if(typeofrole!==\"string\"||role===\"\")returnnull;returnObject.prototype.hasOwnProperty.call(ROLES,role)?role:\"unknown\";}"
    ));
    assert!(!fields_read().iter().any(|f| f.contains("role")));
    assert!(!js.contains("p.role") && !js.contains("p[\""));
    // One writer of a tab's role, and it takes a name of the list or none.
    assert_eq!(js.matches(".role=").count(), 1);
    assert_eq!(js.matches(".role==").count(), 0);
    assert!(js.contains(
        "functioncast(tab,id){varknown=Object.prototype.hasOwnProperty.call(ROLES,id);tab.role=known?id:null;//"
    ));
    // A card keeps its tab, and the role is read from that tab at each paint.
    assert!(js.contains("varrole=roleOf(c.from);"));
    // Ten places read it. One of them is the Stage of the tab itself: with
    // a role, it is up on air before its first card.
    assert_eq!(js.matches("roleOf(").count(), 10);
    for (name, source) in [
        ("stage_hook.rs", include_str!("stage_hook.rs")),
        ("stage_inbox.rs", include_str!("stage_inbox.rs")),
        ("stage_rail.rs", include_str!("stage_rail.rs")),
        ("stage_frame.rs", include_str!("stage_frame.rs")),
        ("stage.rs", include_str!("stage.rs")),
    ] {
        assert!(!source.to_lowercase().contains("role"), "{name}");
    }
    // The window's listener passes the tab of the event's number.
    assert!(page().contains("window.Stage.card(byId(p.tab),p);"));
}

/// Two named hosts. The person writes the names of the roles in
/// broadcast.json (`broadcast/cast.rs`). A card carries that name, and one
/// Host tab with two names speaks with two voices: a line that starts with
/// one of the two names and a colon is that host's line.
#[test]
fn a_name_on_a_card_is_one_that_the_person_wrote() {
    let js = packed(STAGE);
    // The names come with the broadcast view, and each is checked again.
    assert!(js.contains(
        "varNAME=/^[A-Za-z0-9](?:[A-Za-z0-9]{0,14}[A-Za-z0-9])?$/;varTWO=\"host\";vargiven={};"
    ));
    assert!(js.contains(
        "functionnames(cast){given={};Object.keys(ROLES).forEach(function(id){varlist=cast&&Object.prototype.hasOwnProperty.call(cast,id)?cast[id]:null;if(!Array.isArray(list)||list.length<1||list.length>(id===TWO?2:1))return;vargood=list.every(function(n){returntypeofn===\"string\"&&NAME.test(n)&&n.indexOf(\"\")===-1;});if(good)given[id]=list.slice();});paintAll();}"
    ));
    // One writer of the names, and one caller of it: the broadcast view.
    assert_eq!(js.matches("given={}").count(), 2);
    assert_eq!(js.matches("given[id]=").count(), 1);
    assert_eq!(js.matches("names(").count(), 1);
    assert!(js.contains("names:names,"));
    let main = packed(include_str!("../ui/main.js"));
    assert!(main.contains(
        "window.Stage.names(view.cast);window.Stage.pack(view.pictures,stagePicture);if(was===broadcast.on)return;window.Stage.mode(broadcast.on);"
    ));
    assert_eq!(main.matches("window.Stage.names(").count(), 1);
    let mode = packed(include_str!("broadcast.rs"));
    assert!(mode.contains("pubstructView{pubon:bool,pubnotice:Option<String>,"));
    assert!(mode.contains("pubcast:cast::Cast,") && mode.contains("pubpictures:Vec<String>,}"));
    // The word on a card, in the menu and in the notice: the person's
    // name, or the role's own word.
    assert!(js.contains(
        "functionnameOf(role,voice){varlist=given[role];returnlist?list[voice===1&&list.length>1?1:0]:ROLES[role];}"
    ));
    assert!(js.contains(
        "functionlabel(id){returngiven[id]?ROLES[id]+\"(\"+given[id].join(\",\")+\")\":ROLES[id];}"
    ));
    // No event names a speaker: the drop's fields are as they were.
    assert!(!fields_read()
        .iter()
        .any(|f| f.contains("name") || f.contains("voice") || f.contains("cast")));
}

#[test]
fn a_host_tab_with_two_names_speaks_with_two_voices() {
    let js = packed(STAGE);
    // Only a Host tab, and only with two names.
    assert!(js.contains(
        "functionvoices(tab){returnroleOf(tab)===TWO&&given[TWO]&&given[TWO].length===2?given[TWO]:null;}"
    ));
    // A mark is one of the tab's two names at the start of a line, then a
    // colon. The name can be bold.
    assert!(js.contains(
        "functionmarkOf(line,pair){varstart=line.replace(/^\\s+/,\"\");for(varv=0;v<pair.length;v++){vart=start;varbold=t.slice(0,2)===\"**\";if(bold)t=t.slice(2);if(t.slice(0,pair[v].length).toLowerCase()!==pair[v].toLowerCase())continue;t=t.slice(pair[v].length);if(bold&&t.slice(0,2)===\"**\"){t=t.slice(2);bold=false;}if(t.charAt(0)!==\":\")continue;t=t.slice(1);if(bold&&t.slice(0,2)===\"**\")t=t.slice(2);return{voice:v,rest:t.replace(/^\\s+/,\"\")};}returnnull;}"
    ));
    // Line by line: a mark ends the card of the host before and starts the
    // next host's. What comes before the first mark is the first host's.
    assert!(js.contains(
        "functionspeak(s,from,id,text,card,pair){varlines=[];functionflush(){varmore=lines.join(\"\\n\");varnone=lines.length===0||(!card&&more.trim()===\"\");lines=[];if(none)return;if(!card)card=newCard(s,from,id);write(card,more);}text.split(\"\\n\").forEach(function(line){varsaid=markOf(line,pair);if(!said){lines.push(line);return;}flush();"
    ));
    assert!(js.contains(
        "varused=card&&(card.text.trim()!==\"\"||card.picture!==null);if(used&&card.voice!==said.voice){card.done=true;card=null;}if(!card)card=newCard(s,from,id);card.voice=said.voice;lines.push(said.rest);});flush();returncard;}"
    ));
    assert!(js.contains(
        "if(!card&&p.text===\"\")returnfalse;if(pair)card=speak(s,from,p.messageId,p.text,card,pair);else{if(!card)card=newCard(s,from,p.messageId);write(card,p.text);}if(card&&p.final===true)card.done=true;returncard!==null;});}"
    ));
    assert!(js.contains("functionwrite(card,more){"));
    // The voice of a card is 0, and a mark is its one writer.
    assert!(js.contains("done:false,"));
    assert!(js.contains("voice:0,"));
    assert_eq!(js.matches(".voice=").count(), 2);
    assert_eq!(js.matches(".voice===").count(), 1);
    assert_eq!(js.matches("markOf(").count(), 2);
    assert_eq!(js.matches("speak(").count(), 2);
    // The two-shot: a side for each host, and for the second host a colour
    // (a variable of the layer) and a shape of its own.
    assert!(js.contains(
        "vartwo=named&&voices(c.from)!==null;c.el.classList.toggle(\"v-1\",two&&c.voice!==1);c.el.classList.toggle(\"v-2\",two&&c.voice===1);c.nameEl.textContent=named?nameOf(role,c.voice):\"\";"
    ));
    assert!(packed(CSS).contains(
        ".stage-card.v-1{margin-right:10%;}.stage-card.v-2{--role:var(--voice-2,#ffc857);margin-left:10%;}.stage-card.v-2::before{left:auto;right:0;}.stage-card.r-host.v-2.stage-mark{clip-path:polygon(50%0,100%50%,50%100%,050%);}"
    ));
}

/// The picture pack (`broadcast/pack.rs`). The page has the names only. A
/// picture is drawn on a canvas from bytes that Rust checked: the page has
/// no picture element and no address of a picture, and the content policy
/// has no source for one.
#[test]
fn a_picture_of_the_pack_is_drawn_from_checked_bytes_and_has_no_address() {
    let js = packed(STAGE);
    // The names come with the broadcast view, with the one call that reads.
    assert!(js.contains("varPICTURE=/^[a-z0-9](?:[a-z0-9-]{0,30}[a-z0-9])?$/;varMAX_PACK=64;"));
    assert!(js.contains(
        "functionpack(list,read){packed={};kept={};order=[];reader=typeofread===\"function\"?read:null;if(Array.isArray(list)){list.slice(0,MAX_PACK).forEach(function(name){if(typeofname===\"string\"&&PICTURE.test(name))packed[name]=true;});}"
    ));
    assert_eq!(js.matches("packed[name]=").count(), 1);
    // The pack comes with a change of the mode, before the Stage hears of
    // it. It draws nothing, so going off air asks for no picture.
    assert!(js.contains(
        "all.forEach(function(tab){tab.stage.cards.forEach(function(c){paintFace(c,null);});if(tab.stage.shot!==null)shot(tab.stage,null,null);});}"
    ));
    assert_eq!(js.matches("pack(").count(), 1);
    assert!(js.contains("pack:pack,"));
    let main = packed(include_str!("../ui/main.js"));
    assert!(
        main.contains("functionstagePicture(name){returninvoke(\"stage_picture\",{name:name});}")
    );
    assert_eq!(main.matches("stage_picture").count(), 1);
    assert_eq!(main.matches("stagePicture").count(), 2);
    assert_eq!(main.matches("window.Stage.pack(").count(), 1);
    // Rust: on air only, a name of its own list, then the checks of the
    // pack. The page gives a name and gets bytes.
    let mode = packed(include_str!("broadcast.rs"));
    assert!(mode.contains(
        "pubfnpicture(&self,profile:Option<&Path>,name:&str)->Option<Vec<u8>>{if!self.is_on()||!self.pictures().iter().any(|have|have==name){returnNone;}pack::read(profile?,name)}"
    ));
    let rust = packed(include_str!("main.rs"));
    assert!(rust.contains(
        "fnstage_picture(mode:State<'_,broadcast::Broadcast>,name:String,)->Result<tauri::ipc::Response,String>{mode.picture(profile_folder().as_deref(),&name).map(tauri::ipc::Response::new).ok_or_else(||\"Nopicture.\".to_owned())}"
    ));
    assert_eq!(rust.matches("pack::").count(), 0);
    assert!(rust.contains("get_broadcast,set_broadcast,stage_picture,"));
    // The read: one asker, the type by the first byte, and a decode with no
    // element. The bytes come as a buffer or as a list of numbers (Tauri
    // sends a list when the page's calls go over messages), and the Blob
    // gets bytes in both cases: a list in a Blob is its digits as text.
    assert!(js.contains("varTYPES={137:\"image/png\",255:\"image/jpeg\",82:\"image/webp\"};"));
    assert!(js.contains(
        "if(have===undefined&&reader!==null){varmine=kept;kept[name]=\"wait\";Promise.resolve(name).then(reader).then(function(bytes){"
    ));
    assert!(js.contains(
        "vardata=bytesinstanceofArrayBuffer?newUint8Array(bytes):Uint8Array.from(bytes);vartype=TYPES[data[0]];if(!type)thrownewError(\"type\");returncreateImageBitmap(newBlob([data],{type:type}));})"
    ));
    assert!(!js.contains("newBlob([bytes]"));
    assert_eq!(js.matches(".then(reader)").count(), 1);
    assert_eq!(js.matches("reader(").count(), 0);
    assert_eq!(js.matches("createImageBitmap(").count(), 1);
    assert_eq!(js.matches("newBlob(").count(), 1);
    for word in [
        "newImage",
        "<img",
        ".src=",
        "createObjectURL",
        "innerHTML",
        "toDataURL",
        "toBlob",
        "getImageData",
    ] {
        assert!(!STAGE.contains(word) && !js.contains(word), "{word}");
    }
    // A read picture is kept small, and few are kept. A read that a new
    // pack forgot is dropped, and a refused one is not asked for again.
    assert!(js.contains("varKEPT_SIDE=1280;varMAX_KEPT=12;"));
    assert!(js.contains(
        "functionshrunk(bitmap){varscale=Math.min(1,KEPT_SIDE/Math.max(bitmap.width,bitmap.height));"
    ));
    assert!(js.contains(
        "if(kept!==mine)return;kept[name]=small;order.push(name);while(order.length>MAX_KEPT)deletekept[order.shift()];paintAll();}).catch(function(){if(kept===mine)kept[name]=\"none\";});returnnull;}"
    ));
    assert!(js.contains("returnhave&&have!==\"wait\"&&have!==\"none\"?have:null;}"));
    assert!(js.contains("varsmall=shrunk(bitmap);bitmap.close();"));
    // Four canvases are made: two for a Stage's picture, one for a card's
    // face, one for a read picture.
    assert_eq!(js.matches("el(\"canvas\",").count(), 4);
    assert_eq!(js.matches("createElement(").count(), 1);
    // The page's own file has no picture element, and the policy has no
    // source for a picture.
    let html = include_str!("../ui/index.html");
    assert!(!html.contains("<img") && !html.contains("<canvas"));
    let conf = include_str!("../tauri.conf.json");
    for word in ["img-src", "blob:", "data:", "assetProtocol", "asset:"] {
        assert!(!conf.contains(word), "{word}");
    }
}

#[test]
fn a_host_s_line_shows_a_picture_and_a_face_stands_for_a_shape() {
    let js = packed(STAGE);
    let css = packed(CSS);
    // The mark: alone on its line, in a Host tab, for a name of the pack.
    // Any other line is text.
    assert!(js.contains(
        "varSHOW=/^\\s*\\[picture:\\s*([A-Za-z0-9][A-Za-z0-9-]{0,31})\\]\\s*$/i;varSHOWS=\"host\";"
    ));
    assert!(STAGE.contains("[A-Za-z0-9 -]{0,31}"));
    assert!(js.contains(
        "functionpackName(word){varname=word.trim().toLowerCase().replace(/+/g,\"-\");returnObject.prototype.hasOwnProperty.call(packed,name)?name:null;}"
    ));
    assert!(
        js.contains("functionpictureOf(line){varm=SHOW.exec(line);returnm?packName(m[1]):null;}")
    );
    assert!(js.contains(
        "varwords=roleOf(card.from)===SHOWS?shown(card,more):more;card.text=tail(joined(card.text,words));"
    ));
    assert!(js.contains(
        "functionshown(card,more){returnmore.split(\"\\n\").filter(function(line){varname=pictureOf(line);if(name!==null)card.picture=name;returnname===null;}).join(\"\\n\");}"
    ));
    assert_eq!(js.matches(".picture=").count(), 1);
    assert_eq!(js.matches("pictureOf(").count(), 2);
    assert_eq!(js.matches("shown(").count(), 2);
    assert_eq!(js.matches("packName(").count(), 4);
    // The Stage's picture is that of its newest card that has one, and not
    // at Stand by. A picture that is not read yet changes nothing, and no
    // change starts before the last one is over.
    assert!(js.contains(
        "functionpaintShot(s,idle,now){varwant=null;for(vari=s.cards.length-1;i>=0&&want===null&&!idle;i--){if(kept[s.cards[i].picture]!==\"none\")want=s.cards[i].picture;}varsource=want!==null?picture(want):null;"
    ));
    assert!(js.contains(
        "varwaits=want!==null&&source===null&&kept[want]===\"wait\";if(source===null)want=null;if(!waits&&want!==s.shot&&now>=s.shotUntil)shot(s,want,source);"
    ));
    assert!(js.contains("s.layer.classList.toggle(\"pictured\",s.shot!==null||now<s.shotUntil);}"));
    assert!(js.contains("paintShot(s,s.layer.classList.contains(\"idle\"),now);"));
    // Two canvases take turns, so one picture fades out while the next
    // fades in. A canvas lets its pixels go after its fade.
    assert!(js.contains(
        "functionshot(s,name,source){varnext=-1;if(name!==null){next=s.shotOn===0?1:0;copy(source,s.shotEls[next],0);}s.shotEls.forEach(function(node,i){node.classList.toggle(\"on\",i===next);});s.shotOn=next;s.shot=name;s.shotUntil=Date.now()+SHOT_MS;setTimeout(function(){if(Date.now()<s.shotUntil)return;s.shotEls.forEach(function(node,i){if(i!==s.shotOn)node.width=0;});},SHOT_MS+100);}"
    ));
    assert_eq!(js.matches("shot(s,").count(), 3);
    assert_eq!(js.matches("shot(tab.stage,").count(), 1);
    // For a stream: a picture is the brightest thing on the Stage, and it
    // comes and goes in 900 ms. Its box has no height with no picture, so
    // the picture is in the page before it shows and its fade runs.
    assert!(js.contains("varSHOT_MS=900;"));
    assert!(css.contains(
        ".stage-shot{flex:00auto;position:relative;height:0;overflow:hidden;transition:opacity600msease;}.stage.pictured.stage-shot{height:42%;margin-bottom:16px;}.stage.aside.stage-shot{opacity:0;}.stage-shot-pic{position:absolute;inset:0;width:100%;height:100%;object-fit:contain;opacity:0;transition:opacity900msease;}.stage-shot-pic.on{opacity:1;}"
    ));
    assert_eq!(css.matches(".stage-shot").count(), 5);
    // A face: the picture with the speaker's name, or for the first voice
    // the one with the role's own word. It is drawn once on its card.
    assert!(js.contains(
        "functionfaceOf(role,voice){varown=packName(nameOf(role,voice));returnown!==null||voice===1?own:packName(role);}"
    ));
    assert!(js.contains(
        "functionpaintFace(c,name){varsource=name!==null&&name!==c.face?picture(name):null;if(name!==null&&name!==c.face&&source===null)name=null;if(name!==c.face){if(name===null)c.faceEl.width=0;elsecopy(source,c.faceEl,FACE);c.face=name;}c.el.classList.toggle(\"faced\",c.face!==null);}"
    ));
    assert!(js.contains("paintFace(c,named?faceOf(role,c.voice):null);"));
    assert!(js.contains("varFACE=96;"));
    // The face stands in the place of the role's shape, in a ring of the
    // role's colour that is 3 px wide. Its rule comes after the shapes.
    let ring = ".stage-card.cast.faced.stage-mark{box-sizing:border-box;width:44px;height:44px;clip-path:none;background:none;border:3pxsolidcurrentColor;border-radius:50%;overflow:hidden;}";
    assert!(css.contains(ring));
    assert!(css.find(ring).unwrap() > css.rfind(".stage-mark{clip-path:polygon(").unwrap());
    assert!(css.contains(
        ".stage-face{display:none;width:100%;height:100%;}.stage-card.faced.stage-face{display:block;}"
    ));
}

#[test]
fn a_tab_shows_another_tab_s_cards_only_when_both_have_a_role() {
    let js = packed(STAGE);
    assert!(js.contains(
        "functionlisteners(from){if(roleOf(from)===null)return[from];returnwithAll(from).filter(function(tab){returntab===from||roleOf(tab)!==null;});}"
    ));
    assert!(js.contains("returnlisteners(from).filter(function(tab){vars=tab.stage;varcard=cardFor(s,from,p.messageId);"));
    // Two tabs can send the same message id: a card is its tab's.
    assert!(js.contains("if(s.cards[i].from===from&&s.cards[i].id===id)returns.cards[i];"));
    // A stop ends only the cards of its own tab.
    assert!(js.contains("other.stage.cards.forEach(function(c){if(c.from===tab)c.done=true;});"));
    // A tab with no role is on its own. A tab that loses its role takes its
    // cards off the other tabs, and the cards of the other tabs leave its
    // Stage; a Stage that held only such cards goes with them.
    assert!(js.contains("if(!known)sweep();paintAll();"));
    assert!(js.contains(
        "functionsweep(){all.forEach(function(tab){vars=tab.stage;varalone=roleOf(tab)===null;s.cards=s.cards.filter(function(c){if(c.from===tab||(!alone&&roleOf(c.from)!==null))returntrue;c.el.remove();returnfalse;});if(s.cards.length===0&&s.cells.length===0)s.seen=false;});}"
    ));
    assert_eq!(js.matches("sweep()").count(), 2);
    // The work rail and the state frame stay the tab's own.
    assert!(js.contains("varshown=p.event===\"message\"?message(tab,p):tool(s,p)?[tab]:[];"));
}

#[test]
fn a_role_has_a_colour_a_shape_and_a_name_and_an_unknown_one_is_grey() {
    let js = packed(STAGE);
    assert!(js.contains("varROLES={host:\"Host\",driver:\"Driver\",builder:\"Builder\",};"));
    assert!(js.contains(
        "varnamed=role!==null&&role!==\"unknown\";c.el.classList.toggle(\"cast\",role!==null);Object.keys(ROLES).forEach(function(id){c.el.classList.toggle(\"r-\"+id,role===id);});c.el.classList.toggle(\"named\",named);"
    ));
    assert!(js.contains("c.nameEl.textContent=named?nameOf(role,c.voice):\"\";"));
    let css = packed(CSS);
    // Grey with no shape and no name, unless the role is of the list.
    assert!(css.contains(".stage-card.cast{--role:#7f8ea3;"));
    assert!(css.contains(".stage-who{flex:00auto;display:none;"));
    assert!(css.contains(".stage-card.named.stage-who{display:flex;}"));
    for (role, colour) in [
        ("host", "var(--cyan)"),
        ("driver", "#2ee6c9"),
        ("builder", "var(--magenta)"),
    ] {
        assert!(
            css.contains(&format!(".stage-card.r-{role}{{--role:{colour};}}")),
            "{role}"
        );
        // Its own shape, so the roles differ without colour.
        assert_eq!(
            css.matches(&format!(
                ".stage-card.r-{role}.stage-mark{{clip-path:polygon("
            ))
            .count(),
            1,
            "{role}"
        );
    }
    let shapes: Vec<&str> = css
        .match_indices(".stage-mark{clip-path:polygon(")
        .map(|(at, _)| &css[at..at + css[at..].find('}').unwrap()])
        .collect();
    // Three roles, and the Host's second voice. No two shapes are the same.
    assert_eq!(shapes.len(), 4);
    for (i, a) in shapes.iter().enumerate() {
        for b in &shapes[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

#[test]
fn the_name_of_a_new_speaker_shows_large_for_5_s() {
    let js = packed(STAGE);
    assert!(js.contains("varINTRO_MS=5000;"));
    assert!(js.contains("varbefore=s.cards[s.cards.length-1];"));
    assert!(js.contains("introUntil:!before||before.from!==from?Date.now()+INTRO_MS:0,"));
    assert!(js.contains("c.el.classList.toggle(\"intro\",named&&now<c.introUntil);"));
    let css = packed(CSS);
    assert!(css.contains(".stage-card.intro.stage-who{background:var(--role);color:var(--bg-0);}"));
    assert!(css.contains(".stage-card.intro.stage-name{font-size:26px;}"));
    assert!(css.contains(".stage-name{transition:font-size900msease;}"));
}

/// The newest card gets the room first. An older card shows only while the
/// newest text is whole with it on the Stage, so a small window cannot leave
/// the newest message one line.
#[test]
fn the_newest_card_gets_the_room_before_an_older_card() {
    let js = packed(STAGE);
    assert!(js.contains("functioncut(c){returnc.textEl.scrollHeight>c.bodyEl.clientHeight+1;}"));
    // Every paint starts with all cards in. The newest card and the newest
    // card of the other speaker are whole, and the rest are rows.
    assert!(js.contains(
        "functionalsoOf(s){varnewest=s.cards.length-1;for(vari=newest-1;i>=0;i--){varc=s.cards[i];if(c.from!==s.cards[newest].from||c.voice!==s.cards[newest].voice)returni;}return-1;}"
    ));
    assert!(js.contains(
        "functionfit(s){varnewest=s.cards.length-1;if(newest<0)return;varnow=s.cards[newest];varalso=alsoOf(s);s.cards.forEach(function(c,i){c.el.classList.remove(\"out\");c.el.classList.remove(\"long\");c.el.classList.toggle(\"now\",i===newest||i===also);c.el.classList.toggle(\"also\",i===also);});"
    ));
    // While the newest text is cut: the rows go, the oldest first; then the
    // other speaker's card is a row; then it goes too. Only then is the
    // text long.
    assert!(js.contains(
        "for(vari=0;i<newest&&cut(now);i++){if(i!==also)s.cards[i].el.classList.add(\"out\");}if(also!==-1&&cut(now)){s.cards[also].el.classList.remove(\"now\");s.cards[also].el.classList.remove(\"also\");}if(also!==-1&&cut(now))s.cards[also].el.classList.add(\"out\");now.el.classList.toggle(\"long\",cut(now));}"
    ));
    assert_eq!(js.matches("alsoOf(").count(), 2);
    assert_eq!(js.matches("\"now\"").count(), 2);
    assert_eq!(js.matches("\"also\"").count(), 2);
    assert!(js.contains("c.el.classList.toggle(\"live\",i===newest&&!c.done);});fit(s);}"));
    assert_eq!(js.matches("fit(s)").count(), 2);
    assert_eq!(js.matches("\"out\"").count(), 3);
    assert_eq!(js.matches("\"long\"").count(), 2);
    let css = packed(CSS);
    assert!(css.contains(".stage-card.out{display:none;}"));
    // The newest card can give way, an older card cannot: its one row is
    // whole or not there.
    assert!(css.contains(".stage-card{position:relative;flex:00auto;"));
    assert!(css.contains(".stage-card.now{flex:01auto;min-height:0;"));
    // The other speaker's card is whole and quieter, and it cannot give
    // way: the script makes it a row. Its bar keeps the role's colour,
    // because the rule of the cast comes later.
    let also = ".stage-card.now.also{flex:00auto;padding:12px20px16px28px;font-size:20px;line-height:1.3;--card:#101f33;border-color:#22364d;color:#b4c0cf;}.stage-card.now.also::before{background:var(--fg-3);}";
    assert!(css.contains(also));
    assert!(css.find(also).unwrap() < css.find(".stage-card.cast.now::before{").unwrap());
    assert_eq!(css.matches(".also").count(), 2);
    // The fade over a long text is one line high at most.
    assert!(css.contains(
        "top:0;height:32px;background:linear-gradient(tobottom,var(--card)12%,transparent);}"
    ));
}

/// An older card is one row: its name, then one line from the start of its
/// text. No part of the Stage has a height in percent, so a small window
/// cannot squeeze a card's text under its fade or out of the card.
#[test]
fn an_older_card_is_one_row_with_its_name_and_one_line_of_its_text() {
    let css = packed(CSS);
    assert!(css.contains(".stage-card:not(.now){flex-direction:row;align-items:center;gap:18px;}"));
    assert!(css.contains(".stage-card:not(.now).stage-who{margin:-6px0-6px-14px;}"));
    assert!(css.contains(
        ".stage-card:not(.now).stage-text{white-space:nowrap;overflow:hidden;text-overflow:ellipsis;}"
    ));
    assert_eq!(css.matches(".stage-card:not(.now)").count(), 3);
    // The line can shrink to the room that the name leaves.
    assert!(css.contains(".stage-body{position:relative;flex:11auto;min-width:0;min-height:0;"));
    // The fade is for the card that is written, where a long text shows its
    // end.
    assert!(css.contains(".stage-card.now.long.stage-fade{display:block;}"));
    assert_eq!(css.matches(".stage-fade{display:").count(), 2);
    for rule in stage_rules() {
        assert!(!rule.contains("max-height"), "{rule}");
    }
}
