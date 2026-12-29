//! The Stage in the page (`ui/stage.js`): on air, an agent's messages show as
//! large cards over its tab. These pins hold its rules.
//!
//! - A card's text is set as text, never as markup.
//! - Off air nothing is kept and nothing is drawn, and going off air forgets
//!   every card.
//! - A tab gets its Stage with its first card. With no card for 5 minutes it
//!   says "Stand by".
//! - One key turns the Stage off and on. It goes to no shell.
//! - For a stream: no text under 26px, no line under 3px, no change faster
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
    // The three places that set words: the fixed word, the clear, a card.
    assert_eq!(js.matches(".textContent=").count(), 3);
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
    assert!(
        js.contains("functionmode(on){onAir=on===true;if(!onAir)all.forEach(forget);paintAll();}")
    );
    assert!(js.contains(
        "functionforget(tab){vars=tab.stage;s.cards=[];s.cardsEl.textContent=\"\";s.last=0;s.seen=false;}"
    ));
    // The page tells the Stage of each change of the mode, once.
    let main = page();
    assert!(main.contains("if(was===broadcast.on)return;window.Stage.mode(broadcast.on);"));
    assert_eq!(main.matches("window.Stage.mode(").count(), 1);
}

#[test]
fn a_tab_gets_its_stage_with_its_first_card_and_says_stand_by_after_5_minutes() {
    let js = packed(STAGE);
    assert!(js.contains("varup=onAir&&wanted&&s.seen;s.layer.classList.toggle(\"up\",up);"));
    assert!(js.contains("varSTAND_BY_MS=5*60*1000;"));
    assert!(js.contains("s.layer.classList.toggle(\"idle\",Date.now()-s.last>=STAND_BY_MS);"));
    assert!(js.contains("s.last=Date.now();s.seen=true;paint(tab);"));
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
    assert!(main
        .contains("varTAB_ACTIONS=[\"new\",\"close\",\"next\",\"prev\",\"broadcast\",\"stage\"];"));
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
    let mut times = 0;
    let mut lines = 0;
    for rule in &rules {
        for part in rule.split(['{', ';']) {
            let Some((name, value)) = part.split_once(':') else {
                continue;
            };
            let name = name.trim();
            // No text under 26px.
            if name == "font-size" {
                sizes += 1;
                assert!(
                    numbers_before(value, "px").iter().all(|n| *n >= 26),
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
    // The two marks that are lines of their own.
    let css = packed(CSS);
    assert!(css.contains(
        ".stage-card::before{content:\"\";position:absolute;left:0;top:0;bottom:0;width:8px;"
    ));
    assert!(css.contains("width:56px;height:5px;"));
    // With reduced motion a card only fades, and nothing pulses.
    assert!(css.contains(
        "@media(prefers-reduced-motion:reduce){.stage-card{animation-name:stage-fade;}.stage-card.live::after{animation:none;}}"
    ));
    assert!(css.contains("@keyframesstage-fade{from{opacity:0;}}"));
}
