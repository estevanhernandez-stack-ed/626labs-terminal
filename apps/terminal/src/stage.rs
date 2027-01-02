//! The app's side of the stage hook (`stage_hook.rs`): each tab's token, and
//! the settings file that tells Claude Code to run the hook.
//!
//! A drop is real only when it holds the token of its tab. The token is 32
//! random bytes, kept in memory and in the environment of the tab's shell
//! (`LABS_STAGE_TOKEN`). The app never logs it, writes it to no file and
//! sends it to no page.
//!
//! The settings file is `.626labs\terminal\stage\hooks-<8 hex>.json`. The
//! hex is a hash of this program's path, so each copy of the program (the
//! installed one, a build from source) has its own file, and one copy never
//! points the other's tabs at itself. A person gives the file to Claude Code
//! by hand (`claude --settings $env:LABS_STAGE_SETTINGS`); no code starts
//! `claude`. In a plain PowerShell tab, on air or off air, the person can
//! type `claude` alone: the tab's init adds the flag and the file to the
//! command line that the person starts (`shell_report.ps1`), also with
//! `--continue` and `--resume`.
//!
//! The file names eight events. Five are the Stage's. Three more
//! (`UserPromptSubmit`, `PermissionRequest`, `Notification`) only tell the
//! tab's state (`tab_state.rs`). Each hook is `async`: it cannot hold up or
//! decide anything in Claude Code.

use crate::broadcast::stage_dir;
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// The environment variable that carries a tab's token to the hook.
pub const TOKEN_VAR: &str = "LABS_STAGE_TOKEN";
/// The environment variable that names the settings file.
pub const SETTINGS_VAR: &str = "LABS_STAGE_SETTINGS";

/// The settings file's name for the program at `exe`: `hooks-<8 hex>.json`.
/// The hex is the 32-bit FNV-1a hash of the path's bytes, the same in every
/// version of the program.
pub fn settings_file(exe: &str) -> String {
    let hash = exe.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    format!("hooks-{hash:08x}.json")
}

/// The token of each tab that has a shell. In memory only.
#[derive(Default)]
pub struct Tokens(Mutex<HashMap<u32, String>>);

impl Tokens {
    fn map(&self) -> MutexGuard<'_, HashMap<u32, String>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A new token for `tab`: 64 lower-case hex characters. Empty, and none
    /// kept, when the system gives no random bytes: the hook then writes
    /// nothing.
    pub fn issue(&self, tab: u32) -> String {
        let mut bytes = [0u8; 32];
        if getrandom::getrandom(&mut bytes).is_err() {
            self.forget(tab);
            return String::new();
        }
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        self.map().insert(tab, token.clone());
        token
    }

    pub fn forget(&self, tab: u32) {
        self.map().remove(&tab);
    }

    pub fn forget_all(&self) {
        self.map().clear();
    }

    /// Whether `given` is the token of `tab`, in constant time.
    pub fn check(&self, tab: u32, given: &str) -> bool {
        self.map()
            .get(&tab)
            .is_some_and(|token| same(token.as_bytes(), given.as_bytes()))
    }
}

/// Equal, with no early exit on the first byte that differs. Texts of two
/// lengths are not equal.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && std::hint::black_box(a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y))) == 0
}

#[derive(Serialize)]
struct Settings<'a> {
    hooks: Hooks<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Hooks<'a> {
    message_display: [Group<'a>; 1],
    pre_tool_use: [Group<'a>; 1],
    post_tool_use: [Group<'a>; 1],
    post_tool_use_failure: [Group<'a>; 1],
    stop: [Group<'a>; 1],
    user_prompt_submit: [Group<'a>; 1],
    permission_request: [Group<'a>; 1],
    notification: [Group<'a>; 1],
    session_end: [Group<'a>; 1],
}

#[derive(Clone, Copy, Serialize)]
struct Group<'a> {
    hooks: [Hook<'a>; 1],
}

/// A command hook in exec form: `command` is started with no shell.
#[derive(Clone, Copy, Serialize)]
struct Hook<'a> {
    r#type: &'static str,
    command: &'a str,
    args: [&'static str; 1],
    r#async: bool,
}

/// The settings file's content for the program at `exe`.
pub fn settings_json(exe: &str) -> serde_json::Result<Vec<u8>> {
    let group = [Group {
        hooks: [Hook {
            r#type: "command",
            command: exe,
            args: [crate::stage_hook::FLAG],
            r#async: true,
        }],
    }];
    // The one hook that Claude Code waits for, so that it runs before the
    // session's program ends. It can decide nothing: Claude Code reads no
    // answer of a hook for this event.
    let mut at_end = group;
    at_end[0].hooks[0].r#async = false;
    serde_json::to_vec(&Settings {
        hooks: Hooks {
            message_display: group,
            pre_tool_use: group,
            post_tool_use: group,
            post_tool_use_failure: group,
            stop: group,
            user_prompt_submit: group,
            permission_request: group,
            notification: group,
            session_end: at_end,
        },
    })
}

/// Writes the settings file under `profile` and gives its path.
pub fn save_settings(profile: &Path, exe: &Path) -> std::io::Result<PathBuf> {
    let exe = exe.to_str().ok_or_else(stage_dir::refused)?;
    let bytes = settings_json(exe)?;
    let folder = stage_dir::make(profile, &stage_dir::FOLDER)?;
    let name = settings_file(exe);
    let file = folder.join(&name);
    let temp = folder.join(format!("{name}.{}.626tmp", std::process::id()));
    stage_dir::put(&file, &temp, &bytes)?;
    Ok(file)
}

/// What the stage keeps for the tabs of this run.
#[derive(Default)]
pub struct Stage {
    pub tokens: Tokens,
    /// The settings file, when this run wrote it.
    settings: OnceLock<PathBuf>,
}

impl Stage {
    /// At app start: writes the settings file. A failure is one log line
    /// with no path, and the tabs are then told of no file.
    pub fn start(&self, profile: Option<&Path>, exe: Option<&Path>) {
        match profile.zip(exe).map(|(p, e)| save_settings(p, e)) {
            Some(Ok(file)) => {
                let _ = self.settings.set(file);
            }
            _ => eprintln!("stage: the hook settings file could not be written"),
        }
    }

    /// What a new tab's environment gets: a new token, and the settings
    /// file's path when there is one.
    pub fn tab_env(&self, tab: u32) -> Vec<(OsString, OsString)> {
        let mut env = Vec::new();
        let token = self.tokens.issue(tab);
        if !token.is_empty() {
            env.push((TOKEN_VAR.into(), token.into()));
        }
        if let Some(file) = self.settings.get() {
            env.push((SETTINGS_VAR.into(), file.into()));
        }
        env
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("626-stage-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn hex(token: &str) -> bool {
        token.len() == 64
            && token
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    }

    #[test]
    fn a_token_is_64_hex_characters_and_each_is_new() {
        let tokens = Tokens::default();
        let one = tokens.issue(1);
        let two = tokens.issue(2);
        assert!(hex(&one) && hex(&two));
        assert!(one != two);
        // A second one for a tab takes the place of the first.
        let again = tokens.issue(1);
        assert!(hex(&again) && again != one);
        assert!(!tokens.check(1, &one));
        assert!(tokens.check(1, &again));
    }

    #[test]
    fn check_takes_the_tab_s_own_token_only() {
        let tokens = Tokens::default();
        let one = tokens.issue(1);
        let two = tokens.issue(2);
        assert!(tokens.check(1, &one));
        assert!(tokens.check(2, &two));
        assert!(!tokens.check(1, &two));
        assert!(!tokens.check(3, &one));
        // One character off, at the start and at the end.
        for at in [0, 63] {
            let mut wrong = one.clone().into_bytes();
            wrong[at] = if wrong[at] == b'0' { b'1' } else { b'0' };
            assert!(!tokens.check(1, std::str::from_utf8(&wrong).unwrap()));
        }
    }

    #[test]
    fn a_wrong_length_is_false() {
        let tokens = Tokens::default();
        let one = tokens.issue(1);
        assert!(!tokens.check(1, ""));
        assert!(!tokens.check(1, &one[..63]));
        assert!(!tokens.check(1, &format!("{one}0")));
    }

    #[test]
    fn a_forgotten_token_is_refused() {
        let tokens = Tokens::default();
        let one = tokens.issue(1);
        let two = tokens.issue(2);
        tokens.forget(1);
        assert!(!tokens.check(1, &one));
        assert!(tokens.check(2, &two));
        tokens.forget_all();
        assert!(!tokens.check(2, &two));
    }

    #[test]
    fn the_settings_are_exactly_nine_exec_form_hooks() {
        let exe = r"C:\Users\example\App Data\terminal.exe";
        let group = concat!(
            r#"[{"hooks":[{"type":"command","#,
            r#""command":"C:\\Users\\example\\App Data\\terminal.exe","#,
            r#""args":["--stage-hook"],"async":true}]}]"#
        );
        let end = group.replace(r#""async":true"#, r#""async":false"#);
        let want = format!(
            concat!(
                r#"{{"hooks":{{"MessageDisplay":{g},"PreToolUse":{g},"PostToolUse":{g},"#,
                r#""PostToolUseFailure":{g},"Stop":{g},"UserPromptSubmit":{g},"#,
                r#""PermissionRequest":{g},"Notification":{g},"SessionEnd":{e}}}}}"#
            ),
            g = group,
            e = end
        );
        let got = String::from_utf8(settings_json(exe).unwrap()).unwrap();
        assert_eq!(got, want);
        // Eight hooks run beside Claude Code and can decide nothing in it.
        // The ninth is the session's end, which Claude Code waits for (it
        // reads no answer of a hook for that event): started beside the
        // program as it ends, it could be lost.
        assert_eq!(got.matches(r#""async":true"#).count(), 8);
        assert_eq!(got.matches(r#""async":false"#).count(), 1);
        assert!(got.ends_with(r#""async":false}]}]}}"#));
        assert_eq!(got.matches(r#""type":"command""#).count(), 9);
        assert!(!got.contains("matcher") && !got.contains("timeout"));
    }

    #[test]
    fn the_settings_file_is_written_whole_and_a_tab_is_told_of_it() {
        let profile = temp("settings");
        let exe = profile.join("terminal.exe");
        let stage = Stage::default();
        stage.start(Some(&profile), Some(&exe));
        let folder = stage_dir::FOLDER
            .iter()
            .fold(profile.clone(), |p, part| p.join(part));
        let file = folder.join(settings_file(exe.to_str().unwrap()));
        assert_eq!(
            std::fs::read(&file).unwrap(),
            settings_json(exe.to_str().unwrap()).unwrap()
        );
        // No temp file is left.
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        let env = stage.tab_env(7);
        assert_eq!(env.len(), 2);
        assert!(env[0].0 == TOKEN_VAR);
        assert!(env[0].1.to_str().is_some_and(|t| stage.tokens.check(7, t)));
        assert!(env[1].0 == SETTINGS_VAR && env[1].1 == *file);
        let _ = std::fs::remove_dir_all(&profile);
    }

    /// Each copy of the program has its own settings file, with a name that
    /// holds no part of the path.
    #[test]
    fn the_settings_file_is_named_from_a_hash_of_the_program_s_path() {
        // FNV-1a, 32 bits: the published values for "" and "a".
        assert_eq!(settings_file(""), "hooks-811c9dc5.json");
        assert_eq!(settings_file("a"), "hooks-e40c292c.json");
        let installed = settings_file("C:\\one\\terminal.exe");
        let built = settings_file("C:\\two\\terminal.exe");
        assert_ne!(installed, built);
        for name in [installed, built] {
            assert_eq!(name.len(), "hooks-00000000.json".len());
            assert!(!name.contains("one") && !name.contains("two") && !name.contains("terminal"));
        }
    }

    /// With no file, a tab has its token and no path.
    #[test]
    fn a_failed_write_gives_a_tab_no_path() {
        let profile = temp("refused");
        // A folder where the file goes.
        let exe = profile.join("terminal.exe");
        let at = stage_dir::make(&profile, &stage_dir::FOLDER)
            .unwrap()
            .join(settings_file(exe.to_str().unwrap()));
        std::fs::create_dir(&at).unwrap();
        let stage = Stage::default();
        stage.start(Some(&profile), Some(&profile.join("terminal.exe")));
        assert!(at.is_dir());
        let env = stage.tab_env(1);
        assert_eq!(env.len(), 1);
        assert!(env[0].0 == TOKEN_VAR);
        let none = Stage::default();
        none.start(None, None);
        assert_eq!(none.tab_env(1).len(), 1);
        let _ = std::fs::remove_dir_all(&profile);
    }

    fn code(source: &str) -> String {
        // Not at the first `cfg(test)`: in some files that is near the top.
        let source = source.split("mod tests {").next().unwrap_or(source);
        source
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect()
    }

    /// The token has one way out of `Tokens`: `issue`, to the environment of
    /// a new tab. Nothing logs it, sends it to the page or writes it.
    #[test]
    fn the_token_goes_to_a_tab_s_environment_and_nowhere_else() {
        let stage = code(include_str!("stage.rs"));
        // No derive that could print or send the map.
        assert!(stage.contains("#[derive(Default)]pubstructTokens(Mutex<HashMap<u32,String>>);"));
        assert_eq!(stage.matches(".issue(").count(), 1);
        assert!(stage.contains(
            "lettoken=self.tokens.issue(tab);if!token.is_empty(){env.push((TOKEN_VAR.into(),token.into()));}"
        ));
        // The one log line is fixed words, and the one file write is the
        // settings, made from the program's path alone.
        assert_eq!(stage.matches("print").count(), 1);
        assert!(stage.contains("_=>eprintln!(\"stage:thehooksettingsfilecouldnotbewritten\"),"));
        assert_eq!(stage.matches("stage_dir::put(").count(), 1);
        assert!(stage.contains("letbytes=settings_json(exe)?;"));
        assert!(stage.contains("stage_dir::put(&file,&temp,&bytes)?;"));
        assert!(!stage.contains("emit") && !stage.contains("fs::write"));

        let pty = code(include_str!("pty.rs"));
        assert_eq!(pty.matches("tab_env(").count(), 1);
        assert!(pty.contains("set.extend(self.stage.tab_env(id));"));
        // The list that holds it goes to the shell's command only: `pty.rs`
        // prints nothing and emits its two events.
        assert_eq!(pty.matches("&set").count(), 1);
        assert!(!pty.contains("print") && !pty.contains("dbg!"));
        // Both go to the window of the tab, and to no other (`windows.rs`).
        assert_eq!(pty.matches("emit(").count(), 0);
        assert_eq!(pty.matches("emit_tab(").count(), 2);
        assert!(pty.contains("emit_tab(&watcher,id,\"pty-exit\",Exited{id})"));
        assert!(pty.contains("emit_tab(&app,id,\"pty-output\",Output{id,data})"));
        for (name, src) in [
            ("main.rs", include_str!("main.rs")),
            ("agent_link.rs", include_str!("agent_link.rs")),
        ] {
            let src = code(src);
            for no in [".issue(", "tab_env(", "TOKEN_VAR"] {
                assert!(!src.contains(no), "{name}: {no}");
            }
        }
    }

    /// The file is written at app start, before the window, so before a tab.
    #[test]
    fn the_settings_file_is_written_before_the_first_tab() {
        let main = code(include_str!("main.rs"));
        let start = "app.state::<Sessions>().stage.start(profile_folder().as_deref(),\
                     std::env::current_exe().ok().as_deref(),);";
        assert_eq!(main.matches(start).count(), 1);
        assert!(main.find(start) < main.find("front::open_main(app)?;"));
    }
}
