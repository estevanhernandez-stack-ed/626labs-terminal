// Marks the paths to Markdown files in a tab's output. Loaded before
// main.js, which calls `DocPaths.attach` for each tab.
//
// Rust finds the paths in a line of text (`doc_paths`, text only: it never
// touches the disk). A path that a program prints opens only on the
// person's Ctrl+click (Cmd+click on macOS, keys.js); a plain click does
// nothing. The open goes to the
// panel, and Rust checks the file there like any other.
(function () {
  "use strict";

  // The rows of one wrapped line that are read together.
  var ROWS_UP = 6;
  var ROWS = 12;
  // A line with none of the three types is not sent to Rust.
  var MAYBE = /\.m(d|md|arkdown)/i;

  // The text of the wrapped line that holds buffer row `y` (from 0), and
  // for each UTF-16 unit of that text the cells it stands in.
  function read(buffer, y) {
    var first = y;
    while (first > 0 && y - first < ROWS_UP) {
      var here = buffer.getLine(first);
      if (!here || !here.isWrapped) break;
      first -= 1;
    }
    var text = "";
    var cells = [];
    for (var row = first; row < first + ROWS; row++) {
      var line = buffer.getLine(row);
      if (!line || (row > first && !line.isWrapped)) break;
      for (var x = 0; x < line.length; x++) {
        var cell = line.getCell(x);
        var w = cell ? cell.getWidth() : 0;
        // Width 0 is the second half of a wide character.
        if (w === 0) continue;
        var chars = cell.getChars() || " ";
        for (var k = 0; k < chars.length; k++) cells.push({ x: x, y: row, w: w });
        text += chars;
      }
    }
    return { text: text, cells: cells };
  }

  // hooks: { invoke, open(tab, path) }
  function attach(tab, hooks) {
    // Kept on the tab: the smoke run asks it for the links of a line.
    tab.pathLinks = {
      provideLinks: function (y, callback) {
        // Off in broadcast mode: the paths on screen are masked.
        if (document.body.classList.contains("broadcast")) {
          callback(undefined);
          return;
        }
        var got = read(tab.term.buffer.active, y - 1);
        if (!MAYBE.test(got.text)) {
          callback(undefined);
          return;
        }
        hooks.invoke("doc_paths", { line: got.text }).then(
          function (found) {
            var links = [];
            (found || []).forEach(function (f) {
              var a = got.cells[f.start];
              var b = got.cells[f.end - 1];
              if (!a || !b) return;
              links.push({
                // Cells count from 1 here, and the end is the last cell.
                range: { start: { x: a.x + 1, y: a.y + 1 }, end: { x: b.x + b.w, y: b.y + 1 } },
                text: String(f.text),
                decorations: { pointerCursor: true, underline: true },
                activate: function (event, text) {
                  if (!event || window.Keys.of(event) !== "open-path") return;
                  hooks.open(tab, text);
                },
                hover: function () {
                  tab.host.title = window.Keys.hint("open-path") + " to open in the Markdown panel";
                },
                leave: function () {
                  tab.host.removeAttribute("title");
                },
              });
            });
            callback(links.length ? links : undefined);
          },
          function () {
            callback(undefined);
          }
        );
      },
    };
    tab.term.registerLinkProvider(tab.pathLinks);
  }

  window.DocPaths = { attach: attach };
})();
