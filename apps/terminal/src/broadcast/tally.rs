//! The tally file: what the tab in front does, for a reader that shows a
//! light on a live stream (OBS reads the file; nothing listens).
//!
//! The file is `%USERPROFILE%\.626labs\terminal\stage\state.json` (on macOS
//! `~/.626labs/terminal/stage/state.json`):
//!
//! ```json
//! {"onAir":true,"state":"working","percent":40,"at":1767000000000}
//! ```
//!
//! It is written only while broadcast mode is on, on each change (the page
//! looks every 250 ms) and every 5 s, and once more when the mode turns off. A reader takes a file whose
//! `at` is older than 15 s as stale: the Terminal is gone.
//!
//! No text from a program can reach the file. The page says booleans and a
//! number ([`Front`]); the word comes from [`State`], a fixed list; `onAir`
//! and `at` come from Rust.

use serde::Serialize;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// The parts of the folder under the profile folder.
const FOLDER: [&str; 3] = [".626labs", "terminal", "stage"];
pub const FILE: &str = "state.json";

/// What the tab in front does: the only words the file can hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Working,
    Idle,
    /// It waits for the person.
    Asks,
    /// There is no tab.
    None,
}

/// What the page says about the tab in front.
#[derive(Clone, Copy, Debug)]
pub struct Front {
    pub has_tab: bool,
    pub working: bool,
    /// The tab's mark is "asks", or its approval bar waits.
    pub asks: bool,
    pub percent: Option<u8>,
}

/// The file's content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tally {
    pub on_air: bool,
    pub state: State,
    /// 0 to 100.
    pub percent: Option<u8>,
    /// Unix time in ms.
    pub at: u64,
}

/// The word for the tab in front. A question wins over work.
pub fn state_of(has_tab: bool, asks: bool, working: bool) -> State {
    if !has_tab {
        State::None
    } else if asks {
        State::Asks
    } else if working {
        State::Working
    } else {
        State::Idle
    }
}

/// The file's content while on air. A percent over 100 counts as 100, as in
/// `progress.rs`; with no tab there is none.
pub fn on_air(front: Front, at: u64) -> Tally {
    Tally {
        on_air: true,
        state: state_of(front.has_tab, front.asks, front.working),
        percent: front.percent.filter(|_| front.has_tab).map(|p| p.min(100)),
        at,
    }
}

/// The page's report. With the mode off (`on` comes from the switch, never
/// from the page) nothing is written.
pub fn report(profile: Option<&Path>, on: bool, front: Front, at: u64) {
    if on {
        save(profile, &on_air(front, at));
    }
}

/// After a switch of the mode: the last write, when it went from on to off.
pub fn switched(profile: Option<&Path>, was_on: bool, on: bool, at: u64) {
    if was_on && !on {
        let off = Tally {
            on_air: false,
            state: State::None,
            percent: None,
            at,
        };
        save(profile, &off);
    }
}

/// Writes the file. A failure never reaches the person: one log line for the
/// run, with no path in it.
fn save(profile: Option<&Path>, tally: &Tally) {
    static SAID: AtomicBool = AtomicBool::new(false);
    let done = profile.is_some_and(|p| write(p, tally).is_ok());
    if !done && !SAID.swap(true, Ordering::SeqCst) {
        eprintln!("broadcast: the tally file could not be written");
    }
}

pub fn path_in(profile: &Path) -> PathBuf {
    FOLDER
        .iter()
        .fold(profile.to_path_buf(), |p, part| p.join(part))
        .join(FILE)
}

fn refused() -> std::io::Error {
    std::io::ErrorKind::InvalidInput.into()
}

/// A temp file in the same folder, then one rename. No part under the profile
/// folder and not the file may be a link (a junction is one): each folder is
/// checked before the next is made. On Unix the folders are 0700 (`.626labs`
/// keeps its mode) and the file 0600.
fn write(profile: &Path, tally: &Tally) -> std::io::Result<()> {
    let mut folder = profile.to_path_buf();
    for (depth, part) in FOLDER.iter().enumerate() {
        folder.push(part);
        match std::fs::create_dir(&folder) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        if !std::fs::symlink_metadata(&folder)?.is_dir() {
            return Err(refused());
        }
        #[cfg(unix)]
        if depth > 0 {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))?;
        }
        #[cfg(not(unix))]
        let _ = depth;
    }
    let file = path_in(profile);
    if std::fs::symlink_metadata(&file).is_ok_and(|m| !m.is_file()) {
        return Err(refused());
    }
    let temp = folder.join(format!("{FILE}.{}.626tmp", std::process::id()));
    // One left by a crash. A link here is removed, not followed.
    let _ = std::fs::remove_file(&temp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let mut new = options.open(&temp)?;
    let written = serde_json::to_vec(tally)
        .map_err(std::io::Error::from)
        .and_then(|bytes| new.write_all(&bytes));
    drop(new);
    let done = written.and_then(|()| std::fs::rename(&temp, &file));
    if done.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("626-tally-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn front(working: bool, asks: bool, percent: Option<u8>) -> Front {
        Front {
            has_tab: true,
            working,
            asks,
            percent,
        }
    }

    fn text(profile: &Path) -> String {
        std::fs::read_to_string(path_in(profile)).unwrap()
    }

    /// The names in the file's folder.
    fn names(profile: &Path) -> Vec<String> {
        std::fs::read_dir(path_in(profile).parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_tab_that_works_is_working() {
        assert_eq!(state_of(true, false, true), State::Working);
    }

    #[test]
    fn a_tab_that_does_not_work_is_idle() {
        assert_eq!(state_of(true, false, false), State::Idle);
    }

    #[test]
    fn a_question_wins_over_work() {
        assert_eq!(state_of(true, true, false), State::Asks);
        assert_eq!(state_of(true, true, true), State::Asks);
    }

    #[test]
    fn no_tab_is_none() {
        assert_eq!(state_of(false, false, false), State::None);
        assert_eq!(state_of(false, true, true), State::None);
    }

    #[test]
    fn each_state_has_its_fixed_word() {
        for (state, word) in [
            (State::Working, "\"working\""),
            (State::Idle, "\"idle\""),
            (State::Asks, "\"asks\""),
            (State::None, "\"none\""),
        ] {
            assert_eq!(serde_json::to_string(&state).unwrap(), word);
        }
    }

    #[test]
    fn a_percent_stays_in_range_and_goes_with_the_tab() {
        assert_eq!(on_air(front(true, false, Some(100)), 1).percent, Some(100));
        assert_eq!(on_air(front(true, false, Some(101)), 1).percent, Some(100));
        assert_eq!(on_air(front(true, false, None), 1).percent, None);
        let none = Front {
            has_tab: false,
            ..front(false, false, Some(5))
        };
        assert_eq!(on_air(none, 1).percent, None);
    }

    #[test]
    fn the_file_is_exactly_the_four_fields_and_no_temp_file_is_left() {
        let profile = temp("json");
        let working = front(true, false, Some(40));
        report(Some(&profile), true, working, 1_767_000_000_000);
        assert_eq!(
            text(&profile),
            r#"{"onAir":true,"state":"working","percent":40,"at":1767000000000}"#
        );
        // A second write takes the place of the first.
        report(Some(&profile), true, front(false, false, None), 5);
        assert_eq!(
            text(&profile),
            r#"{"onAir":true,"state":"idle","percent":null,"at":5}"#
        );
        assert_eq!(names(&profile), [FILE]);
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn the_mode_off_writes_once_and_nothing_else() {
        let profile = temp("off");
        report(Some(&profile), false, front(true, false, None), 1);
        switched(Some(&profile), false, false, 2);
        switched(Some(&profile), false, true, 3);
        switched(Some(&profile), true, true, 4);
        // Not even the folder.
        assert!(!profile.join(FOLDER[0]).exists());
        switched(Some(&profile), true, false, 6);
        assert_eq!(
            text(&profile),
            r#"{"onAir":false,"state":"none","percent":null,"at":6}"#
        );
        report(Some(&profile), false, front(true, true, None), 7);
        assert!(text(&profile).ends_with(r#""at":6}"#));
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_thing_in_the_way_is_left_and_no_temp_file_stays() {
        let tally = on_air(front(true, false, None), 1);
        // A folder where the file goes.
        let profile = temp("dir-file");
        std::fs::create_dir_all(path_in(&profile)).unwrap();
        assert!(write(&profile, &tally).is_err());
        assert!(path_in(&profile).is_dir());
        assert_eq!(names(&profile), [FILE]);
        let _ = std::fs::remove_dir_all(&profile);
        // A file where a folder goes.
        let profile = temp("file-dir");
        std::fs::write(profile.join(FOLDER[0]), b"x").unwrap();
        assert!(write(&profile, &tally).is_err());
        assert_eq!(std::fs::read(profile.join(FOLDER[0])).unwrap(), b"x");
        let _ = std::fs::remove_dir_all(&profile);
    }

    /// Unix only: to make a link on Windows takes a right that a test run
    /// does not have, or a program.
    #[cfg(unix)]
    #[test]
    fn a_link_in_the_files_or_a_folders_place_is_refused() {
        use std::os::unix::fs::symlink;
        let tally = on_air(front(true, false, None), 1);
        for depth in 0..FOLDER.len() {
            let profile = temp(&format!("link-{depth}"));
            let elsewhere = temp(&format!("link-to-{depth}"));
            let mut at = profile.clone();
            for part in &FOLDER[..depth] {
                at.push(part);
                std::fs::create_dir(&at).unwrap();
            }
            symlink(&elsewhere, at.join(FOLDER[depth])).unwrap();
            assert!(write(&profile, &tally).is_err(), "{depth}");
            assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
            let _ = std::fs::remove_dir_all(&profile);
            let _ = std::fs::remove_dir_all(&elsewhere);
        }
        let profile = temp("link-file");
        let target = profile.join("target");
        std::fs::write(&target, b"keep").unwrap();
        std::fs::create_dir_all(path_in(&profile).parent().unwrap()).unwrap();
        symlink(&target, path_in(&profile)).unwrap();
        assert!(write(&profile, &tally).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[cfg(unix)]
    #[test]
    fn the_folders_are_0700_and_the_file_0600() {
        use std::os::unix::fs::MetadataExt;
        let profile = temp("modes");
        write(&profile, &on_air(front(true, false, None), 1)).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().mode() & 0o7777;
        assert_eq!(mode(&path_in(&profile)), 0o600);
        assert_eq!(mode(path_in(&profile).parent().unwrap()), 0o700);
        assert_eq!(mode(&profile.join(FOLDER[0]).join(FOLDER[1])), 0o700);
        let _ = std::fs::remove_dir_all(&profile);
    }

    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    /// The command takes booleans and a number: no argument can carry text of
    /// a tab. The writer's word is the enum.
    #[test]
    fn no_text_can_reach_the_file() {
        let main = packed(include_str!("../main.rs"));
        assert_eq!(
            main.matches(
                "#[tauri::command]fnstage_tally(mode:State<'_,broadcast::Broadcast>,has_tab:bool,working:bool,asks:bool,percent:Option<u8>,){"
            )
            .count(),
            1
        );
        let code = include_str!("tally.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap();
        let code = packed(code);
        assert!(code.contains("pubstate:State,"));
        assert!(!code.contains("String") && !code.contains("state:&"));
    }

    /// Both ways to switch the mode off write the last state.
    #[test]
    fn each_switch_of_the_mode_tells_the_tally() {
        let main = packed(include_str!("../main.rs"));
        assert_eq!(main.matches("mode.switch(").count(), 2);
        assert_eq!(main.matches("tally::switched(").count(), 2);
        assert_eq!(main.matches("tally::report(").count(), 1);
    }

    /// The page sends the four values and nothing else, only on air, and its
    /// beat goes through the same gate.
    #[test]
    fn the_page_sends_four_values_and_only_on_air() {
        let js = packed(include_str!("../../ui/main.js"));
        assert!(js.contains(
            "functiontally(){if(!broadcast.on){tallySent=\"\";return;}vartab=active&&!active.closed?active:null;varsaid={hasTab:tab!==null,working:!!(tab&&!tab.exited&&tab.view&&tab.view.working===true),asks:!!(tab&&((tab.mark&&tab.mark.kind===\"asks\")||(tab.bar&&tab.bar.pending))),percent:tab&&tab.progress&&typeoftab.progress.percent===\"number\"?tab.progress.percent:null,};"
        ));
        assert!(js.contains(
            "varnow=Date.now();if(key===tallySent&&now-tallyAt<TALLY_BEAT_MS)return;tallySent=key;tallyAt=now;invoke(\"stage_tally\",said).then(null,function(){});}setInterval(tally,TALLY_LOOK_MS);"
        ));
        assert!(js.contains("varTALLY_LOOK_MS=250;varTALLY_BEAT_MS=5000;"));
        assert_eq!(js.matches("stage_tally").count(), 1);
        // The look is the only caller: the definition and the timer.
        assert_eq!(js.matches("tally(").count(), 1);
        assert_eq!(js.matches("tally,").count(), 1);
    }
}
