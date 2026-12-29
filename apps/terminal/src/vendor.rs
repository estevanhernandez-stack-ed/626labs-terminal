//! Pins the vendored files. A changed byte fails the test.

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};
    use std::fs;
    use std::path::Path;

    const PINS: [(&str, &str); 17] = [
        // @xterm/xterm 6.0.0, and the addons that came out with it.
        (
            "xterm.js",
            "14903579ff54664cd72f8e8699e6961a6272c21863ec1c3b118cdc8af5d4a972",
        ),
        (
            "xterm.css",
            "854a7c0fb70e8b1a083c16797ab827299fb18744f5ad34f227b48337e33293c6",
        ),
        (
            "addon-fit.js",
            "ba3ea256ce0620a0992a197d6c9baea64823fc93d8da07a9e366ca9943c18527",
        ),
        // The GPU renderer of a tab (gpu.js): @xterm/addon-webgl 0.19.0.
        (
            "addon-webgl.js",
            "b85f8d4b3e9756bebb757e3fe47134d70f03ea3d6b187624426d2e2b65dec06c",
        ),
        // The Unicode 11 widths of a tab (main.js): @xterm/addon-unicode11 0.9.0.
        (
            "addon-unicode11.js",
            "72353b5178e1a7382716df1cfedf8ab070eea655d38995bb9f4f284fe56e2f2b",
        ),
        // The grapheme widths of a tab on the newer console host (main.js):
        // @xterm/addon-unicode-graphemes 0.4.0.
        (
            "addon-unicode-graphemes.js",
            "8e7f926f4def5733a190b80cff5cbaa550404e143b0750962f7d756138203cb8",
        ),
        // The pictures of a tab on the newer console host (main.js):
        // @xterm/addon-image 0.9.0.
        (
            "addon-image.js",
            "1f28c132c9c43e7d649d49e5acddad63660291296855bed59511e60a0558b61e",
        ),
        // The mono face of the window (faces.rs): JetBrains Mono 2.304, the
        // files of the release.
        (
            "JetBrainsMono-Regular.woff2",
            "a9cb1cd82332b23a47e3a1239d25d13c86d16c4220695e34b243effa999f45f2",
        ),
        (
            "JetBrainsMono-Bold.woff2",
            "c503cc5ec5f8b2c7666b7ecda1adf44bd45f2e6579b2eba0fc292150416588a2",
        ),
        (
            "JetBrainsMono-Italic.woff2",
            "cb6a1b246318ed3885d7dffa14a2609297fe80e9b8e500bea33b52fa312a36a4",
        ),
        (
            "JetBrainsMono-BoldItalic.woff2",
            "3a013466c0eee979fb9d42c2d7a8887cd3645dc8b897cfc5b71781cf982efc5a",
        ),
        // The face for letters styled by code point (letters.rs):
        // JuliaMono 0.63.2, the file of the release.
        (
            "JuliaMono-Regular.woff2",
            "cd371c92e94978a6888b71e89a4b57f443604ad63595150511ceb7d5c354b857",
        ),
        // The display face of the window (display.rs): Space Grotesk 2.0.0,
        // the variable file of the release under a name with no bracket.
        (
            "SpaceGrotesk-wght.woff2",
            "8e085aa438094f11487a836652edd5c054fa6a96f63fc7c282105ee3a4b08c07",
        ),
        // The code editor of the Markdown panel (code.js): CodeMirror 5.65.21.
        (
            "codemirror.js",
            "e98aac5ffa07bae58acd4ff07c4293059f8921c0ae0eba506929d8c6f41c9288",
        ),
        (
            "codemirror.css",
            "eb494ea972d2661ef86f7f6ac656dd6786d721e49c9c1b46e1eb967e4b6f9bf3",
        ),
        // @xterm/addon-serialize 0.14.0: the screen of a tab that moves.
        (
            "addon-serialize.js",
            "65d8dd7c2b3b37a77f583ea5e0d14a23bbcc846e4ae0d6bb534ae12a380aea0d",
        ),
        (
            "codemirror-markdown.js",
            "8fe7b11848f79cc9119b2a239f38a00944f6f2bb764a00bc837ecf8d34cf7690",
        ),
    ];

    #[test]
    fn the_vendored_files_are_the_pinned_ones() {
        for (name, want) in PINS {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("ui/vendor")
                .join(name);
            let bytes = fs::read(&path).unwrap_or_else(|_| panic!("ui/vendor/{name} is bundled"));
            let hex: String = Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert_eq!(hex, want, "ui/vendor/{name} changed");
        }
    }

    /// xterm.js 6 scrolls in an element of its own. The old viewport
    /// element is still in the page, with a native scroll bar and a black
    /// ground, and both showed under the last row of a tab.
    #[test]
    fn the_old_viewport_element_shows_nothing() {
        let css = include_str!("../ui/style.css");
        assert!(css.contains(
            "#term .xterm .xterm-viewport { overflow-y: hidden; background-color: transparent; }"
        ));
        // The rule it replaced styled a scroll bar that is no longer drawn.
        assert!(!css.contains("#term .xterm-viewport { color-scheme: dark; }"));
    }

    /// Git changes no line ending in a pinned file, so the hash holds on
    /// every checkout, and each file has its row in the README's table.
    #[test]
    fn every_pinned_file_is_kept_byte_for_byte_and_listed() {
        let attributes = include_str!("../../../.gitattributes");
        let readme = include_str!("../ui/vendor/README.md");
        let names = PINS.iter().map(|(name, _)| *name).chain(["mermaid.min.js"]);
        for name in names {
            let rule = format!("apps/terminal/ui/vendor/{name} -text");
            assert_eq!(
                attributes.lines().filter(|l| l.trim() == rule).count(),
                1,
                "{rule}"
            );
            let cell = format!("`{name}`");
            assert!(
                readme
                    .lines()
                    .any(|l| l.starts_with("| ") && l.contains(&cell)),
                "README: no table row for {name}"
            );
        }
    }

    /// The same file as the Agent's, held to the one shared value.
    #[test]
    fn the_vendored_mermaid_is_the_pinned_one() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/vendor/mermaid.min.js");
        let bytes = fs::read(&path).expect("ui/vendor/mermaid.min.js is bundled");
        let hex: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            hex,
            mdrender::MERMAID_SHA256,
            "ui/vendor/mermaid.min.js changed"
        );
    }
}
