// The Markdown panel: one beside each shell tab. Loaded before main.js,
// which calls `DocPanel.init` once and `DocPanel.attach` for each tab.
//
// The panel only shows. The HTML comes from Rust (`doc_open`, `doc_link`,
// and `doc_pick` for the file dialog),
// cleaned by the allowlist in the `mdrender` crate: no script, no `href`,
// no image. It is put into the page in one place, `draw`. Every other text
// here is set with textContent. A link to another file is an element with
// `data-file`; a click sends that text back to Rust, which decides. The
// Mermaid blocks are drawn by diagram.js.
(function () {
  "use strict";

  var WIDTH_KEY = "docWidth";
  var WIDTH_DEFAULT = 480;
  var WIDTH_MIN = 220; // the same number as in style.css
  var STEP = 24;
  var CHECK_MS = 1000;

  var hooks = null; // { invoke, refit, active, focusShell }
  var width = WIDTH_DEFAULT;

  function readWidth() {
    try {
      var n = parseInt(window.localStorage.getItem(WIDTH_KEY), 10);
      if (n >= WIDTH_MIN && n <= 4000) return n;
    } catch (e) {
      /* no storage: the default */
    }
    return WIDTH_DEFAULT;
  }

  function saveWidth() {
    try {
      window.localStorage.setItem(WIDTH_KEY, String(width));
    } catch (e) {
      /* kept for this window only */
    }
  }

  // The width is one value for every tab. style.css keeps it between the
  // least width of the panel and of the shell.
  function applyWidth() {
    document.documentElement.style.setProperty("--doc-w", width + "px");
  }

  function setWidth(tab, px) {
    var most = Math.max(WIDTH_MIN, tab.pane.clientWidth - WIDTH_MIN - 6);
    width = Math.round(Math.min(most, Math.max(WIDTH_MIN, px)));
    applyWidth();
    tab.doc.divider.setAttribute("aria-valuenow", String(width));
  }

  function el(tag, cls, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  }

  function button(cls, label, text) {
    var b = el("button", "doc-btn " + cls, text);
    b.type = "button";
    b.title = label;
    b.setAttribute("aria-label", label);
    return b;
  }

  function setStatus(doc, text) {
    doc.status.textContent = text || "";
    doc.status.hidden = !text;
  }

  function drawHead(doc) {
    var view = doc.view;
    doc.name.textContent = view ? view.name : "Markdown";
    doc.name.title = view ? view.path : "";
    doc.back.disabled = doc.index <= 0;
    doc.forward.disabled = doc.index >= doc.history.length - 1;
  }

  // The one place where the HTML from Rust enters the page: `view.html`
  // goes into a holder, and the holder's nodes go into the panel.
  //
  // A new file shows at once, and its diagrams are drawn in place. The
  // same file after a change on disk (`quiet`) is made whole out of sight,
  // diagrams and all, and then put in: the old text stays until then, so
  // nothing flashes and the place in the text holds.
  function draw(doc, view, scroll, quiet) {
    var seq = ++doc.drawSeq;
    function alive() {
      return doc.drawSeq === seq;
    }
    var holder = document.createElement("div");
    holder.innerHTML = view.html;
    var links = holder.querySelectorAll("a.file");
    for (var i = 0; i < links.length; i++) {
      links[i].tabIndex = 0;
      links[i].setAttribute("role", "link");
    }
    doc.view = view;
    doc.gone = false;
    setStatus(doc, "");
    drawHead(doc);

    function show(at) {
      // A link that had the focus goes away with the old text: the focus
      // then stays in the panel, so the keys still scroll and go back.
      var had = doc.el.contains(document.activeElement);
      doc.body.textContent = "";
      while (holder.firstChild) doc.body.appendChild(holder.firstChild);
      doc.body.classList.toggle("diagram-file", view.kind === "diagram");
      doc.body.scrollTop = at;
      if (had && !doc.el.contains(document.activeElement)) doc.body.focus();
    }

    if (quiet) {
      window.DocDiagram.draw(holder, alive).then(function () {
        if (alive()) show(doc.body.scrollTop);
      });
      return;
    }
    show(scroll || 0);
    // The diagrams come a moment later and change the heights. When the
    // person did not scroll in between, the place is set once more.
    doc.touched = false;
    window.DocDiagram.draw(doc.body, alive).then(function () {
      if (alive() && !doc.touched) doc.body.scrollTop = scroll || 0;
    });
  }

  function setShown(tab, on) {
    var doc = tab.doc;
    if (doc.shown === on) return;
    doc.shown = on;
    doc.el.hidden = !on;
    doc.divider.hidden = !on;
    if (on) setWidth(tab, width);
    hooks.refit(tab);
  }

  // Runs one call to Rust for a tab. A late answer for an older call is
  // dropped. A refusal is one plain sentence; the file on show stays.
  function ask(tab, command, args, then) {
    var doc = tab.doc;
    var seq = ++doc.seq;
    hooks.invoke(command, args).then(
      function (view) {
        if (tab.closed || seq !== doc.seq) return;
        then(view);
      },
      function (err) {
        if (tab.closed || seq !== doc.seq) return;
        setShown(tab, true);
        setStatus(doc, String(err));
        drawHead(doc);
      }
    );
  }

  function keepScroll(doc) {
    if (doc.index >= 0) doc.history[doc.index].scroll = doc.body.scrollTop;
  }

  // A new file: what was ahead in the history is dropped.
  function arrive(tab, view) {
    var doc = tab.doc;
    if (doc.view && doc.view.path === view.path) {
      draw(doc, view, 0, true);
    } else {
      keepScroll(doc);
      doc.history = doc.history.slice(0, doc.index + 1);
      doc.history.push({ path: view.path, scroll: 0 });
      doc.index = doc.history.length - 1;
      draw(doc, view, 0);
    }
    setShown(tab, true);
  }

  function open(tab, path, base) {
    ask(tab, "doc_open", { path: String(path), base: base || null }, function (view) {
      arrive(tab, view);
    });
  }

  function follow(tab, target) {
    var doc = tab.doc;
    if (!doc.view) return;
    ask(
      tab,
      "doc_link",
      { from: doc.view.path, target: String(target), folder: tab.folder || null },
      function (view) {
        arrive(tab, view);
      }
    );
  }

  // The Windows file dialog. Rust shows it and opens what the person
  // picks; nothing comes back on Cancel. The keys go back to the shell.
  function pick(tab) {
    var doc = tab.doc;
    if (doc.picking) return;
    doc.picking = true;
    hooks.invoke("doc_pick", { folder: tab.folder || null }).then(
      function (view) {
        doc.picking = false;
        if (tab.closed) return;
        if (view) {
          // What the person picked wins over an older answer on its way.
          doc.seq += 1;
          arrive(tab, view);
        }
        hooks.focusShell(tab);
      },
      function (err) {
        doc.picking = false;
        if (tab.closed) return;
        setShown(tab, true);
        setStatus(doc, String(err));
        drawHead(doc);
        hooks.focusShell(tab);
      }
    );
  }

  function go(tab, delta) {
    var doc = tab.doc;
    var to = doc.index + delta;
    if (to < 0 || to >= doc.history.length) return;
    keepScroll(doc);
    var entry = doc.history[to];
    ask(tab, "doc_open", { path: entry.path, base: null }, function (view) {
      doc.index = to;
      draw(doc, view, entry.scroll);
    });
  }

  function reload(tab) {
    var doc = tab.doc;
    var path = doc.view.path;
    ask(tab, "doc_open", { path: path, base: null }, function (view) {
      if (doc.view && doc.view.path === path) draw(doc, view, 0, true);
    });
  }

  // Once a second, for the tab in front: did the file change on disk?
  function check() {
    var tab = hooks.active();
    if (!tab || tab.closed || document.hidden) return;
    var doc = tab.doc;
    if (!doc.shown || !doc.view || doc.checking) return;
    var view = doc.view;
    doc.checking = true;
    hooks.invoke("doc_stamp", { path: view.path }).then(
      function (stamp) {
        doc.checking = false;
        if (tab.closed || doc.view !== view) return;
        if (!stamp) {
          doc.gone = true;
          setStatus(doc, "This file is gone. The text is the last copy read.");
          return;
        }
        var same = stamp.modifiedMs === view.stamp.modifiedMs && stamp.len === view.stamp.len;
        if (!same || doc.gone) reload(tab);
      },
      function () {
        doc.checking = false;
      }
    );
  }

  function fileLink(target) {
    return target && target.closest ? target.closest("a.file") : null;
  }

  function attach(tab) {
    var divider = el("div", "doc-divider");
    divider.hidden = true;
    divider.tabIndex = 0;
    divider.setAttribute("role", "separator");
    divider.setAttribute("aria-orientation", "vertical");
    divider.setAttribute("aria-label", "Width of the Markdown panel");
    divider.setAttribute("aria-valuemin", String(WIDTH_MIN));

    var panel = el("aside", "doc");
    panel.hidden = true;
    panel.setAttribute("aria-label", "Markdown panel");
    var head = el("div", "doc-head");
    var back = button("doc-back", "Back (Alt+Left)", "\u2039");
    var forward = button("doc-forward", "Forward (Alt+Right)", "\u203a");
    var name = el("span", "doc-name", "Markdown");
    var close = button("doc-close", "Hide the panel (Ctrl+Shift+M)", "\u00d7");
    head.appendChild(back);
    head.appendChild(forward);
    head.appendChild(name);
    head.appendChild(close);
    var status = el("div", "doc-status");
    status.setAttribute("role", "status");
    status.hidden = true;
    var body = el("div", "doc-body md");
    body.tabIndex = 0;
    body.appendChild(el("p", "doc-empty", "No file is open."));
    var first = el("button", "doc-open-file", "Open a file");
    first.type = "button";
    body.appendChild(first);
    first.addEventListener("click", function () {
      pick(tab);
    });
    panel.appendChild(head);
    panel.appendChild(status);
    panel.appendChild(body);
    tab.pane.appendChild(divider);
    tab.pane.appendChild(panel);

    var doc = {
      el: panel,
      divider: divider,
      back: back,
      forward: forward,
      name: name,
      status: status,
      body: body,
      shown: false,
      view: null,
      gone: false,
      checking: false,
      history: [],
      index: -1,
      seq: 0,
      drawSeq: 0,
      touched: false,
      picking: false,
    };
    tab.doc = doc;
    drawHead(doc);

    back.addEventListener("click", function () {
      go(tab, -1);
    });
    forward.addEventListener("click", function () {
      go(tab, 1);
    });
    close.addEventListener("click", function () {
      setShown(tab, false);
      hooks.focusShell(tab);
    });
    // The person moved in the text: a late diagram must not move it back.
    ["wheel", "pointerdown", "keydown", "touchstart"].forEach(function (name) {
      body.addEventListener(
        name,
        function () {
          doc.touched = true;
        },
        { passive: true }
      );
    });
    body.addEventListener("click", function (e) {
      var a = fileLink(e.target);
      if (!a) return;
      e.preventDefault();
      follow(tab, a.getAttribute("data-file"));
    });
    panel.addEventListener("keydown", function (e) {
      if (e.altKey && !e.ctrlKey && !e.shiftKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
        e.preventDefault();
        go(tab, e.key === "ArrowLeft" ? -1 : 1);
        return;
      }
      var a = fileLink(e.target);
      if (a && e.key === "Enter") {
        e.preventDefault();
        follow(tab, a.getAttribute("data-file"));
      }
    });

    // The divider: drag it, or use the arrow keys on it. The panel is at
    // the right, so a move to the left makes it wider.
    var drag = null;
    divider.addEventListener("pointerdown", function (e) {
      if (e.button !== 0) return;
      e.preventDefault();
      drag = { last: 0 };
      divider.setPointerCapture(e.pointerId);
      divider.classList.add("dragging");
    });
    divider.addEventListener("pointermove", function (e) {
      if (!drag) return;
      setWidth(tab, tab.pane.getBoundingClientRect().right - e.clientX - 3);
      var now = Date.now();
      if (now - drag.last > 100) {
        drag.last = now;
        hooks.refit(tab);
      }
    });
    function endDrag() {
      if (!drag) return;
      drag = null;
      divider.classList.remove("dragging");
      saveWidth();
      hooks.refit(tab);
    }
    divider.addEventListener("pointerup", endDrag);
    divider.addEventListener("pointercancel", endDrag);
    divider.addEventListener("keydown", function (e) {
      if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
      e.preventDefault();
      setWidth(tab, width + (e.key === "ArrowLeft" ? STEP : -STEP));
      saveWidth();
      hooks.refit(tab);
    });
  }

  function toggle(tab) {
    var on = !tab.doc.shown;
    setShown(tab, on);
    // The panel is gone: the keys go back to the shell.
    if (!on) hooks.focusShell(tab);
  }

  function isToggleKey(e) {
    return (
      e.type === "keydown" &&
      e.ctrlKey &&
      e.shiftKey &&
      !e.altKey &&
      !e.metaKey &&
      e.key.toLowerCase() === "m"
    );
  }

  function init(h) {
    hooks = h;
    width = readWidth();
    applyWidth();
    // Before xterm sees the key: Ctrl+Shift+M never reaches the shell.
    document.addEventListener(
      "keydown",
      function (e) {
        if (!isToggleKey(e)) return;
        e.preventDefault();
        e.stopPropagation();
        var tab = hooks.active();
        if (tab) toggle(tab);
      },
      true
    );
    // Nothing in the panel navigates the window, even if a link slipped
    // past the allowlist and past the cut in diagram.js.
    document.addEventListener(
      "click",
      function (e) {
        if (e.target && e.target.closest && e.target.closest(".doc a")) e.preventDefault();
      },
      true
    );
    setInterval(check, CHECK_MS);
  }

  window.DocPanel = { init: init, attach: attach, open: open, pick: pick, toggle: toggle };
})();
