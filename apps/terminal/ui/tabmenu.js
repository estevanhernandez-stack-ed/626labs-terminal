// tabmenu.js: the Terminal's own menu for a tab.
//
// Shift + right click in a shell opens it (main.js decides when). It takes
// the place of the web view's menu, which offered commands that do nothing
// in a terminal.
//
// One menu is open at a time. It closes on a choice, on Escape or Tab, on a
// press of the mouse outside it, and when the window loses focus or changes
// size. The words of an item are set as text: nothing here makes HTML.
(function () {
  "use strict";

  var el = null;
  var after = null;

  function close() {
    if (!el) return;
    var node = el;
    var done = after;
    el = null;
    after = null;
    if (node.parentNode) node.parentNode.removeChild(node);
    if (done) done();
  }

  function buttons() {
    return el ? Array.prototype.slice.call(el.querySelectorAll("button:not(:disabled)")) : [];
  }

  function move(delta) {
    var list = buttons();
    if (list.length === 0) return;
    var at = list.indexOf(document.activeElement);
    var next = at === -1 ? (delta > 0 ? 0 : list.length - 1) : (at + delta + list.length) % list.length;
    list[next].focus();
  }

  // items: [{ label, key, enabled, run }]. done: called when the menu
  // closes, before the chosen item runs, so the item finds the focus where
  // it was.
  function open(x, y, items, done) {
    close();
    var menu = document.createElement("div");
    menu.className = "tab-menu";
    menu.setAttribute("role", "menu");
    menu.tabIndex = -1;
    items.forEach(function (item) {
      var b = document.createElement("button");
      b.type = "button";
      b.className = "tab-menu-item";
      b.setAttribute("role", "menuitem");
      b.disabled = !item.enabled;
      var label = document.createElement("span");
      label.textContent = item.label;
      b.appendChild(label);
      if (item.key) {
        var key = document.createElement("span");
        key.className = "tab-menu-key";
        key.textContent = item.key;
        b.appendChild(key);
      }
      b.addEventListener("click", function () {
        close();
        item.run();
      });
      menu.appendChild(b);
    });
    menu.addEventListener("keydown", function (e) {
      if (e.key === "Escape" || e.key === "Tab") {
        e.preventDefault();
        close();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        move(1);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        move(-1);
      }
      // No key of the menu reaches the shell.
      e.stopPropagation();
    });
    menu.addEventListener("contextmenu", function (e) {
      e.preventDefault();
    });
    document.body.appendChild(menu);
    el = menu;
    after = done || null;
    // At the pointer, but never past an edge of the window.
    menu.style.left = Math.max(4, Math.min(x, window.innerWidth - menu.offsetWidth - 4)) + "px";
    menu.style.top = Math.max(4, Math.min(y, window.innerHeight - menu.offsetHeight - 4)) + "px";
    var first = buttons()[0];
    if (first) first.focus();
    else menu.focus();
  }

  document.addEventListener(
    "mousedown",
    function (e) {
      if (el && !el.contains(e.target)) close();
    },
    true
  );
  window.addEventListener("blur", close);
  window.addEventListener("resize", close);

  window.TabMenu = {
    open: open,
    close: close,
    isOpen: function () {
      return el !== null;
    },
  };
})();
