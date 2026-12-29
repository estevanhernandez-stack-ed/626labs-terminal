// The Stage: on air, an agent's own messages show as large cards over its
// tab, and they hide the tab's own text. The messages come from
// Claude Code's hooks (stage_hook.rs), not from the screen text. Rust reads
// each one, checks the tab's token and masks the text (stage_inbox.rs), and
// sends it here as a `stage` event.
//
// The Stage shows only while broadcast mode is on. A tab gets its Stage with
// its first card, so a tab with no agent looks as it did. With no card for 5
// minutes the Stage says "Stand by". One key turns the Stage off and on
// (keys.js); off, the tab shows as before.
//
// The work rail is the row at the top: each tool call of the agent is one
// small cell, a shape for its kind. No command, no path and no tool name
// comes here: Rust sends one of six kinds (stage_hook.rs). A cell dims when
// its call ends, and a failed call turns magenta. Rust also holds the pace:
// calls that start too close together come as a count (stage_rail.rs).
//
// The state frame is a line around the Stage and one large word at its
// top: Working, Waiting, Needs a human or Done. Rust chooses the word and
// holds each for 3 s (stage_frame.rs); this script draws it from a fixed
// table, with a colour for each. A word alone brings no Stage to a tab.
//
// The cast: a person gives a tab a role in the tab menu, from a fixed list.
// A card of that tab then carries the role's colour, shape and name, and it
// also shows on the Stage of every other tab with a role, so a tab of the
// cast in front shows the cast behind it. A tab with no role is on its own:
// its cards show on its own Stage only, and it shows no other tab's cards.
// The role is read from the tab, never from an event. The name of a new
// speaker shows large for 5 s, as a lower third.
//
// The person comes first. A key or a click in the tab, or a tab that needs
// a person, puts the cards and the rail aside: the tab shows as it is, under
// the frame and its word. The Stage comes back with the next news of an
// agent, once the person sent the line (Enter) or left the keys for 8 s.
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
  // The cells the rail keeps.
  var MAX_CELLS = 8;
  // The highest count that is shown.
  var MAX_MORE = 999;
  // The words of the state frame, by the name that Rust sends.
  var STATES = {
    working: "Working",
    waiting: "Waiting",
    human: "Needs a human",
    done: "Done",
  };
  // The kinds of a tool call that have a shape and a word of their own. Any
  // other kind is drawn as "other" and reads "Working".
  var WORDS = {
    read: "Reading",
    write: "Writing",
    run: "Running",
    web: "On the web",
    agent: "Agent at work",
  };

  // The roles a person can give a tab. A role's name is the only word of it
  // that is drawn.
  var ROLES = {
    host: "Host",
    driver: "Driver",
    builder: "Builder",
  };
  // How long the name of a new speaker shows large.
  var INTRO_MS = 5000;
  // How long after a key or a click the Stage stays aside for the person.
  var ASIDE_MS = 8000;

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
    var frame = el("div", "stage-frame");
    var state = el("div", "stage-state");
    layer.appendChild(frame);
    layer.appendChild(state);
    var rail = el("div", "stage-rail");
    var word = el("div", "stage-word");
    var cells = el("div", "stage-cells");
    var more = el("div", "stage-more");
    rail.appendChild(word);
    rail.appendChild(cells);
    rail.appendChild(more);
    layer.appendChild(rail);
    var cards = el("div", "stage-cards");
    var idle = el("div", "stage-idle");
    idle.textContent = "Stand by";
    layer.appendChild(cards);
    layer.appendChild(idle);
    host.appendChild(layer);
    tab.stage = {
      layer: layer,
      cardsEl: cards,
      cards: [],
      last: 0,
      seen: false,
      railEl: rail,
      wordEl: word,
      cellsEl: cells,
      moreEl: more,
      cells: [],
      more: 0,
      moreFailed: false,
      stateEl: state,
      state: null,
      keyAt: 0,
      holdUntil: 0,
    };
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
    s.cells = [];
    s.cellsEl.textContent = "";
    s.more = 0;
    s.moreFailed = false;
    s.state = null;
    s.keyAt = 0;
    s.holdUntil = 0;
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

  // ---- The cast.

  // The role of a tab as the page draws it: one of the fixed names,
  // "unknown" for any other value, or null with no role. It is read from the
  // tab, never from an event.
  function roleOf(tab) {
    var role = tab.role;
    if (typeof role !== "string" || role === "") return null;
    return Object.prototype.hasOwnProperty.call(ROLES, role) ? role : "unknown";
  }

  // `tab` first, then every other tab with a Stage.
  function withAll(tab) {
    return [tab].concat(
      all.filter(function (other) {
        return other !== tab;
      })
    );
  }

  // The tabs whose Stage shows a message of `from`: its own, and with a role
  // every other tab that has a role too. A tab with no role is on its own.
  function listeners(from) {
    if (roleOf(from) === null) return [from];
    return withAll(from).filter(function (tab) {
      return tab === from || roleOf(tab) !== null;
    });
  }

  // A card of another tab stays on a Stage only while both tabs have a
  // role. A Stage that held only such cards goes with them.
  function sweep() {
    all.forEach(function (tab) {
      var s = tab.stage;
      var alone = roleOf(tab) === null;
      s.cards = s.cards.filter(function (c) {
        if (c.from === tab || (!alone && roleOf(c.from) !== null)) return true;
        c.el.remove();
        return false;
      });
      if (s.cards.length === 0 && s.cells.length === 0) s.seen = false;
    });
  }

  // The tab menu's list.
  function roles() {
    return Object.keys(ROLES).map(function (id) {
      return { id: id, name: ROLES[id] };
    });
  }

  function roleName(tab) {
    var role = roleOf(tab);
    return role === null || role === "unknown" ? "none" : ROLES[role];
  }

  // The tab menu: gives a tab one of the fixed roles, or none. It gives the
  // words to show.
  function cast(tab, id) {
    var known = Object.prototype.hasOwnProperty.call(ROLES, id);
    tab.role = known ? id : null;
    // With no role a tab is on its own: its cards leave every other Stage,
    // and the cards of the other tabs leave its Stage.
    if (!known) sweep();
    paintAll();
    return known ? "This tab is " + ROLES[id] + "." : "This tab has no role.";
  }

  // ---- The cards.

  function cardFor(s, from, id) {
    for (var i = s.cards.length - 1; i >= 0; i--) {
      if (s.cards[i].from === from && s.cards[i].id === id) return s.cards[i];
    }
    return null;
  }

  function newCard(s, from, id) {
    var node = el("div", "stage-card");
    var who = el("div", "stage-who");
    var name = el("div", "stage-name");
    who.appendChild(el("div", "stage-mark"));
    who.appendChild(name);
    var body = el("div", "stage-body");
    var text = el("div", "stage-text");
    body.appendChild(text);
    // Over the top of a text that is higher than its card.
    body.appendChild(el("div", "stage-fade"));
    node.appendChild(who);
    node.appendChild(body);
    s.cardsEl.appendChild(node);
    var before = s.cards[s.cards.length - 1];
    var card = {
      id: id,
      from: from,
      el: node,
      nameEl: name,
      bodyEl: body,
      textEl: text,
      text: "",
      done: false,
      // Another speaker than the card before: its name shows large for a time.
      introUntil: !before || before.from !== from ? Date.now() + INTRO_MS : 0,
    };
    s.cards.push(card);
    while (s.cards.length > KEEP) s.cards.shift().el.remove();
    return card;
  }

  // Puts a batch on every Stage that shows this tab, and gives those tabs.
  function message(from, p) {
    if (typeof p.messageId !== "string" || typeof p.text !== "string") return [];
    return listeners(from).filter(function (tab) {
      var s = tab.stage;
      var card = cardFor(s, from, p.messageId);
      // The last batch of a message can be empty: it makes no card.
      if (!card && p.text === "") return false;
      if (!card) card = newCard(s, from, p.messageId);
      card.text = tail(joined(card.text, p.text));
      // An empty line at the start or the end is not drawn.
      card.textEl.textContent = card.text.trim();
      if (p.final === true) card.done = true;
      return true;
    });
  }

  // ---- The work rail.

  // The kind as the page draws it: one of the fixed names, or "other". No
  // other word of an event is ever a class or a text.
  function kindOf(p) {
    return Object.prototype.hasOwnProperty.call(WORDS, p.kind) ? p.kind : "other";
  }

  function wordOf(kind) {
    return kind === "other" ? "Working" : WORDS[kind];
  }

  // The cell of a call that ends: the one with its id, or with no id the
  // oldest running cell of its kind.
  function cellFor(s, p) {
    var id = typeof p.toolUseId === "string" ? p.toolUseId : null;
    var kind = kindOf(p);
    for (var i = 0; i < s.cells.length; i++) {
      var c = s.cells[i];
      if (c.done) continue;
      if (id !== null ? c.id === id : c.id === null && c.kind === kind) return c;
    }
    return null;
  }

  function tool(s, p) {
    if (p.event === "toolStart") {
      var kind = kindOf(p);
      var node = el("div", "stage-cell k-" + kind);
      s.cellsEl.appendChild(node);
      s.cells.push({
        id: typeof p.toolUseId === "string" ? p.toolUseId : null,
        kind: kind,
        el: node,
        done: false,
        failed: false,
      });
      while (s.cells.length > MAX_CELLS) s.cells.shift().el.remove();
      // The count is of the calls since the last cell.
      s.more = 0;
      s.moreFailed = false;
      return true;
    }
    if (p.event === "toolMore") {
      if (typeof p.count !== "number" || !(p.count >= 1)) return false;
      s.more = Math.min(Math.floor(p.count), MAX_MORE);
      return true;
    }
    if (p.event !== "toolEnd" && p.event !== "toolFailed") return false;
    var failed = p.event === "toolFailed";
    // A failed call with no cell of its own: the count shows it.
    var cell = cellFor(s, p);
    if (cell) {
      cell.done = true;
      cell.failed = failed;
    } else if (failed) {
      s.moreFailed = s.more > 0;
    }
    return true;
  }

  function paintRail(s) {
    var running = null;
    s.cells.forEach(function (c) {
      c.el.classList.toggle("done", c.done && !c.failed);
      c.el.classList.toggle("failed", c.failed);
      if (!c.done) running = c;
    });
    s.railEl.classList.toggle("has", s.cells.length > 0);
    s.railEl.classList.toggle("rest", running === null);
    if (running !== null) s.wordEl.textContent = wordOf(running.kind);
    s.moreEl.textContent = s.more > 0 ? "+" + s.more : "";
    s.moreEl.classList.toggle("failed", s.moreFailed);
  }

  // ---- The state frame.

  function paintFrame(s) {
    var layer = s.layer;
    Object.keys(STATES).forEach(function (name) {
      layer.classList.toggle("s-" + name, s.state === name);
    });
    if (s.state !== null) s.stateEl.textContent = STATES[s.state];
  }

  // ---- The person at the tab.

  // The cards and the rail are aside: the tab needs a person, the person is
  // still at the keys, or no agent has said a thing since the last key.
  function isAside(s, now) {
    if (s.state === "human") return true;
    if (s.keyAt === 0) return false;
    return now < s.holdUntil || s.last <= s.keyAt;
  }

  // A key or a click of the person in a tab (main.js). A plain Enter sends
  // the line: the next news brings the Stage back with no wait. Only the
  // key's name is read, and nothing of it is kept.
  function person(tab, e) {
    if (!onAir || !tab || !tab.stage) return;
    var s = tab.stage;
    var now = Date.now();
    var sent = !!e && e.key === "Enter" && !e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey;
    s.keyAt = now;
    s.holdUntil = sent ? now : now + ASIDE_MS;
    s.layer.classList.add("aside");
  }

  // One event from Rust for a tab. Off air nothing is kept and nothing is
  // drawn. The word of the state frame is kept for a tab with no Stage yet,
  // and it is no news: it brings no Stage up and ends no "Stand by".
  function card(tab, p) {
    if (!onAir || !tab || !tab.stage || !p) return;
    var s = tab.stage;
    if (p.event === "frame") {
      if (!Object.prototype.hasOwnProperty.call(STATES, p.state)) return;
      s.state = p.state;
      paint(tab);
      return;
    }
    if (p.event === "stop") {
      // The reply ended: no card of this tab is still written, on any Stage,
      // and no call still runs.
      withAll(tab).forEach(function (other) {
        other.stage.cards.forEach(function (c) {
          if (c.from === tab) c.done = true;
        });
      });
      s.cells.forEach(function (c) {
        c.done = true;
      });
      // A stop alone brings no Stage to a tab that showed none.
      if (s.seen) s.last = Date.now();
      paintAll();
      return;
    }
    var shown = p.event === "message" ? message(tab, p) : tool(s, p) ? [tab] : [];
    shown.forEach(function (other) {
      other.stage.last = Date.now();
      other.stage.seen = true;
      paint(other);
    });
  }

  function paint(tab) {
    var s = tab.stage;
    var up = onAir && wanted && s.seen;
    s.layer.classList.toggle("up", up);
    if (!up) return;
    s.layer.classList.toggle("aside", isAside(s, Date.now()));
    s.layer.classList.toggle("idle", Date.now() - s.last >= STAND_BY_MS);
    paintRail(s);
    paintFrame(s);
    var now = Date.now();
    var newest = s.cards.length - 1;
    s.cards.forEach(function (c, i) {
      // The role is the speaker's own, as it is now. A role that is not in
      // the list has no shape and no name.
      var role = roleOf(c.from);
      var named = role !== null && role !== "unknown";
      c.el.classList.toggle("cast", role !== null);
      Object.keys(ROLES).forEach(function (id) {
        c.el.classList.toggle("r-" + id, role === id);
      });
      c.el.classList.toggle("named", named);
      c.el.classList.toggle("intro", named && now < c.introUntil);
      c.nameEl.textContent = named ? ROLES[role] : "";
      c.el.classList.toggle("now", i === newest);
      c.el.classList.toggle("live", i === newest && !c.done);
      // A text higher than its card shows its end, under a fade at the top.
      c.el.classList.toggle("long", c.textEl.scrollHeight > c.bodyEl.clientHeight + 1);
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
    roles: roles,
    roleName: roleName,
    cast: cast,
    person: person,
    // For a check of the page.
    state: function () {
      return { onAir: onAir, wanted: wanted, tabs: all.length };
    },
  };
})();
