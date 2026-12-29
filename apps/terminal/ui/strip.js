// The tab strip scrolls when its tabs do not fit.
//
// The tabs get narrow first (style.css). When they are as narrow as they
// go, the strip scrolls sideways, and no tab is cut out of reach: the wheel
// moves the strip, and the tab that becomes active comes into view. A side
// of the strip that hides tabs fades out (`more-left`, `more-right`), so
// the person sees that there are more.
//
// This file asks Rust for nothing and knows no tab: it reads the strip's
// own boxes. main.js calls `attach` once and `reveal` for the active tab.
(function () {
  "use strict";

  // A wheel step that comes in lines, in CSS pixels.
  var LINE = 30;

  // Marks each side of the strip that hides a part of a tab.
  function marks(list) {
    var left = list.scrollLeft > 1;
    var right = list.scrollLeft + list.clientWidth < list.scrollWidth - 1;
    list.classList.toggle("more-left", left);
    list.classList.toggle("more-right", right);
  }

  // Brings a tab into view with the least move. Only the strip moves: the
  // browser's own call for this can also move the page.
  function reveal(list, el) {
    if (!list || !el) return;
    var room = list.getBoundingClientRect();
    var box = el.getBoundingClientRect();
    if (box.left < room.left) list.scrollLeft -= room.left - box.left;
    else if (box.right > room.right) list.scrollLeft += box.right - room.right;
    marks(list);
  }

  // The tab in front, after the strip or its tabs changed size.
  function settle(list) {
    var front = list.querySelector(".tab.active");
    if (front) reveal(list, front);
    else marks(list);
  }

  function attach(list) {
    // The wheel moves the strip, up and down too: a mouse has no other.
    // With all tabs in view the wheel is left alone.
    list.addEventListener(
      "wheel",
      function (e) {
        if (list.scrollWidth <= list.clientWidth) return;
        var by = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
        if (e.deltaMode === 1) by *= LINE;
        else if (e.deltaMode === 2) by *= list.clientWidth;
        if (!by) return;
        e.preventDefault();
        list.scrollLeft += by;
      },
      { passive: false }
    );
    list.addEventListener("scroll", function () {
      marks(list);
    });
    // The window changed size, a tab came or went, or a name changed.
    new ResizeObserver(function () {
      settle(list);
    }).observe(list);
    new MutationObserver(function () {
      marks(list);
    }).observe(list, { childList: true, subtree: true, characterData: true });
    marks(list);
  }

  window.Strip = { attach: attach, reveal: reveal };
})();
