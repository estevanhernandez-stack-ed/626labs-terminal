//! Pins how a tab counts the width of a character (`wideEmoji` in
//! `ui/main.js`, the xterm.js Unicode 11 addon). An emoji is two cells
//! wide, as the Windows console host counts it. With the Unicode 6 widths
//! of xterm.js alone it was one cell: the picture was cut, and the text
//! after it stood one cell to the left.
//!
//! On Microsoft's newer console host (host.rs) a tab counts by grapheme
//! (`widthsFor`, the grapheme addon), because that host does. The page
//! learns the host with the tab's number, before it writes any output.

#[cfg(test)]
mod tests {
    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    /// The addon loads after xterm.js and before the tab code, once.
    #[test]
    fn the_page_loads_the_widths_before_the_tab_code() {
        let page = include_str!("../ui/index.html");
        let at = |src: &str| {
            let tag = format!("<script src=\"{src}\"></script>");
            assert_eq!(page.matches(&tag).count(), 1, "{src}");
            page.find(&tag).unwrap()
        };
        assert!(at("vendor/xterm.js") < at("vendor/addon-unicode11.js"));
        assert!(at("vendor/addon-unicode11.js") < at("main.js"));
        assert!(at("vendor/xterm.js") < at("vendor/addon-unicode-graphemes.js"));
        assert!(at("vendor/addon-unicode-graphemes.js") < at("main.js"));
    }

    /// Each tab gets the widths before its terminal is in the page, so no
    /// character is counted the old way. A failure leaves the old widths
    /// and a tab that works.
    #[test]
    fn a_tab_counts_by_unicode_11_from_its_first_character() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains(
            "functionwideEmoji(term){try{term.loadAddon(newwindow.Unicode11Addon.Unicode11Addon());term.unicode.activeVersion=\"11\";}catch(e){"
        ));
        assert!(js.contains("term.loadAddon(fit);wideEmoji(term);"));
        assert_eq!(js.matches("wideEmoji(").count(), 2);
        let made = js.find("wideEmoji(term);").unwrap();
        assert!(made < js.find("term.open(host);").unwrap());
        assert_eq!(js.matches("activeVersion").count(), 2);
    }

    /// The widths follow the host that runs the tab's console. The page
    /// sets them when it learns the tab's number, and only then writes
    /// the output that waited, so no character is counted the other way.
    #[test]
    fn a_tab_on_the_newer_host_counts_by_grapheme_before_its_first_output() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains(
            "if(host===\"new\"){try{term.loadAddon(newwindow.UnicodeGraphemesAddon.UnicodeGraphemesAddon());term.unicode.activeVersion=\"15-graphemes\";return;}catch(e){"
        ));
        // One definition and two calls: a tab the page starts, and a tab
        // that Rust started.
        assert_eq!(js.matches("widthsFor(").count(), 3);
        assert!(js.contains("tab.id=adopt;widthsFor(term,opts.host);"));
        let started = js.find("widthsFor(term,res.host);").unwrap();
        let written = js[started..].find("term.write(p.data);").unwrap();
        assert!(written > 0);
        // Both places that open a tab Rust started pass the host on.
        assert_eq!(js.matches("host:p.host").count(), 1);
        assert_eq!(js.matches("host:res.host").count(), 1);
    }

    /// Any other host, or a failed load: the Unicode 11 widths stay, and
    /// the window says so once. It never falls back without a word.
    #[test]
    fn the_window_says_once_when_a_tab_is_not_on_the_newer_host() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains("if(hostTold)return;hostTold=true;showNotice(why);}"));
        assert_eq!(js.matches("hostTold=true").count(), 1);
    }

    /// A program can ask for the size of the text area in cells. No other
    /// window report or window command is turned on.
    #[test]
    fn a_tab_answers_the_text_area_question_and_no_other_window_question() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains("windowOptions:{getWinSizeChars:true},"));
        assert_eq!(js.matches("windowOptions").count(), 1);
    }

    /// xterm.js gives `term.unicode` only with this option. The option
    /// opens five calls of xterm.js, and the window uses this one alone.
    #[test]
    fn the_option_for_the_widths_opens_nothing_else_in_use() {
        let js = packed(include_str!("../ui/main.js"));
        assert_eq!(js.matches("allowProposedApi:true,").count(), 1);
        assert_eq!(js.matches("term.unicode").count(), 3);
        for call in [
            ".markers",
            "registerCharacterJoiner",
            "deregisterCharacterJoiner",
            "registerDecoration",
        ] {
            assert!(!js.contains(call), "{call}");
        }
    }
}
