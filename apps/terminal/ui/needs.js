// Which tab needs the person next (pinned by src/needs.rs). This file is
// pure: it hears no event, calls no Rust and touches no element. main.js
// gives it what it knows of each tab and acts on the answer.
//
// A tab needs the person when it has a mark (attention.rs: it asks, or it
// is done), or when an approval bar waits in it behind another tab. The
// tab in front is never where the key goes: the person is there.
(function () {
  "use strict";

  // The most tabs of one kind in a report to Rust (needs.rs has the same).
  var MAX = 64;

  // What a tab needs: "asks", "done" or null. A tab that asks comes first.
  function kind(tab, front) {
    if (!tab || tab.closed) return null;
    if (tab.mark && tab.mark.kind === "asks") return "asks";
    if (tab !== front && tab.bar && tab.bar.pending) return "asks";
    if (tab.mark && tab.mark.kind === "done") return "done";
    return null;
  }

  // The tab to go to: the next one after the front tab, around the strip,
  // that asks. With none that asks, the next one that is done. With none
  // at all, null.
  function next(tabs, front) {
    var n = tabs.length;
    var at = tabs.indexOf(front);
    var done = null;
    for (var i = 1; i <= n; i++) {
      var tab = tabs[(at + i + n) % n];
      if (tab === front) continue;
      var k = kind(tab, front);
      if (k === "asks") return tab;
      if (k === "done" && done === null) done = tab;
    }
    return done;
  }

  // How many tabs of this window need the person.
  function count(tabs, front) {
    var n = 0;
    tabs.forEach(function (tab) {
      if (kind(tab, front) !== null) n += 1;
    });
    return n;
  }

  // The numbers of those tabs, for the other windows. A tab whose shell
  // has no number yet is left out.
  function lists(tabs, front) {
    var out = { asks: [], done: [] };
    tabs.forEach(function (tab) {
      var k = kind(tab, front);
      if (k === null || typeof tab.id !== "number") return;
      if (out[k].length < MAX) out[k].push(tab.id);
    });
    return out;
  }

  // A count that another window sent, as a whole number from 0 to 999.
  // Anything else is 0.
  function sent(n) {
    return typeof n === "number" && n >= 0 && n <= 999 && Math.floor(n) === n ? n : 0;
  }

  // The words of the count in the title row.
  function words(n) {
    return n === 1 ? "1 needs you" : n + " need you";
  }

  window.Needs = { kind: kind, next: next, count: count, lists: lists, sent: sent, words: words };
})();
