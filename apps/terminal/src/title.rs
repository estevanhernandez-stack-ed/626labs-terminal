//! What a tab shows as its name. A program in a tab can set the terminal
//! title (OSC 0 or 2), and xterm hands that text to the window. Claude Code
//! sets it to a state glyph and a short name for the session:
//!
//! - `◐ Fix the build` or `◑ Fix the build` while the session works
//! - `✳ Fix the build` when the turn ended
//! - `✳ Claude Code` before the session has a name
//!
//! The title is text from a program, so it is treated as untrusted: one
//! line of plain text with a length limit. A tab always keeps a name that
//! the person can place: with no usable title, it shows the folder's name.

use serde::Serialize;

/// The longest title a tab shows, in characters. The tab bar cuts the rest
/// with an ellipsis anyway; this keeps the tooltip short too.
pub const MAX_TITLE_CHARS: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TabTitle {
    /// The text for the tab.
    pub text: String,
    /// The program in the tab says that it is at work.
    pub working: bool,
    /// `text` came from the program, not from the folder.
    pub named: bool,
}

/// Glyphs that Claude Code puts first while a session works.
fn is_working_glyph(c: char) -> bool {
    matches!(c, '\u{25D0}'..='\u{25D3}' | '\u{2800}'..='\u{28FF}')
}

/// Glyphs that Claude Code puts first when a session does not work.
fn is_idle_glyph(c: char) -> bool {
    matches!(
        c,
        '\u{2733}' | '\u{2731}' | '\u{2736}' | '\u{273B}' | '\u{273D}' | '\u{2722}'
    )
}

/// The last part of a folder path, as the tab's fallback name.
pub fn folder_name(folder: &str) -> String {
    #[cfg(windows)]
    let mut parts = folder.split(['\\', '/']);
    // On Unix a backslash is a plain character of a name.
    #[cfg(not(windows))]
    let mut parts = folder.split('/');
    parts.rfind(|p| !p.is_empty()).unwrap_or(folder).to_owned()
}

/// A title that names a program and not a piece of work: a shell sets its
/// own path, and Claude Code sets its product name before the session has
/// a name.
fn is_program_name(text: &str) -> bool {
    let lower = text.to_lowercase();
    let b = text.as_bytes();
    let drive_path = b.len() >= 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    drive_path
        || text.starts_with('\\')
        || text.starts_with('/')
        || lower.ends_with(".exe")
        || matches!(
            lower.as_str(),
            "claude" | "claude code" | "pwsh" | "powershell" | "cmd" | "windows powershell"
        )
}

/// One line of plain text: no control, invisible or text-direction
/// character, single spaces, at most [`MAX_TITLE_CHARS`] characters.
fn plain(raw: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in raw.chars() {
        if c.is_control() || pipe::text::is_hidden(c) {
            continue;
        }
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    if out.chars().count() > MAX_TITLE_CHARS {
        let mut cut: String = out.chars().take(MAX_TITLE_CHARS - 1).collect();
        cut.truncate(cut.trim_end().len());
        cut.push('\u{2026}');
        return cut;
    }
    out
}

/// The tab's name for the title `raw` that the program in it set, in the
/// folder `folder`.
pub fn tab_title(raw: &str, folder: &str) -> TabTitle {
    let cleaned = plain(raw);
    let mut chars = cleaned.chars();
    let first = chars.next();
    let (working, rest) = match first {
        Some(c) if is_working_glyph(c) => (true, chars.as_str()),
        Some(c) if is_idle_glyph(c) => (false, chars.as_str()),
        _ => (false, cleaned.as_str()),
    };
    let name = rest.trim();
    if name.is_empty() || is_program_name(name) {
        return TabTitle {
            text: folder_name(folder),
            working,
            named: false,
        };
    }
    TabTitle {
        text: name.to_owned(),
        working,
        named: true,
    }
}

/// The longest name that the person gives a tab, in characters.
pub const MAX_NAME_CHARS: usize = 40;

/// A name that the person gave a tab, and what the tab shows for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Named {
    /// The name as it is kept, or none for a tab with no name of its own.
    pub name: Option<String>,
    /// The name as it shows: masked while broadcast mode is on.
    pub shown: Option<String>,
}

/// The name that the person typed for a tab: one line of plain text by the
/// rule of a title, at most [`MAX_NAME_CHARS`] characters. A name with
/// nothing in it is none, which takes the name off the tab.
pub fn given(raw: &str) -> Option<String> {
    let mut name: String = plain(raw).chars().take(MAX_NAME_CHARS).collect();
    name.truncate(name.trim_end().len());
    (!name.is_empty()).then_some(name)
}

/// True for a name in the form that [`given`] makes.
pub fn given_ok(name: &str) -> bool {
    given(name).as_deref() == Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    const FOLDER: &str = r"C:\Users\me\Projects\my-app";
    #[cfg(not(windows))]
    const FOLDER: &str = "/Users/someone/Projects/my-app";

    fn t(raw: &str) -> TabTitle {
        tab_title(raw, FOLDER)
    }

    #[test]
    fn a_session_title_gives_the_name_and_the_state() {
        // The three shapes seen from Claude Code 2.1.353.
        for (raw, text, working) in [
            ("\u{25D0} Fix the build", "Fix the build", true),
            ("\u{25D1} Fix the build", "Fix the build", true),
            ("\u{2733} Fix the build", "Fix the build", false),
            ("\u{280B} Fix the build", "Fix the build", true),
            ("Fix the build", "Fix the build", false),
        ] {
            assert_eq!(
                t(raw),
                TabTitle {
                    text: text.to_owned(),
                    working,
                    named: true
                },
                "{raw:?}"
            );
        }
    }

    #[test]
    fn a_program_name_falls_back_to_the_folder() {
        for raw in [
            "",
            "   ",
            "\u{2733}",
            "\u{2733} Claude Code",
            "Claude Code",
            "claude",
            r"C:\Program Files\PowerShell\7\pwsh.EXE",
            r"C:\WINDOWS\system32\cmd.exe",
            "pwsh.exe",
            "/usr/bin/bash",
            r"\\server\share\tool",
            "D:/tools/thing",
            "Windows PowerShell",
        ] {
            let got = t(raw);
            assert_eq!(got.text, "my-app", "{raw:?}");
            assert!(!got.named, "{raw:?}");
            assert!(!got.working, "{raw:?}");
        }
    }

    #[test]
    fn a_session_with_no_name_yet_keeps_the_folder_and_shows_the_state() {
        assert_eq!(
            t("\u{25D0} Claude Code"),
            TabTitle {
                text: "my-app".to_owned(),
                working: true,
                named: false
            }
        );
    }

    #[test]
    fn two_tabs_in_one_folder_can_differ() {
        assert_ne!(
            t("\u{25D0} Fix the build").text,
            t("\u{25D0} Write the guide").text
        );
    }

    #[test]
    fn a_title_is_one_line_of_plain_text() {
        for (raw, text) in [
            ("a\nb", "ab"),
            ("a\r\nb", "ab"),
            ("a\tb", "ab"),
            ("a   b", "a b"),
            ("  a b  ", "a b"),
            ("a\u{1b}[31mb", "a[31mb"),
            ("a\u{7}b", "ab"),
            ("a\u{202E}b", "ab"),
            ("a\u{200B}b", "ab"),
            ("\u{FEFF}name", "name"),
            ("<b>bold</b>", "<b>bold</b>"),
            ("Fix the I/O bug", "Fix the I/O bug"),
            (r"Rename a\b to c", r"Rename a\b to c"),
        ] {
            assert_eq!(t(raw).text, text, "{raw:?}");
        }
    }

    #[test]
    fn a_hidden_character_cannot_hide_a_state_glyph_or_a_program_name() {
        assert!(t("\u{200B}\u{25D0} Fix").working);
        assert!(!t("Claude\u{200B} Code").named);
    }

    #[test]
    fn a_long_title_is_cut() {
        let long = "word ".repeat(40);
        let got = t(&long).text;
        assert!(got.chars().count() <= MAX_TITLE_CHARS);
        assert!(got.starts_with("word word"));
        assert!(got.ends_with('\u{2026}'));
        assert!(!got.contains(" \u{2026}"));
        let exact = "a".repeat(MAX_TITLE_CHARS);
        assert_eq!(t(&exact).text, exact);
        let over = "a".repeat(MAX_TITLE_CHARS + 1);
        assert_eq!(t(&over).text.chars().count(), MAX_TITLE_CHARS);
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_name_is_the_last_part_of_a_unix_path() {
        for (folder, name) in [
            ("/Users/you/Projects/app", "app"),
            ("/Users/you/Projects/app/", "app"),
            ("/Users/you//app//", "app"),
            (r"/Users/you/a\b", r"a\b"),
            ("solo", "solo"),
            ("/", "/"),
            ("", ""),
        ] {
            assert_eq!(folder_name(folder), name, "{folder:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_folder_name_is_the_last_part() {
        for (folder, name) in [
            (r"C:\Users\me\Projects\my-app", "my-app"),
            (r"C:\Users\me\Projects\my-app\", "my-app"),
            ("C:/a/b", "b"),
            ("solo", "solo"),
            (r"C:\", "C:"),
            ("", ""),
        ] {
            assert_eq!(folder_name(folder), name, "{folder:?}");
        }
    }

    /// Text with no white space and no comment lines.
    fn code(text: &str) -> String {
        text.lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect()
    }

    #[test]
    fn a_name_from_the_person_is_one_plain_line_of_forty_characters() {
        assert_eq!(given("Build"), Some("Build".to_owned()));
        assert_eq!(given("  My   build \t "), Some("My build".to_owned()));
        // Nothing in it: the tab has no name of its own.
        for raw in ["", " ", "\t\r\n", "\u{200B}\u{202E}", "\u{1b}"] {
            assert_eq!(given(raw), None, "{raw:?}");
        }
        // No control, invisible or text-direction character.
        assert_eq!(given("a\u{1b}[31mb"), Some("a[31mb".to_owned()));
        assert_eq!(given("one\r\ntwo"), Some("onetwo".to_owned()));
        assert_eq!(given("a\u{202E}b\u{200B}c"), Some("abc".to_owned()));
        // Text that a shell would read as code is only a name here.
        let shell_text = "$(calc) `x` %PATH% \"q\"";
        assert_eq!(given(shell_text), Some(shell_text.to_owned()));
        // The length is in characters, and the cut has no mark.
        let long = "n".repeat(MAX_NAME_CHARS + 30);
        assert_eq!(given(&long), Some("n".repeat(MAX_NAME_CHARS)));
        let wide = "\u{e9}".repeat(MAX_NAME_CHARS + 1);
        assert_eq!(given(&wide).unwrap().chars().count(), MAX_NAME_CHARS);
        let cut = format!("{} b", "n".repeat(MAX_NAME_CHARS - 1));
        assert_eq!(given(&cut), Some("n".repeat(MAX_NAME_CHARS - 1)));
        assert_eq!(MAX_NAME_CHARS, 40);
        // The form is stable: a name that was cut is cut to itself.
        for raw in [
            "Build",
            "  My   build ",
            &long,
            &wide,
            &cut,
            "a\u{202E}b",
            shell_text,
        ] {
            let name = given(raw).unwrap();
            assert_eq!(given(&name), Some(name.clone()), "{raw:?}");
            assert!(given_ok(&name), "{raw:?}");
        }
        for bad in ["", " x", "x ", "x  y", "x\ny", "a\u{200B}b", long.as_str()] {
            assert!(!given_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_name_command_cuts_the_name_and_masks_only_what_shows() {
        let main = code(include_str!("main.rs"));
        assert!(main.contains(
            "fntab_name(mode:State<'_,broadcast::Broadcast>,raw:String)->title::Named{\
             letname=title::given(&raw);letshown=name.as_deref().map(|n|mode.display(n));\
             title::Named{name,shown}}"
        ));
        assert!(main.contains("tab_title,tab_name,"));
        assert_eq!(main.matches("title::given(").count(), 1);
        // What the page gets: the two parts by these names.
        let named = Named {
            name: Some("Build".to_owned()),
            shown: Some("Build".to_owned()),
        };
        assert_eq!(
            serde_json::to_string(&named).unwrap(),
            r#"{"name":"Build","shown":"Build"}"#
        );
        // The name is never a line for a shell, and the Lab's side of the
        // program does not reach it.
        for other in [include_str!("agent_link.rs"), include_str!("connected.rs")] {
            assert!(!other.contains("tab_name") && !other.contains("title::given"));
        }
    }

    #[test]
    fn the_page_shows_the_persons_name_over_the_title_and_the_folder() {
        let js = code(include_str!("../ui/main.js"));
        // Rust's answer is what the tab keeps and what it shows.
        assert!(js.contains(
            "functionnameTab(tab,raw,keep){varseq=(tab.nameSeq=(tab.nameSeq||0)+1);\
             invoke(\"tab_name\",{raw:String(raw)}).then(function(n){\
             if(tab.closed||seq!==tab.nameSeq)return;tab.name=n.name;tab.nameShown=n.shown;\
             drawTab(tab);if(keep)keepTabs();},function(){});}"
        ));
        assert_eq!(js.matches("\"tab_name\"").count(), 1);
        // The fourth: an agent tab starts with the name that the person
        // gave it (`agent_tab.rs`).
        assert!(js.contains("tab.agent=agent;tab.name=agent;nameTab(tab,agent,false);"));
        assert_eq!(js.matches("tab.name=").count(), 4);
        assert_eq!(
            js.matches("tab.nameShown=").count() - js.matches("tab.nameShown==").count(),
            1
        );
        // The name stands first: in the tab, in its tooltip and for a
        // screen reader. The program's title and the folder come after it.
        assert!(js.contains(
            "varown=tab.nameShown||null;\
             varname=own||(t?t.text:tab.folderName===undefined?tab.titleEl.textContent:tab.folderName);"
        ));
        assert!(js.contains("if(own)where=own+\"\\u00b7\"+where;tab.titleEl.textContent=name;"));
        assert!(js.contains("tab.tabEl.setAttribute(\"aria-label\",name+state);"));
        // The folder does not take the name's place when it is drawn again.
        assert!(js.contains(
            "tab.folderName=name;if(tab.titleSeq===0&&!tab.nameShown){tab.titleEl.textContent=name;"
        ));
        // A change of broadcast mode asks again how the name shows.
        assert!(js.contains(
            "if(tab.rawTitle!==undefined)retitle(tab);if(tab.name)nameTab(tab,tab.name,false);"
        ));
        // The field: Enter or a click elsewhere takes the name, Escape
        // leaves it, and the tab's own keys stay in the field. A name that
        // broadcast mode masks never stands in the field.
        assert!(js.contains(&format!(
            "functionrenameTab(tab){{if(tab.closed||tab.nameEl)return;\
             varbefore=tab.name&&tab.nameShown===tab.name?tab.name:\"\";\
             varfield=document.createElement(\"input\");field.type=\"text\";\
             field.className=\"tab-name\";field.maxLength={MAX_NAME_CHARS};field.spellcheck=false;\
             field.value=before;"
        )));
        assert!(js.contains(
            "varend=function(take){if(tab.nameEl!==field)return;tab.nameEl=null;\
             if(field.parentNode)field.parentNode.removeChild(field);tab.titleEl.hidden=false;\
             if(take&&field.value!==before)nameTab(tab,field.value,true);"
        ));
        assert!(js.contains(
            "field.addEventListener(\"keydown\",function(e){if(e.key===\"Enter\")end(true);\
             elseif(e.key===\"Escape\")end(false);elsereturn;e.preventDefault();e.stopPropagation();});\
             field.addEventListener(\"blur\",function(){end(true);});"
        ));
        assert!(js.contains(
            "[\"pointerdown\",\"mousedown\",\"click\",\"dblclick\"].forEach(function(name){\
             field.addEventListener(name,function(e){e.stopPropagation();});});"
        ));
        // Only the field's own text becomes a name: no title of a program
        // and no text of the screen.
        // The name of an agent tab is the text of its own field, which
        // Rust checked (`agent_tab.rs`).
        assert_eq!(js.matches("nameTab(tab,agent,false)").count(), 1);
        assert_eq!(js.matches("nameTab(tab,").count(), 6);
        assert_eq!(js.matches("nameTab(tab,field.value,true)").count(), 1);
        assert_eq!(js.matches("nameTab(tab,tab.name,false)").count(), 3);
        // The Stage's page has no part in it.
        assert!(!include_str!("../ui/stage.js").contains("tab_name"));
        let css = code(include_str!("../ui/style.css"));
        assert!(css.contains(".tab.tab-name{flex:11auto;min-width:0;width:100%;height:20px;"));
        assert!(css.contains(".tab.tab-title[hidden]{display:none;}"));
    }
}
