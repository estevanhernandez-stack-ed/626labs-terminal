// A tab is dragged out of the strip: it moves to a new window, as with
// "Move to new window" in the tab's menu (main.js has the move). This file
// only reads the drag. It moves nothing and gives no place: Rust reads
// where the pointer is when the tab is let go.
//
// A press that moves less than START is a click. A drag leaves the strip
// when the pointer is more than AWAY above or below it, or out of the
// window. Then the tab shows that it will go, and letting go sends it.
// Back in the strip, or with Escape, nothing happens.
(function () {
  "use strict";

  // CSS pixels.
  var START = 6;
  var AWAY = 24;

  // The drag that runs, of all tabs: one at a time.
  var now = null;
  // True from a drop to the click that the browser sends after it. That
  // click is not a click on the tab: a tab that goes is not brought to the
  // front first.
  var dropped = false;

  // True when a point is off the strip. `p` is {x, y}, `strip` is
  // {top, bottom}, `view` is {w, h}: all in the window's own pixels.
  function away(p, strip, view) {
    return (
      p.x < 0 ||
      p.y < 0 ||
      p.x > view.w ||
      p.y > view.h ||
      p.y < strip.top - AWAY ||
      p.y > strip.bottom + AWAY
    );
  }

  function stop() {
    var d = now;
    now = null;
    if (!d) return null;
    d.el.classList.remove("tearing");
    try {
      d.el.releasePointerCapture(d.id);
    } catch (e) {
      /* the capture is gone already */
    }
    return d;
  }

  // `may()` says whether the tab can move now. `drop()` moves it.
  function attach(el, strip, may, drop) {
    function off(e) {
      var r = strip.getBoundingClientRect();
      return away(
        { x: e.clientX, y: e.clientY },
        { top: r.top, bottom: r.bottom },
        { w: window.innerWidth, h: window.innerHeight }
      );
    }
    el.addEventListener("pointerdown", function (e) {
      if (now || e.button !== 0 || e.isPrimary === false) return;
      // The close button is a button, not a grip.
      if (e.target && e.target.closest && e.target.closest("button")) return;
      now = { el: el, id: e.pointerId, x: e.clientX, y: e.clientY, moved: false };
      // With the capture the page hears the pointer outside the window too.
      try {
        el.setPointerCapture(e.pointerId);
      } catch (err) {
        /* a drag inside the window still works */
      }
    });
    el.addEventListener("pointermove", function (e) {
      var d = now;
      if (!d || d.el !== el || e.pointerId !== d.id) return;
      if (!d.moved && Math.abs(e.clientX - d.x) + Math.abs(e.clientY - d.y) < START) return;
      d.moved = true;
      el.classList.toggle("tearing", off(e) && may());
    });
    el.addEventListener("pointerup", function (e) {
      var d = now;
      if (!d || d.el !== el || e.pointerId !== d.id) return;
      stop();
      if (d.moved && off(e) && may()) {
        dropped = true;
        drop();
      }
    });
    el.addEventListener("pointercancel", function () {
      if (now && now.el === el) stop();
    });
    el.addEventListener("lostpointercapture", function () {
      if (now && now.el === el) stop();
    });
    // The web view's own drag of text or of a picture would end the pointer
    // (pointercancel) and with it the drag of the tab.
    el.addEventListener("dragstart", function (e) {
      e.preventDefault();
    });
  }

  // Escape ends a drag, and the key goes no further.
  window.addEventListener(
    "keydown",
    function (e) {
      if (!now || e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      stop();
    },
    true
  );
  window.addEventListener("blur", stop);
  window.addEventListener(
    "click",
    function (e) {
      if (!dropped) return;
      dropped = false;
      e.preventDefault();
      e.stopPropagation();
    },
    true
  );
  // No click came: the next press starts with nothing kept.
  window.addEventListener(
    "pointerdown",
    function () {
      dropped = false;
    },
    true
  );

  window.TabTear = { attach: attach, away: away, START: START, AWAY: AWAY };
})();
