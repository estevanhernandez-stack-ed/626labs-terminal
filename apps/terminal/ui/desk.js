// The desk: every tab of every window on one view (pinned by src/desk.rs).
// This file is pure: it hears no event, calls no Rust and touches no
// element. main.js gives it what it knows of each tab and draws the answer.
//
// A card holds no text of a session. Its name is the one that the person
// gave the tab, the name of an agent tab, or the last part of the folder.
// The title that a program set is never a card's name.
(function () {
  "use strict";

  // The limits that Rust has too (desk.rs).
  var MAX_CARDS = 64;
  var MAX_NAME = 64;
  var MAX_FOLDER = 400;
  // The most folders that one opening of the desk asks git about.
  var MAX_FOLDERS = 24;

  // The last part of a folder, with either slash.
  function last(folder) {
    var parts = String(folder).split(/[\\/]/).filter(function (p) { return p !== ""; });
    return parts.length ? parts[parts.length - 1] : String(folder);
  }

  // Plain text of at most max characters: control characters go, and a
  // text that is too long ends in three dots.
  function plain(text, max) {
    var out = String(text).replace(/[\u0000-\u001f\u007f-\u009f]/g, " ").trim();
    var chars = Array.from(out);
    return chars.length <= max ? out : chars.slice(0, max - 1).join("") + "\u2026";
  }

  // The card's name. Never tab.view: that is the program's title.
  function name(tab) {
    if (typeof tab.name === "string" && tab.name.trim() !== "") return plain(tab.name, MAX_NAME);
    if (typeof tab.agent === "string" && tab.agent !== "") return plain(tab.agent, MAX_NAME);
    if (typeof tab.folder === "string" && tab.folder !== "") return plain(last(tab.folder), MAX_NAME);
    return "Tab";
  }

  // What the tab's session does, and since when: "ended", "asks", "done",
  // "working", or null for a tab at rest.
  function state(tab) {
    if (tab.exited) return { state: "ended", since: null };
    var mark = tab.mark;
    if (mark && (mark.kind === "asks" || mark.kind === "done")) {
      return { state: mark.kind, since: typeof mark.at === "number" ? mark.at : null };
    }
    if (tab.view && tab.view.working === true) {
      return { state: "working", since: typeof tab.workingSince === "number" ? tab.workingSince : null };
    }
    return { state: null, since: null };
  }

  // One tab as a card for Rust, or null for a tab with no number yet.
  function card(tab, front) {
    if (!tab || tab.closed || typeof tab.id !== "number") return null;
    var s = state(tab);
    var folder = typeof tab.folder === "string" && tab.folder !== "" && Array.from(tab.folder).length <= MAX_FOLDER ? tab.folder : null;
    // A whole number from 0 to 100, or nothing: Rust takes no other.
    var p = tab.meter ? tab.meter.percent : null;
    var percent = typeof p === "number" && p >= 0 && p <= 100 ? Math.round(p) : null;
    return {
      tab: tab.id,
      name: name(tab),
      folder: folder,
      agent: typeof tab.agent === "string" && tab.agent !== "" ? tab.agent : null,
      state: s.state,
      since: s.since === null ? null : Math.max(0, Math.floor(s.since)),
      percent: percent,
      front: tab === front,
    };
  }

  // The window's report: its tabs in the order of the strip.
  function cards(tabs, front) {
    var out = [];
    tabs.forEach(function (tab) {
      var c = card(tab, front);
      if (c && out.length < MAX_CARDS) out.push(c);
    });
    return out;
  }

  // How long ago, in the fewest words: "now", "4 min", "2 h", "3 d".
  function ago(since, now) {
    if (typeof since !== "number" || typeof now !== "number" || since > now) return "";
    var min = Math.floor((now - since) / 60000);
    if (min < 1) return "now";
    if (min < 60) return min + " min";
    var h = Math.floor(min / 60);
    if (h < 24) return h + " h";
    return Math.floor(h / 24) + " d";
  }

  var WORDS = { working: "Working", asks: "Asks for you", done: "Done", ended: "Ended" };

  // The words of a card's state: "Asks for you \u00b7 4 min". A tab at rest
  // says "At rest".
  function words(c, now) {
    // A time goes only with a state that this file knows.
    if (!Object.prototype.hasOwnProperty.call(WORDS, c.state)) return "At rest";
    var time = c.since !== null ? ago(c.since, now) : "";
    return time ? WORDS[c.state] + " \u00b7 " + time : WORDS[c.state];
  }

  // What a list from Rust may hold: each row is checked again, and a card
  // of another shape is dropped.
  function rows(list) {
    if (!Array.isArray(list)) return [];
    var out = [];
    list.forEach(function (r) {
      if (!r || typeof r.window !== "string" || typeof r.title !== "string" || !Array.isArray(r.cards)) return;
      var kept = r.cards.filter(function (c) {
        return (
          c &&
          typeof c.tab === "number" &&
          typeof c.name === "string" &&
          (c.folder === null || typeof c.folder === "string") &&
          (c.agent === null || typeof c.agent === "string") &&
          (c.state === null || Object.prototype.hasOwnProperty.call(WORDS, c.state)) &&
          (c.since === null || typeof c.since === "number") &&
          (c.percent === null || (typeof c.percent === "number" && c.percent >= 0 && c.percent <= 100))
        );
      });
      if (kept.length) out.push({ window: r.window, title: r.title, here: r.here === true, cards: kept });
    });
    return out;
  }

  // How many cards of each kind, for the view's first line.
  function sum(list) {
    var n = { tabs: 0, asks: 0, working: 0, done: 0 };
    list.forEach(function (r) {
      r.cards.forEach(function (c) {
        n.tabs += 1;
        if (c.state === "asks" || c.state === "working" || c.state === "done") n[c.state] += 1;
      });
    });
    return n;
  }

  // The first line: "7 tabs in 2 windows \u00b7 1 asks \u00b7 3 working".
  function head(list) {
    var n = sum(list);
    if (n.tabs === 0) return "No tabs.";
    var parts = [(n.tabs === 1 ? "1 tab" : n.tabs + " tabs") + " in " + (list.length === 1 ? "1 window" : list.length + " windows")];
    if (n.asks) parts.push(n.asks === 1 ? "1 asks" : n.asks + " ask");
    if (n.working) parts.push(n.working + " working");
    if (n.done) parts.push(n.done + " done");
    return parts.join(" \u00b7 ");
  }

  // The folders to ask git about: each folder and agent name once, the
  // cards that ask first, at most MAX_FOLDERS.
  function folders(list) {
    var seen = {};
    var out = [];
    var rank = { asks: 0, working: 1, done: 2 };
    var all = [];
    list.forEach(function (r) {
      r.cards.forEach(function (c) {
        if (c.folder !== null) all.push(c);
      });
    });
    all.sort(function (a, b) {
      var ra = Object.prototype.hasOwnProperty.call(rank, a.state) ? rank[a.state] : 3;
      var rb = Object.prototype.hasOwnProperty.call(rank, b.state) ? rank[b.state] : 3;
      return ra - rb;
    });
    all.forEach(function (c) {
      var key = key_of(c);
      if (seen[key] || out.length >= MAX_FOLDERS) return;
      seen[key] = true;
      out.push({ key: key, folder: c.folder, agent: c.agent });
    });
    return out;
  }

  // One key for a folder and an agent name.
  function key_of(c) {
    return JSON.stringify([c.folder, c.agent]);
  }

  // The words of a folder's changes: "main \u00b7 3 changed", "main \u00b7 clean".
  // g is the answer of changes_list, or null.
  function git(g) {
    if (!g || typeof g !== "object" || !Array.isArray(g.files)) return "";
    var branch = typeof g.branch === "string" && g.branch !== "" ? plain(g.branch, 40) : "";
    var n = g.files.length;
    var count = n === 0 ? "clean" : n + (g.more === true ? "+" : "") + " changed";
    return branch ? branch + " \u00b7 " + count : count;
  }

  window.Desk = {
    MAX_CARDS: MAX_CARDS,
    MAX_FOLDERS: MAX_FOLDERS,
    last: last,
    name: name,
    state: state,
    card: card,
    cards: cards,
    ago: ago,
    words: words,
    rows: rows,
    sum: sum,
    head: head,
    folders: folders,
    keyOf: key_of,
    git: git,
  };
})();
