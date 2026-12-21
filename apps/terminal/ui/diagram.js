// Draws the Mermaid blocks of the Markdown panel. Loaded before doc.js.
//
// Rust writes each diagram as `<pre class="mermaid">` with the escaped
// source (the `mdrender` crate). This script hands that text to the bundled
// Mermaid (vendor/mermaid.min.js, the same pinned file as the Agent's) and
// puts the SVG it returns in place of the block. A block that cannot be
// drawn stays as source, with a note.
//
// The file is 5.7 MB, so the window loads it only when a file on show has a
// diagram. It comes from the app itself; nothing loads from the network.
(function () {
  "use strict";

  // The same limits as a report: 20 diagrams a file, 50,000 characters each.
  var MAX_DIAGRAMS = 20;
  var MAX_TEXT = 50000;
  var NOTE_MAX = 400;
  var SOURCE = "vendor/mermaid.min.js";
  var SVG = "http://www.w3.org/2000/svg";
  var XLINK = "http://www.w3.org/1999/xlink";

  var loading = null;
  var drawn = 0;
  var scratch = null;
  // One drawing at a time: Mermaid measures in one scratch element.
  var queue = Promise.resolve();

  function configure(mermaid) {
    // Strict: no click handlers, output cleaned by Mermaid itself.
    // htmlLabels off: labels are SVG text, never HTML.
    mermaid.initialize({
      startOnLoad: false,
      securityLevel: "strict",
      htmlLabels: false,
      flowchart: { htmlLabels: false },
      maxTextSize: MAX_TEXT,
      // No error diagram is drawn into the page; the source stays instead.
      suppressErrorRendering: true,
      theme: "base",
      themeVariables: {
        darkMode: true,
        background: "#0f1f31",
        mainBkg: "#192e44",
        nodeBorder: "#17d4fa",
        clusterBkg: "#0f1f31",
        edgeLabelBackground: "#0f1f31",
        actorBkg: "#192e44",
        actorBorder: "#17d4fa",
        actorTextColor: "#ffffff",
        signalColor: "#a4aebd",
        signalTextColor: "#c4cdda",
        noteBkgColor: "#223a54",
        noteTextColor: "#ffffff",
        primaryColor: "#192e44",
        primaryBorderColor: "#17d4fa",
        primaryTextColor: "#ffffff",
        secondaryColor: "#223a54",
        tertiaryColor: "#192e44",
        lineColor: "#a4aebd",
        textColor: "#c4cdda",
        fontFamily: "Segoe UI, system-ui, sans-serif",
      },
    });
  }

  function load() {
    if (loading) return loading;
    loading = new Promise(function (resolve, reject) {
      var s = document.createElement("script");
      s.src = SOURCE;
      s.onload = function () {
        if (!window.mermaid) return reject(new Error("no mermaid"));
        configure(window.mermaid);
        resolve(window.mermaid);
      };
      s.onerror = function () {
        reject(new Error("not loaded"));
      };
      document.head.appendChild(s);
    });
    return loading;
  }

  // Strict mode stops click callbacks but still draws a `click ... "url"`
  // as a link. A diagram links to nothing: every <a> becomes a <g> with the
  // same place, and every href and handler attribute goes.
  function unlink(root) {
    Array.prototype.slice.call(root.querySelectorAll("a")).forEach(function (a) {
      var g = document.createElementNS(SVG, "g");
      Array.prototype.slice.call(a.attributes).forEach(function (at) {
        var n = at.name.toLowerCase();
        if (n === "href" || n === "xlink:href" || n === "target" || n.indexOf("on") === 0) return;
        g.setAttribute(at.name, at.value);
      });
      while (a.firstChild) g.appendChild(a.firstChild);
      a.parentNode.replaceChild(g, a);
    });
    Array.prototype.slice.call(root.querySelectorAll("*")).forEach(function (n) {
      n.removeAttribute("href");
      n.removeAttributeNS(XLINK, "href");
      Array.prototype.slice.call(n.attributes).forEach(function (at) {
        if (at.name.toLowerCase().indexOf("on") === 0) n.removeAttribute(at.name);
      });
    });
  }

  // A note under a block that stays as source. Plain text only.
  function cannotDraw(pre, why, detail) {
    if (!pre.parentNode) return;
    var note = document.createElement("p");
    note.className = "diagram-note";
    note.textContent = why;
    pre.parentNode.insertBefore(note, pre.nextSibling);
    if (detail) {
      var more = document.createElement("pre");
      more.className = "diagram-detail";
      more.textContent = String(detail).slice(0, NOTE_MAX);
      note.parentNode.insertBefore(more, note.nextSibling);
    }
  }

  function scratchElement() {
    if (!scratch) {
      scratch = document.createElement("div");
      scratch.className = "diagram-scratch";
      scratch.setAttribute("aria-hidden", "true");
      document.body.appendChild(scratch);
    }
    return scratch;
  }

  // What a drawn diagram keeps for a copy: its source, out of sight, and
  // two buttons. All of it is made of elements and text.
  function keep(figure, source) {
    var kept = document.createElement("pre");
    kept.className = "diagram-source";
    kept.hidden = true;
    kept.textContent = source;
    figure.appendChild(kept);
    var tools = document.createElement("div");
    tools.className = "diagram-tools";
    [
      ["svg", "Copy as SVG"],
      ["source", "Copy source"],
    ].forEach(function (tool) {
      var b = document.createElement("button");
      b.type = "button";
      b.className = "diagram-copy";
      b.setAttribute("data-copy", tool[0]);
      b.textContent = tool[1];
      tools.appendChild(b);
    });
    figure.appendChild(tools);
  }

  function one(mermaid, pre, alive) {
    if (!alive() || !pre.parentNode) return Promise.resolve();
    var source = pre.textContent;
    drawn += 1;
    var id = "doc-diagram-" + drawn;
    return mermaid.render(id, source, scratchElement()).then(
      function (out) {
        scratch.textContent = "";
        if (!alive() || !pre.parentNode) return;
        var figure = document.createElement("div");
        figure.className = "diagram";
        var line = pre.getAttribute("data-line");
        if (line) figure.setAttribute("data-line", line);
        // The second place where HTML enters the page: an SVG that Mermaid
        // made in strict mode from text. Its links are cut right after.
        figure.innerHTML = out.svg;
        unlink(figure);
        pre.parentNode.replaceChild(figure, pre);
        keep(figure, source);
      },
      function (err) {
        scratch.textContent = "";
        if (!alive()) return;
        cannotDraw(pre, "This diagram could not be drawn.", err && err.message);
      }
    );
  }

  // Draws every `pre.mermaid` under `root`. `alive` says whether `root`
  // still holds the same text; a newer text stops the work.
  function draw(root, alive) {
    var blocks = Array.prototype.slice.call(root.querySelectorAll("pre.mermaid"));
    if (blocks.length === 0) return Promise.resolve();
    var todo = [];
    blocks.forEach(function (pre, i) {
      if (i >= MAX_DIAGRAMS) {
        cannotDraw(pre, "This diagram is not drawn: a file shows at most 20.");
      } else if (pre.textContent.length > MAX_TEXT) {
        cannotDraw(pre, "This diagram is not drawn: it is over 50,000 characters.");
      } else {
        todo.push(pre);
      }
    });
    var work = queue.then(function () {
      if (!alive()) return;
      return load().then(
        function (mermaid) {
          var chain = Promise.resolve();
          todo.forEach(function (pre) {
            chain = chain.then(function () {
              return one(mermaid, pre, alive);
            });
          });
          return chain;
        },
        function () {
          if (!alive()) return;
          todo.forEach(function (pre) {
            cannotDraw(pre, "This diagram could not be drawn.");
          });
        }
      );
    });
    queue = work.then(
      function () {},
      function () {}
    );
    return queue;
  }

  window.DocDiagram = { draw: draw };
})();
