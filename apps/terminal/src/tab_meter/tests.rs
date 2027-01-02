use super::*;

const RANDOM: [u8; 4] = [0x00, 0x1a, 0xbc, 0xff];

fn token() -> String {
    "0123456789abcdef".repeat(4)
}

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("626-tab-meter-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn folder_of(profile: &Path) -> PathBuf {
    INBOX
        .iter()
        .fold(profile.to_path_buf(), |p, part| p.join(part))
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

fn full() -> Meter {
    meter(Some(42), Some(123), Some("Opus 5.6"))
}

/// This file's code, with no comments and no spaces. The tests are in
/// another file.
fn code() -> String {
    include_str!("../tab_meter.rs")
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .flat_map(str::split_whitespace)
        .collect()
}

/// A status line's input with the fields that Claude Code's page names, and
/// text in every field that can hold some. `more` replaces top fields.
fn status(more: serde_json::Value) -> Vec<u8> {
    let mut all = serde_json::json!({
        "session_id": "made-up-session",
        "session_name": "SECRET-NAME",
        "transcript_path": r"C:\Users\example\transcript.jsonl",
        "cwd": r"C:\Users\example\work",
        "workspace": {
            "current_dir": r"C:\Users\example\work",
            "project_dir": r"C:\Users\example\work",
            "repo": {"owner": "SECRET-OWNER", "name": "SECRET-REPO"},
        },
        "worktree": {"name": "SECRET-TREE", "branch": "SECRET-BRANCH"},
        "model": {"id": "claude-made-up", "display_name": "Opus 5.6"},
        "cost": {"total_cost_usd": 1.2345, "total_duration_ms": 45000, "total_lines_added": 156},
        "context_window": {
            "used_percentage": 42.4,
            "remaining_percentage": 57.6,
            "context_window_size": 200_000,
            "total_input_tokens": 15_234,
        },
        "output_style": {"name": "SECRET-STYLE"},
    });
    for (name, value) in more.as_object().unwrap() {
        all[name] = value.clone();
    }
    serde_json::to_vec(&all).unwrap()
}

fn run(profile: &Path, input: &[u8]) -> Option<PathBuf> {
    handle(Some("7"), Some(&token()), Some(profile), input, 5, RANDOM)
}

#[test]
fn the_percentage_is_claude_code_s_own_as_a_whole_number_to_100() {
    for (used, want) in [
        (0.0, Some(0)),
        (0.4, Some(0)),
        (0.5, Some(1)),
        (42.4, Some(42)),
        (42.5, Some(43)),
        (99.4, Some(99)),
        (99.6, Some(100)),
        (100.0, Some(100)),
        (100.1, Some(100)),
        (250.0, Some(100)),
        (-0.1, None),
        (-42.0, None),
        (f64::NAN, None),
        (f64::INFINITY, None),
        (f64::NEG_INFINITY, None),
    ] {
        assert_eq!(percent_of(used), want, "{used}");
    }
}

#[test]
fn the_cost_is_whole_cents_and_has_a_ceiling() {
    assert_eq!(MAX_CENTS, 99_999_999);
    for (usd, want) in [
        (0.0, Some(0)),
        (0.004, Some(0)),
        (0.006, Some(1)),
        (1.2345, Some(123)),
        (1.236, Some(124)),
        (12.0, Some(1200)),
        (999_999.99, Some(MAX_CENTS)),
        (1_000_000.0, None),
        (1e300, None),
        (-0.01, None),
        (f64::NAN, None),
        (f64::INFINITY, None),
    ] {
        assert_eq!(cents_of(usd), want, "{usd}");
    }
}

#[test]
fn a_model_s_name_is_a_few_plain_words() {
    assert_eq!(MAX_MODEL, 40);
    let longest = "a".repeat(MAX_MODEL);
    for good in [
        "Opus 5.6",
        "Fable 5.2",
        "Sonnet 5.6 (1M context)",
        "claude-haiku-5-5",
        "A",
        "7",
        longest.as_str(),
    ] {
        assert!(model_ok(good), "{good}");
    }
    let long = "a".repeat(MAX_MODEL + 1);
    for bad in [
        "",
        long.as_str(),
        " Opus",
        "(Opus)",
        "-Opus",
        ".Opus",
        "Opus\n5.6",
        "Opus\t5.6",
        "Opus\u{1b}[31m",
        "Opus/5",
        r"C:\Users\example",
        "Opus <b>",
        "Opus & co",
        "Opus_5",
        "Opus:5",
        "Opus;5",
        "Opus, 5",
        "Opus [1m]",
        "Opus \u{e9}",
        "\u{41f}\u{43e}",
        "Opus\u{a0}5.6",
    ] {
        assert!(!model_ok(bad), "{bad:?}");
    }
}

#[test]
fn an_input_gives_three_values() {
    let none = serde_json::json!({});
    assert_eq!(from_input(&status(none)), Some(full()));
    // Each value is there or not by itself.
    for (more, want) in [
        (
            serde_json::json!({"context_window": null}),
            meter(None, Some(123), Some("Opus 5.6")),
        ),
        (
            serde_json::json!({"context_window": {"used_percentage": null}}),
            meter(None, Some(123), Some("Opus 5.6")),
        ),
        (
            serde_json::json!({"context_window": {"context_window_size": 200_000}}),
            meter(None, Some(123), Some("Opus 5.6")),
        ),
        (
            serde_json::json!({"context_window": {"used_percentage": -3}}),
            meter(None, Some(123), Some("Opus 5.6")),
        ),
        (
            serde_json::json!({"context_window": {"used_percentage": 7}}),
            meter(Some(7), Some(123), Some("Opus 5.6")),
        ),
        (
            serde_json::json!({"cost": {}}),
            meter(Some(42), None, Some("Opus 5.6")),
        ),
        (
            serde_json::json!({"cost": {"total_cost_usd": 5e9}}),
            meter(Some(42), None, Some("Opus 5.6")),
        ),
        (
            serde_json::json!({"model": {"id": "claude-made-up"}}),
            meter(Some(42), Some(123), None),
        ),
        (
            serde_json::json!({"model": {"display_name": "SECRET <b>name</b>"}}),
            meter(Some(42), Some(123), None),
        ),
        (
            serde_json::json!({"model": {"display_name": r"C:\Users\example"}}),
            meter(Some(42), Some(123), None),
        ),
    ] {
        assert_eq!(from_input(&status(more.clone())), Some(want), "{more}");
    }
    // With none of the three there is nothing to say.
    let bare = serde_json::json!({"context_window": null, "cost": null, "model": null});
    assert_eq!(from_input(&status(bare)), None);
    for nothing in [&b"{}"[..], b"", b"[]", b"null", b"{ broken", b"42"] {
        assert_eq!(from_input(nothing), None);
    }
    // A value of another type is not guessed at: the input is not ours.
    for odd in [
        serde_json::json!({"context_window": {"used_percentage": "42"}}),
        serde_json::json!({"context_window": "42"}),
        serde_json::json!({"cost": {"total_cost_usd": "1.23"}}),
        serde_json::json!({"cost": 1.23}),
        serde_json::json!({"cost": ["1.23"]}),
        serde_json::json!({"model": "Opus 5.6"}),
        serde_json::json!({"model": {"display_name": 5}}),
    ] {
        assert_eq!(from_input(&status(odd.clone())), None, "{odd}");
    }
}

#[test]
fn the_mode_reads_three_fields_of_the_input_and_no_other() {
    let here = code();
    assert!(here.contains(
        "#[derive(Deserialize)]structInput{context_window:Option<Window>,cost:Option<Cost>,model:Option<Model>,}\
         #[derive(Deserialize)]structWindow{used_percentage:Option<f64>,}\
         #[derive(Deserialize)]structCost{total_cost_usd:Option<f64>,}\
         #[derive(Deserialize)]structModel{display_name:Option<String>,}"
    ));
    assert!(here.contains("#[derive(Deserialize)]structEvent{hook_event_name:Option<String>,}"));
    for no in [
        "cwd",
        "transcript_path",
        "session_id",
        "session_name",
        "workspace",
        "worktree",
        "current_dir",
        "project_dir",
        "prompt",
        "message",
        "reason",
    ] {
        assert!(!here.contains(no), "{no}");
    }
    // Each input is parsed into its struct and in no other way.
    assert_eq!(here.matches("from_slice").count(), 2);
    assert!(here.contains("letinput:Input=serde_json::from_slice(input).ok()?;"));
    assert!(here.contains("serde_json::from_slice::<Event>(input)"));
    assert!(!here.contains("Value") && !here.contains("from_str"));
    // The one text goes through its rule before it is held.
    assert_eq!(here.matches("display_name").count(), 2);
    assert!(here.contains(
        "letname=input.model.and_then(|m|m.display_name);\
         letmeter=Meter{percent:used.and_then(percent_of),cents:usd.and_then(cents_of),model:name.filter(|n|model_ok(n)),};\
         (!meter.is_empty()).then_some(meter)"
    ));
}

#[test]
fn a_drop_is_one_tab_one_token_and_three_values() {
    let drop = Drop::of(7, &token(), full());
    assert_eq!(
        serde_json::to_string(&drop).unwrap(),
        format!(
            r#"{{"v":1,"tab":7,"token":"{}","percent":42,"cents":123,"model":"Opus 5.6"}}"#,
            token()
        )
    );
    assert_eq!(drop.meter(), Some(full()));
    let here = code();
    assert!(here.contains(
        "#[serde(deny_unknown_fields)]pubstructDrop{pubv:u8,pubtab:u32,pubtoken:String,\
         pubpercent:Option<u8>,pubcents:Option<u32>,pubmodel:Option<String>,}"
    ));
    // The drop of a session that ended holds no value.
    let gone = Drop::of(7, &token(), Meter::default());
    assert_eq!(
        serde_json::to_string(&gone).unwrap(),
        format!(
            r#"{{"v":1,"tab":7,"token":"{}","percent":null,"cents":null,"model":null}}"#,
            token()
        )
    );
    assert_eq!(gone.meter(), Some(Meter::default()));
    assert!(Meter::default().is_empty() && !full().is_empty());
    for one in [
        meter(Some(0), None, None),
        meter(None, Some(0), None),
        meter(None, None, Some("A")),
    ] {
        assert!(!one.is_empty(), "{one:?}");
    }
}

#[test]
fn a_reader_checks_the_drop_again() {
    let good = format!(
        r#"{{"v":1,"tab":7,"token":"{}","percent":42,"cents":123,"model":"Opus 5.6"}}"#,
        token()
    );
    let read = |text: &str| serde_json::from_str::<Drop>(text).ok();
    assert_eq!(read(&good).and_then(|d| d.meter()), Some(full()));
    // Not a drop at all.
    for bad in [
        good.replace(r#""cents":123"#, r#""cents":123,"text":"Hello.""#),
        good.replace(r#""cents":123"#, r#""cents":123,"session":"x""#),
        good.replace(r#""percent":42"#, r#""percent":"42""#),
        good.replace(r#""percent":42"#, r#""percent":-1"#),
        good.replace(r#""percent":42"#, r#""percent":256"#),
        good.replace(r#""percent":42"#, r#""percent":42.5"#),
        good.replace(r#""cents":123"#, r#""cents":-1"#),
        good.replace(r#""cents":123"#, r#""cents":1.5"#),
        good.replace(r#""model":"Opus 5.6""#, r#""model":["Opus"]"#),
        good.replace(r#""tab":7"#, r#""tab":-7"#),
        good.replace(r#""tab":7"#, r#""tab":"7""#),
        good.replace(r#","token":"#, r#","Token":"#),
    ] {
        assert!(read(&bad).is_none(), "{bad}");
    }
    // A drop in shape, with a value that the mode cannot have written.
    for bad in [
        good.replace(r#""v":1"#, r#""v":2"#),
        good.replace(r#""v":1"#, r#""v":0"#),
        good.replace(r#""percent":42"#, r#""percent":101"#),
        good.replace(r#""percent":42"#, r#""percent":255"#),
        good.replace(r#""cents":123"#, r#""cents":100000000"#),
        good.replace(r#""cents":123"#, r#""cents":4294967295"#),
        good.replace("Opus 5.6", "Opus <b>"),
        good.replace("Opus 5.6", r"C:\\Users\\example"),
        good.replace("Opus 5.6", ""),
        good.replace("Opus 5.6", &"a".repeat(MAX_MODEL + 1)),
    ] {
        let drop = read(&bad).unwrap_or_else(|| panic!("{bad}"));
        assert_eq!(drop.meter(), None, "{bad}");
    }
    // The edges are in.
    for edge in [
        good.replace(r#""percent":42"#, r#""percent":100"#),
        good.replace(r#""percent":42"#, r#""percent":0"#),
        good.replace(r#""cents":123"#, r#""cents":99999999"#),
        good.replace(r#""cents":123"#, r#""cents":null"#),
    ] {
        assert!(read(&edge).and_then(|d| d.meter()).is_some(), "{edge}");
    }
}

#[test]
fn a_session_s_end_is_read_by_the_event_s_name_and_nothing_else() {
    let hook = |event: serde_json::Value, more: serde_json::Value| {
        let mut all =
            serde_json::json!({"session_id": "made-up-session", "cwd": r"C:\Users\example\work"});
        all["hook_event_name"] = event;
        for (name, value) in more.as_object().unwrap() {
            all[name] = value.clone();
        }
        serde_json::to_vec(&all).unwrap()
    };
    let none = serde_json::json!({});
    for reason in [
        "clear",
        "resume",
        "logout",
        "prompt_input_exit",
        "other",
        "SECRET",
    ] {
        let input = hook("SessionEnd".into(), serde_json::json!({"reason": reason}));
        assert!(ended(&input), "{reason}");
    }
    assert!(ended(&hook("SessionEnd".into(), none.clone())));
    for other in [
        "SessionStart",
        "Stop",
        "SubagentStop",
        "sessionend",
        "SessionEnd ",
        "SessionEnded",
        "",
    ] {
        assert!(!ended(&hook(other.into(), none.clone())), "{other}");
    }
    // The name in another field, or as another type, is not the event.
    assert!(!ended(&hook(
        "Stop".into(),
        serde_json::json!({"reason": "SessionEnd", "last_assistant_message": "SessionEnd"})
    )));
    assert!(!ended(&hook(
        serde_json::json!(["SessionEnd"]),
        none.clone()
    )));
    assert!(!ended(&hook(serde_json::Value::Null, none)));
    for nothing in [&b"{}"[..], b"", b"{ broken", b"\"SessionEnd\""] {
        assert!(!ended(nothing));
    }
    // A status line's input is no hook's input, and the other way round.
    assert!(!ended(&status(serde_json::json!({}))));
    assert_eq!(
        from_input(&hook(
            "SessionEnd".into(),
            serde_json::json!({"reason": "other"})
        )),
        None
    );
    assert!(code().contains("constENDED:&str=\"SessionEnd\";"));
}

#[test]
fn one_run_writes_one_drop_with_the_values_and_nothing_else_of_the_input() {
    let profile = temp("run");
    let path = run(&profile, &status(serde_json::json!({}))).unwrap();
    let folder = folder_of(&profile);
    assert_eq!(path, folder.join("7-5-001abcff.json"));
    assert_eq!(names(&folder), ["7-5-001abcff.json"]);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        text,
        format!(
            r#"{{"v":1,"tab":7,"token":"{}","percent":42,"cents":123,"model":"Opus 5.6"}}"#,
            token()
        )
    );
    for no in ["SECRET", "made-up", "example", "transcript", "Users"] {
        assert!(!text.contains(no), "{no}");
    }
    // It is a folder of its own.
    assert_eq!(INBOX, [".626labs", "terminal", "stage", "meter"]);
    assert_ne!(INBOX, crate::stage_hook::INBOX);
    assert_ne!(INBOX, crate::tab_state::INBOX);
    // Nothing else is in the profile folder.
    assert_eq!(names(&profile), [".626labs"]);
    assert_eq!(names(&profile.join(".626labs").join("terminal")), ["stage"]);
    assert_eq!(
        names(&profile.join(".626labs").join("terminal").join("stage")),
        ["meter"]
    );
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn the_mode_never_writes_the_drop_that_says_ended() {
    let profile = temp("never-ended");
    for input in [
        status(serde_json::json!({"context_window": null, "cost": null, "model": null})),
        br#"{"hook_event_name":"SessionEnd","reason":"other"}"#.to_vec(),
        b"{}".to_vec(),
        b"{ broken".to_vec(),
        Vec::new(),
    ] {
        assert_eq!(run(&profile, &input), None);
        assert_eq!(names(&profile), Vec::<String>::new());
    }
    let here = code();
    assert!(here.contains("letmeter=from_input(&input?)?;"));
    assert_eq!(here.matches("Meter::default()").count(), 0);
    assert_eq!(here.matches("ended(").count(), 1);
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn a_bad_tab_a_bad_token_no_profile_or_too_much_input_writes_nothing() {
    let profile = temp("bad");
    let good = token();
    let input = status(serde_json::json!({}));
    let upper = good.to_uppercase();
    let long = format!("{good}0");
    for bad in [
        None,
        Some(""),
        Some(&good[..63]),
        Some(long.as_str()),
        Some(upper.as_str()),
    ] {
        assert_eq!(
            handle(Some("7"), bad, Some(&profile), &input[..], 5, RANDOM),
            None
        );
    }
    for bad in [
        None,
        Some(""),
        Some("-7"),
        Some("7 "),
        Some("seven"),
        Some("7.0"),
    ] {
        assert_eq!(
            handle(bad, Some(&good), Some(&profile), &input[..], 5, RANDOM),
            None
        );
    }
    assert_eq!(
        handle(Some("7"), Some(&good), None, &input[..], 5, RANDOM),
        None
    );
    // An input over the hook's cap is dropped whole.
    let big = status(serde_json::json!({"session_name": "x".repeat(300 * 1024)}));
    assert_eq!(run(&profile, &big), None);
    assert_eq!(names(&profile), Vec::<String>::new());
    // The good one, in the same folder, is written.
    assert!(run(&profile, &input).is_some());
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn a_full_folder_takes_no_more() {
    assert_eq!(MAX_FILES, 300);
    let profile = temp("full");
    let folder = stage_dir::make(&profile, &INBOX).unwrap();
    for n in 0..MAX_FILES - 1 {
        std::fs::write(folder.join(format!("9-1-{n:08x}.json")), b"{}").unwrap();
    }
    let drop = Drop::of(7, &token(), full());
    assert!(write(&profile, &drop, "7-5-00000001").is_ok());
    assert_eq!(names(&folder).len(), MAX_FILES);
    assert!(write(&profile, &drop, "7-5-00000002").is_err());
    assert_eq!(names(&folder).len(), MAX_FILES);
    assert!(!folder.join("7-5-00000002.json").exists());
    assert!(!folder.join("7-5-00000002.626tmp").exists());
    // The mode says nothing about it.
    assert_eq!(run(&profile, &status(serde_json::json!({}))), None);
    let _ = std::fs::remove_dir_all(&profile);
}

/// Whether a file stands where a folder must be, or a folder where the drop
/// must be, the write fails and what is there stays.
#[test]
fn what_stands_in_the_way_is_left_as_it_is() {
    let drop = Drop::of(7, &token(), full());
    let profile = temp("blocked");
    let stage = profile.join(INBOX[0]).join(INBOX[1]).join(INBOX[2]);
    std::fs::create_dir_all(stage.parent().unwrap()).unwrap();
    std::fs::write(&stage, b"x").unwrap();
    assert!(write(&profile, &drop, "7-5-00000001").is_err());
    assert_eq!(std::fs::read(&stage).unwrap(), b"x");
    let _ = std::fs::remove_dir_all(&profile);

    let profile = temp("folder");
    let folder = stage_dir::make(&profile, &INBOX).unwrap();
    std::fs::create_dir(folder.join("7-5-00000001.json")).unwrap();
    assert!(write(&profile, &drop, "7-5-00000001").is_err());
    assert!(folder.join("7-5-00000001.json").is_dir());
    assert_eq!(names(&folder), ["7-5-00000001.json"]);
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn no_part_of_a_path_comes_from_the_input() {
    let here = code();
    assert!(here.contains("constINBOX:[&str;4]=[\".626labs\",\"terminal\",\"stage\",\"meter\"];"));
    assert_eq!(here.matches("stage_dir::make(").count(), 1);
    assert!(here.contains("letinbox=stage_dir::make(profile,&INBOX)?;"));
    assert_eq!(here.matches(".join(").count(), 2);
    assert!(here.contains("lettemp=inbox.join(format!(\"{stem}.626tmp\"));"));
    assert!(here.contains("letdone=inbox.join(format!(\"{stem}.json\"));"));
    for no in [".push(", "PathBuf::from", "Path::new", "with_file_name"] {
        assert!(!here.contains(no), "{no}");
    }
    // One write, by the folder's own rule: a new temp file, then a rename.
    assert!(here.contains("stage_dir::put(&done,&temp,&serde_json::to_vec(drop)?)?;"));
    assert!(!here.contains("fs::write") && !here.contains("File::create"));
    // The stem is the hook's own: the tab's number, the time and random
    // bytes (`stage_hook.rs`).
    assert!(here.contains(
        "letstem=crate::stage_hook::file_stem(tab,now_ms,random);write(profile,&Drop::of(tab,token,meter),&stem).ok()"
    ));
    assert_eq!(here.matches("write(profile,&").count(), 1);
}

#[test]
fn the_mode_checks_the_tab_and_the_token_first_and_prints_nothing() {
    let here = code();
    let handle = &here[here.find("fnhandle(").unwrap()..here.find("pubfnrun()").unwrap()];
    assert!(handle.contains(
        "letinput=crate::stage_hook::read_capped(stdin);\
         lettab=crate::stage_hook::parse_tab(tab?)?;\
         lettoken=token.filter(|t|crate::stage_hook::token_shape(t))?;\
         letprofile=profile?;letmeter=from_input(&input?)?;"
    ));
    // It does not ask whether the Terminal is on air: the drop holds no text.
    for no in [
        "Broadcast",
        "is_on",
        "broadcast::file",
        "file::read",
        "mask",
    ] {
        assert!(!here.contains(no), "{no}");
    }
    // Its output would be a part of the person's status line.
    for no in [
        "print!",
        "println!",
        "eprint",
        "dbg!",
        "stdout",
        "stderr",
        "process::exit",
    ] {
        assert!(!here.contains(no), "{no}");
    }
    let run = &here[here.find("pubfnrun()").unwrap()..];
    assert!(run.contains("std::panic::set_hook(Box::new(|_|{}));let_=std::panic::catch_unwind(||{"));
    assert!(run.contains(
        "handle(std::env::var(crate::mdv::TAB_VAR).ok().as_deref(),std::env::var(crate::stage::TOKEN_VAR).ok().as_deref(),\
         crate::profile_folder().as_deref(),std::io::stdin().lock(),now,random,)"
    ));
    assert_eq!(here.matches("env::var").count(), 2);
}

#[test]
fn main_runs_the_mode_before_any_of_the_app() {
    let main: String = include_str!("../main.rs")
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .flat_map(str::split_whitespace)
        .collect();
    assert_eq!(FLAG, "--tab-meter");
    assert_ne!(FLAG, crate::stage_hook::FLAG);
    let mode =
        "ifstd::env::args_os().nth(1).is_some_and(|a|a==tab_meter::FLAG){tab_meter::run();return;}";
    assert_eq!(main.matches(mode).count(), 1);
    assert_eq!(main.matches("tab_meter::").count(), 2);
    let at = main.find(mode).unwrap();
    assert!(main.find("stage_hook::run();return;}").unwrap() < at);
    for later in [
        "agent_start::run(",
        "tauri::Builder::default()",
        "tauri_plugin_single_instance::init(",
    ] {
        assert!(at < main.find(later).unwrap(), "{later}");
    }
}

/// A session has one status line. One in the Terminal's settings file would
/// take the place of the person's own.
#[test]
fn the_terminal_sets_no_status_line() {
    let settings =
        String::from_utf8(crate::stage::settings_json(r"C:\Users\example\terminal.exe").unwrap())
            .unwrap();
    assert!(!settings.contains("statusLine") && !settings.contains(FLAG));
    assert!(settings.starts_with(r#"{"hooks":{"#));
    for (name, source) in [
        ("stage.rs", include_str!("../stage.rs")),
        ("shell_report.rs", include_str!("../shell_report.rs")),
        ("shell_report.ps1", include_str!("../shell_report.ps1")),
        ("pty.rs", include_str!("../pty.rs")),
        ("reopen.rs", include_str!("../reopen.rs")),
        ("agent_tab.rs", include_str!("../agent_tab.rs")),
    ] {
        let lower = source.to_lowercase();
        assert!(!lower.contains("statusline"), "{name}");
        assert!(!source.contains("--tab-meter"), "{name}");
    }
}
