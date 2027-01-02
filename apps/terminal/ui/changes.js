// The Changes view of the panel: the files of the tab's folder that are
// not committed, and the diff of each file that the person opens. Loaded
// before doc.js, which makes one for each tab (`DocChanges.make`) and
// shows it in the place of the Markdown text.
//
// The view has two scopes. "Not committed" is the folder against the last
// commit. "Branch" is the folder against the commit where the branch left
// the default branch: all that the branch changed, committed or not.
//
// Each change of a diff has a Quote button. It hands the change's lines,
// with git's signs, to the panel's list of quotes (quote.js), which sends
// them to Rust with the person's comment. This script writes to no shell.
//
// The view only shows. Rust runs git (`changes_list` and `changes_file`,
// see changes.rs) and gives plain data: names, counts and lines. No HTML
// comes from Rust for this view, and every text here is set with
// textContent. A file's path goes back to Rust as Rust gave it, and Rust
// checks it again.
(function () {
  "use strict";

  // How often the list is read again while the view shows.
  var RELOAD_MS = 5000;
  // The diffs open at once. One more closes the one that was opened first.
  var MAX_OPEN = 6;
  var STATES = {
    modified: ["M", "Modified"],
    added: ["A", "Added"],
    deleted: ["D", "Deleted"],
    renamed: ["R", "Renamed"],
    new: ["N", "New"],
    conflict: ["!", "Conflict"],
  };
  var SIGNS = { added: "+", removed: "\u2212", context: "", note: "" };
  // The signs of a quote are git's own, in plain letters.
  var MARKS = { added: "+", removed: "-", context: " " };
  var QUOTE_TIP = "Quote this change for the tab. With lines selected in it, only those lines.";
  // The two scopes: the word for Rust, the button's word and its tooltip.
  var SCOPES = [
    ["work", "Not committed", "What is not committed, against the last commit"],
    ["branch", "Branch", "All that this branch changed, against the default branch"],
  ];
  var READING = "Reading the changes.";
  var CLEAN = "Nothing to commit. The folder is the same as the last commit.";
  var EMPTY = "No commit yet, and no file.";
  var MORE = "The first 300 files. There are more.";
  var STALE = " The list is the last one read.";
  var CUT = "The first 5,000 lines. This file has more.";
  var FOLDER = "A folder with a repository of its own. It has no diff here.";

  function el(tag, cls, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  }

  // The lines of one change that a quote takes: from the first to the last
  // line that the selection holds some text of, or every line when it
  // holds none. Whole lines only.
  function picked(drawn) {
    var sel = window.getSelection();
    var range = sel && sel.rangeCount && !sel.isCollapsed ? sel.getRangeAt(0) : null;
    var first = -1;
    var last = -1;
    if (range) {
      drawn.forEach(function (d, i) {
        var node = d.el.firstChild;
        if (!node || !range.intersectsNode(node)) return;
        var from = node === range.startContainer ? range.startOffset : 0;
        var to = node === range.endContainer ? range.endOffset : node.nodeValue.length;
        if (to <= from) return;
        if (first === -1) first = i;
        last = i;
      });
    }
    return first === -1 ? drawn : drawn.slice(first, last + 1);
  }

  // Those lines as one piece for the list of quotes: the text with git's
  // signs, and where the lines stand in the file as it is now. The path is
  // the one that goes to Rust; the name is the one on show.
  function piece(file, lines) {
    var now = lines
      .map(function (d) {
        return d.now;
      })
      .filter(function (n) {
        return n !== null;
      });
    return {
      path: file.path,
      name: file.shown,
      first: now.length ? now[0] : null,
      last: now.length ? now[now.length - 1] : null,
      text: lines
        .map(function (d) {
          return MARKS[d.kind] + d.text;
        })
        .join("\n"),
    };
  }

  function counted(n) {
    return n === 1 ? "1 file" : n + " files";
  }

  function sums(added, removed) {
    return "+" + added + " \u2212" + removed;
  }

  // A state that this file knows, whatever was sent.
  function stateOf(f) {
    return Object.prototype.hasOwnProperty.call(STATES, f.state) ? f.state : "modified";
  }

  // What stands at the end of a file's row.
  function tally(f) {
    if (f.folder) return "folder";
    if (f.binary) return "binary";
    if (typeof f.added === "number" && typeof f.removed === "number") return sums(f.added, f.removed);
    return f.state === "new" ? "new" : "";
  }

  // The line over the list: the branch, what it is compared with in the
  // branch scope, the files and the sums.
  function summary(listing) {
    var branch = listing.branch || "No branch";
    var parts = [listing.base ? branch + " against " + listing.base : branch, counted(listing.files.length)];
    if (listing.added || listing.removed) parts.push(sums(listing.added, listing.removed));
    return parts.join(" \u00b7 ");
  }

  // The folder part of a path and the name, for two tones.
  function split(path) {
    var at = path.lastIndexOf("/", path.length - 2);
    return [path.slice(0, at + 1), path.slice(at + 1)];
  }

  function make(tab, parts) {
    var root = el("div", "chg");
    root.hidden = true;
    var bar = el("div", "chg-bar");
    var scopes = el("div", "chg-scopes");
    scopes.setAttribute("role", "group");
    scopes.setAttribute("aria-label", "What the folder is compared with");
    var again = el("button", "chg-refresh", "Refresh");
    again.type = "button";
    again.title = "Read the changes again";
    bar.appendChild(scopes);
    bar.appendChild(again);
    var sum = el("div", "chg-sum");
    sum.setAttribute("role", "status");
    var note = el("div", "chg-note");
    note.setAttribute("role", "status");
    note.hidden = true;
    var rows = el("div", "chg-rows");
    rows.setAttribute("role", "list");
    rows.setAttribute("aria-label", "Files that are not committed");
    root.appendChild(bar);
    root.appendChild(sum);
    root.appendChild(note);
    root.appendChild(rows);

    var listing = null;
    var seq = 0;
    var busy = false;
    var entries = {}; // by path
    var open = []; // paths, the one opened first is first
    var wantsRow = false; // the focus waits on Refresh for the first row
    var scope = SCOPES[0][0];

    function say(text) {
      note.textContent = text || "";
      note.hidden = !text;
    }

    function drawDiff(entry, diff) {
      var box = entry.diff;
      box.textContent = "";
      if (diff.note) box.appendChild(el("div", "chg-diff-note", diff.note));
      (diff.hunks || []).forEach(function (hunk) {
        var head = el("div", "chg-hunk");
        head.appendChild(el("span", "chg-hunk-head", hunk.head));
        var quote = el("button", "chg-quote", "Quote");
        quote.type = "button";
        quote.title = QUOTE_TIP;
        quote.setAttribute("aria-label", "Quote this change of " + entry.file.shown + " for the tab");
        head.appendChild(quote);
        box.appendChild(head);
        // The lines of the file in this change, as drawn. A note of git
        // ("No newline at end of file") is not one.
        var drawn = [];
        (hunk.lines || []).forEach(function (l) {
          var kind = Object.prototype.hasOwnProperty.call(SIGNS, l.kind) ? l.kind : "context";
          var line = el("div", "chg-line " + kind);
          line.appendChild(el("span", "chg-no", typeof l.old === "number" ? String(l.old) : ""));
          line.appendChild(el("span", "chg-no", typeof l.new === "number" ? String(l.new) : ""));
          line.appendChild(el("span", "chg-sign", SIGNS[kind]));
          line.appendChild(el("span", "chg-text", String(l.text)));
          box.appendChild(line);
          if (kind !== "note") {
            drawn.push({ kind: kind, now: typeof l.new === "number" ? l.new : null, text: String(l.text), el: line.lastChild });
          }
        });
        quote.addEventListener("click", function () {
          parts.quote(piece(entry.file, picked(drawn)));
        });
      });
      if (diff.cut) box.appendChild(el("div", "chg-diff-note", CUT));
    }

    // Reads one open file's diff. The same answer as the last is not
    // drawn again, so the place in the text holds.
    function loadFile(path) {
      var entry = entries[path];
      if (!entry || open.indexOf(path) === -1) return;
      var f = entry.file;
      if (f.folder) {
        entry.last = null;
        drawDiff(entry, { note: FOLDER });
        return;
      }
      // The branch scope compares with the commit that the list named.
      var base = scope === "branch" ? (listing && listing.baseId) || null : null;
      if (scope === "branch" && !base) return;
      var mine = ++entry.seq;
      parts
        .invoke("changes_file", {
          folder: tab.folder || null,
          agent: tab.agent || null,
          path: f.path,
          orig: f.orig || null,
          // Nothing of the file is committed: Rust reads the file itself.
          fresh: f.state === "new" || !!(listing && listing.initial),
          base: base,
        })
        .then(
          function (diff) {
            if (tab.closed || mine !== entry.seq || open.indexOf(path) === -1) return;
            var key = JSON.stringify(diff);
            if (key === entry.last) return;
            entry.last = key;
            drawDiff(entry, diff);
          },
          function (err) {
            if (tab.closed || mine !== entry.seq || open.indexOf(path) === -1) return;
            entry.last = null;
            drawDiff(entry, { note: String(err) });
          }
        );
    }

    function close(path) {
      var at = open.indexOf(path);
      if (at === -1) return;
      open.splice(at, 1);
      var entry = entries[path];
      if (!entry) return;
      entry.seq += 1;
      entry.last = null;
      entry.diff.hidden = true;
      entry.diff.textContent = "";
      entry.row.setAttribute("aria-expanded", "false");
    }

    function toggle(path) {
      var entry = entries[path];
      if (!entry) return;
      if (open.indexOf(path) !== -1) {
        close(path);
        return;
      }
      open.push(path);
      if (open.length > MAX_OPEN) close(open[0]);
      entry.diff.hidden = false;
      entry.row.setAttribute("aria-expanded", "true");
      loadFile(path);
    }

    function makeEntry(path) {
      var item = el("div", "chg-file");
      item.setAttribute("role", "listitem");
      var row = el("button", "chg-row");
      row.type = "button";
      var letter = el("span", "chg-state");
      var where = el("span", "chg-path");
      var dir = el("span", "chg-dir");
      var name = el("span", "chg-name");
      var from = el("span", "chg-from");
      where.appendChild(dir);
      where.appendChild(name);
      where.appendChild(from);
      var count = el("span", "chg-count");
      row.appendChild(letter);
      row.appendChild(where);
      row.appendChild(count);
      var diff = el("div", "chg-diff");
      item.appendChild(row);
      item.appendChild(diff);
      row.addEventListener("click", function () {
        toggle(path);
      });
      // A diff that was open before the list was read again stays open.
      var shown = open.indexOf(path) !== -1;
      diff.hidden = !shown;
      row.setAttribute("aria-expanded", shown ? "true" : "false");
      return {
        el: item,
        row: row,
        letter: letter,
        dir: dir,
        name: name,
        from: from,
        count: count,
        diff: diff,
        file: null,
        seq: 0,
        last: null,
      };
    }

    function paint(entry, f) {
      var state = stateOf(f);
      entry.file = f;
      entry.row.className = "chg-row " + state;
      entry.letter.textContent = STATES[state][0];
      entry.letter.title = STATES[state][1];
      entry.letter.setAttribute("aria-label", STATES[state][1]);
      var two = split(String(f.shown));
      entry.dir.textContent = two[0];
      entry.name.textContent = two[1];
      entry.from.textContent = f.origShown ? "from " + f.origShown : "";
      entry.from.hidden = !f.origShown;
      entry.count.textContent = tally(f);
    }

    function draw(got) {
      listing = got;
      sum.textContent = summary(got);
      sum.title = String(got.repo);
      var n = got.files.length;
      var none = got.initial ? EMPTY : got.base ? "Nothing differs from " + got.base + "." : CLEAN;
      say(n === 0 ? none : got.more ? MORE : "");
      var next = {};
      var want = got.files.map(function (f) {
        var entry = entries[f.path] || makeEntry(f.path);
        paint(entry, f);
        next[f.path] = entry;
        return entry.el;
      });
      // A file that left the list takes its open diff with it.
      open = open.filter(function (path) {
        return !!next[path];
      });
      entries = next;
      var same = rows.children.length === want.length;
      for (var i = 0; same && i < want.length; i++) same = rows.children[i] === want[i];
      if (same) return;
      // The rows changed: the row with the focus keeps it, and the place in
      // the list holds.
      var had = document.activeElement;
      var at = rows.scrollTop;
      rows.textContent = "";
      want.forEach(function (item) {
        rows.appendChild(item);
      });
      rows.scrollTop = at;
      if (had && rows.contains(had)) had.focus();
      // The view was shown before its list came: the focus goes on to the
      // first row, unless the person moved it.
      if (wantsRow && document.activeElement === again && want.length) want[0].firstChild.focus();
      wantsRow = false;
    }

    function load() {
      if (busy) return;
      busy = true;
      var mine = ++seq;
      if (!listing) sum.textContent = READING;
      parts.invoke("changes_list", { folder: tab.folder || null, agent: tab.agent || null, scope: scope }).then(
        function (got) {
          busy = false;
          if (tab.closed || mine !== seq) return;
          draw(got);
          open.slice().forEach(loadFile);
        },
        function (err) {
          busy = false;
          if (tab.closed || mine !== seq) return;
          if (!listing) sum.textContent = "";
          say(String(err) + (listing ? STALE : ""));
        }
      );
    }

    // What shows goes at once, and an answer that is on its way is dropped.
    function clear() {
      seq += 1;
      busy = false;
      listing = null;
      entries = {};
      rows.textContent = "";
      sum.textContent = "";
      say("");
    }

    // One button for each scope. The word that goes to Rust is one of this
    // file's own two.
    var scopeButtons = SCOPES.map(function (s) {
      var b = el("button", "chg-scope", s[1]);
      b.type = "button";
      b.title = s[2];
      b.setAttribute("aria-pressed", s[0] === scope ? "true" : "false");
      b.addEventListener("click", function () {
        if (scope === s[0]) return;
        scope = s[0];
        scopeButtons.forEach(function (other) {
          other.setAttribute("aria-pressed", other === b ? "true" : "false");
        });
        // A diff of the other scope is another diff: none stays open.
        open = [];
        clear();
        load();
      });
      scopes.appendChild(b);
      return b;
    });

    again.addEventListener("click", load);
    // The arrow keys go from row to row.
    rows.addEventListener("keydown", function (e) {
      if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
      var row = e.target && e.target.closest ? e.target.closest(".chg-row") : null;
      if (!row) return;
      var all = Array.prototype.slice.call(rows.querySelectorAll(".chg-row"));
      var to = all[all.indexOf(row) + (e.key === "ArrowDown" ? 1 : -1)];
      if (!to) return;
      e.preventDefault();
      to.focus();
    });

    return {
      el: root,
      show: function () {
        root.hidden = false;
        load();
      },
      hide: function () {
        root.hidden = true;
      },
      // The regular look, for the tab in front.
      tick: function () {
        if (!root.hidden && parts.shown()) load();
      },
      // Broadcast mode changed: what shows was read before the change. It
      // goes at once, and an answer that is on its way is dropped. The
      // diffs that were open come back with the new list.
      again: function () {
        clear();
        if (!root.hidden) load();
      },
      focus: function () {
        var first = rows.querySelector(".chg-row");
        wantsRow = !first;
        (first || again).focus();
      },
    };
  }

  // `active` gives the tab in front. Only its view is read again.
  function init(active) {
    setInterval(function () {
      var tab = active();
      if (!tab || tab.closed || document.hidden || !tab.doc) return;
      tab.doc.changes.tick();
    }, RELOAD_MS);
  }

  window.DocChanges = { make: make, init: init };
})();
