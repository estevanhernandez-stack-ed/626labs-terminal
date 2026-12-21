// The GPU renderer of a tab: xterm.js's WebGL addon. It draws the block
// and box characters itself, from cell edge to cell edge, so pixel art (a
// mod's sprite, Claude Code's logo) has no seams. Without it xterm.js
// draws in the DOM, where each block is a font glyph in its own box.
// The DOM renderer stays as the fall back: where WebGL2 does not start,
// and for a tab whose context is lost.
(function () {
  "use strict";

  // No tab tries again in this window: WebGL2 did not start, or the
  // context of a tab on screen was lost twice.
  var off = false;
  var lostOnScreen = 0;

  // xterm.js sizes its rows when a renderer changes, and a hidden pane
  // has no size. So a renderer changes only while its tab is on screen.
  function shown(tab) {
    return !tab.closed && !tab.pane.classList.contains("hidden");
  }

  function list(nodes) {
    return Array.prototype.slice.call(nodes);
  }

  function release(tab) {
    var addon = tab.gpu;
    tab.gpu = null;
    tab.gpuLost = false;
    if (!addon) return;
    try {
      addon.dispose();
    } catch (e) {
      /* the DOM renderer draws either way */
    }
  }

  function attach(tab) {
    if (off || tab.gpu || !window.WebglAddon) return;
    if (!tab.term.element || !shown(tab)) return;
    var screen = tab.term.element.querySelector(".xterm-screen");
    var before = screen ? list(screen.querySelectorAll("canvas")) : [];
    var addon = null;
    try {
      addon = new window.WebglAddon.WebglAddon();
      tab.term.loadAddon(addon);
    } catch (e) {
      off = true;
      if (addon) {
        try {
          addon.dispose();
        } catch (e2) {
          /* it never drew */
        }
      }
      // The addon can leave a canvas behind when it fails: it comes out.
      if (screen) {
        list(screen.querySelectorAll("canvas")).forEach(function (c) {
          if (before.indexOf(c) === -1) c.remove();
        });
      }
      return;
    }
    tab.gpu = addon;
    // The addon waits 3 s for the context to come back before it says so.
    addon.onContextLoss(function () {
      if (tab.gpu !== addon) return;
      if (!shown(tab)) {
        // The web view took it for a newer tab (it keeps 16): the tab
        // gets a new one when it comes to the front.
        tab.gpuLost = true;
        return;
      }
      lostOnScreen += 1;
      if (lostOnScreen >= 2) off = true;
      release(tab);
      // The DOM renderer's cells are a little wider: the shell learns the
      // new width.
      if (window.Gpu.resized) window.Gpu.resized(tab);
    });
  }

  // The tab came to the front.
  function wake(tab) {
    if (tab.gpuLost) release(tab);
    attach(tab);
  }

  // main.js sets `resized` to its refit.
  window.Gpu = { attach: attach, wake: wake, resized: null };
})();
