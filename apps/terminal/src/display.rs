//! The display face of the window: Space Grotesk, bundled.
//!
//! Space Grotesk is first in the window's list of display faces: the
//! title, the tabs, the buttons and the words of a rendered Markdown file.
//! A machine showed it only where it was installed, and every other
//! machine showed Segoe UI. `ui/vendor/SpaceGrotesk-wght.woff2` is the
//! variable file of Space Grotesk 2.0.0 (SIL Open Font License 1.1; the
//! file of the release, unchanged and pinned in `vendor.rs`). The release
//! names it `SpaceGrotesk[wght].woff2`; the name here has no bracket,
//! because a bracket is a pattern sign in `.gitattributes`.
//!
//! One file holds every weight from 300 to 700, so the window's 600 is a
//! real weight and not a bold made by the system. The static files of the
//! release have no 600. The face has no italic: the window slants it.
//!
//! No tab waits for this face. A tab takes its cell size from the mono
//! face only (`faces.rs`).
//!
//! This module holds no code.

#[cfg(test)]
mod tests {
    /// One rule, under the font's own name, so the bundled file wins over
    /// an installed copy. Its weight range is the one of the file.
    #[test]
    fn the_display_face_has_one_rule_under_the_font_s_own_name() {
        let css = include_str!("../ui/style.css");
        let rule = "@font-face { font-family: \"Space Grotesk\"; src: url(\"vendor/SpaceGrotesk-wght.woff2\") format(\"woff2\"); font-weight: 300 700; font-style: normal; font-display: block; }";
        assert_eq!(css.lines().filter(|l| l.trim() == rule).count(), 1);
        assert_eq!(
            css.matches("@font-face { font-family: \"Space Grotesk\";")
                .count(),
            1
        );
        assert_eq!(css.matches("SpaceGrotesk").count(), 1);
    }

    /// The list of display faces names the bundled one first, with the
    /// faces of the system after it.
    #[test]
    fn the_list_of_display_faces_names_the_bundled_one() {
        let css = include_str!("../ui/style.css");
        assert!(
            css.contains("--font-display: \"Space Grotesk\", \"Segoe UI\", system-ui, sans-serif;")
        );
        assert_eq!(css.matches("--font-display:").count(), 1);
    }

    /// Every weight that the style sheet asks for is in the file's range,
    /// so the system makes no bold by itself.
    #[test]
    fn every_weight_in_the_sheet_is_in_the_file() {
        let css = include_str!("../ui/style.css");
        let mut seen = 0;
        for part in css.split("font-weight:").skip(1) {
            let value = part.split([';', '}']).next().unwrap().trim();
            if value == "300 700" {
                continue;
            }
            let weight: u32 = match value {
                "normal" => 400,
                "bold" => 700,
                number => number
                    .parse()
                    .unwrap_or_else(|_| panic!("font-weight: {value}")),
            };
            assert!((300..=700).contains(&weight), "font-weight: {value}");
            seen += 1;
        }
        assert!(seen > 0);
    }

    /// The tab does not wait for this face, and no script names it.
    #[test]
    fn no_tab_waits_for_the_display_face() {
        let js = include_str!("../ui/main.js");
        assert!(!js.contains("Space Grotesk"));
    }

    /// The font's license goes with it. It reserves no font name, so the
    /// file may have another file name.
    #[test]
    fn the_license_of_the_display_face_is_bundled() {
        let text = include_str!("../ui/vendor/SpaceGrotesk-LICENSE.txt");
        assert!(text.starts_with("Copyright 2020 The Space Grotesk Project Authors"));
        assert!(text.contains("SIL OPEN FONT LICENSE Version 1.1"));
        assert!(!text.contains("with Reserved Font Name"));
        let readme = include_str!("../ui/vendor/README.md");
        assert!(readme.contains("SpaceGrotesk-LICENSE.txt"));
    }
}
