//! The one face that the Terminal bundles: letters that a program styles
//! by code point.
//!
//! A program can write "bold", "script" or "small capitals" with no
//! escape sequence at all: Unicode has whole alphabets in those styles
//! (the Mathematical Alphanumeric Symbols, with their holes in the
//! Letterlike block, and the small capitals of the phonetic blocks). The
//! `now-playing` mod does this for a song's title. The mono faces of
//! Windows hold almost none of these letters, so the system draws them from
//! a proportional face that does not fit a cell: the letters come out
//! cramped, cut and unevenly spaced.
//!
//! `ui/vendor/JuliaMono-Regular.woff2` (JuliaMono 0.63.2, SIL Open Font
//! License 1.1, the file of the release, unchanged and pinned in
//! `vendor.rs`) holds them all at one cell width. A `@font-face` rule in
//! `ui/style.css` names it "Styled Letters" and gives it those letters
//! only, by `unicode-range`. It is first in a tab's font list, so every
//! other character keeps the tab's own face. The page's content policy
//! does not change: the file comes from the app itself.
//!
//! This module holds no code. Its tests pin the rule and the page's use
//! of it.

#[cfg(test)]
mod tests {
    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    /// The `unicode-range` of the rule, as inclusive ranges.
    fn ranges() -> Vec<(u32, u32)> {
        let css = include_str!("../ui/style.css");
        let rule = css
            .lines()
            .find(|l| l.starts_with("@font-face"))
            .expect("the rule");
        let list = rule
            .split("unicode-range:")
            .nth(1)
            .expect("a range")
            .split(';')
            .next()
            .unwrap();
        list.split(',')
            .map(|part| {
                let part = part.trim().strip_prefix("U+").expect("U+");
                let mut ends = part.split('-');
                let first = u32::from_str_radix(ends.next().unwrap(), 16).expect("hex");
                let last = ends
                    .next()
                    .map_or(first, |e| u32::from_str_radix(e, 16).expect("hex"));
                assert!(ends.next().is_none() && first <= last, "{part}");
                (first, last)
            })
            .collect()
    }

    fn held(c: char) -> bool {
        ranges()
            .iter()
            .any(|(first, last)| (*first..=*last).contains(&(c as u32)))
    }

    // The tables of the `now-playing` mod (hooks/theme.ts, 0.2.0).
    const BLOCKS: [(&str, u32, u32, u32); 8] = [
        ("bold", 0x1d400, 0x1d41a, 0x1d7ce),
        ("italic", 0x1d434, 0x1d44e, 0),
        ("bolditalic", 0x1d468, 0x1d482, 0),
        ("sans", 0x1d5d4, 0x1d5ee, 0x1d7ec),
        ("mono", 0x1d670, 0x1d68a, 0x1d7f6),
        ("double", 0x1d538, 0x1d552, 0x1d7d8),
        ("script", 0x1d49c, 0x1d4b6, 0),
        ("fraktur", 0x1d504, 0x1d51e, 0),
    ];
    const HOLES: &str = "ℎℂℍℕℙℚℝℤℬℰℱℋℐℒℳℛℯℊℴℭℌℑℜℨ";
    const SMALL_CAPS: &str = "ᴀʙᴄᴅᴇꜰɢʜɪᴊᴋʟᴍɴᴏᴘʀꜱᴛᴜᴠᴡʏᴢ";

    #[test]
    fn the_face_gets_every_letter_that_the_mod_can_write() {
        for (name, upper, lower, digit) in BLOCKS {
            for i in 0..26 {
                for start in [upper, lower] {
                    let c = char::from_u32(start + i).unwrap();
                    assert!(held(c), "{name} U+{:X}", start + i);
                }
            }
            if digit != 0 {
                for i in 0..10 {
                    assert!(held(char::from_u32(digit + i).unwrap()), "{name} digit {i}");
                }
            }
        }
        for c in HOLES.chars().chain(SMALL_CAPS.chars()) {
            assert!(held(c), "U+{:X}", c as u32);
        }
    }

    /// The face takes no plain letter, digit, sign, box or block character,
    /// and no character that can be an emoji.
    #[test]
    fn every_other_character_keeps_the_tab_s_own_face() {
        let keep = "AZaz09 |─━█▚●♪❚✦✧→≠ǫ\u{2116}\u{2122}\u{2139}\u{2705}\u{2728}\u{2764}\u{25B6}\u{1F3B5}\u{1F3AC}\u{1F7E2}";
        for c in keep.chars() {
            assert!(!held(c), "U+{:X}", c as u32);
        }
        // Nothing below the phonetic letters, and nothing in a plane that
        // holds emoji.
        for (first, last) in ranges() {
            assert!(first >= 0x250, "U+{first:X}");
            assert!(last <= 0x1D7FF, "U+{last:X}");
            assert!(!(first..=last).contains(&0xFE0F));
        }
    }

    /// One bundled face, from the app's own files, and no address.
    #[test]
    fn the_rule_names_the_bundled_file_and_nothing_else() {
        let css = include_str!("../ui/style.css");
        assert_eq!(css.matches("@font-face").count(), 1);
        assert_eq!(css.matches("url(").count(), 1);
        assert!(css.contains(
            "@font-face { font-family: \"Styled Letters\"; src: url(\"vendor/JuliaMono-Regular.woff2\") format(\"woff2\"); font-weight: 400; font-style: normal; font-display: block; unicode-range: "
        ));
        assert!(!css.contains("http:") && !css.contains("https:") && !css.contains("@import"));
        // The content policy has no word for fonts: the default covers the
        // app's own files only.
        let conf = include_str!("../tauri.conf.json");
        assert!(conf.contains("default-src 'self';"));
        assert!(!conf.contains("font-src"));
    }

    /// The face is first in a tab's list, before the tab's own faces.
    #[test]
    fn a_tab_asks_for_the_face_first() {
        let js = include_str!("../ui/main.js");
        assert!(js.contains(
            "fontFamily: '\"Styled Letters\", \"JetBrains Mono\", \"Cascadia Mono\", Consolas, monospace',"
        ));
        assert_eq!(js.matches("fontFamily:").count(), 1);
    }

    /// The GPU renderer keeps each glyph that it drew. A tab that drew a
    /// styled letter before the face was loaded draws it again.
    #[test]
    fn the_face_loads_at_start_and_open_tabs_draw_again() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains(
            "document.fonts.load('14px\"StyledLetters\"',\"\\ud835\\udc00\").then(function(){tabs.forEach(function(tab){if(tab.closed)return;try{tab.term.clearTextureAtlas();tab.term.refresh(0,tab.term.rows-1);}catch(e){"
        ));
        assert!(js.contains("}loadLetters();Promise.all([invoke(\"pty_shells\"),"));
    }

    /// The font's license goes with it, and it names the font's own name.
    #[test]
    fn the_license_of_the_face_is_bundled() {
        let text = include_str!("../ui/vendor/JuliaMono-LICENSE.txt");
        assert!(text.contains("with Reserved Font Name JuliaMono."));
        assert!(text.contains("SIL OPEN FONT LICENSE Version 1.1"));
        let readme = include_str!("../ui/vendor/README.md");
        assert!(readme.contains("JuliaMono-LICENSE.txt"));
    }
}
