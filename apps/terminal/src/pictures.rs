//! Pins how a tab draws pictures (`pictures` in `ui/main.js`, the xterm.js
//! image addon): Sixel, and the inline image of iTerm2 (OSC 1337; PNG, JPEG
//! or GIF by its first bytes). A picture is the bytes that the program in
//! the tab wrote. The page asks for no file and saves none.
//!
//! Only a tab on Microsoft's newer console host gets pictures (host.rs).
//! Windows's own host passes part of a picture on and then writes the next
//! lines over it.
//!
//! The Sixel decoder is WebAssembly, so the page's content policy allows
//! WebAssembly to compile (`'wasm-unsafe-eval'`). It allows no `eval` of
//! script, and scripts still come from the app's own files alone. What a
//! tab or a Markdown file shows cannot run script, so it cannot reach
//! WebAssembly either.

#[cfg(test)]
mod tests {
    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    /// The addon loads after xterm.js and before the tab code, once.
    #[test]
    fn the_page_loads_the_picture_code_before_the_tab_code() {
        let page = include_str!("../ui/index.html");
        let at = |src: &str| {
            let tag = format!("<script src=\"{src}\"></script>");
            assert_eq!(page.matches(&tag).count(), 1, "{src}");
            page.find(&tag).unwrap()
        };
        assert!(at("vendor/xterm.js") < at("vendor/addon-image.js"));
        assert!(at("vendor/addon-image.js") < at("main.js"));
    }

    /// The host is known when the page learns the tab's number. Pictures
    /// start then, before the output that waited is written, and never on
    /// another host. A failure leaves a tab that shows text.
    #[test]
    fn a_tab_draws_pictures_on_the_newer_host_only() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains(
            "functionpictures(term,host){if(host!==\"new\"&&host!==\"unix\")return;try{term.loadAddon(newwindow.ImageAddon.ImageAddon(PICTURES));}catch(e){"
        ));
        // One definition and two calls: a tab the page starts, and a tab
        // that Rust started.
        assert_eq!(js.matches("pictures(").count(), 3);
        assert!(js.contains("widthsFor(term,opts.host);pictures(term,opts.host);"));
        let started = js
            .find("widthsFor(term,res.host);pictures(term,res.host);")
            .unwrap();
        assert!(js[started..].contains("term.write(p.data);"));
        assert_eq!(js.matches("ImageAddon").count(), 2);
    }

    /// A tab's output is not trusted, and a window holds many tabs. So one
    /// tab's pictures have limits below the addon's own: a picture as large
    /// as a 4K screen, 10 MB as sent, 32 MB of drawn pictures kept.
    #[test]
    fn one_tab_s_pictures_have_limits() {
        let js = packed(include_str!("../ui/main.js"));
        for limit in [
            "pixelLimit:8294400,",
            "sixelSizeLimit:10000000,",
            "iipSizeLimit:10000000,",
            "storageLimit:32,",
            "sixelPaletteLimit:256,",
        ] {
            assert_eq!(js.matches(limit).count(), 1, "{limit}");
        }
    }

    /// The window reports are set in one place, not by the addon: the text
    /// area in cells and in pixels, and one cell in pixels. A program asks
    /// for them to fit a picture. No window command is turned on.
    #[test]
    fn a_tab_answers_three_size_questions_and_no_other_window_question() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains("enableSizeReports:false,"));
        assert!(js.contains(
            "windowOptions:{getWinSizeChars:true,getWinSizePixels:true,getCellSizePixels:true,},"
        ));
        assert_eq!(js.matches("windowOptions").count(), 1);
    }

    /// The one new right in the page is WebAssembly, for the Sixel decoder.
    /// No `eval` of script, no script from anywhere but the app, and no new
    /// place to load a picture from.
    #[test]
    fn the_content_policy_allows_webassembly_and_nothing_else_new() {
        let conf = include_str!("../tauri.conf.json");
        assert!(conf.contains(
            "\"csp\": \"default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'\""
        ));
        assert!(!conf.contains("'unsafe-eval'"));
        assert!(!conf.contains("img-src"));
        assert!(!conf.contains("blob:"));
    }

    /// macOS has the same policy and one source more: Tauri calls Rust over
    /// `ipc://localhost` there, which `default-src 'self'` refuses. The file
    /// for macOS changes nothing else.
    #[test]
    fn on_macos_the_policy_adds_the_address_that_calls_rust() {
        let base: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let mac: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.macos.conf.json")).unwrap();
        let csp = base["app"]["security"]["csp"].as_str().unwrap();
        let added = format!("{csp}; connect-src 'self' ipc:");
        assert_eq!(
            mac,
            serde_json::json!({
                "$schema": base["$schema"],
                "app": { "security": { "csp": added } },
            })
        );
    }

    /// The right is used by one file: the image addon, which is pinned by
    /// its hash. No other script of the window names WebAssembly.
    #[test]
    fn the_image_addon_is_the_one_script_that_uses_webassembly() {
        fn scripts(folder: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(folder).expect("the ui folder") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    scripts(&path, found);
                } else if path.extension().is_some_and(|e| e == "js") {
                    found.push(path);
                }
            }
        }
        let ui = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
        let mut all = Vec::new();
        scripts(&ui, &mut all);
        assert!(all.len() > 10, "the scripts of the window");
        let with: Vec<String> = all
            .iter()
            .filter(|path| {
                String::from_utf8_lossy(&std::fs::read(path).expect("a script"))
                    .contains("WebAssembly")
            })
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(with, ["addon-image.js"]);
    }
}
