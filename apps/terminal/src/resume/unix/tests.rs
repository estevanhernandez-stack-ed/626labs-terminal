use super::super::{resume_command, started, Started, MODES};
use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
const ID2: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";

fn id_of(command: &str) -> Option<String> {
    started(command).map(|s| s.id)
}

/// A value as the Agent's `quote_text` writes it into a recipe.
fn quoted(v: &str) -> String {
    format!("'{}'", v.replace('\'', r"'\''"))
}

#[test]
fn a_plain_claude_command_gives_its_id_and_mode() {
    assert_eq!(
        started(&format!(
            "claude 'fix the build' --worktree --permission-mode auto --session-id {ID}"
        )),
        Some(Started {
            id: ID.to_owned(),
            mode: Some("auto".to_owned())
        })
    );
    assert_eq!(
        started(&format!("claude --session-id {ID}")),
        Some(Started {
            id: ID.to_owned(),
            mode: None
        })
    );
    // An `=` inside a word is only text.
    assert_eq!(
        id_of(&format!("claude --model=x --session-id {ID}")).as_deref(),
        Some(ID)
    );
}

#[test]
fn an_id_that_is_not_an_option_is_not_an_id() {
    for cmd in [
        format!("claude --session-id '{ID}'"),
        format!("claude --session-id \"{ID}\""),
        format!("claude '--session-id {ID}'"),
        format!("claude \"--session-id {ID}\""),
        format!("claude 'fix it, then --session-id {ID}'"),
        format!("claude \"fix it, then --session-id {ID}\""),
        format!("claude x #--session-id {ID}"),
        format!("claude x # --session-id {ID}"),
        format!("claude x; --session-id {ID}"),
        format!("claude x ; claude --session-id {ID}"),
        format!("claude x && claude --session-id {ID}"),
        format!("claude $(echo --session-id {ID})"),
        format!("claude -- --session-id {ID}"),
        format!("claude '--' --session-id {ID}"),
        format!("claude --session-id={ID}"),
        format!("claude --session-id {ID} --session-id {ID2}"),
        format!("claude --session-id {}", ID.to_uppercase()),
    ] {
        assert_eq!(started(&cmd), None, "{cmd:?}");
    }
    // Beside the real one, a text that names another is only a value.
    for cmd in [
        format!("claude 'x --session-id {ID2}' --session-id {ID}"),
        format!("claude \"x --session-id {ID2}\" --session-id {ID}"),
        format!("claude --session-id {ID} -- --session-id {ID2}"),
    ] {
        assert_eq!(id_of(&cmd).as_deref(), Some(ID), "{cmd:?}");
    }
}

#[test]
fn claude_is_named_bare_and_first() {
    for first in [
        "/usr/local/bin/claude",
        "./claude",
        "bin/claude",
        "command claude",
        "env X=1 claude",
        "X=1 claude",
        "sudo claude",
        "exec claude",
        "noglob claude",
        "- claude",
        "! claude",
        "=claude",
        "claude.exe",
        "Claude",
        "'claude'",
        "cla''ude",
        "\\claude",
    ] {
        let cmd = format!("{first} --session-id {ID}");
        assert_eq!(started(&cmd), None, "{cmd:?}");
    }
}

#[test]
fn a_character_that_a_shell_acts_on_keeps_nothing() {
    for c in ";&|<>()$`\\{}*?[]!#~^".chars() {
        for cmd in [
            format!("claude --session-id {ID} {c} x"),
            format!("claude --session-id {ID} {c}x"),
            format!("claude --session-id {ID} x{c}y"),
            format!("claude {c}x --session-id {ID}"),
        ] {
            assert_eq!(started(&cmd), None, "{cmd:?}");
        }
    }
    for cmd in [
        format!("claude --session-id {ID} =ls"),
        format!("claude --session-id {ID}\ncalc"),
        format!("claude --session-id {ID}\rcalc"),
        format!("claude 'a\nb' --session-id {ID}"),
        format!("claude\t--session-id {ID}"),
        format!("claude '\u{e9}' --session-id {ID}"),
        format!("claude \u{2018}x\u{2019} --session-id {ID}"),
        format!("claude '{}' --session-id {ID}", "a".repeat(1000)),
    ] {
        assert_eq!(started(&cmd), None, "{cmd:?}");
    }
    // In single quotes they are only text.
    let text =
        format!("claude 'a; b | c & $d `e (f) {{g}} <h> *i ?j [k] ~l #m \\n' --session-id {ID}");
    assert_eq!(id_of(&text).as_deref(), Some(ID));
}

#[test]
fn double_quotes_with_an_expansion_keep_nothing() {
    for text in ["$HOME", "$(calc)", "`calc`", "a\\\"b", "a!!b"] {
        let cmd = format!("claude \"{text}\" --session-id {ID}");
        assert_eq!(started(&cmd), None, "{cmd:?}");
    }
    let plain = format!("claude \"a; b | 'c' # d\" --session-id {ID}");
    assert_eq!(id_of(&plain).as_deref(), Some(ID));
}

#[test]
fn a_quoted_flag_that_is_refused_bare_is_refused() {
    for cmd in [
        format!("claude '--dangerously-skip-permissions' --session-id {ID}"),
        format!("claude --dangerously''-skip-permissions --session-id {ID}"),
        format!("claude --allow-dangerously\"\"-skip-permissions --session-id {ID}"),
        format!("claude --session-id {ID} --perm''ission-mode bypassPermissions"),
        format!("claude --session-id {ID} --sess''ion-id {ID2}"),
        format!("claude --session-id {ID} --permission-mode 'bypassPermissions'"),
    ] {
        assert_eq!(started(&cmd), None, "{cmd:?}");
    }
}

/// `claude {task} --permission-mode plan` with `{session-id}` as item 17's
/// renderer writes it: the task in the Agent's quoting.
#[test]
fn a_rendered_recipe_line_keeps_its_own_id_and_no_flag_of_the_task() {
    // The quoting here is the Agent's, letter for letter.
    assert!(include_str!("../../../../agent/src/recipes_unix.rs")
        .contains(r#"format!("'{}'", v.replace('\'', r"'\''"))"#));
    let task = format!("it's done; --session-id {ID2} # '--dangerously-skip-permissions' ''");
    let line = format!(
        "claude --session-id {ID} --permission-mode plan {}",
        quoted(&task)
    );
    assert_eq!(
        started(&line),
        Some(Started {
            id: ID.to_owned(),
            mode: Some("plan".to_owned())
        })
    );
    for edge in ["'", "''", "'x", "x'", "'\\''", "\\"] {
        let line = format!("claude {} --session-id {ID}", quoted(edge));
        assert_eq!(id_of(&line).as_deref(), Some(ID), "{line:?}");
    }
    // Any other backslash outside quotes keeps nothing.
    for cmd in [
        format!(r"claude \' --session-id {ID}"),
        format!(r"claude 'a'\'b --session-id {ID}"),
        format!(r"claude 'a'\\''b' --session-id {ID}"),
    ] {
        assert_eq!(started(&cmd), None, "{cmd:?}");
    }
}

/// The values of the table that proves the Agent's quoting on real shells.
#[test]
fn every_quoted_value_of_the_quoting_table_is_read_as_a_value() {
    #[derive(serde::Deserialize)]
    struct Case {
        a: String,
        b: String,
    }
    let table: Vec<Case> = serde_json::from_str(include_str!(
        "../../../../agent/tests/unix-quoting-cases.json"
    ))
    .unwrap();
    let mut read = 0;
    for case in table {
        let line = format!(
            "claude {} {} --session-id {ID}",
            quoted(&case.a),
            quoted(&case.b)
        );
        let flag = [&case.a, &case.b]
            .iter()
            .any(|v| FLAGS.iter().any(|f| v.starts_with(f)));
        if pipe::text::runs_as_shown(&line).is_ok() && !flag && case.a != "--" && case.b != "--" {
            assert_eq!(id_of(&line).as_deref(), Some(ID), "{line:?}");
            read += 1;
        }
    }
    assert!(read > 40, "{read}");
}

#[test]
fn every_resume_command_can_be_typed() {
    for id in [ID, ID2, "00000000-0000-0000-0000-000000000000"] {
        for mode in std::iter::once(None).chain(MODES.map(Some)) {
            let line = resume_command(id, mode).unwrap();
            assert_eq!(pipe::text::runs_as_shown(&line), Ok(()), "{line}");
            assert!(crate::approval::check_command(&line).is_ok(), "{line}");
        }
    }
}

/// A new Agent home with mode 0700 under a temp folder of its own.
fn home(tag: &str) -> PathBuf {
    let root =
        std::env::temp_dir().join(format!("terminal-resume-unix-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let agent = root.join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    set_mode(&agent, 0o700);
    agent
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

fn record(id: &str) -> Record {
    Record {
        id: id.to_owned(),
        folder: "/Users/someone/Projects/my-app".to_owned(),
        mode: None,
        name: "Fix".to_owned(),
        started_at_ms: 1,
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    all.sort();
    all
}

#[test]
fn the_file_is_written_0600_by_one_rename_and_read_back() {
    let dir = home("write");
    let path = dir.join("terminal-tabs.json");
    save(&path, &[record(ID)]).unwrap();
    assert_eq!(mode(&path), 0o600);
    // A wider file is replaced, and a temp name that is taken is left alone.
    set_mode(&path, 0o644);
    let taken = path.with_extension(format!("{}-0.tmp", std::process::id()));
    std::fs::write(&taken, "not ours").unwrap();
    save(&path, &[record(ID2)]).unwrap();
    assert_eq!(mode(&path), 0o600);
    assert_eq!(load(&path), [record(ID2)]);
    assert_eq!(std::fs::read_to_string(&taken).unwrap(), "not ours");
    assert_eq!(names(&dir).len(), 2);
}

#[test]
fn no_agent_home_is_made_and_nothing_is_written() {
    let dir = home("missing");
    std::fs::remove_dir(&dir).unwrap();
    let path = dir.join("terminal-tabs.json");
    assert!(save(&path, &[record(ID)]).is_err());
    assert!(!dir.exists());
    assert_eq!(load(&path), []);
    // The records still work for this run.
    let resumes = super::super::Resumes {
        store: Default::default(),
        path: Some(path),
    };
    resumes.with(|s| {
        let kept = s.on_started(1, "/x", &format!("claude --session-id {ID}"), 1);
        ((), kept)
    });
    assert_eq!(resumes.with(|s| (s.records().len(), false)), Some(1));
    assert!(!dir.exists());
}

#[test]
fn a_folder_that_others_can_open_or_that_is_a_link_is_not_written() {
    let dir = home("folder");
    let path = dir.join("terminal-tabs.json");
    for wide in [0o750, 0o701, 0o777] {
        set_mode(&dir, wide);
        assert!(save(&path, &[record(ID)]).is_err(), "{wide:o}");
        assert_eq!(mode(&dir), wide);
    }
    assert!(names(&dir).is_empty());
    set_mode(&dir, 0o700);
    save(&path, &[record(ID)]).unwrap();
    // Others may write the folder: the file is not read.
    set_mode(&dir, 0o720);
    assert_eq!(load(&path), []);
    set_mode(&dir, 0o700);
    let link = dir.parent().unwrap().join("link");
    std::os::unix::fs::symlink(&dir, &link).unwrap();
    let through = link.join("terminal-tabs.json");
    assert_eq!(load(&through), []);
    assert!(save(&through, &[record(ID2)]).is_err());
    assert_eq!(load(&path), [record(ID)]);
}

#[test]
fn a_file_that_is_a_link_or_that_others_may_write_is_refused() {
    let dir = home("file");
    let path = dir.join("terminal-tabs.json");
    save(&path, &[record(ID)]).unwrap();
    for wide in [0o620, 0o602, 0o666] {
        set_mode(&path, wide);
        assert_eq!(load(&path), [], "{wide:o}");
    }
    set_mode(&path, 0o600);
    assert_eq!(load(&path), [record(ID)]);

    let other = dir.join("other.json");
    std::fs::rename(&path, &other).unwrap();
    std::os::unix::fs::symlink(&other, &path).unwrap();
    let before = std::fs::read(&other).unwrap();
    assert_eq!(load(&path), []);
    assert!(save(&path, &[record(ID2)]).is_err());
    assert_eq!(std::fs::read(&other).unwrap(), before);
    assert!(std::fs::symlink_metadata(&path).unwrap().is_symlink());
    // A folder of that name, and a file past the limit.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert_eq!(load(&path), []);
    std::fs::remove_dir(&path).unwrap();
    let mut long = std::fs::read(&other).unwrap();
    long.resize(MAX_FILE_BYTES as usize + 1, b' ');
    std::fs::write(&path, long).unwrap();
    set_mode(&path, 0o600);
    assert_eq!(load(&path), []);
}
