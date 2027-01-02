// A tab that moves to a new window (windows.rs has the steps). The old page
// makes the carry: the screen as the text that draws it again, and the few
// things of the tab that only a page knows. The new page draws it. The
// shell is not touched here: it goes on, and keeps its number.
//
// The screen comes from xterm's own serialize addon, with its colours, its
// cursor and the modes that a program set (bracketed paste, the mouse, the
// second screen). The addon loads the first time a tab moves. A picture in
// the tab and the address of a link (OSC 8) do not move with it.
//
// The addon leaves out three things that a full-screen program sets: the
// form of the mouse reports, a hidden cursor and the cursor's shape. With
// the wrong form the program would misread every click after the move.
// xterm does not let a page read them, so `watch` follows the sequences
// that set them in each tab, and `make` writes them after the screen.
(function () {
  "use strict";

  var SOURCE = "vendor/addon-serialize.js";
  // The limit of windows.rs (MAX_SCREEN), in bytes.
  var MAX_SCREEN = 4000000;
  // All of the scrollback, then less of it, then the screen alone.
  var SCROLLBACK = [null, 200, 0];
  // The limits of windows.rs for the short parts are in bytes; a character
  // is at most 4 of them.
  var TITLE = 256;

  var ESC = "\x1b";

  var waiting = null;

  // Follows what the tab's program sets. A handler here gives false, so
  // xterm handles each sequence as it always does.
  function watch(tab) {
    var seen = { hidden: false, mouse: null, shape: null };
    tab.carrySeen = seen;
    var parser = tab.term.parser;
    function mode(on) {
      return function (params) {
        for (var i = 0; i < params.length; i++) {
          // 25: the cursor shows. 1006 and 1016: the two forms of mouse
          // report that xterm has beside its first one; either reset
          // brings the first one back.
          if (params[i] === 25) seen.hidden = !on;
          else if (params[i] === 1006 || params[i] === 1016) seen.mouse = on ? params[i] : null;
        }
        return false;
      };
    }
    parser.registerCsiHandler({ prefix: "?", final: "h" }, mode(true));
    parser.registerCsiHandler({ prefix: "?", final: "l" }, mode(false));
    // The cursor's shape, 1 to 6. With no number xterm takes 1; 0 is the
    // terminal's own shape.
    parser.registerCsiHandler({ intermediates: " ", final: "q" }, function (params) {
      var n = params.length ? params[0] : 1;
      seen.shape = n >= 1 && n <= 6 ? n : null;
      return false;
    });
    // A soft reset shows the cursor in its own shape. A full reset brings
    // back the cursor's own shape and the first form of mouse report, but
    // in xterm.js 6 it leaves a hidden cursor hidden: the new window shows
    // what the old one showed.
    parser.registerCsiHandler({ intermediates: "!", final: "p" }, function () {
      seen.hidden = false;
      seen.shape = null;
      return false;
    });
    parser.registerEscHandler({ final: "c" }, function () {
      seen.shape = null;
      seen.mouse = null;
      return false;
    });
  }

  // What `watch` saw, as the sequences that set it again.
  function rest(tab) {
    var seen = tab.carrySeen;
    if (!seen) return "";
    return (
      (seen.mouse ? ESC + "[?" + seen.mouse + "h" : "") +
      (seen.shape ? ESC + "[" + seen.shape + " q" : "") +
      (seen.hidden ? ESC + "[?25l" : "")
    );
  }

  function load(done) {
    if (window.SerializeAddon) {
      done(true);
      return;
    }
    if (waiting) {
      waiting.push(done);
      return;
    }
    waiting = [done];
    var answer = function (ok) {
      var all = waiting;
      waiting = null;
      all.forEach(function (fn) {
        fn(ok && !!window.SerializeAddon);
      });
    };
    var s = document.createElement("script");
    s.src = SOURCE;
    s.onload = function () {
      answer(true);
    };
    s.onerror = function () {
      answer(false);
    };
    document.head.appendChild(s);
  }

  function bytes(text) {
    return new TextEncoder().encode(text).length;
  }

  // The screen of a terminal as text, or null when even the screen alone
  // is over the limit.
  function screenOf(term, tail) {
    var addon = new window.SerializeAddon.SerializeAddon();
    term.loadAddon(addon);
    try {
      for (var i = 0; i < SCROLLBACK.length; i++) {
        var text = addon.serialize(SCROLLBACK[i] === null ? {} : { scrollback: SCROLLBACK[i] }) + tail;
        if (bytes(text) <= MAX_SCREEN) return text;
      }
      return null;
    } finally {
      addon.dispose();
    }
  }

  // The carry of a tab, or null when it cannot be made. Rust holds the
  // tab's output while this runs, so nothing comes after the screen is
  // read. xterm draws what it was given in pieces: the empty write comes
  // back when all of it is in.
  function make(tab, doc, done) {
    load(function (ok) {
      if (!ok || tab.closed) {
        done(null);
        return;
      }
      tab.term.write("", function () {
        var screen = null;
        try {
          screen = screenOf(tab.term, rest(tab));
        } catch (e) {
          screen = null;
        }
        if (screen === null) {
          done(null);
          return;
        }
        done({
          screen: screen,
          cols: tab.term.cols,
          rows: tab.term.rows,
          folder: tab.folder || "",
          title: tab.rawTitle ? String(tab.rawTitle).slice(0, TITLE) : null,
          role: tab.role || null,
          doc: doc || null,
          name: tab.name || null,
          agent: tab.agent || null,
        });
      });
    });
  }

  // In the new page: the screen at the size it had, so each line stands
  // where it stood. The page then gives the tab its own size.
  function draw(tab, carry, done) {
    try {
      tab.term.resize(carry.cols, carry.rows);
    } catch (e) {
      /* the page's own size holds */
    }
    tab.term.write(String(carry.screen), done);
  }

  window.TabCarry = { watch: watch, make: make, draw: draw };
})();
