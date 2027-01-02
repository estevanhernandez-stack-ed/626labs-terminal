// The window's own keys, in one place. Loaded before the scripts that use
// them. `action` maps a key event (or a click) and a platform to the name of
// an action, or to null: null means the window has no use for it. It is a
// pure function, so the smoke run can check both tables on one machine.
//
// Each caller acts only on the names it owns: "back" in a shell is not the
// window's (Alt+Left on Windows belongs to the program there).
//
// Rust says the platform once (`platform`): "windows" or "macos". Until the
// answer comes the Windows table holds.
(function () {
  "use strict";

  // The words for each action's key, for tooltips and labels.
  var HINTS = {
    windows: {
      new: "Ctrl+Shift+T",
      close: "Ctrl+Shift+W",
      panel: "Ctrl+Shift+M",
      broadcast: "Ctrl+Shift+B",
      stage: "Ctrl+Shift+S",
      window: "Ctrl+Shift+N",
      needs: "Ctrl+Shift+A",
      agent: "Ctrl+Shift+E",
      changes: "Ctrl+Shift+G",
      desk: "Ctrl+Shift+D",
      save: "Ctrl+S",
      back: "Alt+Left",
      forward: "Alt+Right",
      "open-path": "Ctrl+click",
    },
    macos: {
      new: "Cmd+T",
      close: "Cmd+W",
      panel: "Cmd+Shift+M",
      broadcast: "Cmd+Shift+B",
      stage: "Cmd+Shift+S",
      window: "Cmd+N",
      needs: "Cmd+Shift+A",
      agent: "Cmd+Shift+E",
      changes: "Cmd+Shift+G",
      desk: "Cmd+Shift+D",
      save: "Cmd+S",
      back: "Cmd+[",
      forward: "Cmd+]",
      "open-path": "Cmd+click",
    },
  };

  function isKey(e) {
    return e.type === "keydown" || e.type === "keyup" || e.type === "keypress";
  }

  // "copy-or-interrupt" is Ctrl+C: it copies while text is selected, and is
  // the shell's interrupt at any other time.
  function windows(e) {
    if (!isKey(e)) return e.ctrlKey ? "open-path" : null;
    if (e.type !== "keydown") return null;
    var k = String(e.key).toLowerCase();
    if (e.ctrlKey && !e.altKey) {
      if (e.shiftKey && k === "t") return "new";
      if (e.shiftKey && k === "w") return "close";
      if (e.shiftKey && k === "n" && !e.metaKey) return "window";
      if (e.key === "Tab") return e.shiftKey ? "prev" : "next";
      if (!e.metaKey) {
        if (k === "c") return e.shiftKey ? "copy" : "copy-or-interrupt";
        if (k === "v" && !e.shiftKey) return "paste";
        if (k === "m" && e.shiftKey) return "panel";
        if (k === "b" && e.shiftKey) return "broadcast";
        if (k === "s" && e.shiftKey) return "stage";
        if (k === "s" && !e.shiftKey) return "save";
        if (k === "a" && e.shiftKey) return "needs";
        if (k === "g" && e.shiftKey) return "changes";
        if (k === "e" && e.shiftKey) return "agent";
        if (k === "d" && e.shiftKey) return "desk";
      }
    }
    if (e.altKey && !e.ctrlKey && !e.shiftKey) {
      if (e.key === "ArrowLeft") return "back";
      if (e.key === "ArrowRight") return "forward";
    }
    return null;
  }

  // Cmd is the window's key and Ctrl is the shell's, so Ctrl+C is always
  // the interrupt. Option is not used: it types what macOS gives.
  function mac(e) {
    if (!isKey(e)) return e.metaKey ? "open-path" : null;
    if (e.type !== "keydown" || e.altKey) return null;
    if (e.ctrlKey && !e.metaKey && e.key === "Tab") return e.shiftKey ? "prev" : "next";
    if (!e.metaKey || e.ctrlKey) return null;
    var k = String(e.key).toLowerCase();
    if (e.shiftKey) {
      if (k === "m") return "panel";
      if (k === "b") return "broadcast";
      if (k === "s") return "stage";
      if (k === "a") return "needs";
      if (k === "g") return "changes";
      if (k === "e") return "agent";
      if (k === "d") return "desk";
      // With Shift the key can be reported as the brace.
      if (k === "[" || k === "{") return "prev";
      if (k === "]" || k === "}") return "next";
      return null;
    }
    if (k === "t") return "new";
    if (k === "n") return "window";
    if (k === "w") return "close";
    if (k === "c") return "copy";
    if (k === "v") return "paste";
    if (k === "s") return "save";
    if (k === "[") return "back";
    if (k === "]") return "forward";
    return null;
  }

  function action(e, platform) {
    return platform === "macos" ? mac(e) : windows(e);
  }

  var keys = {
    platform: "windows",
    action: action,
    of: function (e) {
      return action(e, keys.platform);
    },
    isMac: function () {
      return keys.platform === "macos";
    },
    hint: function (name) {
      return HINTS[keys.platform][name];
    },
  };
  keys.ready = window.__TAURI__.core.invoke("platform").then(
    function (word) {
      if (word === "macos") keys.platform = word;
    },
    function () {}
  );
  window.Keys = keys;
})();
