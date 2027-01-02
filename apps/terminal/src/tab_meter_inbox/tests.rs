use super::*;
use crate::stage::Tokens;
use crate::tab_meter::write;

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("626-meter-inbox-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A profile folder with the folder of the drops.
fn made(tag: &str) -> (PathBuf, PathBuf) {
    let profile = temp(tag);
    let inbox = stage_dir::make(&profile, &INBOX).unwrap();
    (profile, inbox)
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn meter(percent: Option<u8>, cents: Option<u32>, model: Option<&str>) -> Meter {
    Meter {
        percent,
        cents,
        model: model.map(str::to_owned),
    }
}

fn put(profile: &Path, tab: u32, token: &str, percent: u8, stem: &str) {
    let drop = Drop::of(
        tab,
        token,
        meter(Some(percent), Some(123), Some("Opus 5.6")),
    );
    write(profile, &drop, stem).unwrap();
}

fn run(inbox: &Path, tokens: &Tokens) -> Vec<Shown> {
    let done = pass(inbox, SystemTime::now(), |tab, token| {
        tokens.check(tab, token)
    });
    assert!(!done.failed);
    done.shown
}

fn shown(tab: u32, percent: u8) -> Shown {
    Shown {
        tab,
        percent: Some(percent),
        cents: Some(123),
        model: Some("Opus 5.6".to_owned()),
    }
}

/// The code of a file, with no comments and no spaces.
fn code(source: &str) -> String {
    source
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .flat_map(str::split_whitespace)
        .collect()
}

fn here() -> String {
    code(include_str!("../tab_meter_inbox.rs"))
}

#[test]
fn a_drop_with_its_tab_s_token_becomes_that_tab_s_numbers() {
    let (profile, inbox) = made("good");
    let tokens = Tokens::default();
    let seven = tokens.issue(7);
    put(&profile, 7, &seven, 42, "7-5-00000001");
    assert_eq!(run(&inbox, &tokens), [shown(7, 42)]);
    // The file is gone, and the next pass has nothing.
    assert!(names(&inbox).is_empty());
    assert!(run(&inbox, &tokens).is_empty());
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn a_drop_with_no_value_says_that_the_session_ended() {
    let (profile, inbox) = made("ended");
    let tokens = Tokens::default();
    let seven = tokens.issue(7);
    put(&profile, 7, &seven, 42, "7-5-00000001");
    write(
        &profile,
        &Drop::of(7, &seven, Meter::default()),
        "7-6-00000002",
    )
    .unwrap();
    let got = run(&inbox, &tokens);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0], shown(7, 42));
    assert_eq!(
        got[1],
        Shown {
            tab: 7,
            percent: None,
            cents: None,
            model: None
        }
    );
    assert_eq!(
        serde_json::to_string(&got[1]).unwrap(),
        r#"{"tab":7,"percent":null,"cents":null,"model":null}"#
    );
    // It needs the tab's token like any other.
    write(
        &profile,
        &Drop::of(7, &"f".repeat(64), Meter::default()),
        "7-7-00000003",
    )
    .unwrap();
    assert!(run(&inbox, &tokens).is_empty());
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn the_numbers_for_the_window_hold_the_tab_and_three_values_only() {
    assert_eq!(
        serde_json::to_string(&shown(7, 42)).unwrap(),
        r#"{"tab":7,"percent":42,"cents":123,"model":"Opus 5.6"}"#
    );
    assert!(here().contains(
        "pubstructShown{pubtab:u32,pubpercent:Option<u8>,pubcents:Option<u32>,pubmodel:Option<String>,}"
    ));
    // The token is checked and goes no further.
    assert_eq!(here().matches("token").count(), 4);
    assert!(here().contains(
        "letdrop:Drop=serde_json::from_slice(bytes).ok()?;letmeter=drop.meter()?;\
         check(drop.tab,&drop.token).then(||Shown::of(drop.tab,meter))"
    ));
}

#[test]
fn on_air_the_window_gets_no_cost() {
    let off = shown(7, 42).for_mode(false);
    assert_eq!(off, shown(7, 42));
    let on = shown(7, 42).for_mode(true);
    assert_eq!(
        on,
        Shown {
            tab: 7,
            percent: Some(42),
            cents: None,
            model: Some("Opus 5.6".to_owned())
        }
    );
    assert_eq!(
        serde_json::to_string(&on).unwrap(),
        r#"{"tab":7,"percent":42,"cents":null,"model":"Opus 5.6"}"#
    );
    // The mode is read once a pass, and every send goes through it.
    let here = here();
    let start = &here[here.find("pubfnstart(").unwrap()..];
    assert_eq!(here.matches("is_on()").count(), 1);
    assert!(start.contains(
        "leton_air=app.state::<Broadcast>().is_on();forshownindone.shown{lettab=shown.tab;\
         crate::windows::emit_tab(&app,tab,EVENT,shown.for_mode(on_air));}"
    ));
    assert_eq!(here.matches("emit").count(), 1);
    assert_eq!(EVENT, "tab-meter");
    // Nothing else of the mode is asked for: no alias and no mask.
    for no in ["broadcast::file", "mask", "aliases"] {
        assert!(!here.contains(no), "{no}");
    }
}

#[test]
fn a_token_of_another_tab_or_of_no_tab_gives_no_numbers() {
    let (profile, inbox) = made("token");
    let tokens = Tokens::default();
    let seven = tokens.issue(7);
    let eight = tokens.issue(8);
    // Another tab's token, a token that no tab has, and a tab that is closed.
    put(&profile, 7, &eight, 10, "7-5-00000001");
    put(&profile, 7, &"f".repeat(64), 20, "7-6-00000002");
    put(&profile, 9, &seven, 30, "9-7-00000003");
    let nine = tokens.issue(9);
    tokens.forget(9);
    put(&profile, 9, &nine, 40, "9-8-00000004");
    assert!(run(&inbox, &tokens).is_empty());
    // Each file is deleted all the same.
    assert!(names(&inbox).is_empty());
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn the_numbers_come_in_the_order_of_their_times() {
    let (profile, inbox) = made("order");
    let tokens = Tokens::default();
    let seven = tokens.issue(7);
    let eight = tokens.issue(8);
    // Written in another order than their times.
    put(&profile, 7, &seven, 30, "7-300-00000001");
    put(&profile, 8, &eight, 21, "8-200-0000000a");
    put(&profile, 7, &seven, 10, "7-100-000000ff");
    put(&profile, 7, &seven, 20, "7-200-00000002");
    assert_eq!(
        run(&inbox, &tokens),
        [shown(7, 10), shown(7, 20), shown(8, 21), shown(7, 30)]
    );
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn a_file_that_is_not_a_drop_is_deleted_and_gives_no_numbers() {
    let (profile, inbox) = made("junk");
    let tokens = Tokens::default();
    let seven = tokens.issue(7);
    let good = format!(
        r#"{{"v":1,"tab":7,"token":"{seven}","percent":42,"cents":123,"model":"Opus 5.6"}}"#
    );
    for (name, bytes) in [
        ("7-1-00000001.json", "{ broken".to_owned()),
        ("7-2-00000002.json", String::new()),
        // Another version, another field, a value out of its range.
        ("7-3-00000003.json", good.replace(r#""v":1"#, r#""v":2"#)),
        (
            "7-4-00000004.json",
            good.replace(r#""cents":123"#, r#""cents":123,"text":"Hello.""#),
        ),
        (
            "7-5-00000005.json",
            good.replace(r#""percent":42"#, r#""percent":101"#),
        ),
        (
            "7-6-00000006.json",
            good.replace(r#""cents":123"#, r#""cents":100000000"#),
        ),
        ("7-7-00000007.json", good.replace("Opus 5.6", "Opus <b>")),
        // The drops of the other two folders are not this folder's.
        (
            "7-8-00000008.json",
            format!(r#"{{"v":1,"tab":7,"token":"{seven}","state":"done"}}"#),
        ),
        (
            "7-9-00000009.json",
            format!(r#"{{"v":1,"tab":7,"token":"{seven}","event":"stop"}}"#),
        ),
        // A good drop under a name that is not a drop's.
        ("7-10-0000000a.txt", good.clone()),
        // Over the largest file that is read.
        (
            "7-11-0000000b.json",
            format!("{good}{}", " ".repeat(70_000)),
        ),
    ] {
        std::fs::write(inbox.join(name), bytes).unwrap();
    }
    assert!(run(&inbox, &tokens).is_empty());
    assert!(names(&inbox).is_empty());
    // The same bytes under a drop's name are a drop.
    std::fs::write(inbox.join("7-12-0000000c.json"), &good).unwrap();
    assert_eq!(run(&inbox, &tokens), [shown(7, 42)]);
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn a_folder_and_a_file_that_is_still_written_stay() {
    let (profile, inbox) = made("stay");
    let tokens = Tokens::default();
    std::fs::create_dir(inbox.join("7-1-00000001.json")).unwrap();
    std::fs::write(inbox.join("7-2-00000002.626tmp"), b"{").unwrap();
    assert!(run(&inbox, &tokens).is_empty());
    assert_eq!(names(&inbox), ["7-1-00000001.json", "7-2-00000002.626tmp"]);
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn a_folder_that_is_not_there_gives_none_and_one_that_cannot_be_read_fails() {
    let profile = temp("missing");
    assert_eq!(folder(Some(&profile)), None);
    assert_eq!(folder(None), None);
    let done = pass(&profile.join("nothing-here"), SystemTime::now(), |_, _| {
        true
    });
    assert!(done.failed && done.shown.is_empty());
    // A file where the folder must be is not a folder.
    let stage = profile.join(INBOX[0]).join(INBOX[1]).join(INBOX[2]);
    std::fs::create_dir_all(&stage).unwrap();
    std::fs::write(stage.join(INBOX[3]), b"x").unwrap();
    assert_eq!(folder(Some(&profile)), None);
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn a_file_is_taken_off_the_disk_before_it_is_parsed() {
    let here = here();
    // The Stage inbox's own two steps: the list, then read and delete.
    assert_eq!(
        here.matches("crate::stage_inbox::waiting(inbox,now)")
            .count(),
        1
    );
    assert_eq!(here.matches("crate::stage_inbox::take(&path)").count(), 1);
    let pass = &here[here.find("pubfnpass(").unwrap()..];
    assert!(pass.find("take(&path)").unwrap() < pass.find("shown_of(b,&check)").unwrap());
    // The definition and that one call.
    assert_eq!(here.matches("shown_of(").count(), 2);
    assert_eq!(here.matches("from_slice(").count(), 1);
}

#[test]
fn nothing_from_a_drop_is_part_of_a_path() {
    let here = here();
    for no in [
        ".join(",
        "format!",
        "PathBuf::from",
        "Path::new",
        "with_file_name",
        "with_extension",
        "stage_dir::make",
        "stage_dir::put",
        "fs::write",
        "File::create",
        "fs::read",
        "remove_",
    ] {
        assert!(!here.contains(no), "{no}");
    }
    assert_eq!(here.matches("stage_dir::find(p,&INBOX)").count(), 1);
}

#[test]
fn the_reader_starts_clean_and_goes_on_after_a_pass_that_fails() {
    let here = here();
    // What was left from another run is deleted first, and read by nobody.
    let start = &here[here.find("pubfnstart(").unwrap()..];
    let empty = "ifletSome(inbox)=folder(profile.as_deref()){crate::stage_inbox::empty(&inbox);}";
    assert_eq!(here.matches(empty).count(), 1);
    assert!(start.find(empty).unwrap() < start.find("std::thread::spawn(").unwrap());
    // The token is checked against the tab's own, in constant time
    // (`stage.rs`).
    assert!(start.contains(
        "pass(&inbox,SystemTime::now(),|tab,token|{app.state::<Sessions>().stage.tokens.check(tab,token)})"
    ));
    // Four looks a second, and a pass that panics is one that failed: the
    // thread goes on.
    assert!(here.contains("constEVERY:Duration=Duration::from_millis(250);"));
    assert!(start.contains("std::thread::sleep(EVERY);"));
    assert!(start.contains("letdone=catch_unwind(AssertUnwindSafe(||{pass("));
    assert!(start.contains(".unwrap_or_else(|_|Pass{failed:true,..Pass::default()});"));
    // The one log line holds nothing of a drop.
    assert_eq!(here.matches("eprintln!").count(), 1);
    assert!(here.contains("eprintln!(\"tabmeter:apartofthefoldercouldnotbehandled\");"));
}

#[test]
fn main_starts_the_reader_once_and_before_the_first_window() {
    let main = code(include_str!("../main.rs"));
    let start = "tab_meter_inbox::start(app.handle().clone());";
    assert_eq!(main.matches(start).count(), 1);
    assert_eq!(main.matches("tab_meter_inbox::").count(), 1);
    assert!(main.find("tab_state_inbox::start(").unwrap() < main.find(start).unwrap());
    assert!(main.find(start).unwrap() < main.find("front::open_main(app)?;").unwrap());
    // The mode that the reader asks for is the app's own.
    assert!(main.contains(".manage(broadcast_at_start())"));
}

/// Every character of a file but the spaces: the comments stay.
fn packed(source: &str) -> String {
    source.split_whitespace().collect()
}

#[test]
fn the_page_draws_a_line_for_the_context_and_says_the_rest_in_words() {
    let js = packed(include_str!("../../ui/main.js"));
    // Once as the event's name and once as the name of the line's class.
    assert_eq!(js.matches("\"tab-meter\"").count(), 2);
    assert_eq!(js.matches("on(\"tab-meter\"").count(), 1);
    assert!(js.contains(
        "on(\"tab-meter\",function(event){varp=event.payload;vartab=p&&typeofp.tab===\"number\"?byId(p.tab):null;\
         if(!tab||tab.exited)return;showMeter(tab,p);});"
    ));
    // Each value is checked again, and a value of another kind is no value.
    assert!(js.contains(
        "varwhole=function(v,top){returntypeofv===\"number\"&&isFinite(v)&&v>=0&&v<=top?Math.round(v):null;};\
         varpercent=m?whole(m.percent,100):null;varcents=m?whole(m.cents,99999999):null;\
         varmodel=m&&typeofm.model===\"string\"&&/^[A-Za-z0-9][A-Za-z0-9.()-]{0,39}$/.test(m.model)?m.model:null;"
    ));
    // The page's rule for the name is Rust's: the packed text above lost the
    // space of the set.
    assert!(include_str!("../../ui/main.js").contains("/^[A-Za-z0-9][A-Za-z0-9 .()-]{0,39}$/"));
    assert_eq!(crate::tab_meter::MAX_MODEL, 40);
    assert_eq!(crate::tab_meter::MAX_CENTS, 99_999_999);
    // With no value nothing is held, and the line has no length.
    assert!(js.contains(
        "varnone=percent===null&&cents===null&&model===null;\
         tab.meter=none?null:{percent:percent,cents:cents,model:model};\
         tab.meterEl.style.width=percent===null?\"\":percent+\"%\";\
         tab.tabEl.classList.toggle(\"meter\",percent!==null);\
         tab.tabEl.classList.toggle(\"meter-high\",percent!==null&&percent>=METER_HIGH);drawTab(tab);}"
    ));
    assert!(js.contains("varMETER_HIGH=80;"));
    // The words are the page's own, and the model's name is set as text.
    assert!(js.contains(
        "functionmeterWords(m,onAir){if(!m)return\"\";varparts=[];\
         if(m.percent!==null)parts.push(\"Context\"+m.percent+\"%\");\
         if(m.cents!==null&&!onAir)parts.push(\"$\"+(m.cents/100).toFixed(2));\
         if(m.model!==null)parts.push(m.model);returnparts.join(\"\\u00b7\");}"
    ));
    assert!(js.contains(
        "varmeter=meterWords(tab.meter,broadcast.on);if(meter){tab.tabEl.title+=\"\\u00b7\"+meter;\
         tab.tabEl.setAttribute(\"aria-label\",name+state+\",\"+meter.toLowerCase());}}"
    ));
    for no in [
        "meterEl.innerHTML",
        "meterEl.textContent",
        "meter.innerHTML",
    ] {
        assert!(!js.contains(no), "{no}");
    }
    // A shell that ended has no session: its numbers go. On air the page
    // holds no cost.
    assert!(js.contains("tab.exited=true;showProgress(tab,null);showMeter(tab,null);"));
    assert!(js.contains(
        "if(tab.meter)showMeter(tab,broadcast.on?{percent:tab.meter.percent,model:tab.meter.model}:tab.meter);"
    ));
    assert_eq!(js.matches("showMeter(").count(), 4);
    // The folder's own repaint sets the tooltip anew: the numbers go back in.
    assert!(js.contains("if(tab.mark||tab.meter)drawTab(tab);"));
    // The line is a part of the tab, made with it.
    assert!(
        js.contains("varmeterEl=document.createElement(\"span\");meterEl.className=\"tab-meter\";")
    );
    assert!(js.contains("tabEl.appendChild(progressEl);tabEl.appendChild(meterEl);"));
    assert!(js.contains("meterEl:meterEl,meter:null,"));
    let css = include_str!("../../ui/style.css");
    assert!(css.contains(
        ".tab-meter { position: absolute; left: 0; bottom: 0; width: 0; height: 2px; background: var(--teal); pointer-events: none; }"
    ));
    assert!(css.contains(".tab.meter-high .tab-meter { background: var(--magenta); box-shadow: 0 0 8px 1px rgba(242, 47, 137, 0.75); }"));
    // No other file of the page hears the event or asks for the numbers.
    for (name, src) in [
        ("stage.js", include_str!("../../ui/stage.js")),
        ("changes.js", include_str!("../../ui/changes.js")),
        ("carry.js", include_str!("../../ui/carry.js")),
        ("needs.js", include_str!("../../ui/needs.js")),
    ] {
        assert!(
            !src.contains("tab-meter") && !src.contains(".meter"),
            "{name}"
        );
    }
}

#[test]
fn the_line_glows_only_on_a_tab_with_a_number() {
    let css = include_str!("../../ui/style.css");
    // The glow has no spread, so a line of no length draws nothing.
    assert!(css.contains(".tab.meter .tab-meter { box-shadow: 0 0 6px rgba(46, 230, 201, 0.6); }"));
    assert_eq!(css.matches(".tab-meter").count(), 3);
    // The rule for little room comes after the glow's rule and so wins.
    let calm = css.find(".tab.meter .tab-meter").unwrap();
    let high = css.find(".tab.meter-high .tab-meter").unwrap();
    assert!(calm < high);
    // The line moves with nothing: no animation and no transition.
    for rule in css.lines().filter(|l| l.contains(".tab-meter")) {
        assert!(
            !rule.contains("animation") && !rule.contains("transition"),
            "{rule}"
        );
    }
}

/// Holds a drop so that it cannot be deleted, and gives the way to let it
/// go. On Windows a second handle without the delete share does it.
#[cfg(windows)]
fn hold(_inbox: &Path, file: &Path) -> impl FnOnce() {
    use std::os::windows::fs::OpenOptionsExt;
    // 1 is FILE_SHARE_READ: others may read the file, and none may delete it.
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(file)
        .unwrap();
    move || drop(held)
}

/// Holds a drop so that it cannot be deleted, and gives the way to let it
/// go. Here the folder takes no change, so none of its files can go.
#[cfg(unix)]
fn hold(inbox: &Path, _file: &Path) -> impl FnOnce() {
    use std::os::unix::fs::PermissionsExt;
    let inbox = inbox.to_owned();
    std::fs::set_permissions(&inbox, std::fs::Permissions::from_mode(0o500)).unwrap();
    move || std::fs::set_permissions(&inbox, std::fs::Permissions::from_mode(0o700)).unwrap()
}

#[test]
fn a_drop_that_cannot_be_deleted_fails_the_pass_and_gives_no_event() {
    let (profile, inbox) = made("held");
    let token = "a".repeat(64);
    put(&profile, 7, &token, 10, "7-1-00000001");
    put(&profile, 8, &token, 20, "8-2-00000002");
    let free = hold(&inbox, &inbox.join("7-1-00000001.json"));
    let done = pass(&inbox, SystemTime::now(), |_, _| true);
    // What cannot be deleted is not shown: the next look would show it
    // again, and the look after that.
    assert!(done.failed);
    assert!(done.shown.iter().all(|s| s.tab != 7));
    assert!(names(&inbox).contains(&"7-1-00000001.json".to_owned()));
    // Where only the one file is held, the other drop of the same look
    // still comes.
    if cfg!(windows) {
        assert_eq!(done.shown.len(), 1);
        assert_eq!(done.shown[0].tab, 8);
    }
    free();
    let done = pass(&inbox, SystemTime::now(), |_, _| true);
    assert!(!done.failed);
    assert!(done
        .shown
        .iter()
        .any(|s| s.tab == 7 && s.percent == Some(10)));
    assert!(names(&inbox).is_empty());
    let _ = std::fs::remove_dir_all(&profile);
}
