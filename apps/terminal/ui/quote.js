// "Quote to tab": pieces of the file on show, kept in a short list with a
// comment each, then put into the prompt of the tab's shell.
//
// The rules:
// - This script writes nothing to a shell. It sends the pieces to Rust
//   (`doc_quote`), and Rust makes every byte that goes in: no control
//   character from a file, and no line end outside a paste that the
//   program in the tab asked for. Nothing presses Enter.
// - A piece is the plain text of a selection that lies inside the file's
//   text, or the lines of one change that the Changes view hands over. It
//   shows here as text only, and no HTML is made from it.
// - The pieces stay in memory, for this tab, until they go to the tab, the
//   person clears them, or broadcast mode changes (a piece holds what
//   showed before the change). They are written to no file.
(function () {
  "use strict";

  // The same numbers as in quote.rs.
  var MAX_QUOTES = 20;
  var MAX_TEXT = 2000;
  var MAX_COMMENT = 500;

  function el(tag, cls, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  }

  // The lines a selection came from: the lowest and the highest line of
  // the blocks that hold some of its words. Rust wrote the line of each
  // block when it rendered the file. A table carries none.
  function lines(body, range) {
    var first = null;
    var last = null;
    var walk = document.createTreeWalker(body, NodeFilter.SHOW_TEXT);
    var node;
    while ((node = walk.nextNode())) {
      if (!range.intersectsNode(node)) continue;
      var from = node === range.startContainer ? range.startOffset : 0;
      var to = node === range.endContainer ? range.endOffset : node.nodeValue.length;
      if (!node.nodeValue.slice(from, to).trim()) continue;
      var mark = node.parentNode && node.parentNode.closest ? node.parentNode.closest("[data-line]") : null;
      if (!mark || !body.contains(mark)) continue;
      var n = parseInt(mark.getAttribute("data-line"), 10);
      if (!(n >= 1)) continue;
      if (first === null || n < first) first = n;
      if (last === null || n > last) last = n;
    }
    return { first: first, last: last };
  }

  // Where a piece came from, for its row in the list.
  function place(q) {
    if (q.first === null) return q.name;
    if (q.last === null || q.last === q.first) return q.name + ", line " + q.first;
    return q.name + ", lines " + q.first + " to " + q.last;
  }

  // Makes the list for one tab's panel. `parts` is
  // { body, invoke, bracketed, focusShell, focus, say }.
  function make(tab, parts) {
    var quotes = [];
    var sending = false;

    var bar = el("div", "doc-quotes");
    bar.hidden = true;
    bar.setAttribute("role", "group");
    bar.setAttribute("aria-label", "Quotes for the tab");
    var rows = el("div", "doc-quotes-rows");
    var foot = el("div", "doc-quotes-foot");
    var send = el("button", "doc-quotes-btn doc-quotes-send", "Quote to tab");
    send.type = "button";
    send.title = "Put the quotes into this tab's prompt. Nothing is sent until you press Enter there.";
    var clear = el("button", "doc-quotes-btn", "Clear");
    clear.type = "button";
    foot.appendChild(send);
    foot.appendChild(clear);
    bar.appendChild(rows);
    bar.appendChild(foot);

    function draw() {
      rows.textContent = "";
      quotes.forEach(function (q, i) {
        var row = el("div", "doc-quote");
        var top = el("div", "doc-quote-top");
        top.appendChild(el("span", "doc-quote-place", place(q)));
        var drop = el("button", "doc-quote-drop", "\u00d7");
        drop.type = "button";
        drop.title = "Remove this quote";
        drop.setAttribute("aria-label", "Remove the quote from " + place(q));
        drop.addEventListener("click", function () {
          quotes.splice(i, 1);
          draw();
          if (quotes.length) send.focus();
          else parts.focus();
        });
        top.appendChild(drop);
        var comment = el("input", "doc-quote-comment");
        comment.type = "text";
        comment.maxLength = MAX_COMMENT;
        comment.placeholder = "Your comment";
        comment.spellcheck = false;
        comment.autocomplete = "off";
        comment.setAttribute("aria-label", "Comment on the quote from " + place(q));
        comment.value = q.comment;
        comment.addEventListener("input", function () {
          q.comment = comment.value;
        });
        row.appendChild(top);
        row.appendChild(el("div", "doc-quote-text", q.text));
        // The lines of a change keep their line ends and their signs.
        if (q.change) row.lastChild.classList.add("change");
        row.appendChild(comment);
        rows.appendChild(row);
      });
      bar.hidden = quotes.length === 0;
      send.textContent = quotes.length > 1 ? "Quote " + quotes.length + " to tab" : "Quote to tab";
    }

    // Keeps one piece when the list has room for it, and goes to its
    // comment.
    function keep(q, tooLong) {
      if (q.text.length > MAX_TEXT) return parts.say(tooLong);
      if (quotes.length >= MAX_QUOTES) return parts.say("The list is full (20 quotes at most).");
      quotes.push(q);
      parts.say("");
      draw();
      var boxes = rows.querySelectorAll(".doc-quote-comment");
      boxes[boxes.length - 1].focus();
      rows.scrollTop = rows.scrollHeight;
    }

    // Adds the selection in the file's text as one piece.
    function add(view) {
      if (!view || sending) return;
      var data = window.DocClip.selection(parts.body);
      var text = data ? String(data.text) : "";
      if (!text.trim()) return parts.say("Select some text in the file first.");
      var at = lines(parts.body, window.getSelection().getRangeAt(0));
      keep(
        { path: String(view.path), name: String(view.name), first: at.first, last: at.last, text: text, comment: "" },
        "That selection is too long to quote (2,000 characters at most)."
      );
    }

    // A line's number from another view: a whole number from 1, or none.
    function line(n) {
      return typeof n === "number" && n >= 1 ? Math.floor(n) : null;
    }

    // Adds a piece that the Changes view made from one change. Each field
    // is made text or a line's number here.
    function put(given) {
      if (!given || sending) return;
      var text = String(given.text);
      if (!text.trim()) return parts.say("That change has no text to quote.");
      keep(
        { path: String(given.path), name: String(given.name), first: line(given.first), last: line(given.last), text: text, comment: "", change: true },
        "That change is too long to quote (2,000 characters at most). Select some of its lines first."
      );
    }

    // Puts every piece into the tab's prompt, in one go.
    function sendAll() {
      if (sending || !quotes.length) return;
      if (tab.closed || typeof tab.id !== "number") return parts.say("This tab has no shell.");
      sending = true;
      send.disabled = true;
      var pieces = quotes.map(function (q) {
        return { path: q.path, first: q.first, last: q.last, text: q.text, comment: q.comment };
      });
      parts
        .invoke("doc_quote", {
          id: tab.id,
          folder: tab.folder || null,
          bracketed: parts.bracketed(tab),
          quotes: pieces,
        })
        .then(
          function (form) {
            sending = false;
            send.disabled = false;
            if (tab.closed) return;
            quotes = [];
            draw();
            parts.say(
              form === "line"
                ? "In the tab, as one line. Nothing is sent until you press Enter."
                : "In the tab. Nothing is sent until you press Enter.",
              true
            );
            parts.focusShell(tab);
          },
          function (err) {
            sending = false;
            send.disabled = false;
            if (!tab.closed) parts.say(String(err));
          }
        );
    }

    send.addEventListener("click", sendAll);
    clear.addEventListener("click", function () {
      if (sending) return;
      quotes = [];
      draw();
      parts.focus();
    });

    return {
      el: bar,
      add: add,
      put: put,
      // Broadcast mode changed: each piece holds what showed before the
      // change, so none stays.
      empty: function () {
        quotes = [];
        draw();
      },
      count: function () {
        return quotes.length;
      },
    };
  }

  window.DocQuote = { make: make };
})();
