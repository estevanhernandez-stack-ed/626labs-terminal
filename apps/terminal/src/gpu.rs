//! Pins how the window uses the GPU renderer of a tab (`ui/gpu.js`, the
//! xterm.js WebGL addon). The renderer draws block and box characters from
//! cell edge to cell edge, so pixel art has no seams. The DOM renderer of
//! xterm.js stays as the fall back.

#[cfg(test)]
mod tests {
    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    /// The addon loads after xterm.js, and `gpu.js` before the tab code
    /// that calls it. Each is in the page once.
    #[test]
    fn the_page_loads_the_renderer_before_the_tab_code() {
        let page = include_str!("../ui/index.html");
        let at = |src: &str| {
            let tag = format!("<script src=\"{src}\"></script>");
            assert_eq!(page.matches(&tag).count(), 1, "{src}");
            page.find(&tag).unwrap()
        };
        assert!(at("vendor/xterm.js") < at("vendor/addon-webgl.js"));
        assert!(at("vendor/addon-webgl.js") < at("gpu.js"));
        assert!(at("gpu.js") < at("main.js"));
    }

    /// A tab gets the renderer after its terminal is in the page and
    /// before its first fit, and again each time it comes to the front
    /// (before the fit there too: the two renderers differ in cell width).
    /// The fall back refits the tab.
    #[test]
    fn a_tab_gets_the_renderer_when_it_opens_and_when_it_comes_to_the_front() {
        let js = packed(include_str!("../ui/main.js"));
        assert!(js.contains("term.open(host);window.Gpu.attach(tab);try{fit.fit();}"));
        assert!(js.contains(
            "t.tabEl.setAttribute(\"aria-selected\",on?\"true\":\"false\");});window.Gpu.wake(tab);refit(tab);"
        ));
        assert!(js.contains("window.Gpu.resized=refit;functionactivate(tab){"));
        assert_eq!(js.matches("window.Gpu.").count(), 3);
    }

    /// One try for the window when WebGL2 does not start: the flag is set,
    /// the addon is disposed, and a canvas it left behind comes out.
    #[test]
    fn a_failed_start_turns_the_renderer_off_for_the_window() {
        let js = packed(include_str!("../ui/gpu.js"));
        assert!(js.contains(
            "functionattach(tab){if(off||tab.gpu||!window.WebglAddon)return;if(!tab.term.element||!shown(tab))return;"
        ));
        assert!(js.contains(
            "try{addon=newwindow.WebglAddon.WebglAddon();tab.term.loadAddon(addon);}catch(e){off=true;if(addon){try{addon.dispose();}catch(e2){"
        ));
        assert!(js.contains(
            "list(screen.querySelectorAll(\"canvas\")).forEach(function(c){if(before.indexOf(c)===-1)c.remove();});}return;}tab.gpu=addon;"
        ));
    }

    /// A renderer changes only while its tab is on screen. A hidden tab
    /// that loses its context is marked and gets a new one when it comes
    /// to the front. A tab on screen falls back to the DOM renderer and
    /// the shell learns the new width; the second such loss ends the tries.
    #[test]
    fn a_lost_context_falls_back_to_the_dom_renderer() {
        let js = packed(include_str!("../ui/gpu.js"));
        assert!(js.contains(
            "functionshown(tab){return!tab.closed&&!tab.pane.classList.contains(\"hidden\");}"
        ));
        assert!(js
            .contains("addon.onContextLoss(function(){if(tab.gpu!==addon)return;if(!shown(tab)){"));
        assert!(js.contains(
            "tab.gpuLost=true;return;}lostOnScreen+=1;if(lostOnScreen>=2)off=true;release(tab);"
        ));
        assert!(js.contains("if(window.Gpu.resized)window.Gpu.resized(tab);});}"));
        assert!(js.contains("functionwake(tab){if(tab.gpuLost)release(tab);attach(tab);}"));
        assert!(js.contains(
            "functionrelease(tab){varaddon=tab.gpu;tab.gpu=null;tab.gpuLost=false;if(!addon)return;try{addon.dispose();}catch(e){"
        ));
    }

    /// The renderer needs no right of its own in the page: scripts come
    /// from the app alone. pictures.rs holds the whole policy.
    #[test]
    fn the_renderer_needs_no_script_from_outside_the_app() {
        let conf = include_str!("../tauri.conf.json");
        assert!(conf.contains("\"csp\": \"default-src 'self'; script-src 'self' "));
        assert!(!conf.contains("'unsafe-eval'"));
    }
}
