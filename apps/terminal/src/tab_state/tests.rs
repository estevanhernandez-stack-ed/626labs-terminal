use super::*;

fn token() -> String {
    "0123456789abcdef".repeat(4)
}

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("626-tab-state-{tag}-{}", std::process::id()));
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

fn drop_of(state: State) -> Drop {
    Drop {
        v: 1,
        tab: 7,
        token: token(),
        state,
    }
}

/// This file's code, with no comments and no spaces. The tests are in
/// another file.
fn code() -> String {
    include_str!("../tab_state.rs")
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .flat_map(str::split_whitespace)
        .collect()
}

#[test]
fn each_event_tells_one_state_or_none() {
    for (event, want) in [
        ("UserPromptSubmit", Some(State::Working)),
        ("PreToolUse", Some(State::Working)),
        ("PostToolUse", Some(State::Working)),
        ("PostToolUseFailure", Some(State::Working)),
        ("PermissionRequest", Some(State::Asks)),
        ("Stop", Some(State::Done)),
        // A message's batch tells none: off air it writes nothing at all.
        ("MessageDisplay", None),
        ("SubagentStop", None),
        ("SessionStart", None),
        ("SessionEnd", None),
        ("Notification", None),
        ("stop", None),
        ("Stop ", None),
        ("", None),
    ] {
        assert_eq!(state_of(event, None, None), want, "{event}");
        // A tool's name changes nothing for an event that is not its start.
        if event != "PreToolUse" {
            for tool in ["AskUserQuestion", "ExitPlanMode"] {
                assert_eq!(state_of(event, None, Some(tool)), want, "{event} {tool}");
            }
        }
    }
}

#[test]
fn a_notification_is_read_by_its_type_only() {
    for (kind, want) in [
        ("permission_prompt", Some(State::Asks)),
        ("elicitation_dialog", Some(State::Asks)),
        ("elicitation_url_dialog", Some(State::Asks)),
        ("agent_needs_input", Some(State::Asks)),
        ("idle_prompt", Some(State::Done)),
        ("agent_completed", Some(State::Done)),
        ("auth_success", None),
        ("auth_storage_failure", None),
        ("elicitation_complete", None),
        ("elicitation_response", None),
        ("quota_auto_resume_fired", None),
        ("plugin_notification", None),
        ("Permission_Prompt", None),
        ("", None),
    ] {
        assert_eq!(state_of("Notification", Some(kind), None), want, "{kind}");
        // The type belongs to a notification, and to no other event.
        assert_eq!(state_of("SessionStart", Some(kind), None), None, "{kind}");
    }
    // The words of a notification are not read: the input below says
    // "permission" in its message only.
    let input = br#"{"hook_event_name":"Notification","message":"Claude needs your permission","notification_type":"auth_success"}"#;
    assert_eq!(from_input(input), None);
}

#[test]
fn the_two_tools_that_need_the_person_ask_and_every_other_tool_works() {
    for tool in ["AskUserQuestion", "ExitPlanMode"] {
        assert_eq!(
            state_of("PreToolUse", None, Some(tool)),
            Some(State::Asks),
            "{tool}"
        );
        // Its end is work again: the person answered.
        assert_eq!(
            state_of("PostToolUse", None, Some(tool)),
            Some(State::Working),
            "{tool}"
        );
    }
    for tool in [
        "Bash",
        "Edit",
        "EnterPlanMode",
        "askuserquestion",
        "AskUserQuestion ",
        "exitplanmode",
        "ExitPlanMode2",
        "",
    ] {
        assert_eq!(
            state_of("PreToolUse", None, Some(tool)),
            Some(State::Working),
            "{tool}"
        );
    }
}

#[test]
fn an_input_tells_its_state_by_three_names() {
    for (input, want) in [
        (
            r#"{"hook_event_name":"Stop","last_assistant_message":"All done."}"#,
            Some(State::Done),
        ),
        (
            r#"{"hook_event_name":"UserPromptSubmit","prompt":"Ship it."}"#,
            Some(State::Working),
        ),
        (
            r#"{"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"git push"}}"#,
            Some(State::Asks),
        ),
        (
            r#"{"hook_event_name":"PreToolUse","tool_name":"AskUserQuestion"}"#,
            Some(State::Asks),
        ),
        (
            r#"{"hook_event_name":"Notification","notification_type":"idle_prompt"}"#,
            Some(State::Done),
        ),
        (
            r#"{"hook_event_name":"MessageDisplay","delta":"Hi."}"#,
            None,
        ),
        // No event's name, a name of another type, and not JSON.
        (r#"{"notification_type":"permission_prompt"}"#, None),
        (r#"{"hook_event_name":7}"#, None),
        (
            r#"{"hook_event_name":"Notification","notification_type":7}"#,
            None,
        ),
        (r#"["Stop"]"#, None),
        ("{ broken", None),
        ("", None),
    ] {
        assert_eq!(from_input(input.as_bytes()), want, "{input}");
    }
}

#[test]
fn the_state_reads_no_other_field_of_the_input() {
    let here = code();
    assert!(here.contains(
        "#[derive(Deserialize)]structInput{hook_event_name:Option<String>,notification_type:Option<String>,tool_name:Option<String>,}"
    ));
    for no in [
        "message:",
        "prompt:",
        "title:",
        "tool_input",
        "tool_response",
        "cwd",
        "transcript_path",
        "session",
        "delta",
    ] {
        assert!(!here.contains(no), "{no}");
    }
    // The input is parsed into that struct and in no other way.
    assert_eq!(here.matches("from_slice").count(), 1);
    assert!(here.contains("letinput:Input=serde_json::from_slice(input).ok()?;"));
    assert!(!here.contains("Value") && !here.contains("from_str"));
    // Each name goes to the rule and nowhere else.
    assert!(here.contains(
        "state_of(input.hook_event_name.as_deref()?,input.notification_type.as_deref(),input.tool_name.as_deref(),)"
    ));
    assert_eq!(here.matches("input.").count(), 3);
}

#[test]
fn a_drop_is_one_tab_one_token_and_one_of_three_words() {
    for (state, word) in [
        (State::Working, "working"),
        (State::Asks, "asks"),
        (State::Done, "done"),
    ] {
        assert_eq!(
            serde_json::to_string(&drop_of(state)).unwrap(),
            format!(
                r#"{{"v":1,"tab":7,"token":"{}","state":"{word}"}}"#,
                token()
            )
        );
    }
    // The drop has no field that could hold text of the session.
    let here = code();
    assert!(here.contains(
        "#[serde(deny_unknown_fields)]pubstructDrop{pubv:u8,pubtab:u32,pubtoken:String,pubstate:State,}"
    ));
    assert!(here.contains("#[serde(rename_all=\"lowercase\")]pubenumState{Working,Asks,Done,}"));
}

#[test]
fn a_file_with_another_field_or_another_word_is_not_a_drop() {
    let good = format!(r#"{{"v":1,"tab":7,"token":"{}","state":"asks"}}"#, token());
    assert_eq!(
        serde_json::from_str::<Drop>(&good).unwrap(),
        drop_of(State::Asks)
    );
    for bad in [
        good.replace(r#""state":"asks""#, r#""state":"asks","text":"Hello.""#),
        good.replace(r#""state":"asks""#, r#""state":"asks","session":"x""#),
        good.replace("asks", "Asks"),
        good.replace("asks", "start"),
        good.replace("asks", ""),
        good.replace(r#""state":"asks""#, r#""state":["asks"]"#),
        good.replace(r#","state":"asks""#, ""),
        good.replace(r#""tab":7"#, r#""tab":-7"#),
        good.replace(r#""tab":7"#, r#""tab":"7""#),
    ] {
        assert!(serde_json::from_str::<Drop>(&bad).is_err(), "{bad}");
    }
}

#[test]
fn a_drop_is_written_whole_and_no_temp_file_is_left() {
    let profile = temp("write");
    let path = write(&profile, &drop_of(State::Done), "7-5-001abcff").unwrap();
    let folder = folder_of(&profile);
    assert_eq!(path, folder.join("7-5-001abcff.json"));
    assert_eq!(names(&folder), ["7-5-001abcff.json"]);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        format!(r#"{{"v":1,"tab":7,"token":"{}","state":"done"}}"#, token())
    );
    // It is not the Stage's inbox.
    assert_eq!(INBOX, [".626labs", "terminal", "stage", "state"]);
    assert_ne!(INBOX, crate::stage_hook::INBOX);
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
    assert!(write(&profile, &drop_of(State::Done), "7-5-00000001").is_ok());
    assert_eq!(names(&folder).len(), MAX_FILES);
    assert!(write(&profile, &drop_of(State::Done), "7-5-00000002").is_err());
    assert_eq!(names(&folder).len(), MAX_FILES);
    assert!(!folder.join("7-5-00000002.json").exists());
    assert!(!folder.join("7-5-00000002.626tmp").exists());
    let _ = std::fs::remove_dir_all(&profile);
}

/// Whether a file stands where a folder must be, or a folder where the drop
/// must be, the write fails and what is there stays.
#[test]
fn what_stands_in_the_way_is_left_as_it_is() {
    let profile = temp("blocked");
    let stage = profile.join(INBOX[0]).join(INBOX[1]).join(INBOX[2]);
    std::fs::create_dir_all(stage.parent().unwrap()).unwrap();
    std::fs::write(&stage, b"x").unwrap();
    assert!(write(&profile, &drop_of(State::Done), "7-5-00000001").is_err());
    assert_eq!(std::fs::read(&stage).unwrap(), b"x");
    let _ = std::fs::remove_dir_all(&profile);

    let profile = temp("folder");
    let folder = stage_dir::make(&profile, &INBOX).unwrap();
    std::fs::create_dir(folder.join("7-5-00000001.json")).unwrap();
    assert!(write(&profile, &drop_of(State::Done), "7-5-00000001").is_err());
    assert!(folder.join("7-5-00000001.json").is_dir());
    assert_eq!(names(&folder), ["7-5-00000001.json"]);
    let _ = std::fs::remove_dir_all(&profile);
}

#[test]
fn no_part_of_a_path_comes_from_the_input() {
    let here = code();
    assert!(here.contains("constINBOX:[&str;4]=[\".626labs\",\"terminal\",\"stage\",\"state\"];"));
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
    let hook: String = include_str!("../stage_hook.rs")
        .split("mod tests {")
        .next()
        .unwrap()
        .split_whitespace()
        .collect();
    assert_eq!(hook.matches("crate::tab_state::write(").count(), 1);
    assert!(
        hook.contains("let_=crate::tab_state::write(profile,&told,&file_stem(tab,now_ms,random));")
    );
}
