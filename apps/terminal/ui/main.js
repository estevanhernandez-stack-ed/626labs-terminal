(function () {
  "use strict";
  var tauri = window.__TAURI__;
  var invoke = tauri.core.invoke;
  // A page hears its own window only. An event for a tab goes to the window
  // that holds the tab (windows.rs); a listener with no target would hear
  // every window's events. What is sent to all windows still comes.
  var HERE = tauri.webviewWindow.getCurrentWebviewWindow().label;
  function listen(name, fn) {
    return tauri.event.listen(name, fn, { target: HERE });
  }

  var tabs = [];
  var active = null;
  var pending = []; // output that arrived before its tab knew its id
  var termHost = document.getElementById("term");
  var tabList = document.getElementById("tab-list");
  var shellPick = document.getElementById("shell-pick");
  var notice = document.getElementById("notice");

  // The strip scrolls when its tabs do not fit (strip.js).
  window.Strip.attach(tabList);

  function lastSegment(folder) {
    // On macOS a backslash is a plain character of a name.
    var between = window.Keys.isMac() ? /\// : /[\\/]/;
    var parts = String(folder).split(between).filter(function (p) {
      return p.length > 0;
    });
    return parts.length ? parts[parts.length - 1] : String(folder);
  }

  // The tab's name before the program in it sets a title: the folder.
  function showFolder(tab, folder) {
    tab.folder = String(folder);
    shownFolder(tab);
  }

  // The folder as the tab shows it. While broadcast mode is on Rust masks
  // it (`mask_for_display`), and until its answer the tab shows dots.
  function shownFolder(tab) {
    var seq = (tab.folderSeq = (tab.folderSeq || 0) + 1);
    var paint = function (where, name) {
      if (tab.closed || seq !== tab.folderSeq) return;
      tab.folderShown = where;
      tab.folderName = name;
      if (tab.titleSeq === 0 && !tab.nameShown) {
        tab.titleEl.textContent = name;
        tab.tabEl.title = where;
        // A tab with a mark says it in its tooltip too, and so does a
        // tab with a session's numbers.
        if (tab.mark || tab.meter) drawTab(tab);
      } else {
        drawTab(tab);
      }
    };
    if (!broadcast.on) {
      paint(tab.folder, lastSegment(tab.folder));
      return;
    }
    paint("\u2022\u2022\u2022", "\u2022\u2022\u2022");
    invoke("mask_for_display", { texts: [tab.folder, lastSegment(tab.folder)] }).then(
      function (r) {
        paint(r[0], r[1]);
      },
      function () {}
    );
  }

  // t is the answer of tab_title: plain text, already cut to length.
  function showTitle(tab, t) {
    tab.view = t;
    if (t.working === true) tab.workedAt = Date.now();
    // Since when the session works, for the desk (desk.js).
    if (t.working !== true) tab.workingSince = null;
    else if (typeof tab.workingSince !== "number") tab.workingSince = Date.now();
    drawTab(tab);
    // The session went on by itself: the mark comes off (rule in Rust). A
    // file that waits for the person keeps it.
    if (t.working === true && tab.mark !== null && !tab.heldDoc) attention(tab, "working");
  }

  // The name that the person gave the tab stays over the program's title
  // and over the folder. Rust cuts it to one plain line (`given` in
  // title.rs) and masks what shows while broadcast mode is on. An empty
  // name takes the name off. `keep` writes the list of tabs again.
  function nameTab(tab, raw, keep) {
    var seq = (tab.nameSeq = (tab.nameSeq || 0) + 1);
    invoke("tab_name", { raw: String(raw) }).then(
      function (n) {
        if (tab.closed || seq !== tab.nameSeq) return;
        tab.name = n.name;
        tab.nameShown = n.shown;
        drawTab(tab);
        if (keep) keepTabs();
      },
      function () {}
    );
  }

  // The person names the tab: a field in the tab, in the place of its
  // name. Enter or a click elsewhere takes the name, Escape leaves the tab
  // as it was, and an empty field takes the name off. A name that
  // broadcast mode masks is not put in the field: the field starts empty,
  // and left empty it changes nothing.
  function renameTab(tab) {
    if (tab.closed || tab.nameEl) return;
    var before = tab.name && tab.nameShown === tab.name ? tab.name : "";
    var field = document.createElement("input");
    field.type = "text";
    field.className = "tab-name";
    field.maxLength = 40;
    field.spellcheck = false;
    field.value = before;
    field.setAttribute("aria-label", "Tab name");
    tab.nameEl = field;
    tab.titleEl.hidden = true;
    tab.tabEl.insertBefore(field, tab.titleEl);
    var end = function (take) {
      if (tab.nameEl !== field) return;
      tab.nameEl = null;
      if (field.parentNode) field.parentNode.removeChild(field);
      tab.titleEl.hidden = false;
      if (take && field.value !== before) nameTab(tab, field.value, true);
      if (active === tab && !tab.closed && !(tab.bar && tab.bar.pending)) tab.term.focus();
    };
    field.addEventListener("keydown", function (e) {
      if (e.key === "Enter") end(true);
      else if (e.key === "Escape") end(false);
      else return;
      e.preventDefault();
      e.stopPropagation();
    });
    field.addEventListener("blur", function () {
      end(true);
    });
    // A press in the field is not a grip of the tab, and not a click on it.
    ["pointerdown", "mousedown", "click", "dblclick"].forEach(function (name) {
      field.addEventListener(name, function (e) {
        e.stopPropagation();
      });
    });
    // No menu in the field: not the tab's, and not the web view's.
    field.addEventListener("contextmenu", function (e) {
      e.preventDefault();
      e.stopPropagation();
    });
    field.focus();
    field.select();
  }

  // The tab's name, its state and its tooltip. A mark shows in place of
  // "working", in words and in shape too, not only as a colour: a tab that
  // asks has a filled dot and bold text, a tab that is done has a ring.
  function drawTab(tab) {
    var t = tab.view;
    var kind = tab.mark ? tab.mark.kind : null;
    var own = tab.nameShown || null;
    var name = own || (t ? t.text : tab.folderName === undefined ? tab.titleEl.textContent : tab.folderName);
    var folder = tab.folderShown === undefined ? tab.folder : tab.folderShown;
    var where = t && t.named ? t.text + " \u00b7 " + folder : folder;
    if (own) where = own + " \u00b7 " + where;
    tab.titleEl.textContent = name;
    tab.tabEl.classList.toggle("asks", kind === "asks");
    tab.tabEl.classList.toggle("done", kind === "done");
    tab.tabEl.classList.toggle("working", kind === null && !!t && t.working === true);
    var words = kind ? tab.mark.words || (kind === "asks" ? "Asks for you" : "Done") : "";
    // The progress is in words too, after the mark's.
    var more = progressWords(tab.progress);
    var said = words && more ? words + " \u00b7 " + more : words || more;
    tab.tabEl.title = said ? said + " \u00b7 " + where : where;
    var state = words ? ", " + words.toLowerCase() : t && t.working === true ? ", working" : "";
    if (more) state += ", progress " + more.toLowerCase();
    tab.tabEl.setAttribute("aria-label", name + state);
    // The session's numbers come last, in the tooltip and for a reader.
    var meter = meterWords(tab.meter, broadcast.on);
    if (meter) {
      tab.tabEl.title += " \u00b7 " + meter;
      tab.tabEl.setAttribute("aria-label", name + state + ", " + meter.toLowerCase());
    }
  }

  // The numbers of the tab's Claude Code session (tab_meter.rs), in our own
  // words: how full the context is, what the session cost, the model. On
  // air no sum of money is said.
  function meterWords(m, onAir) {
    if (!m) return "";
    var parts = [];
    if (m.percent !== null) parts.push("Context " + m.percent + "%");
    if (m.cents !== null && !onAir) parts.push("$" + (m.cents / 100).toFixed(2));
    if (m.model !== null) parts.push(m.model);
    return parts.join(" \u00b7 ");
  }

  // Shows the numbers: a thin line on the tab's lower edge as long as the
  // context is full, and the words in the tooltip. m is the `tab-meter`
  // event, or null. With no value the session ended, and the line goes.
  // Rust checked the ranges; a value of another kind is no value here.
  var METER_HIGH = 80;
  function showMeter(tab, m) {
    var whole = function (v, top) {
      return typeof v === "number" && isFinite(v) && v >= 0 && v <= top ? Math.round(v) : null;
    };
    var percent = m ? whole(m.percent, 100) : null;
    var cents = m ? whole(m.cents, 99999999) : null;
    var model = m && typeof m.model === "string" && /^[A-Za-z0-9][A-Za-z0-9 .()-]{0,39}$/.test(m.model) ? m.model : null;
    var none = percent === null && cents === null && model === null;
    tab.meter = none ? null : { percent: percent, cents: cents, model: model };
    tab.meterEl.style.width = percent === null ? "" : percent + "%";
    tab.tabEl.classList.toggle("meter", percent !== null);
    tab.tabEl.classList.toggle("meter-high", percent !== null && percent >= METER_HIGH);
    drawTab(tab);
  }

  // The words for a tab's progress: our own, never the program's.
  function progressWords(p) {
    if (!p || p.state === "none") return "";
    var at = typeof p.percent === "number" ? "" + p.percent + "%" : "";
    if (p.state === "value") return at;
    if (p.state === "busy") return "Busy";
    if (p.state === "error") return at ? "Error " + at : "Error";
    if (p.state === "paused") return at ? "Paused " + at : "Paused";
    return "";
  }

  // The progress that the program in the tab reports (OSC 9;4), as a bar
  // on the top edge of the tab. p is the answer of tab_progress (the rule
  // is in progress.rs), or null for no bar. The bar's length is the amount;
  // an error or a pause with no amount fills the bar; a busy bar moves.
  function showProgress(tab, p) {
    if (!p || p.state === "none") p = null;
    tab.progress = p;
    ["value", "error", "busy", "paused"].forEach(function (s) {
      tab.tabEl.classList.toggle("progress-" + s, p !== null && p.state === s);
    });
    if (p === null) {
      tab.progressEl.style.width = "";
    } else {
      var wide = p.state === "busy" ? null : typeof p.percent === "number" ? p.percent : 100;
      tab.progressEl.style.width = wide === null ? "" : wide + "%";
    }
    drawTab(tab);
  }

  // The person came back to the window: they see the chosen tab.
  window.addEventListener("focus", function () {
    if (active) attention(active, "touched");
  });

  // One signal for the tab's mark: "bell", "working" or "touched". The rule
  // is in attention.rs. A touch clears at once, so the mark never lags a
  // click; a late answer for an older signal is dropped.
  function attention(tab, signal) {
    var seq = ++tab.attnSeq;
    if (signal === "touched") {
      // The person has seen every bell so far (stage_frame.rs).
      tab.seenRings = tab.rings;
      if (tab.mark === null) return;
      tab.mark = null;
      drawTab(tab);
      return;
    }
    var mark = tab.mark;
    // A bell says more than "this tab opened behind": it gets its own mark.
    // So does the word of the session's own hook.
    if (signal !== "working" && mark && mark.what === "opened") mark = null;
    invoke("tab_attention", {
      mark: mark,
      signal: signal,
      now: Date.now(),
      seen: active === tab && document.hasFocus(),
      workedAt: tab.workedAt,
    }).then(function (mark) {
      if (tab.closed || seq !== tab.attnSeq) return;
      tab.mark = mark && (mark.kind === "asks" || mark.kind === "done") ? mark : null;
      drawTab(tab);
    });
  }

  // The notice line. A message can hold an error's own text, so on air it
  // goes through the mask, and shows dots until the answer comes.
  var noticeText = "";
  var noticeSeq = 0;
  function paintNotice() {
    var seq = ++noticeSeq;
    if (!broadcast.on) {
      notice.textContent = noticeText;
      return;
    }
    notice.textContent = "\u2022\u2022\u2022";
    invoke("mask_for_display", { texts: [noticeText] }).then(
      function (r) {
        if (seq === noticeSeq) notice.textContent = r[0];
      },
      function () {}
    );
  }
  function showNotice(message) {
    noticeText = String(message);
    paintNotice();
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

  // An emoji is two cells wide (the Unicode 11 widths), as the Windows
  // console host counts it. xterm.js alone counts by Unicode 6: one cell,
  // so the picture was cut and the text after it stood one cell to the
  // left of where the program put it. A tab works with the old widths.
  function wideEmoji(term) {
    try {
      term.loadAddon(new window.Unicode11Addon.Unicode11Addon());
      term.unicode.activeVersion = "11";
    } catch (e) {
      /* the old widths stay */
    }
  }

  // Pictures in a tab: Sixel, and the inline image of iTerm2 (OSC 1337,
  // PNG, JPEG or GIF), on Microsoft's newer console host only (host.rs).
  // That host passes both on to the page and lets the page place the text
  // after a picture. Windows's own host passes part of a picture on and
  // then writes the next lines over it, so a tab on that host gets no
  // pictures, as before. A Unix pty ("unix") passes every byte on, so it
  // gets pictures too. The limits are for one tab. A picture over a limit is not drawn,
  // and the oldest pictures go when the store is full. The page asks for
  // no file and saves none: a picture is the bytes that the program wrote.
  // A tab works without pictures.
  var PICTURES = {
    // The window reports are set in one place, where the terminal is made.
    enableSizeReports: false,
    sixelSupport: true,
    sixelScrolling: true,
    sixelPaletteLimit: 256,
    iipSupport: true,
    showPlaceholder: true,
    // 3840 x 2160: one picture as large as a 4K screen.
    pixelLimit: 8294400,
    // Bytes of one picture as the program sends it.
    sixelSizeLimit: 10000000,
    iipSizeLimit: 10000000,
    // MB of drawn pictures that one tab keeps.
    storageLimit: 32,
  };
  function pictures(term, host) {
    if (host !== "new" && host !== "unix") return null;
    try {
      var addon = new window.ImageAddon.ImageAddon(PICTURES);
      term.loadAddon(addon);
      return addon;
    } catch (e) {
      /* text only */
      return null;
    }
  }

  // On air a tab shows no picture: a mask cannot judge pixels. Rust drops a
  // new picture before it comes here (broadcast/stream.rs). The ones a tab
  // drew before the mode turned on go here: once now, and once after the
  // output that still waits to be written.
  function clearPictures(tab) {
    if (!tab.pictures) return;
    var clear = function () {
      try {
        tab.pictures.reset();
      } catch (e) {
        /* nothing was drawn */
      }
    };
    clear();
    tab.term.write("", clear);
  }

  // The console host of the tab decides how a width is counted (host.rs).
  // The newer host counts by grapheme, as this addon does: a flag, a
  // family, a keycap and an emoji with a selector are two cells each. On
  // Windows's own host the Unicode 11 widths above are the closer match,
  // and the window says once that the newer host did not start. A Unix pty
  // ("unix") has no host in between, so it counts by grapheme too.
  var hostTold = false;
  function widthsFor(term, host) {
    var why = "The newer console host did not start, so tabs run on the one of Windows. Some emoji can stand one cell off, and pictures do not show.";
    if (host === "new" || host === "unix") {
      try {
        term.loadAddon(new window.UnicodeGraphemesAddon.UnicodeGraphemesAddon());
        term.unicode.activeVersion = "15-graphemes";
        return;
      } catch (e) {
        why = "The grapheme widths did not load. Some emoji can stand one cell off.";
      }
    }
    if (hostTold) return;
    hostTold = true;
    showNotice(why);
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

  // May this tab come to the front? On air only the person's own action
  // moves the front tab. What a program asked for stays behind it.
  function mayTakeFront(onAir, byPerson, hasFront) {
    return byPerson || !onAir || !hasFront;
  }

  // The mark of what waits behind the front tab: one of the two marks of a
  // tab, with words of its own. `what` is "request" or "opened".
  function markWaiting(tab, kind, words, what) {
    tab.attnSeq += 1;
    tab.mark = { at: Date.now(), kind: kind, words: words, what: what };
    drawTab(tab);
  }

  // A tab that opens behind the front one. Its pane has its size but does
  // not show, so the shell gets the true width.
  function openBehind(tab) {
    tab.pane.classList.add("behind");
    if (tab.bar && tab.bar.pending) markWaiting(tab, "asks", "Asks for you", "request");
    else markWaiting(tab, "done", "Opened behind", "opened");
  }

  // A file for a tab that is not in front waits for the person to go there.
  function holdDoc(tab, path) {
    tab.heldDoc = path;
    if (tab.mark === null || tab.mark.what === "opened") {
      markWaiting(tab, "done", "A file waits", "opened");
    }
  }

  window.Gpu.resized = refit;

  function activate(tab) {
    active = tab;
    // The person chose this tab: its mark comes off.
    attention(tab, "touched");
    tabs.forEach(function (t) {
      var on = t === tab;
      t.pane.classList.toggle("hidden", !on);
      t.pane.classList.remove("behind");
      t.tabEl.classList.toggle("active", on);
      t.tabEl.setAttribute("aria-selected", on ? "true" : "false");
    });
    window.Gpu.wake(tab);
    refit(tab);
    // The tab in front is in view, also in a strip that scrolls.
    window.Strip.reveal(tabList, tab.tabEl);
    // A tab with an open approval bar keeps keyboard focus on the bar
    // container, never on a button, so a stray Enter cannot approve.
    if (tab.bar && tab.bar.pending) tab.bar.el.focus();
    else tab.term.focus();
    keepTabs();
    if (tab.heldDoc) {
      var held = tab.heldDoc;
      tab.heldDoc = null;
      window.DocPanel.open(tab, held, null);
    }
  }

  // The strip, for the next start (reopen.rs): the numbers of the tabs in
  // their order, each tab's role, and the tab in front. Rust has its own
  // note of each tab's folder and shell, takes a report only from the
  // first window, and writes its file only when the list changed. An empty
  // strip is the window on its way out, and says nothing: the tabs of a
  // window that the person closed come back too.
  function keepTabs() {
    var rows = [];
    tabs.forEach(function (t) {
      if (t.id !== null && !t.closed) rows.push({ id: t.id, role: t.role || null, name: t.name || null });
    });
    if (!rows.length) return;
    invoke("tab_list", { rows: rows, front: active && active.id !== null ? active.id : null });
  }

  // The tabs of the last run. Rust gave a role for each and keeps the rest:
  // each tab asks for its shell by its place in the list (`reopen` in
  // newTab). Gives the tab in front, or null when no tab was kept.
  function comeBack(list, front) {
    if (!Array.isArray(list) || !list.length) return null;
    var made = list.map(function (kept, i) {
      return newTab(null, { reopen: i, role: kept ? kept.role : null, name: kept ? kept.name : null });
    });
    var tab = made[typeof front === "number" && made[front] ? front : 0];
    activate(tab);
    return tab;
  }

  // A tab with unsaved text in its editor asks first (edit.js).
  function closeTab(tab) {
    if (tab.closed) return;
    if (!window.DocPanel.unsaved(tab)) {
      endTab(tab);
      return;
    }
    activate(tab);
    window.DocPanel.leave(tab, function () {
      endTab(tab);
    });
  }

  // `moved`: the tab went to another window. Its shell goes on there, so
  // it is not ended here.
  function endTab(tab, moved) {
    if (tab.closed) return;
    tab.closed = true;
    var idx = tabs.indexOf(tab);
    tabs.splice(idx, 1);
    // A closed Claude tab can come back: the list counts it after the kill.
    if (tab.id !== null && moved !== true) {
      invoke("pty_kill", { id: tab.id }).then(refreshClosed, refreshClosed);
    }
    window.Stage.detach(tab);
    tab.term.dispose();
    tab.pane.remove();
    tab.tabEl.remove();
    if (tabs.length === 0) {
      invoke("close_window");
      return;
    }
    if (active === tab) activate(tabs[Math.min(idx, tabs.length - 1)]);
    else keepTabs();
  }

  // ---- Auto-close of a tab whose request ended without running.
  var AUTO_CLOSE_SECONDS = 8;
  var ENDED_STATES = ["denied", "expired", "withdrawn"];

  // Pure. Close an ended-without-running tab only if the person has not
  // touched it and it is not the last tab. A tab whose command ran
  // ("running") never closes. No automated test: this file has no JS runner.
  function shouldAutoClose(state, touched, tabCount) {
    return ENDED_STATES.indexOf(state) !== -1 && !touched && tabCount > 1;
  }

  function stopAutoClose(tab) {
    if (tab.autoClose === null) return;
    clearInterval(tab.autoClose.timer);
    tab.autoClose = null;
    if (tab.bar) tab.bar.statusEl.textContent = tab.bar.baseText;
  }

  function touch(tab) {
    tab.touched = true;
    stopAutoClose(tab);
  }

  // On air the front tab closes only for the person: when it goes, the tab
  // beside it comes to the front, and that one may have opened behind.
  function holdsFront(tab) {
    return broadcast.on && active === tab;
  }

  function startAutoClose(tab) {
    if (tab.autoClose !== null || tab.closed || !tab.bar) return;
    if (holdsFront(tab)) return;
    var bar = tab.bar;
    var ac = { left: AUTO_CLOSE_SECONDS, timer: null };
    tab.autoClose = ac;
    function show() {
      bar.statusEl.textContent = bar.baseText + ". Closing in " + ac.left + " s";
    }
    show();
    ac.timer = setInterval(function () {
      ac.left -= 1;
      if (holdsFront(tab) || !shouldAutoClose(bar.state, tab.touched, tabs.length)) {
        stopAutoClose(tab);
        return;
      }
      if (ac.left <= 0) {
        clearInterval(ac.timer);
        tab.autoClose = null;
        closeTab(tab);
        return;
      }
      show();
    }, 1000);
  }

  // ---- The result of a recipe that sends it back. The shell of such a tab
  // leaves two marks: C when the command is about to run, D when the next
  // prompt comes. The text between them is read from the xterm buffer, so it
  // is what a person sees. Rust decides whether anything is sent. PowerShell
  // leaves a mark as its title for a moment, with the cursor's place
  // (shell_report.rs). zsh and bash on macOS send OSC 6262, which a Unix pty
  // keeps in its place (shell_report/unix.rs).
  var MARK =
    /6262;(?:(C)|(D));([0-9a-f]{32})(?:;(-?\d{1,10}))?;(\d{1,5});(\d{1,5})$/;

  // Every line from the start mark to the cursor, wrapped rows joined. Null
  // when the state is not clear.
  function finishedText(term, start) {
    var buf = term.buffer.active;
    if (buf.type !== "normal" || !start.marker) return null;
    var first = start.marker.line;
    var fromCol = start.col;
    var headGone = false;
    if (start.marker.isDisposed || first < 0) {
      // The start scrolled out of a full buffer: all that is left came after
      // it. In a buffer that is not full, something cleared the screen.
      if (buf.length < term.options.scrollback + term.rows) return null;
      first = 0;
      fromCol = 0;
      headGone = true;
    }
    var last = buf.baseY + buf.cursorY;
    if (first > last) return null;
    var lines = [];
    for (var y = first; y <= last; y++) {
      var row = buf.getLine(y);
      if (!row) return null;
      var next = y < last ? buf.getLine(y + 1) : null;
      var wraps = !!next && next.isWrapped;
      var text = row.translateToString(
        !wraps,
        y === first ? fromCol : 0,
        y === last ? buf.cursorX : term.cols
      );
      if (row.isWrapped && y > first) lines[lines.length - 1] += text;
      else lines.push(text);
    }
    // The first line lost its head, and with it maybe a telling name.
    if (headGone && buf.getLine(0).isWrapped) lines.shift();
    return lines.join("\n");
  }

  function watchResult(tab, nonce) {
    var term = tab.term;
    var start = null;
    var done = false;
    function onTitle(title) {
      var m = MARK.exec(title);
      if (!m || m[3] !== nonce) return false;
      // The mark is in order only when the cursor is where the shell left it.
      var buf = term.buffer.active;
      var inPlace =
        buf.cursorY === Number(m[5]) &&
        Math.min(buf.cursorX, term.cols - 1) === Number(m[6]);
      mark(m[1], m[3], m[4], inPlace);
      return true;
    }
    // A mark with no nonce or another one is dropped here. An OSC that we do
    // not know is never drawn.
    function onOsc(data) {
      var m = /^(?:(C)|(D));([0-9a-f]{32})(?:;(\d{1,3}))?$/.exec(data);
      if (m && m[3] === nonce) mark(m[1], m[3], m[4], true);
      return true;
    }
    function mark(began, sent, code, inPlace) {
      var buf = term.buffer.active;
      if (began) {
        // Only the first command in this tab is the approved one.
        if (start === null) {
          start = {
            marker: inPlace ? term.registerMarker(0) : null,
            col: buf.cursorX,
          };
        }
      } else if (start !== null && !done) {
        done = true;
        var text = inPlace && code !== undefined ? finishedText(term, start) : null;
        if (text !== null) {
          // The smoke run reads this (smoke.js).
          tab.result = { exitCode: Number(code), output: text };
          invoke("run_finished", {
            tab: tab.id,
            nonce: sent,
            exitCode: Number(code),
            output: text,
          }).catch(function () {});
        }
      }
    }
    if (window.Keys.isMac()) {
      term.parser.registerOscHandler(6262, onOsc);
      return;
    }
    // 0 sets the title and the icon name, 2 the title alone.
    term.parser.registerOscHandler(0, onTitle);
    term.parser.registerOscHandler(2, onTitle);
  }

  function step(delta) {
    if (!active || tabs.length < 2) return;
    var i = tabs.indexOf(active);
    activate(tabs[(i + delta + tabs.length) % tabs.length]);
  }

  // The actions of the window that a shell must not get (keys.js).
  var TAB_ACTIONS = ["new", "close", "next", "prev", "broadcast", "stage", "window", "needs", "agent", "desk"];

  // Copies the selected text of a tab. xterm answers the page's own copy
  // event with its selection; the clipboard call is for a web view that
  // refuses that command. With nothing selected the clipboard stays as it
  // is. On Windows the selection is cleared after, so the next Ctrl+C is
  // the interrupt again. On macOS it stays, as in every Mac terminal.
  function copySelection(term) {
    if (!term.hasSelection()) return;
    var text = term.getSelection();
    if (!document.execCommand("copy") && navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).catch(function () {});
    }
    if (!window.Keys.isMac()) term.clearSelection();
  }

  // Sends the shell what Ctrl+V sends. Rust picks it (paste.rs): the
  // clipboard's text, when the program in the tab asked for pastes or the
  // text is one line, or else a key, and the program reads the clipboard
  // itself. The window reads no clipboard. The tab counts as touched, as
  // for any key.
  function pasteKey(tab) {
    attention(tab, "touched");
    touch(tab);
    window.Stage.person(tab, null);
    if (tab.id !== null && !tab.exited) {
      invoke("pty_paste_key", {
        id: tab.id,
        bracketed: tab.term.modes.bracketedPasteMode === true,
      });
    }
  }

  // A paste by the mouse needs a shell that runs and no approval bar that
  // waits: a stray click must not put text into a shell whose command
  // waits for a decision.
  function mousePaste(tab) {
    return tab.id !== null && !tab.exited && !tab.closed && !(tab.bar && tab.bar.pending);
  }

  // Windows only (the listener leaves macOS to the system's menu). A right
  // click in a shell does one thing, by the rule of Windows Terminal: it
  // copies the selected text, or it pastes when nothing is selected. With
  // Shift it opens the Terminal's own menu, and so does the menu key. The
  // web view's menu never shows.
  //
  // A program that takes the mouse (Claude Code in fullscreen mode) got the
  // click from xterm already, and what the click does is the program's:
  // the Terminal adds nothing to it. Shift goes round the program, as it
  // does for a selection.
  function rightClick(tab, e) {
    var term = tab.term;
    if (e.shiftKey || e.button !== 2) {
      tabMenu(tab, e.clientX, e.clientY);
      return;
    }
    if (term.modes.mouseTrackingMode !== "none") return;
    term.focus();
    if (term.hasSelection()) copySelection(term);
    else if (mousePaste(tab)) pasteKey(tab);
  }

  // The roles of the Stage's cast (stage.js), from its fixed list: a second
  // menu, in the place of the first. On air a card of the tab carries the
  // role's colour, shape and name, and shows on the tab in front too.
  function roleMenu(tab, x, y) {
    var term = tab.term;
    var items = window.Stage.roles().map(function (role) {
      return {
        label: role.name,
        key: tab.role === role.id ? "On" : "",
        enabled: true,
        run: function () {
          showNotice(window.Stage.cast(tab, role.id));
          keepTabs();
        },
      };
    });
    items.push({
      label: "No role",
      key: tab.role ? "" : "On",
      enabled: true,
      run: function () {
        showNotice(window.Stage.cast(tab, null));
        keepTabs();
      },
    });
    window.TabMenu.open(x, y, items, function () {
      if (active === tab && !tab.closed && !(tab.bar && tab.bar.pending)) term.focus();
    });
  }

  // The menu of a tab (tabmenu.js). Clear empties the lines above the prompt;
  // a program that draws the whole screen owns its screen, so the item is
  // off there.
  function tabMenu(tab, x, y) {
    var term = tab.term;
    window.TabMenu.open(
      x,
      y,
      [
        {
          label: "Copy",
          key: "Ctrl+Shift+C",
          enabled: term.hasSelection(),
          run: function () {
            copySelection(term);
          },
        },
        {
          label: "Paste",
          key: "Ctrl+V",
          enabled: mousePaste(tab),
          run: function () {
            pasteKey(tab);
          },
        },
        {
          label: "Select all",
          key: "",
          enabled: true,
          run: function () {
            term.selectAll();
          },
        },
        {
          label: broadcast.on ? "Turn broadcast mode off" : "Turn broadcast mode on",
          key: window.Keys.hint("broadcast"),
          enabled: true,
          run: function () {
            setBroadcast(!broadcast.on);
          },
        },
        {
          label: "Role: " + window.Stage.roleName(tab),
          key: "",
          enabled: true,
          run: function () {
            roleMenu(tab, x, y);
          },
        },
        {
          label: tab.name ? "Rename tab: " + (tab.nameShown || tab.name) : "Name this tab",
          key: "",
          enabled: true,
          run: function () {
            renameTab(tab);
          },
        },
        {
          label: "New agent tab",
          key: window.Keys.hint("agent"),
          enabled: true,
          run: agentTab,
        },
        {
          label: "New window",
          key: window.Keys.hint("window"),
          enabled: true,
          run: newWindow,
        },
        {
          label: "Move to new window",
          key: "",
          enabled: mayMove(tab),
          run: function () {
            moveOut(tab);
          },
        },
      ]
        .concat(
          targets.map(function (t) {
            return {
              label: "Move to " + t.title,
              key: "",
              enabled: mayJoin(tab),
              run: function () {
                moveOut(tab, false, t.label);
              },
            };
          })
        )
        .concat([
        {
          label: "Clear",
          key: "",
          enabled: term.buffer.active.type !== "alternate",
          run: function () {
            term.clear();
          },
        },
      ]),
      function () {
        if (active === tab && !tab.closed && !(tab.bar && tab.bar.pending)) term.focus();
      }
    );
  }

  // "New agent tab" (agent_tab.rs): a tab for one Claude Code session that
  // works in a git worktree of its own. The person gives a name in a field
  // beside the tabs. Rust checks the name and finds the top of this tab's
  // repository; the new tab opens there, with the name, and Rust puts
  // `claude --worktree <name>` in its prompt. Nothing presses Enter: the
  // person sends the line, or not. Escape, an empty field or a click
  // elsewhere opens nothing. A name that an open agent tab of this window
  // has opens no second tab: that tab comes to the front.
  var AGENT_OPEN = "An agent tab with that name is open. It is in front now.";
  var agentAsk = null;
  function agentTab() {
    if (agentAsk) {
      agentAsk.focus();
      return;
    }
    var folder = active && active.folder ? active.folder : null;
    var slot = document.createElement("div");
    slot.className = "agent-ask";
    var field = document.createElement("input");
    field.type = "text";
    field.maxLength = 40;
    field.spellcheck = false;
    field.placeholder = "Agent name";
    field.setAttribute("aria-label", "Name of the new agent tab");
    slot.appendChild(field);
    var strip = document.getElementById("tabs");
    strip.insertBefore(slot, document.getElementById("new-tab"));
    agentAsk = field;
    var asked = false;
    var end = function () {
      if (agentAsk !== field) return;
      agentAsk = null;
      if (slot.parentNode) slot.parentNode.removeChild(slot);
    };
    var back = function () {
      end();
      if (active && !active.closed && !(active.bar && active.bar.pending)) active.term.focus();
    };
    var take = function () {
      var name = field.value;
      if (asked) return;
      if (!name) {
        back();
        return;
      }
      var same = tabs.filter(function (t) {
        return !t.closed && t.agent === name;
      })[0];
      if (same) {
        end();
        activate(same);
        showNotice(AGENT_OPEN);
        return;
      }
      asked = true;
      invoke("agent_place", { folder: folder, name: name }).then(
        function (place) {
          if (agentAsk !== field) return;
          end();
          newTab(String(place), { agent: name });
        },
        function (err) {
          asked = false;
          if (agentAsk !== field) return;
          showNotice(String(err));
          field.focus();
          field.select();
        }
      );
    };
    field.addEventListener("keydown", function (e) {
      if (e.key === "Enter") take();
      else if (e.key === "Escape") back();
      else return;
      e.preventDefault();
      e.stopPropagation();
    });
    field.addEventListener("blur", function () {
      if (!asked) end();
    });
    field.focus();
  }

  function runKey(which) {
    if (which === "new") newTab(null);
    else if (which === "close") {
      if (active) closeTab(active);
    } else if (which === "next") step(1);
    else if (which === "prev") step(-1);
    else if (which === "broadcast") setBroadcast(!broadcast.on);
    else if (which === "stage") flipStage();
    else if (which === "window") newWindow();
    else if (which === "needs") goNeeds();
    else if (which === "agent") agentTab();
    else if (which === "desk") toggleDesk();
  }

  // ---- The tabs that need the person (needs.js has the rule, needs.rs
  // the other windows). One key goes to the next such tab; the count in
  // the title row does the same by a click.
  var needsBtn = document.getElementById("needs");
  var needsElsewhere = 0;
  var needsSent = "";
  var needsShown = -1;

  // One look every 250 ms, as for the tally: a new way to change a tab's
  // mark cannot be forgotten here. Rust gets the numbers of the tabs only
  // when they change, and answers with the count of the other windows.
  var NEEDS_LOOK_MS = 250;
  function needsLook() {
    var said = window.Needs.lists(tabs, active);
    var key = JSON.stringify(said);
    if (key !== needsSent) {
      needsSent = key;
      invoke("tab_needs", said).then(needsCame, function () {});
    }
    var n = window.Needs.count(tabs, active) + needsElsewhere;
    if (n === needsShown) return;
    needsShown = n;
    needsBtn.hidden = n === 0;
    if (n > 0) needsBtn.textContent = window.Needs.words(n);
  }
  function needsCame(n) {
    needsElsewhere = window.Needs.sent(n);
    needsLook();
  }
  setInterval(needsLook, NEEDS_LOOK_MS);

  // To the next tab that needs the person: in this window first, then in
  // the window that the person used before this one (Rust brings it
  // forward and sends "needs-go" there). With no such tab nothing happens.
  function goNeeds() {
    var tab = window.Needs.next(tabs, active);
    if (tab) activate(tab);
    else invoke("needs_next").catch(function () {});
  }
  needsBtn.addEventListener("click", goNeeds);

  // ---- The desk: every tab of every window on one view (desk.js has the
  // rules, desk.rs the other windows). One key opens it. A card holds no
  // text of a tab's program. Its name is the person's, an agent tab's or
  // the folder's, never the title that a program set. The desk does not
  // open on air.
  var deskEl = document.getElementById("desk");
  var deskRows = document.getElementById("desk-rows");
  var deskSum = document.getElementById("desk-sum");
  var DESK_ON_AIR = "The desk does not open on air.";
  // The words of a time move on: the cards are drawn again this often.
  var DESK_AGAIN_MS = 20000;
  var deskSent = "";
  var deskList = [];
  var deskGit = {};
  var deskSeq = 0;
  var deskWalk = 0;
  var deskAgain = null;
  var deskFirst = false;

  // One look every 250 ms, as for the tabs that need the person: Rust gets
  // this window's cards only when they change. On air the report is empty,
  // so the desk holds no name of a tab during a stream.
  function deskLook() {
    var said = broadcast.on ? [] : window.Desk.cards(tabs, active);
    var key = JSON.stringify(said);
    if (key === deskSent) return;
    deskSent = key;
    invoke("desk_report", { cards: said }).catch(function () {});
  }
  setInterval(deskLook, NEEDS_LOOK_MS);

  function deskOpen() {
    return !deskEl.hidden;
  }

  // Closes the view and forgets what it held. With focus the keyboard
  // goes back to the tab in front.
  function closeDesk(focus) {
    if (!deskOpen()) return;
    deskEl.hidden = true;
    deskSeq += 1;
    deskWalk += 1;
    clearInterval(deskAgain);
    deskAgain = null;
    deskRows.textContent = "";
    deskSum.textContent = "";
    deskList = [];
    deskGit = {};
    if (focus && active && active.term) active.term.focus();
  }

  // A click on a card, or Enter on it: to that tab. A tab of this window
  // comes in front here; for another window Rust brings that window
  // forward and sends it "desk-go".
  function deskGo(row, c) {
    closeDesk(false);
    if (!row.here) {
      invoke("desk_go", { tab: c.tab }).catch(function () {});
      return;
    }
    var tab = byId(c.tab);
    if (tab && !tab.closed) activate(tab);
    else if (active && active.term) active.term.focus();
  }

  // One card. Every text is set as text.
  function deskCard(row, c, now) {
    var el = document.createElement("button");
    el.type = "button";
    el.className = "desk-card" + (c.state ? " " + c.state : "") + (c.front ? " front" : "");
    el.setAttribute("data-tab", String(c.tab));
    var line = function (cls, text) {
      var s = document.createElement("span");
      s.className = cls;
      s.textContent = text;
      el.appendChild(s);
      return s;
    };
    line("desk-name", c.name);
    line("desk-state", window.Desk.words(c, now));
    // The whole folder is the card's tooltip. Its last part is a line of
    // its own only when the name does not say it already.
    if (c.folder !== null) {
      el.title = c.folder;
      if (window.Desk.last(c.folder) !== c.name) line("desk-folder", window.Desk.last(c.folder));
    }
    var git = window.Desk.git(deskGit[window.Desk.keyOf(c)]);
    if (git) line("desk-git", git);
    if (c.percent !== null) {
      line("desk-context", "Context " + c.percent + "%");
      var fill = document.createElement("span");
      fill.style.width = c.percent + "%";
      line("desk-meter", "").appendChild(fill);
      if (c.percent >= METER_HIGH) el.classList.add("meter-high");
    }
    el.addEventListener("click", function () {
      deskGo(row, c);
    });
    return el;
  }

  // Draws the cards from what is held. The card that had the keyboard
  // keeps it; at the first draw it goes to the first card that asks, or to
  // this window's tab in front.
  function drawDesk() {
    var now = Date.now();
    var at = document.activeElement;
    var had = at && deskRows.contains(at) ? at.getAttribute("data-tab") : null;
    deskSum.textContent = window.Desk.head(deskList);
    deskRows.textContent = "";
    deskList.forEach(function (row) {
      var group = document.createElement("section");
      group.className = "desk-window";
      var name = document.createElement("h2");
      name.className = "desk-window-name";
      name.textContent = row.here ? row.title + " \u00b7 this window" : row.title;
      group.appendChild(name);
      var list = document.createElement("div");
      list.className = "desk-cards";
      row.cards.forEach(function (c) {
        list.appendChild(deskCard(row, c, now));
      });
      group.appendChild(list);
      deskRows.appendChild(group);
    });
    var to = null;
    if (deskFirst) to = deskRows.querySelector(".desk-card.asks") || deskRows.querySelector(".desk-card.front") || deskRows.querySelector(".desk-card");
    else if (had !== null && /^[0-9]+$/.test(had)) to = deskRows.querySelector('.desk-card[data-tab="' + had + '"]');
    if (deskFirst && deskList.length) deskFirst = false;
    if (to) to.focus();
  }

  // Asks git about each folder, one at a time: the branch and how many
  // files changed (the changes view's own command, read only).
  function deskFolders(walk, list, i) {
    if (walk !== deskWalk || !deskOpen() || i >= list.length) return;
    var f = list[i];
    var next = function (g) {
      if (walk !== deskWalk || !deskOpen()) return;
      deskGit[f.key] = g;
      drawDesk();
      deskFolders(walk, list, i + 1);
    };
    invoke("changes_list", { folder: f.folder, agent: f.agent, scope: "work" }).then(next, function () {
      next(null);
    });
  }

  // Reads the list of every window. With git, the folders are asked about
  // after it.
  function readDesk(git) {
    var seq = (deskSeq += 1);
    invoke("desk_list").then(
      function (list) {
        if (seq !== deskSeq || !deskOpen()) return;
        deskList = window.Desk.rows(list);
        drawDesk();
        if (git) deskFolders(deskWalk, window.Desk.folders(deskList), 0);
      },
      function (err) {
        if (seq !== deskSeq || !deskOpen()) return;
        closeDesk(true);
        showNotice(String(err));
      }
    );
  }

  function openDesk() {
    if (broadcast.on) {
      showNotice(DESK_ON_AIR);
      return;
    }
    deskEl.style.top = termHost.getBoundingClientRect().top + "px";
    deskEl.hidden = false;
    deskFirst = true;
    deskGit = {};
    deskWalk += 1;
    // This window's cards as they are now, then the list.
    var said = window.Desk.cards(tabs, active);
    deskSent = JSON.stringify(said);
    var read = function () {
      readDesk(true);
    };
    invoke("desk_report", { cards: said }).then(read, read);
    deskAgain = setInterval(function () {
      if (deskOpen()) drawDesk();
    }, DESK_AGAIN_MS);
    document.getElementById("desk-close").focus();
  }

  function toggleDesk() {
    if (deskOpen()) closeDesk(true);
    else openDesk();
  }

  document.getElementById("desk-close").addEventListener("click", function () {
    closeDesk(true);
  });
  document.getElementById("desk-refresh").addEventListener("click", function () {
    if (!deskOpen()) return;
    deskGit = {};
    deskWalk += 1;
    readDesk(true);
  });
  // Escape closes the desk, and the arrows go from card to card.
  deskEl.addEventListener("keydown", function (e) {
    if (e.key === "Escape") {
      e.preventDefault();
      closeDesk(true);
      return;
    }
    var step = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    var cards = Array.prototype.slice.call(deskRows.querySelectorAll(".desk-card"));
    if (step === 0 || !cards.length) return;
    e.preventDefault();
    var at = cards.indexOf(document.activeElement);
    var to = cards[at === -1 ? 0 : (at + step + cards.length) % cards.length];
    to.focus();
  });

  // ---- A tab moves to a new window. Its shell goes on. Rust keeps what the
  // shell makes on the way and has the rules (windows.rs); the screen and
  // the page's own things of the tab go in the carry (carry.js).

  // Rust says no for more reasons, with a sentence (a request that waits,
  // no more windows).
  function movable(tab) {
    return (
      tab.id !== null &&
      !tab.closed &&
      !tab.exited &&
      tab.moving !== true &&
      !(tab.bar && tab.bar.pending) &&
      !window.DocPanel.unsaved(tab)
    );
  }

  // To a new window. The last tab stays: its window would close and the
  // new one would be the same window in another place.
  function mayMove(tab) {
    return tabs.length > 1 && movable(tab);
  }

  // The other windows that a tab can move into: Rust's list, with a label
  // and a title each. It is asked for again when the window gets the
  // keyboard and when a press starts in the tab strip.
  var targets = [];
  function refreshTargets() {
    invoke("tab_move_targets").then(
      function (list) {
        targets = Array.isArray(list) ? list : [];
      },
      function () {
        targets = [];
      }
    );
  }

  // Into another window that is open. A window's only tab can go too: its
  // window then closes.
  function mayJoin(tab) {
    return targets.length > 0 && movable(tab);
  }

  // `dropped`: the tab was dragged out. Rust reads where the pointer is:
  // on the tab strip of another window the tab goes into that window, else
  // a new window opens there. `to`: the label of the window that the menu
  // item named.
  function moveOut(tab, dropped, to) {
    var into = typeof to === "string" ? to : null;
    var may = into !== null ? mayJoin(tab) : mayMove(tab) || (dropped === true && mayJoin(tab));
    if (!may) return;
    tab.moving = true;
    invoke("tab_move_hold", { id: tab.id, dropped: dropped === true, to: into }).then(null, function (err) {
      tab.moving = false;
      showNotice(String(err));
    });
  }

  // Rust holds the tab's output from here on, and this event came after
  // all the output before the hold: the screen is complete.
  // What the person reads when a window's only tab was let go on no other
  // window.
  var ONLY_TAB = "This is the window's only tab. Drop it on the tabs of another window to move it there.";

  // `joins`: the tab goes into a window that is open, so this window's only
  // tab may go.
  function moveHeld(id, joins) {
    var tab = byId(id);
    if (!tab || tab.moving !== true) return;
    window.TabCarry.make(tab, window.DocPanel.path(tab), function (carry) {
      if (tab.closed) return;
      var only = tabs.length < 2 && joins !== true;
      if (!carry || window.DocPanel.unsaved(tab) || only) {
        tab.moving = false;
        invoke("tab_move_cancel", { id: tab.id });
        showNotice(carry && only ? ONLY_TAB : "The tab could not move. It stays here.");
        return;
      }
      invoke("tab_move_out", { id: tab.id, carry: carry }).then(
        function () {
          endTab(tab, true);
        },
        function (err) {
          tab.moving = false;
          showNotice(String(err));
        }
      );
    });
  }

  // In the new window: the tab that moved here, with the shell it had. The
  // screen is drawn first. Then Rust sends what the shell made on the way,
  // in order (`tab_move_done`).
  function arrive(moved) {
    var carry = moved.carry;
    return newTab(carry.folder || null, {
      adopt: moved.tab,
      host: moved.host,
      bar: moved.bar || null,
      carried: carry,
    });
  }

  function settle(tab, carry) {
    // The person moved it: it never closes by itself.
    touch(tab);
    // An agent tab is one in its new window too. Rust checked the name.
    if (carry.agent) tab.agent = String(carry.agent);
    // Rust checked the name (`fits`); it says again how the name shows.
    if (carry.name) {
      tab.name = String(carry.name);
      nameTab(tab, tab.name, false);
    }
    if (carry.role) window.Stage.cast(tab, carry.role);
    keepTabs();
    window.TabCarry.draw(tab, carry, function () {
      if (tab.closed) return;
      // The title is not in the screen's text: the program set it before.
      if (carry.title) {
        tab.rawTitle = String(carry.title);
        var seq = ++tab.titleSeq;
        invoke("tab_title", { raw: tab.rawTitle, folder: tab.folder, tab: tab.id }).then(function (t) {
          if (tab.closed || seq !== tab.titleSeq) return;
          showTitle(tab, t);
        });
      }
      // The page's own size from here on.
      refit(tab);
      // Rust sends what it kept as soon as it hears this, so every
      // listener of the page is there first.
      var stands = function () {
        invoke("tab_move_done", { id: tab.id });
      };
      Promise.all(listening).then(stands, stands);
      if (carry.doc) window.DocPanel.open(tab, carry.doc, tab.folder || null);
      if (active === tab && !(tab.bar && tab.bar.pending)) tab.term.focus();
    });
  }

  // One more window, with one plain tab (front.rs). Rust says why when
  // none opens.
  function newWindow() {
    invoke("window_new").then(null, function (err) {
      showNotice(String(err));
    });
  }

  // The Stage or the tab as it is (stage.js). Its words are fixed.
  function flipStage() {
    showNotice(window.Stage.flip());
  }

  // ---- Broadcast mode (broadcast.rs): one switch for the whole window. Rust
  // masks the output before it comes here; the page shows the state. Every
  // way to flip it (the key, the tab menu, the macOS menu) ends in the
  // `broadcast` event.
  var broadcast = { on: false };
  // The font of every tab: 14, and 18 on air so a phone can read the stream.
  var FONT_SIZE = 14;
  var BROADCAST_FONT_SIZE = 18;

  // A tab's font for the mode. The tab in front is fitted at once; a hidden
  // tab has no size, and is fitted when it is shown (activate).
  function fontFor(tab) {
    var size = broadcast.on ? BROADCAST_FONT_SIZE : FONT_SIZE;
    if (tab.term.options.fontSize === size) return;
    tab.term.options.fontSize = size;
    if (tab === active) refit(tab);
  }

  // The one call that reads a picture of the person's pack. The Stage gets
  // it from here: stage.js asks Rust for nothing by itself. Rust gives the
  // bytes on air only, checked, for a name of its own list.
  function stagePicture(name) {
    return invoke("stage_picture", { name: name });
  }

  // The Stage's look for a show (theme.rs). Rust read it from the person's
  // file, checked that it can be read on a stream and made every colour.
  // The page sets the variables that the Stage's rules read, by their fixed
  // names, and takes off the ones that a look does not have: those keep
  // the Stage's own value.
  var THEME = {
    ground: "--st-ground",
    card: "--st-card",
    cardNow: "--st-card-now",
    line: "--st-line",
    lineNow: "--st-line-now",
    text: "--st-text",
    also: "--st-also",
    mid: "--st-mid",
    soft: "--st-soft",
    accent: "--st-accent",
    accent2: "--st-accent-2",
    voice2: "--st-voice-2",
    driver: "--st-driver",
    on: "--st-on",
    track: "--st-track",
  };
  var THEME_PX = {
    workText: "--st-work-text",
    workCell: "--st-work-cell",
    workPulse: "--st-work-pulse",
  };
  // The time of the Stage's own fade. Never under 600 ms: that is the
  // least for a change of brightness on a stream.
  var THEME_MS = {
    fade: "--st-fade",
  };
  function stageTheme(look) {
    var root = document.documentElement;
    Object.keys(THEME).forEach(function (key) {
      var value = look ? look[key] : null;
      if (typeof value === "string" && /^#[0-9a-f]{6}$/.test(value)) root.style.setProperty(THEME[key], value);
      else root.style.removeProperty(THEME[key]);
    });
    Object.keys(THEME_PX).forEach(function (key) {
      var n = look ? look[key] : null;
      if (typeof n === "number" && n >= 20 && n <= 40 && Math.floor(n) === n) root.style.setProperty(THEME_PX[key], n + "px");
      else root.style.removeProperty(THEME_PX[key]);
    });
    Object.keys(THEME_MS).forEach(function (key) {
      var n = look ? look[key] : null;
      if (typeof n === "number" && n >= 600 && n <= 2000 && Math.floor(n) === n) root.style.setProperty(THEME_MS[key], n + "ms");
      else root.style.removeProperty(THEME_MS[key]);
    });
  }

  function showBroadcast(view) {
    var was = broadcast.on;
    broadcast.on = view.on === true;
    document.body.classList.toggle("broadcast", broadcast.on);
    if (view.notice) showNotice(view.notice);
    // The look changes only while the Stage is down: at the start and when
    // the mode goes on, before the Stage comes up. So no colour changes at
    // once on a stream.
    if (!was) stageTheme(view.theme);
    // Stand by as the person set it, and the names of the Stage's roles:
    // both from the person's file.
    window.Stage.standby(view.standby);
    window.Stage.names(view.cast);
    window.Stage.pack(view.pictures, stagePicture);
    if (was === broadcast.on) return;
    window.Stage.mode(broadcast.on);
    // The desk shows every window's folders: it goes with the change.
    if (broadcast.on) closeDesk(false);
    // A confirm for a link shows an address: it goes with the change.
    tabs.forEach(function (t) {
      window.TabLink.close(t, false);
    });
    if (!notice.hidden) paintNotice();
    // The list of closed tabs holds names: the old rows go at once.
    if (broadcast.on) closedList.textContent = "";
    refreshClosed();
    // What already shows is drawn again, masked or not. The output that is
    // on screen stays as it was drawn; new output follows the mode. A
    // picture does not stay: going on air clears every tab's pictures.
    tabs.forEach(function (tab) {
      if (tab.closed) return;
      if (broadcast.on) clearPictures(tab);
      fontFor(tab);
      // On air the page holds no cost; off air the words come back whole
      // with the next numbers.
      if (tab.meter) showMeter(tab, broadcast.on ? { percent: tab.meter.percent, model: tab.meter.model } : tab.meter);
      if (tab.folder !== undefined) shownFolder(tab);
      if (tab.rawTitle !== undefined) retitle(tab);
      if (tab.name) nameTab(tab, tab.name, false);
      window.DocPanel.refresh(tab);
    });
  }

  // The state of the tab in front, for the tally file (tally.rs) and the
  // Stage's state frame (stage_frame.rs). Booleans and numbers go to Rust,
  // no text of a tab: the last three are the tab's number, how many times
  // it rang its bell, and that count at the person's last touch. On air only: a look every
  // 250 ms sends a change, and after 5 s it sends anyway, so the file does
  // not go stale. No other code calls this: a new way to change a tab's
  // state cannot be forgotten here.
  var TALLY_LOOK_MS = 250;
  var TALLY_BEAT_MS = 5000;
  var tallySent = "";
  var tallyAt = 0;
  function tally() {
    if (!broadcast.on) {
      tallySent = "";
      return;
    }
    var tab = active && !active.closed ? active : null;
    var said = {
      hasTab: tab !== null,
      working: !!(tab && !tab.exited && tab.view && tab.view.working === true),
      asks: !!(tab && ((tab.mark && tab.mark.kind === "asks") || (tab.bar && tab.bar.pending))),
      percent: tab && tab.progress && typeof tab.progress.percent === "number" ? tab.progress.percent : null,
      tab: tab ? tab.id : null,
      rings: tab ? tab.rings : 0,
      seenRings: tab ? tab.seenRings : 0,
    };
    var key = JSON.stringify(said);
    var now = Date.now();
    if (key === tallySent && now - tallyAt < TALLY_BEAT_MS) return;
    tallySent = key;
    tallyAt = now;
    invoke("stage_tally", said).then(null, function () {});
  }
  setInterval(tally, TALLY_LOOK_MS);

  function retitle(tab) {
    var seq = ++tab.titleSeq;
    invoke("tab_title", { raw: tab.rawTitle, folder: tab.folder, tab: tab.id }).then(function (t) {
      if (tab.closed || seq !== tab.titleSeq) return;
      showTitle(tab, t);
    });
  }

  function setBroadcast(on) {
    invoke("set_broadcast", { on: on }).then(function () {}, function (err) {
      showNotice("Broadcast mode could not change: " + err);
    });
  }

  // opts.adopt: the pty id of a shell Rust already opened (an approval tab).
  // opts.nonce: set when that tab's recipe sends its result back.
  // opts.byProgram: the person did not ask for this tab (`mayTakeFront`).
  function newTab(folder, opts) {
    var adopt = opts && typeof opts.adopt === "number" ? opts.adopt : null;
    var pane = document.createElement("div");
    pane.className = "pane";
    // The shell and its approval bar are one column; the Markdown panel
    // (doc.js) sits at its right.
    var shellCol = document.createElement("div");
    shellCol.className = "shell-col";
    var host = document.createElement("div");
    host.className = "term-host";
    shellCol.appendChild(host);
    pane.appendChild(shellCol);
    termHost.appendChild(pane);

    var term = new window.Terminal({
      // "Styled Letters" is first, and its rule in style.css gives it only
      // the letters that a program styles by code point. Every other
      // character comes from the faces after it: the bundled JetBrains
      // Mono, then a face of the system if that file did not load.
      fontFamily: '"Styled Letters", "JetBrains Mono", "Cascadia Mono", Consolas, monospace',
      fontSize: 14,
      cursorBlink: true,
      // A program may ask for the size of the text area in cells (CSI 18 t).
      // Windows's own console host answered that itself. The newer host
      // passes the question on. A program that draws a picture also asks
      // for the text area and for one cell in pixels (CSI 14 t, CSI 16 t),
      // to fit the picture. No other window report is turned on, and no
      // window command.
      windowOptions: {
        getWinSizeChars: true,
        getWinSizePixels: true,
        getCellSizePixels: true,
      },
      // For `term.unicode` alone (wideEmoji).
      allowProposedApi: true,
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
    wideEmoji(term);

    var tabEl = document.createElement("div");
    tabEl.className = "tab";
    tabEl.setAttribute("role", "tab");
    var titleEl = document.createElement("span");
    titleEl.className = "tab-title";
    titleEl.textContent = folder && !broadcast.on ? lastSegment(folder) : "...";
    var closeEl = document.createElement("button");
    closeEl.type = "button";
    closeEl.className = "tab-close";
    closeEl.title = "Close tab (" + window.Keys.hint("close") + ")";
    closeEl.setAttribute("aria-label", "Close tab");
    closeEl.textContent = "\u00d7";
    var progressEl = document.createElement("span");
    progressEl.className = "tab-progress";
    var meterEl = document.createElement("span");
    meterEl.className = "tab-meter";
    tabEl.appendChild(titleEl);
    tabEl.appendChild(closeEl);
    tabEl.appendChild(progressEl);
    tabEl.appendChild(meterEl);
    tabList.appendChild(tabEl);

    var tab = {
      id: null,
      term: term,
      fit: fit,
      pane: pane,
      host: host,
      bar: null,
      tabEl: tabEl,
      titleEl: titleEl,
      progressEl: progressEl,
      progress: null,
      progressSeq: 0,
      meterEl: meterEl,
      meter: null, // the session's numbers (tab_meter.rs)
      hostWord: null, // the console host that Rust reported (host.rs)
      closed: false,
      touched: false,
      autoClose: null,
      folder: folder || "",
      titleSeq: 0,
      view: null,
      mark: null,
      heldDoc: null, // a file that waits for the person (holdDoc)
      workedAt: null,
      attnSeq: 0,
      rings: 0,
      seenRings: 0,
      role: null, // the Stage's cast (stage.js)
    };
    tabs.push(tab);
    window.Stage.attach(tab, host);
    // A link that a program prints (OSC 8) never opens on the click: the
    // tab's confirm shows where it goes (link.js). xterm's own handler asks
    // in a system box and then wants a new window, which this app has not.
    window.TabLink.attach(tab, host, invoke);
    term.options.linkHandler = {
      activate: function (e, uri) {
        window.TabLink.ask(tab, uri);
      },
    };
    // What a move to another window takes beside the screen (carry.js).
    window.TabCarry.watch(tab);
    window.DocPanel.attach(tab);
    // A path that a program prints: a Ctrl+click opens it in the panel. A
    // path with no drive is read from the folder the tab started in.
    window.DocPaths.attach(tab, {
      invoke: invoke,
      open: function (t, path) {
        window.DocPanel.open(t, path, t.folder || null);
      },
    });
    tabEl.addEventListener("click", function () {
      activate(tab);
    });
    // A double click on the tab names it, and a right click opens its menu.
    tabEl.addEventListener("dblclick", function (e) {
      if (e.target && e.target.closest && e.target.closest("button")) return;
      renameTab(tab);
    });
    tabEl.addEventListener("contextmenu", function (e) {
      e.preventDefault();
      tabMenu(tab, e.clientX, e.clientY);
    });
    // Dragged out of the strip, the tab moves to a new window where it is
    // let go (tear.js reads the drag).
    window.TabTear.attach(
      tabEl,
      tabList,
      function () {
        return mayMove(tab) || mayJoin(tab);
      },
      function () {
        moveOut(tab, true);
      }
    );
    closeEl.addEventListener("click", function (e) {
      e.stopPropagation();
      closeTab(tab);
    });

    // A click in the terminal area (not the approval bar) also counts.
    host.addEventListener("mousedown", function () {
      touch(tab);
      attention(tab, "touched");
      window.Stage.person(tab, null);
    });

    // A right click in the shell (rightClick). The listener runs before
    // xterm's own and ends the event there: xterm would get the web view's
    // menu ready, and that menu must not show. On macOS the system's menu
    // is the right one, and its Paste fires the paste event below.
    host.addEventListener(
      "contextmenu",
      function (e) {
        if (window.Keys.isMac()) return;
        e.preventDefault();
        e.stopPropagation();
        rightClick(tab, e);
      },
      true
    );

    // The program in the tab set the terminal title (Claude Code does: a
    // state glyph and the session's name). The rule for what the tab shows
    // is in title.rs; a late answer for an older title is dropped.
    term.onTitleChange(function (raw) {
      tab.rawTitle = String(raw);
      var seq = ++tab.titleSeq;
      invoke("tab_title", { raw: String(raw), folder: tab.folder, tab: tab.id }).then(function (t) {
        if (tab.closed || seq !== tab.titleSeq) return;
        showTitle(tab, t);
      });
    });

    // The program reports its progress (OSC 9;4; Claude Code does during
    // long work). Another OSC 9 is not ours. A late answer for an older
    // report is dropped.
    term.parser.registerOscHandler(9, function (data) {
      if (data.slice(0, 2) !== "4;") return false;
      if (data.length > 12) return true;
      var seq = ++tab.progressSeq;
      invoke("tab_progress", { raw: data }).then(function (p) {
        if (tab.closed || tab.exited || seq !== tab.progressSeq || !p) return;
        showProgress(tab, p);
      });
      return true;
    });

    // The program rang the bell: it wants the person. Claude Code does
    // this for a permission or a question, and when a session is done and
    // sits idle, if its notification channel is the terminal bell. No
    // sound is made.
    term.onBell(function () {
      // The count is for the Stage's state frame: there the bell of the
      // tab in front counts too.
      tab.rings = (tab.rings + 1) % 1000000;
      attention(tab, "bell");
    });
    // A key clears the mark. Not onData: that also carries the terminal's
    // own replies to the program, which are not the person.
    term.onKey(function (key) {
      attention(tab, "touched");
      // xterm sends this key's data at once after this call.
      tab.keyed = true;
      // On air the Stage steps aside for the person (stage.js).
      window.Stage.person(tab, key.domEvent);
    });

    // Let the tab shortcuts through to the window instead of the shell.
    term.attachCustomKeyEventHandler(function (e) {
      var what = window.Keys.of(e);
      // On macOS the web view and the Edit menu paste by themselves, and
      // the paste event below decides what the shell gets.
      if (what === "paste" && window.Keys.isMac()) return false;
      // Ctrl+V goes to Rust, which sends the shell Ctrl+V as always, or
      // the image key when the clipboard holds a screenshot. The web view
      // must not paste by itself: the text would arrive twice.
      if (what === "paste") {
        e.preventDefault();
        pasteKey(tab);
        return false;
      }
      // Ctrl+Shift+C copies. Ctrl+C copies too while text is selected, as in
      // Windows Terminal, and is the shell's interrupt at any other time.
      // On macOS Cmd+C copies and Ctrl+C is always the interrupt. Copy is
      // not typing: nothing goes to the shell, and the tab's marks stay as
      // they are.
      if (what === "copy" || (what === "copy-or-interrupt" && term.hasSelection())) {
        e.preventDefault();
        copySelection(term);
        return false;
      }
      if (TAB_ACTIONS.indexOf(what) !== -1) return false;
      // macOS: a Cmd key types nothing into the shell. It is not held back
      // from the menu.
      return !(window.Keys.isMac() && e.type === "keydown" && e.metaKey);
    });
    // A paste on macOS (Cmd+V or Edit, Paste) is taken here, before xterm
    // sees it. Rust says what the clipboard holds (paste.rs): text goes in
    // as xterm pastes it, and an image alone sends the shell Ctrl+V.
    host.addEventListener(
      "paste",
      function (e) {
        if (!window.Keys.isMac()) return;
        e.preventDefault();
        e.stopPropagation();
        var text = e.clipboardData ? e.clipboardData.getData("text/plain") : "";
        attention(tab, "touched");
        touch(tab);
        window.Stage.person(tab, null);
        if (tab.id === null || tab.exited) return;
        invoke("pty_paste", { id: tab.id }).then(function (kind) {
          if (tab.closed || tab.exited) return;
          if (kind === "text" && text) term.paste(text);
          tab.pasted = kind;
        });
      },
      true
    );
    // The person typed into this shell: never auto-close it. Data that came
    // with no key can be the person too (voice typing, an input method, an
    // on-screen keyboard): the Stage looks at it, and it leaves out the
    // terminal's own replies to the program.
    term.onData(function (data) {
      if (!tab.keyed) window.Stage.typed(tab, data);
      tab.keyed = false;
      touch(tab);
      if (tab.id !== null && !tab.exited) {
        invoke("pty_write", { id: tab.id, data: data });
      }
    });

    if (opts && opts.bar) attachBar(tab, opts.bar);
    var byPerson = !(opts && opts.byProgram);
    if (mayTakeFront(broadcast.on, byPerson, active !== null)) activate(tab);
    else openBehind(tab);
    // On air every tab has the larger font, a new one too.
    if (broadcast.on) term.options.fontSize = BROADCAST_FONT_SIZE;
    term.open(host);
    window.Gpu.attach(tab);
    try {
      fit.fit();
    } catch (e) {
      /* sized on the next resize */
    }

    if (adopt !== null) {
      tab.id = adopt;
      widthsFor(term, opts.host);
      tab.pictures = pictures(term, opts.host);
      tab.hostWord = opts.host;
      // Before the output that waited is written.
      if (opts.nonce) watchResult(tab, opts.nonce);
      showFolder(tab, folder);
      // A tab that moved here: its screen first (settle).
      if (opts.carried) {
        settle(tab, opts.carried);
        return tab;
      }
      pending = pending.filter(function (p) {
        if (p.id === tab.id) {
          term.write(p.data);
          return false;
        }
        return true;
      });
      refit(tab);
      return tab;
    }

    var shell = shellPick.value || null;
    // An agent tab (agent_tab.rs): it starts with the name that the person
    // gave, and its Changes view reads the worktree of that name.
    var agent = opts && typeof opts.agent === "string" ? opts.agent : null;
    if (agent !== null) {
      tab.agent = agent;
      tab.name = agent;
      nameTab(tab, agent, false);
    }
    // A tab of the last run asks by its place in the list: Rust has its
    // folder and its shell (reopen.rs). Its role is the one it had, and so
    // is the name that the person gave it: Rust read both from the file.
    var back = opts && typeof opts.reopen === "number" ? opts.reopen : null;
    if (back !== null && opts.role) window.Stage.cast(tab, opts.role);
    if (back !== null && opts.name) {
      tab.name = String(opts.name);
      nameTab(tab, tab.name, false);
    }
    var started =
      back !== null
        ? invoke("tab_reopen", { index: back, cols: term.cols, rows: term.rows })
        : invoke("pty_spawn", {
            folder: folder,
            shell: shell,
            cols: term.cols,
            rows: term.rows,
          });
    started.then(
      function (res) {
        if (tab.closed) {
          invoke("pty_kill", { id: res.id });
          return;
        }
        tab.id = res.id;
        // Before the output that waited is written.
        widthsFor(term, res.host);
        tab.pictures = pictures(term, res.host);
        tab.hostWord = res.host;
        showFolder(tab, res.folder);
        // The one line of an agent tab, for the person to send.
        if (agent !== null) {
          invoke("agent_line", { id: tab.id, name: agent }).then(
            function () {},
            function (err) {
              showNotice(String(err));
            }
          );
        }
        pending = pending.filter(function (p) {
          if (p.id === tab.id) {
            term.write(p.data);
            return false;
          }
          return true;
        });
        refit(tab);
        if (active === tab && !(tab.bar && tab.bar.pending)) term.focus();
        keepTabs();
      },
      function (err) {
        if (back !== null) {
          // Its folder is gone, or its shell did not start: no tab, and
          // fixed words say so. The window keeps at least one tab.
          if (tabs.length === 1) newTab(null);
          endTab(tab);
          showNotice("A tab of the last run could not come back.");
          return;
        }
        titleEl.textContent = "error";
        // The error's own text can hold a path: on air it goes through the
        // mask, and with no answer only the fixed words show.
        var line = "Could not start a shell: " + err;
        if (!broadcast.on) {
          term.write(line + "\r\n");
          return;
        }
        invoke("mask_for_display", { texts: [line] }).then(
          function (r) {
            term.write(r[0] + "\r\n");
          },
          function () {
            term.write("Could not start a shell.\r\n");
          }
        );
      }
    );
    return tab;
  }

  // ---- Approval bar. All text is set with textContent. The decision logic
  // lives in Rust; this only shows it and reports the click.
  var CHOICE_LABELS = {
    once: "Approve once",
    "1d": "Approve for 1 day",
    "7d": "Approve for 7 days",
    "30d": "Approve for 30 days",
  };

  function div(cls, text) {
    var el = document.createElement("div");
    el.className = cls;
    if (text !== undefined) el.textContent = text;
    return el;
  }

  function approvedText(choice) {
    if (choice === "phone") return "Approved once on your phone";
    if (choice === "once") return "Approved once";
    var n = parseInt(choice, 10);
    if (n === 1) return "Approved for 1 day";
    if (n > 1) return "Approved for " + n + " days";
    return "Approved";
  }

  function countdownText(ms) {
    var left = Math.max(0, Math.ceil((ms - Date.now()) / 1000));
    var m = Math.floor(left / 60);
    var s = left % 60;
    return "Expires in " + m + ":" + (s < 10 ? "0" : "") + s;
  }

  function attachBar(tab, view) {
    var el = div("approval waiting");
    el.tabIndex = -1;
    el.setAttribute("role", "group");
    el.setAttribute("aria-label", "Approval request");
    var bar = {
      el: el,
      id: view.id,
      pending: false,
      expiresAtMs: view.expiresAtMs,
      timer: null,
      state: "",
      baseText: "",
      buttons: [],
    };
    el.appendChild(
      div("ap-head", view.senderName + " (" + view.senderWords + ") asks to run:")
    );
    var cmd = document.createElement("pre");
    cmd.className = "ap-cmd";
    cmd.textContent = view.command;
    // Rust marks the runs outside ASCII (`pieces`): a letter that only looks
    // like an English one, a space that is not a space. Text nodes only.
    var pieces = view.commandPieces || [];
    var odd = pieces.some(function (p) {
      return p.odd === true;
    });
    if (odd) {
      cmd.textContent = "";
      pieces.forEach(function (p) {
        if (p.odd !== true) {
          cmd.appendChild(document.createTextNode(p.text));
          return;
        }
        var mark = document.createElement("span");
        mark.className = "ap-odd";
        mark.textContent = p.text;
        cmd.appendChild(mark);
      });
    }
    el.appendChild(cmd);
    if (odd) {
      el.appendChild(
        div(
          "ap-odd-note",
          "The marked characters are not plain English letters or signs. Check that the command is what you expect."
        )
      );
    }
    el.appendChild(div("ap-where", "in " + view.folder));
    if (view.recipeTitle) el.appendChild(div("ap-recipe", view.recipeTitle));
    if (view.returnResult) {
      el.appendChild(
        div(
          "ap-returns",
          "The exit code and the last 20 lines of the output go back to the Lab. A filter hides secrets, but it can miss some."
        )
      );
    }
    bar.countEl = div("ap-count", "");
    bar.statusEl = div("ap-status", "");
    bar.buttonsEl = div("ap-buttons");
    // Rust drops what is typed here while the request is open (`may_type`).
    bar.typingEl = div("ap-typing", "Typing in this tab is off until you answer.");
    el.appendChild(bar.countEl);
    el.appendChild(bar.buttonsEl);
    el.appendChild(bar.typingEl);
    el.appendChild(bar.statusEl);
    var offered = (view.choices || []).filter(function (c) {
      return CHOICE_LABELS[c] !== undefined;
    });
    offered.push("deny");
    offered.forEach(function (choice) {
      var b = document.createElement("button");
      b.type = "button";
      b.className = choice === "deny" ? "ap-btn deny" : "ap-btn";
      b.textContent = choice === "deny" ? "Deny" : CHOICE_LABELS[choice];
      b.addEventListener("click", function (e) {
        // A real pointer click, or Enter or Space on a button the person
        // reached with Tab. A scripted click event is not trusted.
        if (!e.isTrusted || bar.buttons[0].disabled) return;
        setDisabled(bar, true);
        invoke("approval_decide", { id: bar.id, choice: choice }).then(
          function () {},
          function (err) {
            bar.statusEl.textContent = String(err);
          }
        );
      });
      bar.buttons.push(b);
      bar.buttonsEl.appendChild(b);
    });
    tab.host.parentNode.insertBefore(el, tab.host);
    tab.bar = bar;
    bar.timer = setInterval(function () {
      if (bar.pending) bar.countEl.textContent = countdownText(bar.expiresAtMs);
    }, 1000);
    applyView(tab, view);
  }

  function setDisabled(bar, on) {
    bar.buttons.forEach(function (b) {
      b.disabled = on;
    });
  }

  function applyView(tab, view) {
    var bar = tab.bar;
    if (!bar) return;
    var wasPending = bar.pending;
    stopAutoClose(tab);
    var s = view.state;
    bar.pending = s === "proposed" || s === "decided";
    var cls = "approval";
    var text = "";
    if (s === "proposed") {
      cls += " waiting";
      setDisabled(bar, false);
      bar.countEl.textContent = countdownText(view.expiresAtMs);
    } else if (s === "decided") {
      cls += " waiting";
      setDisabled(bar, true);
      text = "Waiting for the Agent";
      bar.countEl.textContent = countdownText(view.expiresAtMs);
    } else {
      setDisabled(bar, true);
      bar.countEl.textContent = "";
      if (s === "running") {
        cls += " ok";
        text =
          view.choice === "timed"
            ? "Ran under your approval: " + (view.label || "")
            : approvedText(view.choice);
      } else if (s === "denied") {
        cls += " ended";
        text = view.byPhone ? "Denied on your phone" : "Denied";
      } else if (s === "expired") {
        cls += " ended";
        text = "Expired, not run";
      } else {
        cls += " ended";
        text = "Withdrawn, not run";
      }
    }
    bar.el.className = cls;
    bar.state = s;
    bar.baseText = text;
    bar.statusEl.textContent = text;
    if (!bar.pending && tab.mark && tab.mark.what === "request") {
      markWaiting(tab, "done", "Opened behind", "opened");
    }
    bar.buttonsEl.hidden = !bar.pending;
    bar.typingEl.hidden = s !== "proposed";
    if (!bar.pending && bar.timer !== null) {
      clearInterval(bar.timer);
      bar.timer = null;
    }
    if (shouldAutoClose(s, tab.touched, tabs.length)) startAutoClose(tab);
    // The bar changed height: fit the terminal again.
    if (wasPending !== bar.pending || s === "decided") refit(tab);
    // If focus sat on a button that is now disabled, park it on the bar.
    if (active === tab && document.activeElement && document.activeElement.disabled) {
      bar.el.focus();
    }
    // The bar is settled: the terminal takes keyboard focus back.
    if (wasPending && !bar.pending && active === tab && document.activeElement === bar.el) {
      tab.term.focus();
    }
  }

  function tabForBar(id) {
    for (var i = 0; i < tabs.length; i++) {
      if (tabs[i].bar && tabs[i].bar.id === id) return tabs[i];
    }
    return null;
  }

  // Every listener is registered through on(); ui_ready waits for all of them.
  var listening = [];
  function on(name, fn) {
    listening.push(listen(name, fn));
  }

  function markExited(tab) {
    tab.exited = true;
    showProgress(tab, null);
    showMeter(tab, null);
    tab.term.write("\r\n[process exited]\r\n");
  }

  on("pty-output", function (event) {
    var p = event.payload;
    var tab = byId(p.id);
    if (tab) {
      tab.term.write(p.data);
      // The Stage's pulse counts how much came, and takes none of it.
      window.Stage.heard(tab, p.data.length);
    } else pending.push(p);
  });

  // Rust holds a tab of this window for its move (windows.rs).
  on("tab-held", function (event) {
    moveHeld(event.payload.id, event.payload.joins === true);
  });

  // A tab of another window moves into this one. The page asks for it as
  // a new window's page does at its start (`tab_claim`, once for each).
  on("tab-arrives", function () {
    invoke("tab_claim").then(
      function (moved) {
        if (moved) arrive(moved);
      },
      function () {}
    );
  });
  window.addEventListener("focus", refreshTargets);
  tabList.addEventListener("pointerdown", refreshTargets, true);
  refreshTargets();

  // A card of the Stage (stage.js). Rust checked the tab's token and masked
  // the text. The tab is the one whose number the event holds.
  on("stage", function (event) {
    var p = event.payload;
    if (p && typeof p.tab === "number") window.Stage.card(byId(p.tab), p);
  });

  // What the session in a tab does now, as its own hooks say it
  // (tab_state.rs): one of three words. Rust checked the tab's token. The
  // rule for the mark is in attention.rs.
  on("tab-state", function (event) {
    var p = event.payload;
    var tab = p && typeof p.tab === "number" ? byId(p.tab) : null;
    if (!tab) return;
    if (p.state === "working") {
      tab.workedAt = Date.now();
      if (tab.mark !== null && !tab.heldDoc) attention(tab, "working");
    } else if (p.state === "asks" || p.state === "done") attention(tab, p.state);
  });

  // The numbers of a tab's session, from the person's own status line
  // (tab_meter.rs). A tab whose shell ended takes none.
  on("tab-meter", function (event) {
    var p = event.payload;
    var tab = p && typeof p.tab === "number" ? byId(p.tab) : null;
    if (!tab || tab.exited) return;
    showMeter(tab, p);
  });

  on("broadcast", function (event) {
    showBroadcast(event.payload);
  });
  invoke("get_broadcast").then(showBroadcast, function () {});

  on("pty-exit", function (event) {
    var tab = byId(event.payload.id);
    if (tab) markExited(tab);
  });

  // The last tab of a second start: its `--md` file goes with it.
  var startTab = null;
  on("open-tab", function (event) {
    startTab = newTab(event.payload.folder, { byProgram: true });
  });

  // `terminal.exe --md <file>`: the file goes beside the tab that asked,
  // the tab of the same start, or the tab in front. On air it does not move
  // the front tab.
  on("open-doc", function (event) {
    var p = event.payload;
    var made = p.newTab && startTab && !startTab.closed ? startTab : null;
    var tab = (typeof p.tab === "number" && byId(p.tab)) || made || active;
    if (!tab) return;
    if (tab !== active) {
      if (!mayTakeFront(broadcast.on, false, active !== null)) {
        holdDoc(tab, p.path);
        return;
      }
      activate(tab);
    }
    window.DocPanel.open(tab, p.path, null);
  });

  on("terminal-notice", function (event) {
    showNotice(event.payload.message);
  });

  // Files over this window, and files dropped on it. Rust holds their
  // paths (file_drop.rs) and types them into the tab in front; the page
  // says which tab that is, and gets no path.
  on("needs-elsewhere", function (event) {
    needsCame(event.payload);
  });
  on("needs-go", function () {
    var tab = window.Needs.next(tabs, active);
    if (tab) activate(tab);
  });
  // Some window's tabs changed: an open desk reads the list again.
  on("desk-changed", function () {
    if (deskOpen()) readDesk(false);
  });
  // A card of this window was chosen in another window's desk.
  on("desk-go", function (event) {
    closeDesk(false);
    var tab = typeof event.payload === "number" ? byId(event.payload) : null;
    if (tab && !tab.closed) activate(tab);
  });
  on("files-over", function (event) {
    document.body.classList.toggle("files-over", event.payload === true);
  });
  on("files-dropped", function () {
    document.body.classList.remove("files-over");
    var tab = active;
    if (!tab || tab.id === null || tab.exited || tab.closed) return;
    attention(tab, "touched");
    touch(tab);
    window.Stage.person(tab, null);
    invoke("drop_type", {
      id: tab.id,
      bracketed: tab.term.modes.bracketedPasteMode === true,
    }).then(
      function () {
        tab.term.focus();
      },
      function (err) {
        showNotice(String(err));
      }
    );
  });

  document.addEventListener(
    "keydown",
    function (e) {
      var which = window.Keys.of(e);
      if (TAB_ACTIONS.indexOf(which) !== -1) {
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
  // A right click on the button gives the two kinds of new tab.
  document.getElementById("new-tab").addEventListener("contextmenu", function (e) {
    e.preventDefault();
    window.TabMenu.open(
      e.clientX,
      e.clientY,
      [
        {
          label: "New tab",
          key: window.Keys.hint("new"),
          enabled: true,
          run: function () {
            newTab(null);
          },
        },
        { label: "New agent tab", key: window.Keys.hint("agent"), enabled: true, run: agentTab },
      ],
      function () {}
    );
  });
  document.getElementById("open-doc").addEventListener("click", function () {
    if (active) window.DocPanel.pick(active);
  });

  // ---- Closed Claude tabs. Rust keeps the records (resume.rs) and builds
  // the command. The window sends only a record's id.
  var closedBtn = document.getElementById("closed-tabs");
  var closedPanel = document.getElementById("closed-panel");
  var closedList = document.getElementById("closed-list");
  var closedSeq = 0;

  function setClosedOpen(open) {
    closedPanel.hidden = !open;
    closedBtn.setAttribute("aria-expanded", open ? "true" : "false");
    if (!open) return;
    // Under its button, but never past the window's right edge.
    var room = closedPanel.parentNode.clientWidth - closedPanel.offsetWidth - 8;
    closedPanel.style.left = Math.max(8, Math.min(closedBtn.offsetLeft, room)) + "px";
  }

  function startedText(ms) {
    return new Date(ms).toLocaleString([], {
      month: "short",
      day: "numeric",
      hour: "numeric",
      minute: "2-digit",
    });
  }

  function closedRow(v) {
    var li = document.createElement("li");
    li.className = "closed-row";
    var text = document.createElement("span");
    text.className = "closed-text";
    var name = document.createElement("span");
    name.className = "closed-name";
    name.textContent = v.name ? v.name : "Claude session";
    var meta = document.createElement("span");
    meta.className = "closed-meta";
    meta.textContent =
      v.folderName + " \u00b7 " + startedText(v.startedAtMs) + (v.mode ? " \u00b7 " + v.mode : "");
    text.appendChild(name);
    text.appendChild(meta);
    var resume = document.createElement("button");
    resume.type = "button";
    resume.textContent = "Resume";
    resume.setAttribute("aria-label", "Resume " + name.textContent);
    var forget = document.createElement("button");
    forget.type = "button";
    forget.className = "closed-forget";
    forget.textContent = "Forget";
    forget.setAttribute("aria-label", "Forget " + name.textContent);
    // It writes a command with no approval bar: a person's click only.
    resume.addEventListener("click", function (e) {
      if (!e.isTrusted) return;
      resume.disabled = true;
      forget.disabled = true;
      invoke("tab_resume", { id: v.id }).then(
        function (res) {
          setClosedOpen(false);
          newTab(res.folder, { adopt: res.id, host: res.host });
          refreshClosed();
        },
        function (err) {
          showNotice(String(err));
          refreshClosed();
        }
      );
    });
    forget.addEventListener("click", function () {
      resume.disabled = true;
      forget.disabled = true;
      invoke("tab_forget", { id: v.id }).then(refreshClosed, refreshClosed);
    });
    li.appendChild(text);
    li.appendChild(resume);
    li.appendChild(forget);
    return li;
  }

  function refreshClosed() {
    if (!isConnected) return;
    var seq = ++closedSeq;
    invoke("resumable").then(function (list) {
      if (seq !== closedSeq) return;
      list = Array.isArray(list) ? list : [];
      closedBtn.hidden = list.length === 0;
      closedBtn.textContent = "Closed (" + list.length + ")";
      if (list.length === 0) setClosedOpen(false);
      closedList.textContent = "";
      list.forEach(function (v) {
        closedList.appendChild(closedRow(v));
      });
    });
  }

  // ---- What only a connected Terminal has: the link in the title bar, the
  // approval bar and the list of closed tabs. Rust says which this is
  // (connected.rs). A plain terminal listens for none of it and holds none
  // of its elements.
  var isConnected = false;
  function connectedParts() {
    isConnected = true;
    var template = document.getElementById("link-template");
    document.querySelector("header.bar").appendChild(template.content.cloneNode(true));
    var link = document.getElementById("link");
    var linkLabel = document.getElementById("link-label");
    function setLink(connected) {
      link.className = connected ? "link on" : "link";
      var text = connected ? "Agent connected" : "Agent not connected";
      link.setAttribute("title", text);
      linkLabel.textContent = text;
    }
    setLink(false);
    var heard = [
      listen("approval-open", function (event) {
        var p = event.payload;
        newTab(p.folder, {
          adopt: p.tab,
          bar: p.bar,
          nonce: p.nonce,
          host: p.host,
          byProgram: true,
        });
      }),
      listen("approval-state", function (event) {
        var tab = tabForBar(event.payload.id);
        if (tab) applyView(tab, event.payload);
      }),
      listen("agent-link", function (event) {
        setLink(!!event.payload.connected);
      }),
      // Other Agent messages are ignored for now; proposals never reach here.
      listen("agent-message", function () {}),
    ];
    invoke("agent_link_status").then(setLink, function () {});
    refreshClosed();
    return Promise.all(heard);
  }
  function plainParts() {
    closedBtn.remove();
    closedPanel.remove();
  }
  listening.push(
    invoke("connected_terminal").then(function (yes) {
      if (yes === true) return connectedParts();
      plainParts();
    })
  );

  closedBtn.addEventListener("click", function () {
    setClosedOpen(closedPanel.hidden);
  });
  document.addEventListener("mousedown", function (e) {
    if (closedPanel.hidden) return;
    if (closedPanel.contains(e.target) || closedBtn.contains(e.target)) return;
    setClosedOpen(false);
  });
  document.addEventListener("keydown", function (e) {
    if (e.key === "Escape" && !closedPanel.hidden) {
      setClosedOpen(false);
      closedBtn.focus();
    }
  });

  window.DocPanel.init({
    invoke: invoke,
    refit: refit,
    active: function () {
      return active;
    },
    focusShell: function (tab) {
      if (!tab.closed && !(tab.bar && tab.bar.pending)) tab.term.focus();
    },
    // True when the program in the tab asked for pastes (bracketed paste).
    bracketed: function (tab) {
      return tab.term.modes.bracketedPasteMode === true;
    },
    // The editor of a tab has unsaved text, or has none again. The tab
    // shows a dot, it no longer closes by itself, and Rust is told, so the
    // window's close button asks first.
    unsaved: function (tab, on) {
      tab.unsaved = on;
      tab.tabEl.classList.toggle("unsaved", on);
      if (on) touch(tab);
      invoke("doc_unsaved", {
        unsaved: tabs.some(function (t) {
          return t.unsaved === true;
        }),
      });
    },
  });

  // The window's close button, with unsaved text in a tab. Rust held the
  // close and asks here. Each such tab asks in turn; Cancel keeps the
  // window.
  function closing() {
    var tab = tabs.filter(function (t) {
      return window.DocPanel.unsaved(t);
    })[0];
    if (!tab) {
      invoke("close_decided", { close: true });
      return;
    }
    activate(tab);
    window.DocPanel.leave(tab, closing, function () {
      invoke("close_decided", { close: false });
    });
  }
  on("close-asked", function () {
    invoke("close_seen");
    closing();
  });

  var timer = null;
  window.addEventListener("resize", function () {
    clearTimeout(timer);
    timer = setTimeout(function () {
      refit(active);
      // The size readout (size.js) shows the cells of the tab in front.
      if (active && !active.closed) window.SizeReadout.cells(active.term.cols, active.term.rows);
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

  // The faces of a tab are files of the app (style.css). The GPU renderer
  // draws text on a canvas, and a canvas uses such a face only once it is
  // loaded. A tab also takes its cell size from the face that it finds
  // when it opens. So the faces load at start, and the first tab waits for
  // them, for 1.5 s at most. A tab that opened before they came measures
  // its cell again and draws its glyphs again.
  var FACES = [
    ['14px "JetBrains Mono"', "M"],
    ['bold 14px "JetBrains Mono"', "M"],
    ['italic 14px "JetBrains Mono"', "M"],
    ['italic bold 14px "JetBrains Mono"', "M"],
    ['14px "Styled Letters"', "\ud835\udc00"],
  ];
  function loadFaces() {
    if (!document.fonts || !document.fonts.load) return Promise.resolve();
    return Promise.all(
      FACES.map(function (face) {
        return document.fonts.load(face[0], face[1]).then(null, function () {
          /* a face of the system draws these characters, as before */
        });
      })
    );
  }
  function facesCame() {
    tabs.forEach(function (tab) {
      if (tab.closed) return;
      try {
        // xterm.js measures the cell when the list of faces changes.
        var list = tab.term.options.fontFamily;
        tab.term.options.fontFamily = "monospace";
        tab.term.options.fontFamily = list;
        tab.term.clearTextureAtlas();
        tab.term.refresh(0, tab.term.rows - 1);
      } catch (e) {
        /* the next output draws it */
      }
      refit(tab);
    });
  }
  var faces = loadFaces();
  faces.then(facesCame);
  // WebKit takes a tab's line height from the first family in its list, even
  // though "Styled Letters" holds no plain character, so a row was 16 px and
  // not 18. A face for the space, from the tab's own font, makes that family
  // give the tab font's height. On macOS alone: the engine of Windows does
  // this right.
  function macCellFace() {
    if (!window.Keys.isMac() || !window.FontFace) return null;
    var space = new window.FontFace("Styled Letters", 'url("vendor/JetBrainsMono-Regular.woff2")', {
      unicodeRange: "U+20",
    });
    document.fonts.add(space);
    return space.load().then(facesCame, function () {
      /* rows stay 16 px */
    });
  }
  var platformReady = window.Keys.ready.then(function () {
    if (window.Keys.isMac()) {
      document.getElementById("new-tab").title = "New tab (" + window.Keys.hint("new") + ")";
      needsBtn.title = "Go to the next tab that needs you (" + window.Keys.hint("needs") + ")";
    }
    return macCellFace();
  });
  listening.push(platformReady);
  // macOS: what an open event asked for before the window was ready comes
  // after the first tab, in its order. Windows does not wait.
  var firstTabMade;
  var firstTab = new Promise(function (go) {
    firstTabMade = go;
  });
  listening.push(
    window.Keys.ready.then(function () {
      return window.Keys.isMac() ? firstTab : null;
    })
  );
  // A window that a tab moved to starts with that tab (`tab_claim`, once).
  var claimed = invoke("tab_claim").then(null, function () {
    return null;
  });
  var facesOrLate = Promise.race([
    faces,
    new Promise(function (go) {
      setTimeout(go, 1500);
    }),
  ]);

  Promise.all([
    invoke("pty_shells"),
    invoke("startup_info"),
    facesOrLate,
    platformReady,
    claimed,
  ]).then(
    function (r) {
      populateShells(r[0]);
      var info = r[1];
      if (info.message) showNotice(info.message);
      // The tabs of the last run come back first (reopen.rs). With them a
      // plain start opens no new tab: only a launch that names a folder or
      // a file gets one more, in front.
      var back = r[4] ? null : comeBack(info.tabs, info.front);
      if (back && !info.folder && !info.doc) {
        firstTabMade();
        return;
      }
      var first = r[4] ? arrive(r[4]) : newTab(info.folder || null);
      if (info.doc) window.DocPanel.open(first, info.doc.path, null);
      firstTabMade();
    },
    function (err) {
      showNotice("The terminal could not start: " + err);
      firstTabMade();
    }
  );

  // The smoke run of a debug build drives the window through these
  // (smoke.js). In any other run smoke.js does not use them.
  window.Smoke.page({
    tabs: function () {
      return tabs;
    },
    // `opts` adopts a shell that Rust opened, as for an approval tab.
    newTab: function (folder, opts) {
      return newTab(folder || null, opts);
    },
    closeTab: closeTab,
    refreshClosed: refreshClosed,
    faces: faces,
  });

  // Tell Rust the window is listening; the pipe link starts on this call.
  Promise.all(listening).then(
    function () {
      return invoke("ui_ready");
    },
    function () {
      return invoke("ui_ready");
    }
  );
})();
