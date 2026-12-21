//! Pins how a tab counts the width of a character (`wideEmoji` in
//! `ui/main.js`, the xterm.js Unicode 11 addon). An emoji is two cells
//! wide, as the Windows console host counts it. With the Unicode 6 widths
//! of xterm.js alone it was one cell: the picture was cut, and the text
//! after it stood one cell to the left.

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
        assert_eq!(js.matches("activeVersion").count(), 1);
    }

    /// xterm.js gives `term.unicode` only with this option. The option
    /// opens five calls of xterm.js, and the window uses this one alone.
    #[test]
    fn the_option_for_the_widths_opens_nothing_else_in_use() {
        let js = packed(include_str!("../ui/main.js"));
        assert_eq!(js.matches("allowProposedApi:true,").count(), 1);
        assert_eq!(js.matches("term.unicode").count(), 2);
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
