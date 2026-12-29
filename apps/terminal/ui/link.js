// A web address that a program in a tab printed as a link (OSC 8), such as
// the sign-in address of Claude Code.
//
// A click never opens it. Rust checks the address and gives its host
// (`web.rs`, the same rule as for a link in the Markdown panel), and a
// confirm over the tab shows the host and the whole address as plain text.
// "Open" in that confirm is the one place here that asks for the browser.
// The words of the link are the program's and can say anything: the confirm
// shows only the address that opens.
//
// On air the confirm shows no part of the address, and a change of the mode
// takes the confirm away.
window.TabLink = (function () {
  "use strict";

  // "Open" does nothing this soon after the confirm came: a double click on
  // the link cannot open the page.
  var GUARD_MS = 500;
  var ASK = "Open this address in your browser?";
  var ON_AIR = "The address is hidden while broadcast mode is on.";

  var invoke = null;

  function el(tag, cls, text) {
    var e = document.createElement(tag);
    e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  }

  // Gives a tab its confirm, over the tab's text and over the Stage.
  function attach(tab, host, call) {
    invoke = call;
    var box = el("div", "doc-confirm tab-link");
    box.hidden = true;
    box.setAttribute("role", "dialog");
    var ask = el("div", "doc-confirm-ask", ASK);
    var hostEl = el("div", "doc-confirm-host");
    var address = el("div", "doc-confirm-address");
    var row = el("div", "doc-confirm-row");
    var open = el("button", "doc-confirm-btn doc-confirm-open", "Open");
    open.type = "button";
    var cancel = el("button", "doc-confirm-btn", "Cancel");
    cancel.type = "button";
    row.appendChild(open);
    row.appendChild(cancel);
    box.appendChild(ask);
    box.appendChild(hostEl);
    box.appendChild(address);
    box.appendChild(row);
    host.appendChild(box);
    tab.link = {
      box: box,
      askEl: ask,
      hostEl: hostEl,
      addressEl: address,
      open: open,
      cancel: cancel,
      web: null,
      seq: 0,
    };
    open.addEventListener("click", function () {
      go(tab);
    });
    cancel.addEventListener("click", function () {
      close(tab, true);
    });
    // The confirm's keys and clicks are its own: none goes to the shell.
    box.addEventListener("keydown", function (e) {
      e.stopPropagation();
      if (e.key !== "Escape") return;
      e.preventDefault();
      close(tab, true);
    });
    box.addEventListener("mousedown", function (e) {
      e.stopPropagation();
    });
  }

  // Shows the confirm, with Cancel in focus: an Enter does not open a page.
  function show(l, ask, canOpen) {
    var onAir = document.body.classList.contains("broadcast");
    l.askEl.textContent = ask;
    l.hostEl.textContent = !l.web ? "" : onAir ? ON_AIR : l.web.host;
    l.addressEl.textContent = !l.web || onAir ? "" : l.web.address;
    l.open.hidden = !canOpen;
    l.box.hidden = false;
    l.cancel.focus();
  }

  // A click on a link in the tab (main.js). Nothing opens here.
  function ask(tab, address) {
    var l = tab.link;
    if (!l || typeof address !== "string") return;
    var seq = ++l.seq;
    invoke("doc_web", { address: address }).then(
      function (web) {
        if (tab.closed || seq !== l.seq) return;
        l.web = { address: web.address, host: web.host, at: Date.now() };
        show(l, ASK, true);
      },
      function (err) {
        if (tab.closed || seq !== l.seq) return;
        l.web = null;
        show(l, String(err), false);
      }
    );
  }

  // Takes the confirm away, and an answer on its way with it.
  function close(tab, refocus) {
    var l = tab.link;
    if (!l) return;
    l.seq += 1;
    l.web = null;
    l.box.hidden = true;
    l.hostEl.textContent = "";
    l.addressEl.textContent = "";
    if (refocus && !tab.closed) tab.term.focus();
  }

  // "Open": the address is the one the confirm shows, and Rust checks it
  // once more.
  function go(tab) {
    var l = tab.link;
    var web = l.web;
    if (!web || Date.now() - web.at < GUARD_MS) return;
    close(tab, true);
    invoke("doc_web_open", { address: web.address }).then(
      function () {},
      function (err) {
        if (tab.closed) return;
        show(l, String(err), false);
      }
    );
  }

  return { attach: attach, ask: ask, close: close };
})();
