// The editor of the Markdown panel: the text of the file on show, to change.
//
// Rust reads the file and writes it (edit.rs). This file holds the text
// while the person works on it, and nothing else: the path, the checks, the
// line ends and the bytes are Rust's. The box itself is code.js: a code
// editor with colours, or a plain text box when that did not load.
//
// - The text goes into the box as text, and comes out the same way.
//   It is never made into HTML.
// - A save sends the text with the mark that Rust gave when the edit
//   started. Rust writes only when the file on disk is still that one.
//   When it is not, nothing is written, and the person chooses: keep mine,
//   take theirs, or show both.
// - Unsaved text is never dropped without a word from the person. What
//   would drop it (another file in the panel, the end of the edit, the
//   close of the tab or of the window) asks first.
// - The text stays in memory. It goes to no log and no other place.
(function () {
  "use strict";

  var SAVED_MS = 2000;

  function el(tag, cls, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  }

  function button(cls, text) {
    var b = el("button", "doc-edit-btn" + (cls ? " " + cls : ""), text);
    b.type = "button";
    return b;
  }

  var ENDS = { crlf: "CRLF", lf: "LF", cr: "CR" };

  // parts: { invoke, mode(on), changed(on), done(), say(text), focus() }
  function make(tab, parts) {
    var wrap = el("div", "doc-edit");
    wrap.hidden = true;
    var bar = el("div", "doc-edit-bar");
    var status = el("span", "doc-edit-status");
    status.setAttribute("role", "status");
    var saveBtn = button("doc-edit-save", "Save");
    saveBtn.title = "Save (Ctrl+S)";
    saveBtn.disabled = true;
    var doneBtn = button("", "Done");
    doneBtn.title = "Back to the formatted text";
    bar.appendChild(status);
    bar.appendChild(saveBtn);
    bar.appendChild(doneBtn);
    var ask = el("div", "doc-edit-ask");
    ask.hidden = true;
    ask.setAttribute("role", "alertdialog");
    var askText = el("div", "doc-edit-ask-text");
    var askRow = el("div", "doc-edit-ask-row");
    ask.appendChild(askText);
    ask.appendChild(askRow);
    var code = window.DocCode.make({
      changed: typed,
      // Esc in the text: the focus goes to the buttons.
      out: function () {
        doneBtn.focus();
      },
    });
    wrap.appendChild(bar);
    wrap.appendChild(ask);
    wrap.appendChild(code.el);

    var on = false;
    var path = "";
    var base = "";
    var saved = ""; // the text as it is on disk
    var busy = false;
    var was = false; // the last word to changed()
    var seq = 0;
    var saidSeq = 0;
    var theirs = null; // the answer of a save that found a changed file
    var leaving = null; // { then, stay } while the unsaved ask shows
    var warning = ""; // what a save does to this file; it stays through typing

    function unsaved() {
      return on && code.get() !== saved;
    }

    function say(text, brief) {
      status.textContent = text || "";
      var mine = ++saidSeq;
      if (!brief) return;
      setTimeout(function () {
        if (saidSeq === mine) status.textContent = "";
      }, SAVED_MS);
    }

    function update() {
      var now = unsaved();
      // While an ask shows, its buttons are the way on.
      saveBtn.disabled = !now || busy || !ask.hidden;
      if (now === was) return;
      was = now;
      parts.changed(now);
    }

    // The buttons of the ask go away. When one of them had the focus, the
    // focus goes to the box, so the next key is not lost.
    function closeAsk() {
      var had = ask.contains(document.activeElement);
      ask.hidden = true;
      askRow.textContent = "";
      code.lock(false);
      update();
      if (had && on) code.focus();
    }

    function openAsk(text, choices) {
      askText.textContent = text;
      askRow.textContent = "";
      var first = null;
      choices.forEach(function (c) {
        var b = button(c.cls || "", c.label);
        b.addEventListener("click", c.run);
        askRow.appendChild(b);
        if (!first) first = b;
      });
      ask.hidden = false;
      code.lock(true);
      update();
      if (first) first.focus();
    }

    function stop() {
      // The focus was in the editor: it goes to the panel's text, so the
      // next key is not lost.
      var had = wrap.contains(document.activeElement);
      seq += 1;
      on = false;
      busy = false;
      theirs = null;
      leaving = null;
      closeAsk();
      wrap.hidden = true;
      code.set("", true);
      saved = "";
      path = "";
      base = "";
      warning = "";
      say("");
      update();
      parts.mode(false);
      if (had) parts.focus();
    }

    // The edit goes on: whoever asked to leave is told.
    function goOn() {
      var l = leaving;
      leaving = null;
      code.lock(false);
      if (l && l.stay) l.stay();
    }

    // The file changed on disk after the edit started. Nothing was written.
    function conflict(answer) {
      theirs = answer;
      goOn();
      update();
      say("");
      openAsk("This file changed on disk after you started. Nothing is saved yet.", [
        { label: "Keep mine", run: keepMine },
        { label: "Take theirs", run: takeTheirs },
        { label: "Show both", run: showBoth },
      ]);
    }

    function keepMine() {
      base = theirs.base;
      theirs = null;
      closeAsk();
      save(null);
    }

    function takeTheirs() {
      code.set(theirs.text, false);
      saved = theirs.text;
      base = theirs.base;
      theirs = null;
      closeAsk();
      update();
      say("The text from disk is in the box.");
      code.focus();
    }

    function showBoth() {
      var answer = theirs;
      var mine = ++seq;
      parts.invoke("doc_edit_both", { mine: code.get(), theirs: answer.text }).then(
        function (text) {
          if (tab.closed || mine !== seq || theirs !== answer) return;
          code.set(String(text), false);
          saved = answer.text;
          base = answer.base;
          theirs = null;
          closeAsk();
          update();
          say("Both texts are in the box, between marker lines. Edit, then save.");
          code.focus();
        },
        function (err) {
          if (tab.closed || mine !== seq) return;
          say(String(err));
        }
      );
    }

    // Sends the text to Rust. `then` runs after a save that wrote the file.
    function save(then) {
      if (!on || busy || theirs !== null) return;
      busy = true;
      update();
      var text = code.get();
      var mine = ++seq;
      parts.invoke("doc_edit_save", { path: path, text: text, base: base }).then(
        function (answer) {
          if (tab.closed || mine !== seq) return;
          busy = false;
          if (answer && answer.kind === "saved") {
            base = answer.base;
            saved = text;
            warning = "";
            update();
            say("Saved.", true);
            if (then) then();
            return;
          }
          conflict(answer);
        },
        function (err) {
          if (tab.closed || mine !== seq) return;
          busy = false;
          update();
          say(String(err));
          goOn();
        }
      );
    }

    // Something is about to drop the text. With unsaved text the person
    // chooses first. `then` runs when the edit is over; `stay` runs when
    // it goes on.
    function leave(then, stay) {
      if (!on) {
        then();
        return;
      }
      if (!unsaved()) {
        stop();
        then();
        return;
      }
      goOn();
      theirs = null;
      leaving = { then: then, stay: stay || null };
      update();
      openAsk("This file has unsaved text.", [
        {
          label: "Save",
          cls: "doc-edit-save",
          run: function () {
            var l = leaving;
            closeAsk();
            // No key goes into the box between the save and the leave.
            code.lock(true);
            save(function () {
              leaving = null;
              stop();
              if (l) l.then();
            });
          },
        },
        {
          label: "Discard",
          run: function () {
            var l = leaving;
            leaving = null;
            stop();
            if (l) l.then();
          },
        },
        {
          label: "Cancel",
          run: function () {
            closeAsk();
            goOn();
            code.focus();
          },
        },
      ]);
    }

    // Reads the file for the box. A refusal is one plain sentence, and the
    // formatted text stays.
    function start(view) {
      if (on || !view) return;
      var mine = ++seq;
      parts.invoke("doc_edit_start", { path: view.path }).then(
        function (draft) {
          if (tab.closed || mine !== seq || on) return;
          // The colours come with the file's type, from its name.
          code.ready(String(draft.name), function (coloured) {
            if (tab.closed || mine !== seq || on) return;
            on = true;
            path = draft.path;
            base = draft.base;
            saved = String(draft.text);
            wrap.hidden = false;
            parts.mode(true);
            code.set(saved, true);
            update();
            var notes = [];
            if (!coloured) notes.push("The code editor did not load. This is a plain text box.");
            if (draft.mixed) {
              notes.push(
                "This file mixes kinds of line end. A save writes them all as " + ENDS[draft.ends] + "."
              );
            }
            warning = notes.join(" ");
            say(warning);
            code.focus();
          });
        },
        function (err) {
          if (tab.closed || mine !== seq) return;
          parts.say(String(err));
        }
      );
    }

    // A key in the box: what the status line said of the last step is old.
    function typed() {
      update();
      if (ask.hidden && !busy) say(warning);
    }
    saveBtn.addEventListener("click", function () {
      save(null);
    });
    doneBtn.addEventListener("click", function () {
      leave(parts.done);
    });
    wrap.addEventListener("keydown", function (e) {
      if (e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey && e.key.toLowerCase() === "s") {
        e.preventDefault();
        e.stopPropagation();
        if (ask.hidden && unsaved()) save(null);
        return;
      }
      // Esc on the unsaved ask is its Cancel. The other ask needs a choice.
      if (e.key === "Escape" && leaving && !ask.hidden) {
        e.preventDefault();
        e.stopPropagation();
        closeAsk();
        goOn();
        code.focus();
      }
    });

    return {
      el: wrap,
      start: start,
      leave: leave,
      active: function () {
        return on;
      },
      unsaved: unsaved,
    };
  }

  window.DocEdit = { make: make };
})();
