// The Stage: on air, an agent's own messages show as large cards over its
// tab, and the tab itself is a veiled backdrop. The messages come from
// Claude Code's hooks (stage_hook.rs), not from the screen text. Rust reads
// each one, checks the tab's token and masks the text (stage_inbox.rs), and
// sends it here as a `stage` event.
//
// The Stage shows only while broadcast mode is on. A tab gets its Stage with
// its first card, so a tab with no agent looks as it did. With no card for 5
// minutes the Stage says "Stand by". One key turns the Stage off and on
// (keys.js); off, the tab shows as before.
//
// Every text is set as text, never as markup. The layer takes no click and
// no key: the tab below works as always.
(function () {
  "use strict";

  // With no card for this long, the Stage says "Stand by".
  var STAND_BY_MS = 5 * 60 * 1000;
  // The cards a tab keeps: the one that is written now, and those before it.
  var KEEP = 3;
  // The most characters of one card. A longer message keeps its end.
  var MAX_CHARS = 6000;
  // How often a tab's Stage looks at the clock.
  var LOOK_MS = 1000;

  var onAir = false;
  // The person's choice for this run of the window: the Stage, or the tab.
  var wanted = true;
  var all = [];

  function el(name, cls) {
    var node = document.createElement(name);
    node.className = cls;
    return node;
  }

  // Gives a tab its layer, over the tab's text and under nothing else: the
  // approval bar is below the host, so the Stage never covers it.
  function attach(tab, host) {
    var layer = el("div", "stage");
    layer.setAttribute("aria-hidden", "true");
    var cards = el("div", "stage-cards");
    var idle = el("div", "stage-idle");
    idle.textContent = "Stand by";
    layer.appendChild(cards);
    layer.appendChild(idle);
    host.appendChild(layer);
    tab.stage = { layer: layer, cardsEl: cards, cards: [], last: 0, seen: false };
    all.push(tab);
  }

  function detach(tab) {
    var i = all.indexOf(tab);
    if (i !== -1) all.splice(i, 1);
  }

  function forget(tab) {
    var s = tab.stage;
    s.cards = [];
    s.cardsEl.textContent = "";
    s.last = 0;
    s.seen = false;
  }

  // The end of a long text. A cut never leaves half of a character.
  function tail(text) {
    if (text.length <= MAX_CHARS) return text;
    var cut = text.slice(text.length - MAX_CHARS);
    var first = cut.charCodeAt(0);
    return first >= 0xdc00 && first <= 0xdfff ? cut.slice(1) : cut;
  }

  // A batch holds whole lines. It starts on a new line of its card.
  function joined(before, more) {
    if (before === "" || more === "") return before + more;
    var open = before.charAt(before.length - 1) === "\n" || more.charAt(0) === "\n";
    return before + (open ? "" : "\n") + more;
  }

  function cardFor(s, id) {
    for (var i = s.cards.length - 1; i >= 0; i--) {
      if (s.cards[i].id === id) return s.cards[i];
    }
    return null;
  }

  function newCard(s, id) {
    var node = el("div", "stage-card");
    var text = el("div", "stage-text");
    node.appendChild(text);
    // Over the top of a text that is higher than its card.
    node.appendChild(el("div", "stage-fade"));
    s.cardsEl.appendChild(node);
    var card = { id: id, el: node, textEl: text, text: "", done: false };
    s.cards.push(card);
    while (s.cards.length > KEEP) s.cards.shift().el.remove();
    return card;
  }

  function message(s, p) {
    if (typeof p.messageId !== "string" || typeof p.text !== "string") return false;
    var card = cardFor(s, p.messageId);
    // The last batch of a message can be empty: it makes no card.
    if (!card && p.text === "") return false;
    if (!card) card = newCard(s, p.messageId);
    card.text = tail(joined(card.text, p.text));
    // An empty line at the start or the end is not drawn.
    card.textEl.textContent = card.text.trim();
    if (p.final === true) card.done = true;
    return true;
  }

  // One event from Rust for a tab. Off air nothing is kept and nothing is
  // drawn. The tools of the agent are not drawn here.
  function card(tab, p) {
    if (!onAir || !tab || !tab.stage || !p) return;
    var s = tab.stage;
    if (p.event === "stop") {
      // The reply ended: no card is still written.
      s.cards.forEach(function (c) {
        c.done = true;
      });
    } else if (p.event !== "message" || !message(s, p)) return;
    s.last = Date.now();
    s.seen = true;
    paint(tab);
  }

  function paint(tab) {
    var s = tab.stage;
    var up = onAir && wanted && s.seen;
    s.layer.classList.toggle("up", up);
    if (!up) return;
    s.layer.classList.toggle("idle", Date.now() - s.last >= STAND_BY_MS);
    var newest = s.cards.length - 1;
    s.cards.forEach(function (c, i) {
      c.el.classList.toggle("now", i === newest);
      c.el.classList.toggle("live", i === newest && !c.done);
      // A text higher than its card shows its end, under a fade at the top.
      c.el.classList.toggle("long", c.textEl.scrollHeight > c.el.clientHeight + 1);
    });
  }

  function paintAll() {
    all.forEach(paint);
  }

  // Broadcast mode changed. Going off air, every card is forgotten.
  function mode(on) {
    onAir = on === true;
    if (!onAir) all.forEach(forget);
    paintAll();
  }

  // The key: the Stage, or the tab as it is. It gives the words to show.
  function flip() {
    if (!onAir) return "The Stage shows on air only.";
    wanted = !wanted;
    paintAll();
    return wanted ? "The Stage is on." : "The Stage is off. The tab shows as it is.";
  }

  setInterval(paintAll, LOOK_MS);
  window.addEventListener("resize", paintAll);

  window.Stage = {
    attach: attach,
    detach: detach,
    card: card,
    mode: mode,
    flip: flip,
    // For a check of the page.
    state: function () {
      return { onAir: onAir, wanted: wanted, tabs: all.length };
    },
  };
})();
