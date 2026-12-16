(function () {
  "use strict";
  var tauri = window.__TAURI__;
  var invoke = tauri.core.invoke;
  var listen = tauri.event.listen;

  var tabs = [];
  var active = null;
  var pending = []; // output that arrived before its tab knew its id
  var termHost = document.getElementById("term");
  var tabList = document.getElementById("tab-list");
  var shellPick = document.getElementById("shell-pick");
  var notice = document.getElementById("notice");

  function lastSegment(folder) {
    var parts = String(folder).split(/[\\/]/).filter(function (p) {
      return p.length > 0;
    });
    return parts.length ? parts[parts.length - 1] : String(folder);
  }

  function showNotice(message) {
    notice.textContent = message;
    notice.hidden = false;
  }
  notice.addEventListener("click", function () {
    notice.hidden = true;
  });

  function byId(id) {
    for (var i = 0; i < tabs.length; i++) {
      if (tabs[i].id === id) return tabs[i];
    }
    return null;
  }

  function refit(tab) {
    if (!tab || tab.closed) return;
    try {
      tab.fit.fit();
    } catch (e) {
      return;
    }
    if (tab.id !== null) {
      invoke("pty_resize", { id: tab.id, cols: tab.term.cols, rows: tab.term.rows });
    }
  }

  function activate(tab) {
    active = tab;
    tabs.forEach(function (t) {
      var on = t === tab;
      t.pane.classList.toggle("hidden", !on);
      t.tabEl.classList.toggle("active", on);
      t.tabEl.setAttribute("aria-selected", on ? "true" : "false");
    });
    refit(tab);
    tab.term.focus();
  }

  function closeTab(tab) {
    if (tab.closed) return;
    tab.closed = true;
    var idx = tabs.indexOf(tab);
    tabs.splice(idx, 1);
    if (tab.id !== null) invoke("pty_kill", { id: tab.id });
    tab.term.dispose();
    tab.pane.remove();
    tab.tabEl.remove();
    if (tabs.length === 0) {
      invoke("close_window");
      return;
    }
    if (active === tab) activate(tabs[Math.min(idx, tabs.length - 1)]);
  }

  function step(delta) {
    if (!active || tabs.length < 2) return;
    var i = tabs.indexOf(active);
    activate(tabs[(i + delta + tabs.length) % tabs.length]);
  }

  function isTabKey(e) {
    if (e.type !== "keydown" || !e.ctrlKey || e.altKey) return null;
    var k = e.key.toLowerCase();
    if (e.shiftKey && k === "t") return "new";
    if (e.shiftKey && k === "w") return "close";
    if (e.key === "Tab") return e.shiftKey ? "prev" : "next";
    return null;
  }

  function runKey(which) {
    if (which === "new") newTab(null);
    else if (which === "close") {
      if (active) closeTab(active);
    } else if (which === "next") step(1);
    else if (which === "prev") step(-1);
  }

  function newTab(folder) {
    var pane = document.createElement("div");
    pane.className = "pane";
    termHost.appendChild(pane);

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

    var tabEl = document.createElement("div");
    tabEl.className = "tab";
    tabEl.setAttribute("role", "tab");
    var titleEl = document.createElement("span");
    titleEl.className = "tab-title";
    titleEl.textContent = folder ? lastSegment(folder) : "...";
    var closeEl = document.createElement("button");
    closeEl.type = "button";
    closeEl.className = "tab-close";
    closeEl.title = "Close tab (Ctrl+Shift+W)";
    closeEl.setAttribute("aria-label", "Close tab");
    closeEl.textContent = "\u00d7";
    tabEl.appendChild(titleEl);
    tabEl.appendChild(closeEl);
    tabList.appendChild(tabEl);

    var tab = {
      id: null,
      term: term,
      fit: fit,
      pane: pane,
      tabEl: tabEl,
      titleEl: titleEl,
      closed: false,
    };
    tabs.push(tab);
    tabEl.addEventListener("click", function () {
      activate(tab);
    });
    closeEl.addEventListener("click", function (e) {
      e.stopPropagation();
      closeTab(tab);
    });

    // Let the tab shortcuts through to the window instead of the shell.
    term.attachCustomKeyEventHandler(function (e) {
      return isTabKey(e) === null;
    });
    term.onData(function (data) {
      if (tab.id !== null && !tab.exited) {
        invoke("pty_write", { id: tab.id, data: data });
      }
    });

    activate(tab);
    term.open(pane);
    try {
      fit.fit();
    } catch (e) {
      /* sized on the next resize */
    }

    var shell = shellPick.value || null;
    invoke("pty_spawn", {
      folder: folder,
      shell: shell,
      cols: term.cols,
      rows: term.rows,
    }).then(
      function (res) {
        if (tab.closed) {
          invoke("pty_kill", { id: res.id });
          return;
        }
        tab.id = res.id;
        titleEl.textContent = lastSegment(res.folder);
        pending = pending.filter(function (p) {
          if (p.id === tab.id) {
            term.write(p.data);
            return false;
          }
          return true;
        });
        refit(tab);
        if (active === tab) term.focus();
      },
      function (err) {
        titleEl.textContent = "error";
        term.write("Could not start a shell: " + err + "\r\n");
      }
    );
    return tab;
  }

  function markExited(tab) {
    tab.exited = true;
    tab.term.write("\r\n[process exited]\r\n");
  }

  listen("pty-output", function (event) {
    var p = event.payload;
    var tab = byId(p.id);
    if (tab) tab.term.write(p.data);
    else pending.push(p);
  });

  listen("pty-exit", function (event) {
    var tab = byId(event.payload.id);
    if (tab) markExited(tab);
  });

  listen("open-tab", function (event) {
    newTab(event.payload.folder);
  });

  var link = document.getElementById("link");
  var linkLabel = document.getElementById("link-label");
  function setLink(connected) {
    link.className = connected ? "link on" : "link";
    var text = connected ? "Agent connected" : "Agent not connected";
    link.setAttribute("title", text);
    linkLabel.textContent = text;
  }
  setLink(false);
  listen("agent-link", function (event) {
    setLink(!!event.payload.connected);
  });
  invoke("agent_link_status").then(setLink, function () {});
  // The window ignores the Agent's messages for now.
  listen("agent-message", function () {});

  listen("terminal-notice", function (event) {
    showNotice(event.payload.message);
  });

  document.addEventListener(
    "keydown",
    function (e) {
      var which = isTabKey(e);
      if (which !== null) {
        e.preventDefault();
        e.stopPropagation();
        runKey(which);
      }
    },
    true
  );

  document.getElementById("new-tab").addEventListener("click", function () {
    newTab(null);
  });

  var timer = null;
  window.addEventListener("resize", function () {
    clearTimeout(timer);
    timer = setTimeout(function () {
      refit(active);
    }, 50);
  });

  function populateShells(list) {
    list.forEach(function (s) {
      var o = document.createElement("option");
      o.value = s.id;
      o.textContent = s.label;
      shellPick.appendChild(o);
    });
  }

  Promise.all([invoke("pty_shells"), invoke("startup_info")]).then(
    function (r) {
      populateShells(r[0]);
      var info = r[1];
      if (info.message) showNotice(info.message);
      newTab(info.folder || null);
    },
    function (err) {
      showNotice("The terminal could not start: " + err);
    }
  );
})();
