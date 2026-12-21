// clip.js: what the Markdown panel puts on the clipboard.
//
// A copy of rendered text has two forms: HTML, for a program that takes
// formatted text, and plain text. The web view's own copy writes the
// panel's dark colours into every element, so a paste into a mail or a
// document comes out light on dark. The HTML is made here instead, from a
// copy of the nodes: no styles, no classes, none of the panel's own
// attributes or controls.
//
// In that copy a web link becomes a real link (its address passed the
// Rust rule when the text was rendered), a link to a file becomes its
// words, and a drawn diagram becomes its source in a code block.
//
// Nothing here puts HTML into the page: the copy is read out as text, and
// goes to the clipboard only.
(function () {
  "use strict";

  var BLOCKS = "p,h1,h2,h3,h4,h5,h6,ul,ol,li,blockquote,pre,table,thead,tbody,tr,td,th,hr,div";
  var INLINE = { EM: 1, STRONG: 1, CODE: 1, A: 1, DEL: 1, S: 1, SUP: 1, SUB: 1, SPAN: 1 };
  // The attributes that stay, by element. Every other attribute goes.
  var KEEP = {
    A: ["href"],
    TD: ["colspan", "rowspan", "align"],
    TH: ["colspan", "rowspan", "align"],
    OL: ["start"],
  };
  var WEB = /^https?:\/\/[^\s"<>]+$/i;
  var scratch = null;

  function list(nodes) {
    return Array.prototype.slice.call(nodes);
  }

  function unwrap(node) {
    var parent = node.parentNode;
    while (node.firstChild) parent.insertBefore(node.firstChild, node);
    parent.removeChild(node);
  }

  function wrap(holder, like) {
    var shell = like.cloneNode(false);
    while (holder.firstChild) shell.appendChild(holder.firstChild);
    holder.appendChild(shell);
  }

  // Makes `holder`, a copy that is not in the page, clean.
  function clean(holder) {
    list(holder.querySelectorAll(".diagram")).forEach(function (figure) {
      var kept = figure.querySelector("pre.diagram-source");
      if (!kept) {
        figure.parentNode.removeChild(figure);
        return;
      }
      var pre = document.createElement("pre");
      var code = document.createElement("code");
      code.textContent = kept.textContent;
      pre.appendChild(code);
      figure.parentNode.replaceChild(pre, figure);
    });
    list(holder.querySelectorAll("button, svg, style, script")).forEach(function (n) {
      if (n.parentNode) n.parentNode.removeChild(n);
    });
    list(holder.querySelectorAll("a")).forEach(function (a) {
      var web = a.getAttribute("data-web");
      if (web && WEB.test(web)) a.setAttribute("href", web);
      else unwrap(a);
    });
    list(holder.querySelectorAll("span")).forEach(unwrap);
    list(holder.querySelectorAll("input")).forEach(function (box) {
      box.parentNode.replaceChild(document.createTextNode(box.checked ? "[x] " : "[ ] "), box);
    });
    list(holder.querySelectorAll("*")).forEach(function (n) {
      var keep = KEEP[n.tagName] || [];
      list(n.attributes).forEach(function (at) {
        if (keep.indexOf(at.name) < 0) n.removeAttribute(at.name);
      });
    });
    return holder;
  }

  // True for an element with no words in it and no rule: what a selection
  // leaves of a block when it ends at that block's start.
  function hollow(n) {
    return n.nodeType === 1 && n.tagName !== "HR" && !n.textContent.trim() && !n.querySelector("hr");
  }

  // Takes hollow elements off both ends of a selection's copy.
  function trim(holder) {
    while (holder.lastChild && hollow(holder.lastChild)) holder.removeChild(holder.lastChild);
    while (holder.firstChild && hollow(holder.firstChild)) holder.removeChild(holder.firstChild);
    return holder;
  }

  // The one place where the copy is read out as HTML text.
  function made(holder, text) {
    return { html: holder.innerHTML, text: text };
  }

  // The selection as {html, text} when all of it is inside `body`.
  // Otherwise null, and the web view's own copy goes on.
  function selection(body) {
    var sel = window.getSelection();
    if (!sel || sel.rangeCount === 0 || sel.isCollapsed) return null;
    var range = sel.getRangeAt(0);
    var at = range.commonAncestorContainer;
    if (at.nodeType !== 1) at = at.parentNode;
    if (!at || !body.contains(at)) return null;
    var holder = document.createElement("div");
    holder.appendChild(range.cloneContents());
    trim(holder);
    // A few words keep what they are in (bold, code, a link). Whole
    // blocks keep what holds them (the list of an item, the table of a
    // row), up to the panel.
    var blocks = holder.querySelector(BLOCKS) !== null;
    while (at && at !== body) {
      if (!blocks && !INLINE[at.tagName]) {
        if (at.tagName === "PRE") wrap(holder, at);
        break;
      }
      wrap(holder, at);
      at = at.parentNode;
    }
    // Clean comes last: the shells put round the copy are copies too.
    return made(clean(holder), sel.toString());
  }

  // All the text of `body` as {html, text}.
  function all(body) {
    var holder = document.createElement("div");
    list(body.childNodes).forEach(function (n) {
      holder.appendChild(n.cloneNode(true));
    });
    clean(holder);
    // The line breaks of plain text come from layout: the clean copy is
    // laid out where nobody sees it, read, and taken away again.
    if (!scratch) {
      scratch = document.createElement("div");
      scratch.className = "clip-scratch md";
      scratch.setAttribute("aria-hidden", "true");
      document.body.appendChild(scratch);
    }
    scratch.appendChild(holder);
    var text = holder.innerText;
    scratch.removeChild(holder);
    return made(holder, text);
  }

  // A drawn diagram as SVG text that stands alone as a file, or null.
  function svg(figure) {
    var drawn = figure.querySelector("svg");
    return drawn ? new XMLSerializer().serializeToString(drawn) : null;
  }

  // The source of a drawn diagram, or null.
  function source(figure) {
    var kept = figure.querySelector("pre.diagram-source");
    return kept ? kept.textContent : null;
  }

  // Puts `data` into a copy event. HTML only when there is some.
  function put(e, data) {
    if (!e.clipboardData) return false;
    if (data.html) e.clipboardData.setData("text/html", data.html);
    e.clipboardData.setData("text/plain", data.text);
    e.preventDefault();
    return true;
  }

  // Puts `data` ({text} or {html, text}) on the clipboard after a click.
  // The copy command makes a copy event, and the data goes in there, so it
  // needs no clipboard permission. Gives a promise of true, of "plain"
  // when only the plain text went (the other way in has no formatted
  // form), or of false.
  function write(data) {
    var took = false;
    function on(e) {
      if (put(e, data)) {
        e.stopPropagation();
        took = true;
      }
    }
    document.addEventListener("copy", on, true);
    var ok = false;
    try {
      ok = document.execCommand("copy");
    } catch (err) {
      ok = false;
    }
    document.removeEventListener("copy", on, true);
    if (ok && took) return Promise.resolve(true);
    var clip = navigator.clipboard;
    if (!clip || !clip.writeText) return Promise.resolve(false);
    return clip.writeText(data.text).then(
      function () {
        return data.html ? "plain" : true;
      },
      function () {
        return false;
      }
    );
  }

  window.DocClip = { selection: selection, all: all, svg: svg, source: source, put: put, write: write };
})();
