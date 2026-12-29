//! The mono face of the window: JetBrains Mono, bundled.
//!
//! JetBrains Mono is first in the window's lists of mono faces, but a
//! machine shows it only where it is installed. On every other machine a
//! tab drew in a face of the system. `ui/vendor/` now holds four files of
//! JetBrains Mono 2.304 (regular, bold, italic, bold italic; SIL Open Font
//! License 1.1; the files of the release, unchanged and pinned in
//! `vendor.rs`). Four `@font-face` rules in `ui/style.css` give them the
//! font's own name, so they win over an installed copy and every machine
//! shows the same face. The page's content policy does not change: the
//! files come from the app itself.
//!
//! Two things follow from a bundled face, and the tests hold both.
//!
//! A tab takes its cell size from the face that it finds when it opens,
//! and the GPU renderer draws with a bundled face only once it is loaded.
//! So `ui/main.js` loads the faces at start and the first tab waits for
//! them, for 1.5 s at most. A tab that opened before they came measures its
//! cell again.
//!
//! The face can join characters into one sign (a ligature). The window
//! draws none: a tab cannot join them, and the approval bar and the address
//! question must show each character as it is. The one exception is the
//! code of a rendered Markdown file, which is for reading.
//!
//! This module holds no code. `letters.rs` holds the tests of the second
//! bundled face, and `display.rs` those of the display face.

#[cfg(test)]
mod tests {
    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    const FILES: [(&str, &str, &str); 4] = [
        ("JetBrainsMono-Regular.woff2", "400", "normal"),
        ("JetBrainsMono-Bold.woff2", "700", "normal"),
        ("JetBrainsMono-Italic.woff2", "400", "italic"),
        ("JetBrainsMono-BoldItalic.woff2", "700", "italic"),
    ];

    /// Each weight and style that a tab can ask for has a file of its own,
    /// so the system makes no bold or italic by itself.
    #[test]
    fn the_four_faces_have_one_rule_each_under_the_font_s_own_name() {
        let css = include_str!("../ui/style.css");
        for (file, weight, style) in FILES {
            let rule = format!(
                "@font-face {{ font-family: \"JetBrains Mono\"; src: url(\"vendor/{file}\") format(\"woff2\"); font-weight: {weight}; font-style: {style}; font-display: block; }}"
            );
            assert_eq!(
                css.lines().filter(|l| l.trim() == rule).count(),
                1,
                "{file}"
            );
        }
        assert_eq!(
            css.matches("@font-face { font-family: \"JetBrains Mono\";")
                .count(),
            4
        );
    }

    /// Six font files in all (four of the mono face, the display face and
    /// the styled letters), each from the app's own folder, and no address.
    #[test]
    fn every_font_file_comes_from_the_app() {
        let css = include_str!("../ui/style.css");
        assert_eq!(css.matches("@font-face").count(), 6);
        assert_eq!(css.matches("url(").count(), 6);
        for part in css.split("url(").skip(1) {
            let name = part.split(')').next().unwrap();
            assert!(
                name.starts_with("\"vendor/") && name.ends_with(".woff2\""),
                "{name}"
            );
            assert!(!name.contains("..") && !name.contains(':'), "{name}");
        }
        assert!(!css.contains("http:") && !css.contains("https:") && !css.contains("@import"));
        // The content policy has no word for fonts: the default covers the
        // app's own files only.
        let conf = include_str!("../tauri.conf.json");
        assert!(conf.contains("default-src 'self';"));
        assert!(!conf.contains("font-src"));
    }

    /// The window's two lists of mono faces name the bundled one, with the
    /// faces of the system after it.
    #[test]
    fn the_lists_of_faces_name_the_bundled_one() {
        let css = include_str!("../ui/style.css");
        assert!(css
            .contains("--font-mono: \"JetBrains Mono\", \"Cascadia Mono\", Consolas, monospace;"));
        let js = include_str!("../ui/main.js");
        assert!(js.contains(
            "fontFamily: '\"Styled Letters\", \"JetBrains Mono\", \"Cascadia Mono\", Consolas, monospace',"
        ));
    }

    /// No ligature in the window, but for the code of a rendered Markdown
    /// file. The rule is on every element: a text box does not inherit
    /// it. The editor's own sheet turns ligatures on for a line, so that
    /// rule is overridden by name.
    #[test]
    fn the_window_draws_no_ligature_outside_rendered_code() {
        let css = include_str!("../ui/style.css");
        assert!(css.contains("\n* { font-variant-ligatures: none; }"));
        assert!(css.contains(
            "\n.cm-s-626.CodeMirror pre.CodeMirror-line, .cm-s-626.CodeMirror pre.CodeMirror-line-like { font-variant-ligatures: none; }"
        ));
        assert_eq!(css.matches("font-variant-ligatures").count(), 3);
        assert!(!css.contains("font-feature-settings"));
        // The one rule that turns them on, and the one selector it has. A
        // wider selector would reach the address beside a link, a
        // diagram's source, the approval bar or the address question.
        assert_eq!(
            css.lines()
                .filter(|l| l.contains("font-variant-ligatures") && !l.contains(": none;"))
                .collect::<Vec<_>>(),
            [".md code { font-variant-ligatures: normal; }"]
        );
        // It comes after the rule for every element, and it names a class,
        // so it wins.
        let every = css.find("\n* { font-variant-ligatures: none; }").unwrap();
        let code = css
            .find("\n.md code { font-variant-ligatures: normal; }")
            .unwrap();
        assert!(every < code);
        // The renderer puts nothing inside a code element, so no child
        // falls back to the rule for every element.
        let renderer = include_str!("../../../crates/mdrender/src/lib.rs");
        assert_eq!(renderer.matches("<code").count(), 1);
        assert!(renderer.contains("<pre data-line=\\\"{line}\\\"><code>"));
        // The reason for the second rule. If the editor's sheet drops its
        // own, this fails and the override can go.
        let editor = include_str!("../ui/vendor/codemirror.css");
        assert!(editor.contains("font-variant-ligatures: contextual;"));
        // No other sheet of the window sets it.
        let tab = include_str!("../ui/vendor/xterm.css");
        assert!(!tab.contains("ligatures"));
    }

    /// The faces load at start, each weight and style by name. A face that
    /// does not load stops nothing.
    #[test]
    fn the_faces_load_at_start() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains(
            "varFACES=[['14px\"JetBrainsMono\"',\"M\"],['bold14px\"JetBrainsMono\"',\"M\"],['italic14px\"JetBrainsMono\"',\"M\"],['italicbold14px\"JetBrainsMono\"',\"M\"],['14px\"StyledLetters\"',\"\\ud835\\udc00\"],];"
        ));
        assert!(js.contains(
            "functionloadFaces(){if(!document.fonts||!document.fonts.load)returnPromise.resolve();returnPromise.all(FACES.map(function(face){returndocument.fonts.load(face[0],face[1]).then(null,function(){"
        ));
        assert!(js.contains("varfaces=loadFaces();faces.then(facesCame);"));
    }

    /// A tab measures its cell when it opens, so the first tab opens after
    /// the faces, but never more than 1.5 s late.
    #[test]
    fn the_first_tab_waits_for_the_faces_but_not_for_long() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains(
            "varfacesOrLate=Promise.race([faces,newPromise(function(go){setTimeout(go,1500);}),]);Promise.all([invoke(\"pty_shells\"),invoke(\"startup_info\"),facesOrLate,platformReady,claimed,]).then(function(r){populateShells(r[0]);varinfo=r[1];"
        ));
        // The one place where the first tab opens.
        assert_eq!(js.matches("invoke(\"startup_info\")").count(), 1);
    }

    /// A tab that opened before the faces came has the cell of another
    /// face and glyphs of another face. It measures again, draws again and
    /// tells its shell the new size.
    #[test]
    fn a_tab_that_opened_early_measures_its_cell_again() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(
            js.contains("functionfacesCame(){tabs.forEach(function(tab){if(tab.closed)return;try{")
        );
        assert!(js.contains(
            "varlist=tab.term.options.fontFamily;tab.term.options.fontFamily=\"monospace\";tab.term.options.fontFamily=list;tab.term.clearTextureAtlas();tab.term.refresh(0,tab.term.rows-1);}catch(e){"
        ));
        assert!(js.contains("}refit(tab);});}varfaces=loadFaces();"));
    }

    /// The font's license goes with it. It reserves no font name.
    #[test]
    fn the_license_of_the_face_is_bundled() {
        let text = include_str!("../ui/vendor/JetBrainsMono-LICENSE.txt");
        assert!(text.starts_with("Copyright 2020 The JetBrains Mono Project Authors"));
        assert!(text.contains("SIL OPEN FONT LICENSE Version 1.1"));
        assert!(!text.contains("with Reserved Font Name"));
        let readme = include_str!("../ui/vendor/README.md");
        assert!(readme.contains("JetBrainsMono-LICENSE.txt"));
    }
}
