// The size readout (place.rs).
//
// While the window changes its size, a small label in the middle of the
// window shows the size: the inside of the window in pixels of the screen,
// and under it the cells of the tab in front. The pixels are the two
// numbers that window.json keeps, and the units that a capture program
// crops by, so a person can size the window for a capture by eye.
//
// The pixels come from Rust, which reads them from the window. The page
// does not work them out from its own width and the screen's scale: at a
// scale that is not a whole number the result can be one pixel off.
//
// The label takes no click and no key. It goes away a moment after the
// last change, and it says nothing at the start of the window.
(function () {
  "use strict";
  var invoke = window.__TAURI__.core.invoke;
  var box = document.getElementById("size-readout");
  var px = document.getElementById("size-px");
  var cells = document.getElementById("size-cells");
  // How long the label stays after the last change.
  var STAY_MS = 1500;
  // The window takes its place and size at its start: that is no change
  // that a person made.
  var START_MS = 2000;

  var started = Date.now();
  var asking = false;
  var again = false;
  var timer = null;
  var last = null;
  var grid = "";

  function away() {
    timer = null;
    box.hidden = true;
  }

  function show(size) {
    asking = false;
    if (again) {
      again = false;
      ask();
    }
    // Nothing comes for a window that is small or has no size.
    if (!Array.isArray(size) || size.length !== 2) return;
    var text = size[0] + " \u00d7 " + size[1] + " px";
    var same = text === last;
    last = text;
    if (Date.now() - started < START_MS) return;
    // The page changed and the window did not: a window that comes back
    // from small, for one.
    if (same && box.hidden) return;
    px.textContent = text;
    cells.textContent = grid;
    box.hidden = false;
    if (timer !== null) clearTimeout(timer);
    timer = setTimeout(away, STAY_MS);
  }

  function failed() {
    asking = false;
    again = false;
  }

  // One question at a time. A change that comes while one is out asks once
  // more after the answer, so the last size is always the one shown.
  function ask() {
    if (asking) {
      again = true;
      return;
    }
    asking = true;
    invoke("window_size").then(show, failed);
  }

  window.addEventListener("resize", ask);

  window.SizeReadout = {
    // main.js gives the cells of the tab in front after each new fit.
    cells: function (cols, rows) {
      var whole = Number.isInteger(cols) && Number.isInteger(rows) && cols > 0 && rows > 0;
      grid = whole ? cols + " \u00d7 " + rows + " cells" : "";
      if (!box.hidden) cells.textContent = grid;
    },
  };

  ask();
})();
