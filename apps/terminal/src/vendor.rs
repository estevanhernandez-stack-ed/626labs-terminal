//! Pins the vendored files. A changed byte fails the test.

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};
    use std::fs;
    use std::path::Path;

    const PINS: [(&str, &str); 6] = [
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
