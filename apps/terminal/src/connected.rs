//! Is this a connected Terminal? One question with one answer, read once at
//! start and fixed for the process.
//!
//! Connected means the Agent's program is where this program's layout puts
//! it (`pipe::transport::sibling_exe`): the helper app inside the bundle, or
//! the program beside this one in a build folder. The Agent's home folder
//! does not count, since one can be left over, and this module never looks
//! at it.
//!
//! When the answer is no, the Terminal is a plain terminal: no link thread,
//! no read or write in the Agent home, no start of an Agent, and the window
//! builds nothing that names one.
//!
//! On Windows the answer is always yes: Windows behaves as it did before
//! this question existed, and has no package without the Agent.

#[cfg(any(unix, test))]
use std::path::Path;
use std::sync::OnceLock;

/// The rule, over the layout: `agent` is where the layout puts the Agent's
/// program, or none when this program stands in no known layout.
#[cfg(any(unix, test))]
fn connected(agent: Option<&Path>, is_file: impl Fn(&Path) -> bool) -> bool {
    agent.is_some_and(is_file)
}

#[cfg(unix)]
fn read() -> bool {
    let agent = pipe::transport::sibling_exe("agent.exe").ok();
    connected(agent.as_deref(), Path::is_file)
}

#[cfg(windows)]
fn read() -> bool {
    true
}

/// The answer for this process. The disk is asked the first time only.
pub fn here() -> bool {
    static ANSWER: OnceLock<bool> = OnceLock::new();
    *ANSWER.get_or_init(read)
}

/// The same answer for the window.
#[tauri::command]
pub fn connected_terminal() -> bool {
    here()
}

/// "Start the Agent" in the app menu (macOS) is enabled only while the link
/// is down. The menu has the item in a connected Terminal alone.
#[cfg(any(target_os = "macos", test))]
pub fn start_item_enabled(link_up: bool) -> bool {
    !link_up
}

/// Whether a click on that item starts the Agent. A smoke run never does.
#[cfg(any(target_os = "macos", test))]
pub fn click_starts_agent(link_up: bool, smoke_run: bool) -> bool {
    start_item_enabled(link_up) && !smoke_run
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The source without white space, up to its tests.
    fn code(source: &str) -> String {
        let source = source.replace("\r\n", "\n");
        let end = source
            .find("\n#[cfg(test)]\nmod tests {")
            .unwrap_or(source.len());
        source[..end].split_whitespace().collect()
    }

    #[test]
    fn connected_means_the_agents_program_is_there() {
        let agent = Path::new("/Users/someone/dev/agent");
        assert!(connected(Some(agent), |p| p == agent));
        assert!(!connected(Some(agent), |_| false));
        assert!(!connected(None, |_| true));
    }

    /// Each layout of `pipe`'s rule, with the files that each package has.
    #[cfg(unix)]
    #[test]
    fn the_answer_for_each_layout() {
        use pipe::unix::{expected_program, Role};
        let app = "/Applications/Terminal 626.app";
        let helper = format!("{app}/Contents/Helpers/626 Labs Agent.app/Contents/MacOS/agent");
        let bundled = format!("{app}/Contents/MacOS/terminal");
        let beside = "/Users/someone/target/debug/agent".to_owned();
        let dev = "/Users/someone/target/debug/terminal";
        let ask = |own: &str, files: &[&String]| {
            let agent = expected_program(Path::new(own), Role::Agent).ok();
            connected(agent.as_deref(), |p| {
                files.iter().any(|f| p == Path::new(f))
            })
        };
        // The full bundle, and the Terminal-only one.
        assert!(ask(&bundled, &[&helper]));
        assert!(!ask(&bundled, &[]));
        // A build folder with both programs, and with the Terminal alone.
        assert!(ask(dev, &[&beside]));
        assert!(!ask(dev, &[]));
        // In a bundle, a program beside the Terminal is not the Agent.
        let wrong = format!("{app}/Contents/MacOS/agent");
        assert!(!ask(&bundled, &[&wrong]));
        // No known layout.
        assert!(!ask("/Users/someone/bin/other", &[&beside]));
    }

    #[test]
    fn the_menu_item_is_for_a_link_that_is_down_and_never_for_a_smoke_run() {
        assert!(start_item_enabled(false));
        assert!(!start_item_enabled(true));
        assert!(click_starts_agent(false, false));
        assert!(!click_starts_agent(true, false));
        assert!(!click_starts_agent(false, true));
        assert!(!click_starts_agent(true, true));
    }

    /// Everything that reaches for the Agent asks first.
    #[test]
    fn the_link_and_the_agent_home_are_behind_the_answer() {
        let main = code(include_str!("main.rs"));
        assert!(main.contains(
            "fnstart_link_once(app:&tauri::AppHandle){ifconnected::here()&&\
             app.state::<UiGate>().claim_start(){"
        ));
        assert_eq!(main.matches("agent_link::start(").count(), 1);
        assert!(main.contains("ifconnected::here(){agent_link::start_ticker("));
        assert_eq!(main.matches("agent_link::start_ticker(").count(), 1);
        // The records of closed tabs are in the Agent home.
        assert!(main.contains(
            ".manage(ifconnected::here(){resume::Resumes::open()}else{resume::Resumes::none()})"
        ));
        assert_eq!(main.matches("Resumes::open()").count(), 1);
    }

    #[test]
    fn a_start_of_the_agent_is_behind_the_answer_and_has_one_spawn() {
        let start = code(include_str!("agent_start.rs"));
        assert!(start.contains(
            "letinstalled=!cfg!(debug_assertions)&&crate::connected::here()&&\
             pipe::transport::running_installed().is_some();"
        ));
        assert_eq!(start.matches("Command::new").count(), 1);
        assert_eq!(start.matches("spawn_agent()").count(), 3);
        assert!(!start.contains("#[tauri::command]"));
    }

    /// The item is made with the menu. Put in afterwards, it let a real open
    /// event bring a quiet smoke run to the front for about half a second.
    #[test]
    fn the_app_menu_is_made_whole() {
        let menu = code(include_str!("menu.rs"));
        assert!(!menu.contains(".insert("));
        assert!(menu.contains("letapplication=Submenu::with_items(app,&name,true,&items)?;"));
    }

    /// The menu item is native: no command of the window reaches it, and a
    /// smoke run is refused before the start.
    #[test]
    fn only_the_menu_starts_the_agent_by_hand() {
        let menu = code(include_str!("menu.rs"));
        assert!(menu.contains("ifcrate::connected::here(){"));
        assert_eq!(menu.matches("crate::agent_start::by_hand()").count(), 1);
        assert!(menu.contains(
            "ifcrate::connected::click_starts_agent(up,smoke_run()){crate::agent_start::by_hand();}"
        ));
        assert!(menu.contains("crate::smoke::scenario().is_some()"));
        assert!(!menu.contains("#[tauri::command]"));
        for other in [
            include_str!("main.rs"),
            include_str!("agent_link.rs"),
            include_str!("smoke_mac.rs"),
        ] {
            assert!(!other.contains("by_hand"));
        }
        for page in [
            include_str!("../ui/main.js"),
            include_str!("../ui/smoke.js"),
        ] {
            assert!(!page.contains("start-agent"));
        }
    }

    /// The page has no Agent chrome of its own: it makes it on a yes.
    #[test]
    fn the_page_shows_the_link_only_when_connected() {
        let page = include_str!("../ui/index.html");
        let template = page
            .find("<template id=\"link-template\">")
            .expect("template");
        let end = page.find("</template>").expect("end");
        let link = page.find("id=\"link\"").expect("link");
        assert!(template < link && link < end);
        assert_eq!(page.matches("id=\"link\"").count(), 1);
        let js = code(include_str!("../ui/main.js"));
        assert!(js.contains("invoke(\"connected_terminal\").then(function(yes){"));
    }
}
