//! Pins the vendored files. A changed byte fails the test.

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};
    use std::fs;
    use std::path::Path;

    const PINS: [(&str, &str); 8] = [
        (
            "xterm.js",
            "1f991ac3b4b283ebf96e60ae23a00a52765dd3a2e46fa6fdda9f1aab032f7495",
        ),
        (
            "xterm.css",
            "ba8e6985669488981ccf40c0cefe3aba80722cb6c92de7ad628b0bd717faf2b6",
        ),
        (
            "addon-fit.js",
            "bdaefa370b1bfc42ee88d46fe6072400902a4d4b2d45cd93438dda9b23c97089",
        ),
        // The GPU renderer of a tab (gpu.js): @xterm/addon-webgl 0.18.0.
        (
            "addon-webgl.js",
            "9ffa9ac3ff6d47d4e6216ed1972ca8e0b5336cef744f50ebdc3f67b0ed727cdb",
        ),
        // The Unicode 11 widths of a tab (main.js): @xterm/addon-unicode11 0.8.0.
        (
            "addon-unicode11.js",
            "b0c3be540a9984713aea996966c24ed1a639d11f60d44986b22661e3a8a148d0",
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
