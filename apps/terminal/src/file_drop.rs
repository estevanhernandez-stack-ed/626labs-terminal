//! Files dropped on a window: their paths, typed into the tab in front.
//!
//! A drop from Explorer or Finder gives the Terminal the paths of the
//! dropped files. The Terminal types them into the shell of the tab in
//! front, as a paste does: each path as one word, a space between two, and
//! a space at the end. Nothing is run, no line end is sent, and no file is
//! opened, read or looked at: the path is text only.
//!
//! # Who holds the paths
//!
//! The system gives the paths to Rust (`WindowEvent::DragDrop`). Rust keeps
//! them for the window, for [`HELD`], and tells that window's page only
//! that files were dropped. The page answers with the number of its tab in
//! front and the terminal's paste mode (`drop_type`), and Rust makes the
//! text. So the page sends no path and no text.
//!
//! # The text
//!
//! - At most [`MAX_PATHS`] paths, each at most [`MAX_PATH_CHARS`] long.
//! - A path is a plain full path of this system: a drive letter, a colon
//!   and a backslash on Windows, a slash on Unix. A network path, a `\\?\`
//!   path and a device path are not typed.
//! - A path of plain characters is typed as it is. Any other path stands in
//!   double quotes.
//! - A name with a character that a shell reads as code inside double
//!   quotes is not typed at all: `$`, a backtick, `%`, `!`, a double quote
//!   (the curly ones too, which PowerShell reads as quotes) and any control
//!   character. One such name refuses the whole drop, so the person never
//!   gets half a list.
//!
//! The text then passes the rule of a paste (`paste::text_for`), which puts
//! it in the paste marks when the program in the tab asked for pastes. The
//! write is `pty_write`, so it counts as typing and is dropped while a
//! request in that tab waits.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{Emitter, Manager};

/// The most paths of one drop.
pub const MAX_PATHS: usize = 16;
/// The most characters of one path.
pub const MAX_PATH_CHARS: usize = 1024;
/// How long a drop waits for its page.
pub const HELD: Duration = Duration::from_secs(10);

/// The event for the page: files are over the window, or are not.
pub const OVER: &str = "files-over";
/// The event for the page: files were dropped on the window.
pub const DROPPED: &str = "files-dropped";

/// Why a drop was not typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The drop is not there any more, or the tab is not in this window.
    Gone,
    /// More than [`MAX_PATHS`] files.
    Many,
    /// A path that is not a plain full path of this system.
    Path,
    /// A name with a character that a shell reads as code.
    Name,
    /// The tab has no shell.
    Shell,
}

impl Refused {
    /// The fixed line that the window shows.
    pub fn message(self) -> &'static str {
        match self {
            Self::Gone => "That drop was not typed. Drop the files again.",
            Self::Many => "Drop at most 16 files at a time.",
            Self::Path => "That file's path cannot be typed here.",
            Self::Name => {
                "A dropped file's name has a character that a shell reads as code. No path was typed."
            }
            Self::Shell => "That tab has no shell.",
        }
    }
}

/// Characters that a shell reads as code inside double quotes, in one of
/// the shells a tab can hold: `$` and a backtick (PowerShell, zsh, bash),
/// `%` (cmd), `!` (bash), and the double quotes, with the curly ones that
/// PowerShell takes as quotes.
const CODE: [char; 8] = ['$', '`', '%', '!', '"', '\u{201C}', '\u{201D}', '\u{201E}'];

/// True for a character that needs no quotes in any shell of a tab.
fn plain(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '\\' | '/')
}

/// True for a plain full path of this system, by its text alone.
#[cfg(windows)]
fn full(path: &str) -> bool {
    let mut chars = path.chars();
    let letter = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    letter && chars.next() == Some(':') && chars.next() == Some('\\')
}

/// True for a plain full path of this system, by its text alone.
#[cfg(unix)]
fn full(path: &str) -> bool {
    path.starts_with('/') && !path.contains('\\')
}

/// One path as it is typed: as it is, or in double quotes.
pub fn word(path: &str) -> Result<String, Refused> {
    if path.is_empty() || path.chars().count() > MAX_PATH_CHARS || !full(path) {
        return Err(Refused::Path);
    }
    if path.chars().any(|c| c.is_control() || CODE.contains(&c)) {
        return Err(Refused::Name);
    }
    if path.chars().all(plain) {
        return Ok(path.to_owned());
    }
    Ok(format!("\"{path}\""))
}

/// What goes to the shell for a drop: each path as a word, a space between
/// two, and a space at the end. `bracketed` is true when the program in the
/// tab asked for pastes.
pub fn text(paths: &[String], bracketed: bool) -> Result<String, Refused> {
    if paths.is_empty() {
        return Err(Refused::Gone);
    }
    if paths.len() > MAX_PATHS {
        return Err(Refused::Many);
    }
    let mut line = String::new();
    for path in paths {
        line.push_str(&word(path)?);
        line.push(' ');
    }
    crate::paste::text_for(&line, bracketed).ok_or(Refused::Path)
}

/// The drops that wait for their pages: one for a window, the newest.
#[derive(Default)]
pub struct Drops(Mutex<HashMap<String, (Vec<String>, Instant)>>);

impl Drops {
    fn with<T>(&self, f: impl FnOnce(&mut HashMap<String, (Vec<String>, Instant)>) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// A drop on this window. It takes the place of one that still waits.
    pub fn put(&self, label: &str, paths: Vec<String>, now: Instant) {
        self.with(|held| held.insert(label.to_owned(), (paths, now)));
    }

    /// The drop of this window, once, and only within [`HELD`].
    pub fn take(&self, label: &str, now: Instant) -> Option<Vec<String>> {
        let (paths, at) = self.with(|held| held.remove(label))?;
        (now.saturating_duration_since(at) <= HELD).then_some(paths)
    }

    /// The window is gone, and its drop with it.
    pub fn gone(&self, label: &str) {
        self.with(|held| held.remove(label));
    }
}

/// The paths of a drop as text. A path that is not text is an empty one,
/// which [`word`] refuses.
fn texts(paths: &[std::path::PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.to_str().unwrap_or_default().to_owned())
        .collect()
}

/// A drag of files over a window, or a drop. The page gets a yes or a no,
/// and for a drop the number of files: never a path.
pub fn on_event(window: &tauri::Window, event: &tauri::DragDropEvent) {
    let app = window.app_handle();
    let label = window.label();
    match event {
        tauri::DragDropEvent::Enter { paths, .. } => {
            let _ = app.emit_to(label, OVER, !paths.is_empty());
        }
        tauri::DragDropEvent::Leave => {
            let _ = app.emit_to(label, OVER, false);
        }
        tauri::DragDropEvent::Drop { paths, .. } => {
            if paths.is_empty() {
                let _ = app.emit_to(label, OVER, false);
                return;
            }
            app.state::<Drops>()
                .put(label, texts(paths), Instant::now());
            let _ = app.emit_to(label, DROPPED, paths.len());
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text with no white space and no comment lines.
    fn code(text: &str) -> String {
        text.lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect()
    }

    /// A full path of this system for a name.
    #[cfg(windows)]
    fn at(name: &str) -> String {
        format!("C:\\work\\{name}")
    }
    #[cfg(unix)]
    fn at(name: &str) -> String {
        format!("/work/{name}")
    }

    #[test]
    fn a_plain_path_is_typed_as_it_is_and_any_other_in_double_quotes() {
        assert_eq!(word(&at("notes.md")), Ok(at("notes.md")));
        assert_eq!(word(&at("shot_1-2.png")), Ok(at("shot_1-2.png")));
        for name in [
            "my notes.md",
            "a(1).png",
            "it's.txt",
            "a&b.txt",
            "a;b.txt",
            "a#b.txt",
            "caf\u{e9}.txt",
            "\u{65e5}\u{672c}.png",
            "a,b=c+d@e~f.txt",
            "[x]{y}^z.txt",
        ] {
            assert_eq!(word(&at(name)), Ok(format!("\"{}\"", at(name))), "{name}");
        }
    }

    #[test]
    fn a_name_that_a_shell_reads_as_code_is_not_typed() {
        for name in [
            "$(calc).txt",
            "$env:TEMP.txt",
            "a`b.txt",
            "100%.png",
            "%PATH%.txt",
            "wow!.png",
            "a\"b.txt",
            "a\u{201C}b.txt",
            "a\u{201D} ; calc ; \u{201C}.txt",
            "a\u{201E}b.txt",
            "a\nb.txt",
            "a\rb.txt",
            "a\tb.txt",
            "a\u{1b}[201~b.txt",
            "a\u{0}b.txt",
            "a\u{7f}b.txt",
            "a\u{9b}b.txt",
        ] {
            assert_eq!(word(&at(name)), Err(Refused::Name), "{name:?}");
        }
        // One such name refuses the whole drop.
        let drop = [at("a.txt"), at("$(calc).txt"), at("b.txt")];
        assert_eq!(text(&drop, true), Err(Refused::Name));
        assert_eq!(text(&drop, false), Err(Refused::Name));
    }

    #[test]
    fn only_a_plain_full_path_of_this_system_is_typed() {
        for path in [
            "",
            "notes.md",
            "work\\notes.md",
            ".\\notes.md",
            "..\\notes.md",
            "\\\\server\\share\\a.txt",
            "\\\\?\\C:\\work\\a.txt",
            "\\\\.\\COM1",
            "\\work\\a.txt",
            "C:notes.md",
            "C:",
            "1:\\a.txt",
            "https://example.com/a.txt",
            "file:///C:/work/a.txt",
            "~/notes.md",
        ] {
            assert_eq!(word(path), Err(Refused::Path), "{path}");
        }
        #[cfg(windows)]
        {
            assert_eq!(word("/work/a.txt"), Err(Refused::Path));
            assert_eq!(word("C:/work/a.txt"), Err(Refused::Path));
            assert_eq!(word("d:\\a.txt"), Ok("d:\\a.txt".to_owned()));
            assert_eq!(word("C:\\"), Ok("C:\\".to_owned()));
        }
        #[cfg(unix)]
        {
            assert_eq!(word("C:\\work\\a.txt"), Err(Refused::Path));
            assert_eq!(word("/work/a\\b.txt"), Err(Refused::Path));
            assert_eq!(word("/"), Ok("/".to_owned()));
        }
        // The length is counted in characters, and the limit is typed.
        let long = at(&"n".repeat(MAX_PATH_CHARS));
        assert_eq!(word(&long), Err(Refused::Path));
        let most = at(&"n".repeat(MAX_PATH_CHARS - at("").chars().count()));
        assert_eq!(most.chars().count(), MAX_PATH_CHARS);
        assert_eq!(word(&most), Ok(most.clone()));
        let wide = at(&"\u{e9}".repeat(MAX_PATH_CHARS - at("").chars().count()));
        assert!(wide.len() > MAX_PATH_CHARS);
        assert_eq!(word(&wide), Ok(format!("\"{wide}\"")));
    }

    #[test]
    fn a_drop_is_words_with_spaces_and_never_a_line_end() {
        let one = [at("a.txt")];
        assert_eq!(text(&one, false), Ok(format!("{} ", at("a.txt"))));
        let two = [at("a.txt"), at("my notes.md")];
        let line = format!("{} \"{}\" ", at("a.txt"), at("my notes.md"));
        assert_eq!(text(&two, false), Ok(line.clone()));
        // With the paste marks when the program asked for pastes.
        assert_eq!(text(&two, true), Ok(format!("\x1b[200~{line}\x1b[201~")));
        for bracketed in [false, true] {
            let sent = text(&two, bracketed).unwrap();
            assert!(!sent.contains('\r') && !sent.contains('\n'));
        }
        // No files, and too many.
        assert_eq!(text(&[], false), Err(Refused::Gone));
        let most: Vec<String> = (0..MAX_PATHS).map(|i| at(&format!("f{i}.txt"))).collect();
        assert_eq!(text(&most, false).unwrap().matches(' ').count(), MAX_PATHS);
        let more: Vec<String> = (0..=MAX_PATHS).map(|i| at(&format!("f{i}.txt"))).collect();
        assert_eq!(text(&more, false), Err(Refused::Many));
        // A path that is not text was made empty, and refuses the drop.
        assert_eq!(
            text(&[at("a.txt"), String::new()], false),
            Err(Refused::Path)
        );
        assert_eq!(
            texts(&[std::path::PathBuf::from(at("a.txt"))]),
            vec![at("a.txt")]
        );
        // The text goes through the rule of a paste, in one place.
        let here = code(include_str!("file_drop.rs"));
        let here = here.split("modtests{").next().unwrap();
        assert!(here.contains("crate::paste::text_for(&line,bracketed).ok_or(Refused::Path)}"));
        assert_eq!(here.matches("format!(").count(), 1);
    }

    #[test]
    fn a_drop_waits_for_its_own_window_once_and_not_for_long() {
        let drops = Drops::default();
        let t0 = Instant::now();
        drops.put("main", vec![at("a.txt")], t0);
        drops.put("side-1", vec![at("b.txt")], t0);
        // Another window gets nothing of it.
        assert_eq!(drops.take("side-2", t0), None);
        assert_eq!(drops.take("main", t0), Some(vec![at("a.txt")]));
        assert_eq!(drops.take("main", t0), None);
        // The newest drop takes the place of one that waits.
        drops.put("side-1", vec![at("c.txt")], t0);
        assert_eq!(drops.take("side-1", t0 + HELD), Some(vec![at("c.txt")]));
        // Too late: nothing, and it is gone.
        drops.put("main", vec![at("a.txt")], t0);
        assert_eq!(
            drops.take("main", t0 + HELD + Duration::from_millis(1)),
            None
        );
        assert_eq!(drops.take("main", t0), None);
        // A window that closed.
        drops.put("main", vec![at("a.txt")], t0);
        drops.gone("main");
        assert_eq!(drops.take("main", t0), None);
    }

    #[test]
    fn each_refusal_has_a_fixed_line_with_no_path_in_it() {
        let all = [
            Refused::Gone,
            Refused::Many,
            Refused::Path,
            Refused::Name,
            Refused::Shell,
        ];
        let mut seen = Vec::new();
        for r in all {
            let line = r.message();
            assert!(
                line.is_ascii() && line.ends_with('.') && line.len() <= 100,
                "{line}"
            );
            assert!(!line.contains('\\') && !line.contains('/') && !line.contains('{'));
            assert!(!seen.contains(&line));
            seen.push(line);
        }
        assert!(Refused::Many.message().contains(&MAX_PATHS.to_string()));
    }

    #[test]
    fn rust_holds_the_paths_and_the_page_sends_a_tab_and_a_mode() {
        let main = code(include_str!("main.rs"));
        let at = |needle: &str| main.find(needle).unwrap_or_else(|| panic!("{needle}"));
        // The command: no path and no text among its arguments.
        let body = &main[at("fndrop_type(")..at("fntab_progress(")];
        assert!(body.contains(
            "fndrop_type(window:tauri::WebviewWindow,sessions:State<'_,Sessions>,\
             approvals:State<'_,approval::Approvals>,held:State<'_,windows::Windows>,\
             drops:State<'_,file_drop::Drops>,id:u32,bracketed:bool,)->Result<(),String>{"
        ));
        // The drop of this window, once; then the tab must be this
        // window's; then the text; then the write of a key.
        assert!(body.contains(
            "letrefuse=|r:file_drop::Refused|r.message().to_owned();\
             letpaths=drops.take(window.label(),std::time::Instant::now()).ok_or_else(||refuse(file_drop::Refused::Gone))?;\
             if!held.held(window.label(),&[id]){returnErr(refuse(file_drop::Refused::Gone));}\
             lettext=file_drop::text(&paths,bracketed).map_err(refuse)?;\
             pty_write(sessions,approvals,id,text).map_err(|_|refuse(file_drop::Refused::Shell))}"
        ));
        // No write of its own, and no text of the system for the page.
        for word in [".write(", "send_line", "to_string()", "format!"] {
            assert!(!body.contains(word), "{word}");
        }
        assert_eq!(main.matches("file_drop::text(").count(), 1);
        assert_eq!(main.matches("drops.take(").count(), 1);
        // The system's event goes to this module, and a closed window's
        // drop goes with it.
        assert!(main
            .contains("tauri::WindowEvent::DragDrop(event)=>file_drop::on_event(window,event),"));
        assert!(main.contains("app.state::<file_drop::Drops>().gone(window.label());"));
        assert_eq!(
            main.matches(".manage(file_drop::Drops::default())").count(),
            1
        );
        assert!(main.contains("tab_list,tab_forget,drop_type,"));
        // What the page gets: a yes or a no, and a count.
        let here = code(include_str!("file_drop.rs"));
        let here = here.split("modtests{").next().unwrap();
        assert_eq!(here.matches("emit_to(").count(), 4);
        for sent in [
            "app.emit_to(label,OVER,!paths.is_empty());",
            "app.emit_to(label,OVER,false);",
            "app.emit_to(label,DROPPED,paths.len());",
        ] {
            assert!(here.contains(sent), "{sent}");
        }
        // No file is opened, read or looked at here.
        for word in ["std::fs", "metadata", "exists()", "canonicalize", "File::"] {
            assert!(!here.contains(word), "{word}");
        }
        // The Lab's side of the program does not reach any of it.
        for other in [include_str!("agent_link.rs"), include_str!("connected.rs")] {
            assert!(!other.contains("file_drop") && !other.contains("drop_type"));
        }
    }

    #[test]
    fn the_page_asks_for_the_drop_with_its_front_tab_and_reads_no_path() {
        let page = code(include_str!("../ui/main.js"));
        assert!(page.contains(
            "on(\"files-over\",function(event){document.body.classList.toggle(\"files-over\",event.payload===true);});"
        ));
        assert!(page.contains(
            "on(\"files-dropped\",function(){document.body.classList.remove(\"files-over\");\
             vartab=active;if(!tab||tab.id===null||tab.exited||tab.closed)return;\
             attention(tab,\"touched\");touch(tab);window.Stage.person(tab,null);\
             invoke(\"drop_type\",{id:tab.id,bracketed:tab.term.modes.bracketedPasteMode===true,}).then(\
             function(){tab.term.focus();},function(err){showNotice(String(err));});});"
        ));
        assert_eq!(page.matches("drop_type").count(), 1);
        // The page listens to no event of the system that holds paths.
        let all = include_str!("../ui/main.js");
        for word in ["tauri://drag", "dataTransfer", "ondrop", "\"drop\""] {
            assert!(!all.contains(word), "{word}");
        }
        assert_eq!(OVER, "files-over");
        assert_eq!(DROPPED, "files-dropped");
        // The mark for a drag over the window: a line of 3 px that comes
        // and goes in 600 ms, and with no motion at once.
        let css = code(include_str!("../ui/style.css"));
        assert!(css.contains(
            "#term{flex:11auto;min-height:0;padding:6px008px;box-shadow:inset0003pxtransparent;transition:box-shadow0.6sease;}"
        ));
        assert!(css.contains("body.files-over#term{box-shadow:inset0003pxvar(--cyan);}"));
        assert!(css.contains("@media(prefers-reduced-motion:reduce){#term{transition:none;}}"));
    }
}
