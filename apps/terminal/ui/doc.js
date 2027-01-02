// The Markdown panel: one beside each shell tab. Loaded before main.js,
// which calls `DocPanel.init` once and `DocPanel.attach` for each tab.
//
// The panel only shows. The HTML comes from Rust (`doc_open`, `doc_link`,
// and `doc_pick` for the file dialog),
// cleaned by the allowlist in the `mdrender` crate: no script, no `href`,
// no image. It is put into the page in one place, `draw`. Every other text
// here is set with textContent. A link to another file is an element with
// `data-file`; a click sends that text back to Rust, which decides. A link
// to a web address is an element with `data-web`; a click only brings up
// the confirm, and "Open" there asks Rust to start the browser. The
// Mermaid blocks are drawn by diagram.js. The file list (`doc_list`) holds
// names only, set as text; a pick goes to `doc_open` like any other path.
// A copy (Ctrl+C on a selection, the Copy bar, a diagram's two buttons)
// puts clean text on the clipboard through clip.js; the Markdown source
// comes from Rust (`doc_source`), which checks the path again.
//
// The panel has a second view, Changes: what is not committed in the tab's
// folder (changes.js). It shows in the place of the text, and the buttons
// that belong to a file are away while it shows.
(function () {
  "use strict";

  var WIDTH_KEY = "docWidth";
  var WIDTH_DEFAULT = 480;
  var WIDTH_MIN = 220; // the same number as in style.css
  var STEP = 24;
  var CHECK_MS = 1000;
  // "Open" does nothing for this long after the confirm comes up: the
  // second click of a double click can land where the button appears.
  var WEB_GUARD_MS = 500;
  // The rows of the file list drawn at once. The filter narrows the rest.
  var LIST_ROWS = 200;
  // How long "Copied." stays.
  var NOTE_MS = 2000;
  // What the confirm says in place of the address while on air.
  var WEB_ON_AIR = "The address is hidden while broadcast mode is on.";
  var panels = 0;

  var hooks = null; // { invoke, refit, active, focusShell, bracketed, unsaved }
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
    doc.status.classList.remove("ok");
  }

  // A short good word in the status line. It goes away by itself.
  function note(doc, text) {
    setStatus(doc, text);
    doc.status.classList.add("ok");
    var seq = ++doc.noteSeq;
    setTimeout(function () {
      if (doc.noteSeq === seq && doc.status.classList.contains("ok")) setStatus(doc, "");
    }, NOTE_MS);
  }

  function drawHead(doc) {
    var view = doc.view;
    doc.name.textContent = doc.changing ? "Changes" : view ? view.name : "Markdown";
    // pathShown is the path, masked while broadcast mode is on.
    doc.name.title = view && !doc.changing ? view.pathShown : "";
    // The Copy and Quote buttons work on the formatted text. The editor
    // shows the source in its place, and the Changes view no file.
    doc.copyBtn.disabled = !view || doc.editing || doc.changing;
    doc.quoteBtn.disabled = !view || doc.editing || doc.changing;
    doc.editBtn.disabled = !view || doc.changing;
    doc.changesBtn.setAttribute("aria-pressed", doc.changing ? "true" : "false");
    doc.editBtn.setAttribute("aria-pressed", doc.editing ? "true" : "false");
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
    var links = holder.querySelectorAll("a.file, a.web");
    for (var i = 0; i < links.length; i++) {
      links[i].tabIndex = 0;
      links[i].setAttribute("role", "link");
    }
    // The confirm belongs to the text it came from. The same file after
    // a change on disk keeps it: it shows the address itself.
    if (!quiet) closeWeb(doc);
    if (!quiet) hideList(doc);
    if (!quiet) hideCopy(doc);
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
    if (!on) closeWeb(doc);
    if (!on) hideList(doc);
    if (!on) hideCopy(doc);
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

  // A new file: what was ahead in the history is dropped. A file takes the
  // panel from the Changes view.
  function arrive(tab, view) {
    var doc = tab.doc;
    setChanges(tab, false);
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

  // Another file is about to take the panel, or the tab is to close.
  // Unsaved text in the editor asks first: `then` runs when the edit is
  // over, `stay` when the person keeps it.
  function leave(tab, then, stay) {
    var doc = tab.doc;
    if (!doc.edit.active()) {
      then();
      return;
    }
    setShown(tab, true);
    doc.edit.leave(then, stay);
  }

  function unsaved(tab) {
    return !!tab.doc && tab.doc.edit.unsaved();
  }

  // The panel's second view: the changes in the tab's folder, in the place
  // of the Markdown text.
  function setChanges(tab, on) {
    var doc = tab.doc;
    if (doc.changing === on) return;
    doc.changing = on;
    doc.el.classList.toggle("changes", on);
    if (on) {
      closeWeb(doc);
      hideList(doc);
      hideCopy(doc);
      setStatus(doc, "");
      doc.changes.show();
    } else doc.changes.hide();
    drawHead(doc);
  }

  // Shows the Changes view. Unsaved text in the editor asks first.
  function showChanges(tab) {
    leave(tab, function () {
      setChanges(tab, true);
      setShown(tab, true);
      tab.doc.changes.focus();
    });
  }

  function open(tab, path, base) {
    leave(tab, function () {
      ask(tab, "doc_open", { path: String(path), base: base || null }, function (view) {
        arrive(tab, view);
      });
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

  // The confirm's two lines. On air neither shows any part of the address.
  function paintWeb(doc) {
    if (!doc.web) return;
    var onAir = document.body.classList.contains("broadcast");
    doc.webHost.textContent = onAir ? WEB_ON_AIR : doc.web.host;
    doc.webAddress.textContent = onAir ? "" : doc.web.address;
  }

  // A web address never opens on the click. Rust checks it and gives its
  // host; the confirm shows the host and the whole address as plain text.
  function askWeb(tab, a) {
    var doc = tab.doc;
    var seq = ++doc.webSeq;
    // A refusal for an earlier link is old news.
    setStatus(doc, "");
    hooks.invoke("doc_web", { address: String(a.getAttribute("data-web")) }).then(
      function (web) {
        if (tab.closed || seq !== doc.webSeq) return;
        doc.web = { address: web.address, host: web.host, from: a, at: Date.now() };
        paintWeb(doc);
        doc.confirm.hidden = false;
        // Cancel has the focus: a second Enter does not open the page.
        doc.webCancel.focus();
      },
      function (err) {
        if (tab.closed || seq !== doc.webSeq) return;
        closeWeb(doc);
        setStatus(doc, String(err));
      }
    );
  }

  // Takes the confirm away, and an answer on its way with it.
  function closeWeb(doc, refocus) {
    doc.webSeq += 1;
    var web = doc.web;
    if (!web) return;
    doc.web = null;
    doc.confirm.hidden = true;
    doc.webHost.textContent = "";
    doc.webAddress.textContent = "";
    if (!refocus) return;
    if (doc.body.contains(web.from)) web.from.focus();
    else doc.body.focus();
  }

  // "Open" in the confirm: the one place that asks for the browser. The
  // address is the one the confirm shows; Rust checks it once more.
  function openWeb(tab) {
    var doc = tab.doc;
    var web = doc.web;
    if (!web || Date.now() - web.at < WEB_GUARD_MS) return;
    closeWeb(doc, true);
    hooks.invoke("doc_web_open", { address: web.address }).then(
      function () {},
      function (err) {
        if (!tab.closed) setStatus(doc, String(err));
      }
    );
  }

  // A link in the text: another file, or a web address.
  function act(tab, a) {
    if (a.classList.contains("web")) askWeb(tab, a);
    else follow(tab, a.getAttribute("data-file"));
  }

  // The files of the list that hold every word of the filter, in any
  // order, without case. A `\` in the filter is read as `/`.
  function matching(files, filter) {
    var words = filter.toLowerCase().replace(/\\/g, "/").split(/\s+/).filter(Boolean);
    if (!words.length) return files;
    return files.filter(function (file) {
      var low = file.toLowerCase();
      return words.every(function (word) {
        return low.indexOf(word) >= 0;
      });
    });
  }

  function counted(n) {
    return n + (n === 1 ? " file" : " files");
  }

  function setActive(doc, i) {
    var rows = doc.rows.children;
    if (doc.listActive >= 0 && rows[doc.listActive]) {
      rows[doc.listActive].classList.remove("active");
      rows[doc.listActive].setAttribute("aria-selected", "false");
    }
    doc.listActive = i;
    if (i < 0 || !rows[i]) {
      doc.filter.removeAttribute("aria-activedescendant");
      return;
    }
    rows[i].classList.add("active");
    rows[i].setAttribute("aria-selected", "true");
    doc.filter.setAttribute("aria-activedescendant", rows[i].id);
    rows[i].scrollIntoView({ block: "nearest" });
  }

  // Draws the rows for the filter as it stands. Every name is set as text.
  function drawList(doc, note) {
    doc.rows.textContent = "";
    doc.listDrawn = [];
    doc.listActive = -1;
    doc.filter.removeAttribute("aria-activedescendant");
    var listing = doc.listing;
    if (!listing) {
      doc.count.textContent = note || "";
      return;
    }
    var all = listing.files;
    var found = matching(all, doc.filter.value);
    var shown = found.slice(0, LIST_ROWS);
    var text = "No Markdown files under this folder.";
    if (all.length) {
      text = found.length === all.length ? counted(all.length) : found.length + " of " + counted(all.length);
      if (found.length > shown.length) text += ". The first " + shown.length + " are shown: type to narrow";
      text += ".";
    }
    if (listing.more) text += " The folder holds more: the list stops at its limits.";
    doc.count.textContent = text;
    var open = doc.view ? doc.view.path.toLowerCase() : "";
    // The folder's own separator: `/` for a macOS folder, `\` on Windows.
    var sep = listing.folder.charAt(0) === "/" ? "/" : "\\";
    var root = listing.folder.toLowerCase().replace(/[\\/]$/, "") + sep;
    for (var i = 0; i < shown.length; i++) {
      var path = shown[i];
      var cut = path.lastIndexOf("/") + 1;
      var row = el("div", "doc-list-row");
      row.id = "doc-file-" + doc.n + "-" + i;
      row.setAttribute("role", "option");
      row.setAttribute("aria-selected", "false");
      // The whole path, for a narrow panel and for a screen reader. Not on
      // air: the folder part can name a person.
      if (!document.body.classList.contains("broadcast")) row.title = path;
      row.setAttribute("aria-label", path);
      row.appendChild(el("span", "doc-list-name", path.slice(cut)));
      if (cut) row.appendChild(el("span", "doc-list-dir", path.slice(0, cut)));
      if (root + path.toLowerCase().replace(/\//g, sep) === open) row.classList.add("current");
      doc.rows.appendChild(row);
    }
    doc.listDrawn = shown;
    setActive(doc, shown.length ? 0 : -1);
  }

  // The file list: Rust reads the names under the tab's folder each time
  // the list opens, so a new file is there.
  function showList(tab) {
    var doc = tab.doc;
    setShown(tab, true);
    if (!tab.folder) {
      setStatus(doc, "This tab has no folder yet.");
      return;
    }
    setStatus(doc, "");
    doc.listShown = true;
    doc.list.hidden = false;
    doc.listBtn.setAttribute("aria-expanded", "true");
    doc.filter.value = "";
    doc.listing = null;
    drawList(doc, "Reading the folder.");
    doc.filter.focus();
    var seq = ++doc.listSeq;
    hooks.invoke("doc_list", { folder: tab.folder }).then(
      function (listing) {
        if (tab.closed || seq !== doc.listSeq) return;
        doc.listing = listing;
        drawList(doc);
      },
      function (err) {
        if (tab.closed || seq !== doc.listSeq) return;
        hideList(doc, true);
        setStatus(doc, String(err));
      }
    );
  }

  // Takes the list away, and an answer on its way with it.
  function hideList(doc, refocus) {
    doc.listSeq += 1;
    if (!doc.listShown) return;
    doc.listShown = false;
    doc.list.hidden = true;
    doc.listBtn.setAttribute("aria-expanded", "false");
    doc.listing = null;
    drawList(doc, "");
    if (refocus) doc.listBtn.focus();
  }

  // A row of the list: its path goes to `doc_open` with the list's folder,
  // and gets every check there.
  function choose(tab, i) {
    var doc = tab.doc;
    var path = doc.listDrawn[i];
    if (!doc.listing || typeof path !== "string") return;
    var base = doc.listing.folder;
    // In the list `~` is a folder's name. On macOS a path that starts with
    // `~/` is the home folder, so such a name is given as `./~`.
    if (base.charAt(0) === "/" && path.charAt(0) === "~") path = "./" + path;
    hideList(doc);
    doc.body.focus();
    open(tab, path, base);
  }

  // The Copy bar: all of the file, as formatted text or as its source. A
  // diagram file has no formatted text, only its source.
  function showCopy(tab) {
    var doc = tab.doc;
    if (!doc.view) return;
    hideList(doc);
    setStatus(doc, "");
    var diagram = doc.view.kind === "diagram";
    doc.copyFormatted.hidden = diagram;
    doc.copySource.textContent = diagram ? "Source" : "Markdown source";
    doc.copyShown = true;
    doc.copyBar.hidden = false;
    doc.copyBtn.setAttribute("aria-expanded", "true");
    (diagram ? doc.copySource : doc.copyFormatted).focus();
  }

  function hideCopy(doc, refocus) {
    if (!doc.copyShown) return;
    doc.copyShown = false;
    doc.copyBar.hidden = true;
    doc.copyBtn.setAttribute("aria-expanded", "false");
    if (refocus) doc.copyBtn.focus();
  }

  // Says how a copy went.
  function told(doc, wrote) {
    wrote.then(function (ok) {
      if (ok === true) note(doc, "Copied.");
      else if (ok === "plain") note(doc, "Copied as plain text.");
      else setStatus(doc, "The copy did not work.");
    });
  }

  function copyFormatted(tab) {
    var doc = tab.doc;
    hideCopy(doc);
    doc.body.focus();
    told(doc, window.DocClip.write(window.DocClip.all(doc.body)));
  }

  // The file's own text. Rust reads it again, with every check, for the
  // path of the file that shows; an answer for another file is dropped.
  function copySource(tab) {
    var doc = tab.doc;
    if (!doc.view) return;
    var path = doc.view.path;
    hideCopy(doc);
    doc.body.focus();
    hooks.invoke("doc_source", { path: path }).then(
      function (text) {
        if (tab.closed || !doc.view || doc.view.path !== path) return;
        told(doc, window.DocClip.write({ text: String(text) }));
      },
      function (err) {
        if (!tab.closed) setStatus(doc, String(err));
      }
    );
  }

  // One of a drawn diagram's two buttons: its SVG, or its source.
  function copyDiagram(tab, b) {
    var figure = b.closest(".diagram");
    if (!figure) return;
    var clip = window.DocClip;
    var text = b.getAttribute("data-copy") === "svg" ? clip.svg(figure) : clip.source(figure);
    if (text === null) return;
    told(tab.doc, clip.write({ text: text }));
  }

  // The system's file dialog. Rust shows it and opens what the person
  // picks; nothing comes back on Cancel. The keys go back to the shell.
  function pick(tab) {
    var doc = tab.doc;
    if (doc.picking) return;
    leave(tab, function () {
      picked(tab);
    });
  }

  function picked(tab) {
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
    // The Changes view has no history.
    if (doc.changing) return;
    var to = doc.index + delta;
    if (to < 0 || to >= doc.history.length) return;
    leave(tab, function () {
      keepScroll(doc);
      var entry = doc.history[to];
      ask(tab, "doc_open", { path: entry.path, base: null }, function (view) {
        doc.index = to;
        draw(doc, view, entry.scroll);
      });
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

  function linkAt(target) {
    return target && target.closest ? target.closest("a.file, a.web") : null;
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
    var back = button("doc-back", "Back (" + window.Keys.hint("back") + ")", "\u2039");
    var forward = button("doc-forward", "Forward (" + window.Keys.hint("forward") + ")", "\u203a");
    var name = el("span", "doc-name", "Markdown");
    var dot = el("span", "doc-dot", "\u25cf");
    dot.hidden = true;
    dot.title = "Unsaved text";
    dot.setAttribute("role", "img");
    dot.setAttribute("aria-label", "Unsaved text");
    var close = button("doc-close", "Hide the panel (" + window.Keys.hint("panel") + ")", "\u00d7");
    head.appendChild(back);
    head.appendChild(forward);
    var listBtn = button("doc-files", "Files under this tab's folder", "\u2630");
    listBtn.setAttribute("aria-expanded", "false");
    var copyBtn = button("doc-copy", "Copy this file's text", "Copy");
    copyBtn.setAttribute("aria-expanded", "false");
    copyBtn.disabled = true;
    var quoteBtn = button("doc-quote-add", "Quote the selected text for this tab", "Quote");
    quoteBtn.disabled = true;
    var editBtn = button("doc-edit-on", "Edit this file's text", "Edit");
    editBtn.setAttribute("aria-pressed", "false");
    editBtn.disabled = true;
    var changesBtn = button(
      "doc-changes-on",
      "What is not committed in this tab's folder (" + window.Keys.hint("changes") + ")",
      "Changes"
    );
    changesBtn.setAttribute("aria-pressed", "false");
    head.appendChild(dot);
    head.appendChild(name);
    head.appendChild(changesBtn);
    head.appendChild(editBtn);
    head.appendChild(quoteBtn);
    head.appendChild(copyBtn);
    head.appendChild(listBtn);
    var copyBar = el("div", "doc-copybar");
    copyBar.hidden = true;
    copyBar.setAttribute("role", "group");
    copyBar.setAttribute("aria-label", "Copy all");
    copyBar.appendChild(el("span", "doc-copybar-ask", "Copy all as"));
    var copyFormattedBtn = el("button", "doc-copybar-btn", "Formatted text");
    copyFormattedBtn.type = "button";
    var copySourceBtn = el("button", "doc-copybar-btn", "Markdown source");
    copySourceBtn.type = "button";
    copyBar.appendChild(copyFormattedBtn);
    copyBar.appendChild(copySourceBtn);
    head.appendChild(close);
    // The file list: a filter box, one line that counts, and the rows.
    var n = ++panels;
    var list = el("div", "doc-list");
    list.hidden = true;
    var filter = el("input", "doc-list-filter");
    filter.type = "text";
    filter.placeholder = "Filter files";
    filter.spellcheck = false;
    filter.autocomplete = "off";
    filter.setAttribute("aria-label", "Filter files");
    filter.setAttribute("role", "combobox");
    filter.setAttribute("aria-autocomplete", "list");
    filter.setAttribute("aria-expanded", "true");
    var count = el("div", "doc-list-count");
    count.setAttribute("role", "status");
    var rows = el("div", "doc-list-rows");
    rows.id = "doc-files-" + n;
    rows.setAttribute("role", "listbox");
    rows.setAttribute("aria-label", "Markdown files");
    filter.setAttribute("aria-controls", rows.id);
    list.appendChild(filter);
    list.appendChild(count);
    list.appendChild(rows);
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
    var second = el("button", "doc-open-file", "Files in this folder");
    second.type = "button";
    body.appendChild(second);
    second.addEventListener("click", function () {
      showList(tab);
    });
    var third = el("button", "doc-open-file", "Changes in this folder");
    third.type = "button";
    body.appendChild(third);
    third.addEventListener("click", function () {
      showChanges(tab);
    });
    // The confirm for a web address. Its words are fixed; the host and the
    // address are set as text when a link is clicked.
    var confirm = el("div", "doc-confirm");
    confirm.hidden = true;
    confirm.setAttribute("role", "alertdialog");
    var webAsk = el("div", "doc-confirm-ask", "Open this address in your browser?");
    var webHost = el("div", "doc-confirm-host");
    var webAddress = el("div", "doc-confirm-address");
    webAsk.id = "doc-web-ask-" + n;
    webHost.id = "doc-web-host-" + n;
    webAddress.id = "doc-web-address-" + n;
    confirm.setAttribute("aria-labelledby", webAsk.id);
    confirm.setAttribute("aria-describedby", webHost.id + " " + webAddress.id);
    var webRow = el("div", "doc-confirm-row");
    var webOpen = el("button", "doc-confirm-btn doc-confirm-open", "Open");
    webOpen.type = "button";
    var webCancel = el("button", "doc-confirm-btn", "Cancel");
    webCancel.type = "button";
    webRow.appendChild(webOpen);
    webRow.appendChild(webCancel);
    confirm.appendChild(webAsk);
    confirm.appendChild(webHost);
    confirm.appendChild(webAddress);
    confirm.appendChild(webRow);
    panel.appendChild(head);
    panel.appendChild(copyBar);
    panel.appendChild(list);
    panel.appendChild(status);
    panel.appendChild(confirm);
    panel.appendChild(body);
    // The quotes for the tab: a list under the text, made by quote.js. It
    // stays when another file shows, so one message can hold a review of
    // several files. A change from the Changes view goes into the same
    // list. When the list is empty again, the focus goes to the view on
    // show.
    var quotes = window.DocQuote.make(tab, {
      body: body,
      invoke: hooks.invoke,
      bracketed: hooks.bracketed,
      focusShell: hooks.focusShell,
      focus: function () {
        if (doc.changing) changes.focus();
        else body.focus();
      },
      say: function (text, ok) {
        if (ok) note(doc, text);
        else setStatus(doc, text);
      },
    });
    panel.appendChild(quotes.el);
    // The editor: a text box in the place of the formatted text, made by
    // edit.js. Rust reads and writes the file.
    function done() {
      if (doc.view) reload(tab);
      doc.body.focus();
    }
    var edit = window.DocEdit.make(tab, {
      invoke: hooks.invoke,
      mode: function (on) {
        doc.editing = on;
        panel.classList.toggle("editing", on);
        if (on) {
          closeWeb(doc);
          hideList(doc);
          hideCopy(doc);
        }
        drawHead(doc);
      },
      changed: function (on) {
        dot.hidden = !on;
        hooks.unsaved(tab, on);
      },
      done: done,
      say: function (text) {
        setStatus(doc, text);
      },
      focus: function () {
        doc.body.focus();
      },
    });
    panel.insertBefore(edit.el, quotes.el);
    // The Changes view: made by changes.js. Rust runs git and reads it.
    var changes = window.DocChanges.make(tab, {
      invoke: hooks.invoke,
      shown: function () {
        return doc.shown && doc.changing;
      },
      quote: function (piece) {
        quotes.put(piece);
      },
    });
    panel.insertBefore(changes.el, quotes.el);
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
      confirm: confirm,
      webHost: webHost,
      webAddress: webAddress,
      webCancel: webCancel,
      web: null,
      webSeq: 0,
      n: n,
      list: list,
      listBtn: listBtn,
      filter: filter,
      count: count,
      rows: rows,
      copyBtn: copyBtn,
      quoteBtn: quoteBtn,
      editBtn: editBtn,
      edit: edit,
      editing: false,
      changes: changes,
      quotes: quotes,
      changesBtn: changesBtn,
      changing: false,
      copyBar: copyBar,
      copyFormatted: copyFormattedBtn,
      copySource: copySourceBtn,
      copyShown: false,
      noteSeq: 0,
      listing: null,
      listShown: false,
      listSeq: 0,
      listDrawn: [],
      listActive: -1,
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
    listBtn.addEventListener("click", function () {
      hideCopy(doc);
      if (doc.listShown) hideList(doc, true);
      else showList(tab);
    });
    copyBtn.addEventListener("click", function () {
      if (doc.copyShown) hideCopy(doc, true);
      else showCopy(tab);
    });
    copyFormattedBtn.addEventListener("click", function () {
      copyFormatted(tab);
    });
    // The selection in the text goes into the list of quotes. The list is
    // under the text, so the two bars at the top close first.
    quoteBtn.addEventListener("click", function () {
      hideCopy(doc);
      hideList(doc);
      quotes.add(doc.view);
    });
    copySourceBtn.addEventListener("click", function () {
      copySource(tab);
    });
    // Changes is a switch too: on, the changes show; off, the file is back.
    changesBtn.addEventListener("click", function () {
      if (!doc.changing) {
        showChanges(tab);
        return;
      }
      setChanges(tab, false);
      doc.body.focus();
    });
    // Edit is a switch: on, the box shows; off, the formatted text is back
    // (after the ask, when there is unsaved text).
    editBtn.addEventListener("click", function () {
      if (edit.active()) edit.leave(done);
      else edit.start(doc.view);
    });
    // Ctrl+C on a selection in the text: the clean forms, not the web
    // view's own. With no selection in the text, nothing changes.
    body.addEventListener("copy", function (e) {
      var data = window.DocClip.selection(body);
      if (data) window.DocClip.put(e, data);
    });
    filter.addEventListener("input", function () {
      drawList(doc);
    });
    filter.addEventListener("keydown", function (e) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        var last = doc.listDrawn.length - 1;
        if (last < 0) return;
        var to = doc.listActive + (e.key === "ArrowDown" ? 1 : -1);
        setActive(doc, Math.max(0, Math.min(last, to)));
      } else if (e.key === "Enter") {
        e.preventDefault();
        if (doc.listActive >= 0) choose(tab, doc.listActive);
      } else if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        hideList(doc, true);
      }
    });
    rows.addEventListener("click", function (e) {
      var row = e.target && e.target.closest ? e.target.closest(".doc-list-row") : null;
      if (!row) return;
      choose(tab, Array.prototype.indexOf.call(rows.children, row));
    });
    webOpen.addEventListener("click", function () {
      openWeb(tab);
    });
    webCancel.addEventListener("click", function () {
      closeWeb(doc, true);
    });
    body.addEventListener("click", function (e) {
      var b = e.target && e.target.closest ? e.target.closest("button.diagram-copy") : null;
      if (b) {
        copyDiagram(tab, b);
        return;
      }
      var a = linkAt(e.target);
      if (!a) return;
      e.preventDefault();
      act(tab, a);
    });
    panel.addEventListener("keydown", function (e) {
      var what = window.Keys.of(e);
      if (what === "back" || what === "forward") {
        e.preventDefault();
        go(tab, what === "back" ? -1 : 1);
        return;
      }
      if (e.key === "Escape" && doc.web) {
        e.preventDefault();
        closeWeb(doc, true);
        return;
      }
      if (e.key === "Escape" && doc.copyShown) {
        e.preventDefault();
        hideCopy(doc, true);
        return;
      }
      var a = linkAt(e.target);
      if (a && e.key === "Enter") {
        e.preventDefault();
        act(tab, a);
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

  function init(h) {
    hooks = h;
    width = readWidth();
    applyWidth();
    // Before xterm sees the key: the panel's two keys (keys.js) never reach
    // the shell. The key of the Changes view shows that view, and hides the
    // panel when that view is on show.
    document.addEventListener(
      "keydown",
      function (e) {
        var what = window.Keys.of(e);
        if (what !== "panel" && what !== "changes") return;
        e.preventDefault();
        e.stopPropagation();
        var tab = hooks.active();
        if (!tab) return;
        if (what === "panel" || (tab.doc.shown && tab.doc.changing)) toggle(tab);
        else showChanges(tab);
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
    window.DocChanges.init(hooks.active);
  }

  window.DocPanel = {
    init: init,
    attach: attach,
    open: open,
    pick: pick,
    toggle: toggle,
    unsaved: unsaved,
    leave: leave,
    // The file that the tab's panel shows, for a tab that moves to another
    // window (carry.js). None while the panel is hidden.
    path: function (tab) {
      return tab.doc && tab.doc.view && tab.doc.shown ? tab.doc.view.path : null;
    },
    // Broadcast mode changed: the file shows again, masked or not. A file
    // being edited keeps its text box (editing is off while the mode is on).
    // The quotes go: each holds a name and text that showed before.
    refresh: function (tab) {
      // An open confirm changes at once, not when the file is read again.
      if (tab.doc) paintWeb(tab.doc);
      if (tab.doc) tab.doc.quotes.empty();
      if (tab.doc && tab.doc.view && !tab.doc.editing) reload(tab);
      if (tab.doc) tab.doc.changes.again();
    },
  };
})();
