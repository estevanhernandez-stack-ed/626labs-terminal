// The code editor of the Markdown panel: colours and line numbers for the
// text that edit.js holds.
//
// The editor is CodeMirror 5, bundled unchanged in vendor/ and pinned by
// hash (vendor.rs). The window loads it the first time a file is edited.
//
// - It gets the text as text and gives it back as text. A mode only reads
//   characters and names their colours: nothing in a file runs, and no
//   mode for a language inside a code block is loaded.
// - It reads no file by itself: a file dropped on it is not opened.
// - It shows the characters that have no shape (the ones that turn the
//   direction of text, the joiners with no width) as a mark.
// - Tab indents, so the Tab key does not leave the text. Esc does: it moves
//   the focus to the buttons.
// - If it does not load, the plain text box does the work, with the same
//   save rules.
(function () {
  "use strict";

  var SOURCES = ["vendor/codemirror.js", "vendor/codemirror-markdown.js"];
  var LABEL = "The file's text";
  var KEYS = "Tab indents. Esc moves to the buttons.";
  var FOREIGN_MS = 250; // longer than the editor's own read of its field

  var state = "none"; // none, loading, ready, failed
  var waiting = [];

  // Loads the two scripts in order, once for the window.
  function load(then) {
    if (state === "ready" || state === "failed") {
      then(state === "ready");
      return;
    }
    waiting.push(then);
    if (state === "loading") return;
    state = "loading";
    var i = 0;
    function done(ok) {
      state = ok ? "ready" : "failed";
      var all = waiting;
      waiting = [];
      all.forEach(function (f) {
        f(ok);
      });
    }
    function next() {
      if (i === SOURCES.length) {
        done(typeof window.CodeMirror === "function");
        return;
      }
      var s = document.createElement("script");
      s.src = SOURCES[i];
      i += 1;
      s.onload = next;
      s.onerror = function () {
        done(false);
      };
      document.head.appendChild(s);
    }
    next();
  }

  // The colours follow the file's type. A diagram file has no mode.
  function modeFor(name) {
    if (/\.(md|markdown)$/i.test(String(name))) {
      return {
        name: "markdown",
        taskLists: true,
        strikethrough: true,
        fencedCodeBlockHighlighting: false,
        xml: false,
      };
    }
    return null;
  }

  // parts: { changed(), out() }
  function make(parts) {
    var host = document.createElement("div");
    host.className = "doc-edit-code";
    var box = document.createElement("textarea");
    box.className = "doc-edit-text";
    box.spellcheck = false;
    box.autocomplete = "off";
    box.wrap = "soft";
    box.setAttribute("aria-label", LABEL);
    host.appendChild(box);

    var cm = null;
    var quiet = false; // a text that the code put in is not a key
    var held = null; // the editor's text, until the next change

    box.addEventListener("input", function () {
      parts.changed();
    });

    function build() {
      // The panel's own keys: the editor leaves them alone.
      var extraKeys = window.Keys.isMac()
        ? { "Cmd-S": false, "Cmd-[": false, "Cmd-]": false }
        : { "Ctrl-S": false, "Alt-Left": false, "Alt-Right": false };
      extraKeys.Tab = function (editor) {
        editor.execCommand(editor.somethingSelected() ? "indentMore" : "insertSoftTab");
      };
      extraKeys["Shift-Tab"] = "indentLess";
      extraKeys.Esc = function () {
        parts.out();
      };
      cm = window.CodeMirror(host, {
        value: "",
        mode: null,
        theme: "626",
        lineNumbers: true,
        lineWrapping: true,
        indentUnit: 4,
        tabSize: 4,
        indentWithTabs: false,
        inputStyle: "contenteditable",
        spellcheck: false,
        autocorrect: false,
        autocapitalize: false,
        dragDrop: false,
        screenReaderLabel: LABEL + ". " + KEYS,
        extraKeys: extraKeys,
      });
      cm.on("changes", function () {
        held = null;
        if (!quiet) parts.changed();
      });
      // A screen reader hears a text field of several lines.
      var field = cm.getInputField();
      field.setAttribute("role", "textbox");
      field.setAttribute("aria-multiline", "true");
      // A tool that sets the field's text itself (the "set value" of UI
      // Automation) puts text and line breaks right under the field, and
      // the editor does not see them: the screen then shows a text that a
      // save does not write. The editor's own lines are elements. So a
      // field that still holds only text after the editor's turn is such a
      // write. It is taken in as a change, or put back while an ask shows.
      // Not while an input method composes: that text is the editor's.
      var foreign = 0;
      var composing = false;
      field.addEventListener("compositionstart", function () {
        composing = true;
      });
      field.addEventListener("compositionend", function () {
        composing = false;
      });
      new MutationObserver(function () {
        clearTimeout(foreign);
        foreign = setTimeout(function () {
          var text = "";
          var n = field.firstChild;
          if (!n || composing) return;
          for (; n; n = n.nextSibling) {
            if (n.nodeType === 3) text += n.nodeValue;
            else if (n.nodeName === "BR") text += "\n";
            else return;
          }
          if (cm.getOption("readOnly")) cm.refresh();
          else cm.setValue(text);
        }, FOREIGN_MS);
      }).observe(field, { childList: true });
      box.hidden = true;
      host.classList.add("coloured");
      // The panel's width changes with no resize of the window.
      new ResizeObserver(function () {
        cm.refresh();
      }).observe(host);
    }

    return {
      el: host,
      // Makes the editor ready for a file with this name. `then` gets true
      // when the colours are there, false when the plain box does the work.
      ready: function (name, then) {
        load(function (ok) {
          if (ok && !cm) build();
          if (cm) cm.setOption("mode", modeFor(name));
          then(cm !== null);
        });
      },
      get: function () {
        if (!cm) return box.value;
        if (held === null) held = cm.getValue();
        return held;
      },
      // `fresh`: another file's text. No undo step leads back to the text
      // before it, and the view starts at the top.
      set: function (value, fresh) {
        if (!cm) {
          box.value = value;
          if (fresh) {
            box.setSelectionRange(0, 0);
            box.scrollTop = 0;
          }
          return;
        }
        quiet = true;
        cm.setValue(value);
        quiet = false;
        held = null;
        if (fresh) {
          cm.clearHistory();
          cm.setCursor(0, 0);
          cm.scrollTo(0, 0);
        }
      },
      lock: function (on) {
        host.classList.toggle("locked", on);
        if (cm) cm.setOption("readOnly", on);
        else box.readOnly = on;
      },
      focus: function () {
        if (cm) {
          cm.refresh();
          cm.focus();
        } else {
          box.focus();
        }
      },
    };
  }

  window.DocCode = { make: make };
})();
