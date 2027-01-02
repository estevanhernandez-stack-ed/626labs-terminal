use super::*;
use crate::stage::Tokens;
use crate::tab_state::write;

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("626-tab-inbox-{tag}-{}", std::process::id()));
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

fn put(profile: &Path, tab: u32, token: &str, state: State, stem: &str) {
    let drop = Drop {
        v: 1,
        tab,
        token: token.to_owned(),
        state,
    };
    write(profile, &drop, stem).unwrap();
}

fn run(inbox: &Path, tokens: &Tokens) -> Vec<Told> {
    let done = pass(inbox, SystemTime::now(), |tab, token| {
        tokens.check(tab, token)
    });
    assert!(!done.failed);
    done.told
}

fn told(tab: u32, state: State) -> Told {
    Told { tab, state }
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
    code(include_str!("../tab_state_inbox.rs"))
}

#[test]
fn a_drop_with_its_tab_s_token_becomes_that_tab_s_word() {
    let (profile, inbox) = made("good");
    let tokens = Tokens::default();
    let seven = tokens.issue(7);
    put(&profile, 7, &seven, State::Asks, "7-5-00000001");
    assert_eq!(run(&inbox, &tokens), [told(7, State::Asks)]);
    // The file is gone, and the next pass has nothing.
    assert!(names(&inbox).is_empty());
    assert!(run(&inbox, &tokens).is_empty());
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn the_word_for_the_window_holds_the_tab_and_the_word_only() {
    assert_eq!(
        serde_json::to_string(&told(7, State::Done)).unwrap(),
        r#"{"tab":7,"state":"done"}"#
    );
    assert_eq!(
        serde_json::to_string(&told(12, State::Working)).unwrap(),
        r#"{"tab":12,"state":"working"}"#
    );
    assert!(here().contains("pubstructTold{pubtab:u32,pubstate:State,}"));
    // The token is checked and goes no further.
    assert_eq!(here().matches("token").count(), 4);
    assert!(here().contains(
        "(drop.v==1&&check(drop.tab,&drop.token)).then_some(Told{tab:drop.tab,state:drop.state,})"
    ));
}

#[test]
fn a_token_of_another_tab_or_of_no_tab_gives_no_word() {
    let (profile, inbox) = made("token");
    let tokens = Tokens::default();
    let seven = tokens.issue(7);
    let eight = tokens.issue(8);
    // Another tab's token, a token that no tab has, and a tab that is closed.
    put(&profile, 7, &eight, State::Asks, "7-5-00000001");
    put(&profile, 7, &"f".repeat(64), State::Asks, "7-6-00000002");
    put(&profile, 9, &seven, State::Asks, "9-7-00000003");
    let nine = tokens.issue(9);
    tokens.forget(9);
    put(&profile, 9, &nine, State::Done, "9-8-00000004");
    assert!(run(&inbox, &tokens).is_empty());
    // Each file is deleted all the same.
    assert!(names(&inbox).is_empty());
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn the_words_come_in_the_order_of_the_hooks_times() {
    let (profile, inbox) = made("order");
    let tokens = Tokens::default();
    let seven = tokens.issue(7);
    let eight = tokens.issue(8);
    // Written in another order than their times.
    put(&profile, 7, &seven, State::Done, "7-300-00000001");
    put(&profile, 8, &eight, State::Asks, "8-200-0000000a");
    put(&profile, 7, &seven, State::Working, "7-100-000000ff");
    put(&profile, 7, &seven, State::Asks, "7-200-00000002");
    assert_eq!(
        run(&inbox, &tokens),
        [
            told(7, State::Working),
            told(7, State::Asks),
            told(8, State::Asks),
            told(7, State::Done),
        ]
    );
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn a_file_that_is_not_a_drop_is_deleted_and_gives_no_word() {
    let (profile, inbox) = made("junk");
    let tokens = Tokens::default();
    let seven = tokens.issue(7);
    let good = format!(r#"{{"v":1,"tab":7,"token":"{seven}","state":"done"}}"#);
    for (name, bytes) in [
        ("7-1-00000001.json", "{ broken".to_owned()),
        ("7-2-00000002.json", String::new()),
        // Another version, another field, another word.
        ("7-3-00000003.json", good.replace(r#""v":1"#, r#""v":2"#)),
        (
            "7-4-00000004.json",
            good.replace(r#""state":"done""#, r#""state":"done","text":"Hello.""#),
        ),
        ("7-5-00000005.json", good.replace("done", "start")),
        // The Stage's own drop is not this folder's.
        (
            "7-6-00000006.json",
            format!(r#"{{"v":1,"tab":7,"token":"{seven}","event":"stop"}}"#),
        ),
        // A good drop under a name that is not a drop's.
        ("7-7-00000007.txt", good.clone()),
        // Over the largest file that is read.
        ("7-8-00000008.json", format!("{good}{}", " ".repeat(70_000))),
    ] {
        std::fs::write(inbox.join(name), bytes).unwrap();
    }
    assert!(run(&inbox, &tokens).is_empty());
    assert!(names(&inbox).is_empty());
    // The same bytes under a drop's name are a drop.
    std::fs::write(inbox.join("7-9-00000009.json"), &good).unwrap();
    assert_eq!(run(&inbox, &tokens), [told(7, State::Done)]);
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
    assert!(done.failed && done.told.is_empty());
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
    assert!(pass.find("take(&path)").unwrap() < pass.find("told_of(b,&check)").unwrap());
    // The definition and that one call.
    assert_eq!(here.matches("told_of(").count(), 2);
    assert_eq!(here.matches("from_slice(").count(), 1);
    assert!(here.contains("letdrop:Drop=serde_json::from_slice(bytes).ok()?;"));
    let inbox = code(include_str!("../stage_inbox.rs"));
    assert!(inbox.contains(
        "pub(crate)fntake(path:&Path)->std::io::Result<Option<Vec<u8>>>{letbytes=read_whole(path);remove(path)?;Ok(bytes)}"
    ));
    assert!(inbox.contains(
        "pub(crate)fnwaiting(inbox:&Path,now:SystemTime)->std::io::Result<Vec<PathBuf>>{"
    ));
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
fn the_reader_reads_on_air_and_off_air_and_sends_each_word_to_its_tab_s_window() {
    let here = here();
    // It does not ask for the mode: the word is the same in both.
    for no in ["Broadcast", "is_on", "broadcast::file", "mask"] {
        assert!(!here.contains(no), "{no}");
    }
    assert_eq!(EVENT, "tab-state");
    // One send, to the window of the drop's tab.
    assert_eq!(here.matches("emit").count(), 1);
    assert!(
        here.contains("fortoldin&done.told{crate::windows::emit_tab(&app,told.tab,EVENT,told);}")
    );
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
    assert!(here.contains("eprintln!(\"tabstate:apartofthefoldercouldnotbehandled\");"));
}

#[test]
fn main_starts_the_reader_once_and_before_the_first_window() {
    let main = code(include_str!("../main.rs"));
    let start = "tab_state_inbox::start(app.handle().clone());";
    assert_eq!(main.matches(start).count(), 1);
    assert_eq!(main.matches("tab_state_inbox::").count(), 1);
    assert!(main.find("stage_inbox::start(").unwrap() < main.find(start).unwrap());
    assert!(main.find(start).unwrap() < main.find("front::open_main(app)?;").unwrap());
}

#[test]
fn the_page_takes_three_words_and_asks_rust_for_the_mark() {
    let js = code(include_str!("../../ui/main.js"));
    assert_eq!(js.matches("\"tab-state\"").count(), 1);
    assert!(js.contains(
        "on(\"tab-state\",function(event){varp=event.payload;vartab=p&&typeofp.tab===\"number\"?byId(p.tab):null;if(!tab)return;\
         if(p.state===\"working\"){tab.workedAt=Date.now();if(tab.mark!==null&&!tab.heldDoc)attention(tab,\"working\");}\
         elseif(p.state===\"asks\"||p.state===\"done\")attention(tab,p.state);});"
    ));
    // The word of a hook, like a bell, takes the place of "opened behind".
    assert!(js.contains("if(signal!==\"working\"&&mark&&mark.what===\"opened\")mark=null;"));
    // The rule is Rust's: the page sends the signal's name as it came.
    assert!(js.contains("invoke(\"tab_attention\",{mark:mark,signal:signal,now:Date.now(),seen:active===tab&&document.hasFocus(),workedAt:tab.workedAt,})"));
}
