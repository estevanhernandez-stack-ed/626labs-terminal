(function () {
  "use strict";
  var tauri = window.__TAURI__;
  var invoke = tauri.core.invoke;
  var listen = tauri.event.listen;

  var term = new window.Terminal({
    fontFamily: '"JetBrains Mono", "Cascadia Mono", Consolas, monospace',
    fontSize: 14,
    cursorBlink: true,
    theme: {
      background: "#0f1f31",
      foreground: "#ffffff",
      cursor: "#17d4fa",
      cursorAccent: "#0f1f31",
      selectionBackground: "rgba(23, 212, 250, 0.3)",
    },
  });
  var fit = new window.FitAddon.FitAddon();
  term.loadAddon(fit);
  term.open(document.getElementById("term"));

  var id = null;
  var pending = [];

  function refit() {
    try {
      fit.fit();
    } catch (e) {
      return;
    }
    if (id !== null) {
      invoke("pty_resize", { id: id, cols: term.cols, rows: term.rows });
    }
  }

  listen("pty-output", function (event) {
    var p = event.payload;
    if (id === null) {
      pending.push(p);
    } else if (p.id === id) {
      term.write(p.data);
    }
  });

  term.onData(function (data) {
    if (id !== null) {
      invoke("pty_write", { id: id, data: data });
    }
  });

  var timer = null;
  window.addEventListener("resize", function () {
    clearTimeout(timer);
    timer = setTimeout(refit, 50);
  });

  fit.fit();
  invoke("pty_spawn", { folder: null, cols: term.cols, rows: term.rows }).then(
    function (newId) {
      id = newId;
      pending.forEach(function (p) {
        if (p.id === id) term.write(p.data);
      });
      pending = [];
      refit();
      term.focus();
    },
    function (err) {
      term.write("Could not start a shell: " + err + "\r\n");
    }
  );
})();