// The window's own title row (frame.rs).
//
// On Windows a window has no title bar of the system. The page's top row is
// the title bar: the tabs, the new-tab controls, and at the end the three
// window buttons. The empty part of the row moves the window, and a double
// press there makes it large or puts it back. On macOS the window keeps the
// system's bar, and this file does nothing there.
//
// Each call here acts on the window that the page is in. Rust takes the
// window from the call itself: the page names no window.
(function () {
  "use strict";
  // Rust takes the system's bar off under the same condition (frame.rs).
  var own = /Windows/.test(navigator.userAgent);
  window.Frame = { own: own };
  if (!own) return;

  var invoke = window.__TAURI__.core.invoke;
  var root = document.documentElement;
  var top = document.getElementById("top");
  var max = document.getElementById("frame-max");
  // A press on one of these is the control's own, not a move of the window.
  var HELD = "button, select, input, textarea, a, .tab, .closed-panel";
  var ASK_MS = 150;

  root.classList.add("own-frame");

  function none() {}

  // Shows whether the window is large now: the middle button puts it back.
  function show(large) {
    var on = large === true;
    root.classList.toggle("frame-large", on);
    max.title = on ? "Restore" : "Maximize";
    max.setAttribute("aria-label", max.title);
  }

  function ask() {
    invoke("frame_state").then(show, none);
  }

  top.addEventListener("mousedown", function (e) {
    if (e.button !== 0 || e.target.closest(HELD)) return;
    e.preventDefault();
    // The second press of a double press: the first one started a move.
    if (e.detail === 2) invoke("frame_toggle").then(show, none);
    else invoke("frame_drag").then(none, none);
  });

  // A press on a window button leaves the keyboard where it is: in the tab.
  document.getElementById("frame-buttons").addEventListener("mousedown", function (e) {
    e.preventDefault();
  });
  document.getElementById("frame-min").addEventListener("click", function () {
    invoke("frame_minimize").then(none, none);
  });
  max.addEventListener("click", function () {
    invoke("frame_toggle").then(show, none);
  });
  document.getElementById("frame-close").addEventListener("click", function () {
    invoke("frame_close").then(none, none);
  });

  // A snap, a key of the system or a double press changes the size with no
  // word to the page: ask after the size settles.
  var timer = null;
  window.addEventListener("resize", function () {
    if (timer !== null) clearTimeout(timer);
    timer = setTimeout(function () {
      timer = null;
      ask();
    }, ASK_MS);
  });
  ask();
})();
