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
// Stand by is an intermission, not an empty panel: under the words stands a
// plate for each speaker of the cast (the face of the pack, or the role's
// shape, and the name), and at the bottom one row of the last card.
//
// The work row is the one slim row at the top: the state's word, the clock
// and the pulse, then the work rail beside them, or under them where the
// window has no width for one row. Its sizes are variables of the layer in
// the sheet, so a theme sets them in one place.
//
// On the work rail each tool call of the agent is one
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
// The pulse shows that the work goes on. Beside the word a clock counts the
// time of the work, and a row of bars follows how much the tab's shell
// wrote in each of the last seconds: a session that hangs draws a flat
// line. The window says only a count for each piece of output (main.js);
// no text of the tab comes here.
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
  // The names that the person gave the roles, in broadcast.json. Rust reads
  // and checks them (broadcast/cast.rs), and each is checked here again. The
  // Host can have two: one Host tab then speaks with two voices.
  var NAME = /^[A-Za-z0-9](?:[A-Za-z0-9 ]{0,14}[A-Za-z0-9])?$/;
  var TWO = "host";
  var given = {};
  // The picture pack: pictures that the person put in a folder
  // (broadcast/pack.rs). The page has the names only. `reader` is the one
  // call that gives a picture's bytes, and main.js hands it over.
  var PICTURE = /^[a-z0-9](?:[a-z0-9-]{0,30}[a-z0-9])?$/;
  var MAX_PACK = 64;
  // A line that shows a picture: "[picture: name]", alone on its line. Only
  // a line of a tab with this role counts.
  var SHOW = /^\s*\[picture:\s*([A-Za-z0-9][A-Za-z0-9 -]{0,31})\]\s*$/i;
  var SHOWS = "host";
  // Stand by, as the person set it in broadcast.json (broadcast/standby.rs):
  // the show's title, the words in place of "Stand by", and the name of a
  // picture of the pack that the Stage shows whole. With no name in the
  // file, the pack's picture with the name of OWN is that picture. The
  // title and the words are letters, digits, single spaces and MARKS: no
  // markup, no path and no dot of an address.
  var MARKS = "'&,!?:-";
  var MAX_TITLE = 40;
  var MAX_WORDS = 60;
  var OWN = "standby";
  var standBy = { title: null, words: null, picture: null };
  // A line that gives the words of the next Stand by: "[standby: Back
  // soon]", alone on its line. Only a line of a tab with the role of SHOWS
  // counts, and its words pass the same check. The words are the tab's
  // masked text.
  var SAYS = /^\s*\[standby:\s*([^\[\]]{1,80})\]\s*$/i;
  // Words longer than this are drawn smaller.
  var LONG_WORDS = 18;
  // A figure: a chart, counts or a meter that the Stage draws from a Host's
  // own numbers. The mark is alone on its line, as a picture's:
  //   [chart: Eggs 120, Coins 45, Gems 9]     2 to 5 bars
  //   [count: Eggs 1,240, Coins 3.2M]         1 to 3 large numbers
  //   [meter: Level 7 of 10]  or  [meter: Quest 70%]
  // A value is digits, with a comma before each three if it has commas, at
  // most two decimals and one of k, M, B, T: 9 characters at most. A
  // meter's two numbers are whole, under a million. The words are the
  // tab's masked text (Rust masks a message before the page has it) and are
  // drawn as text. A line that is not all of this stays plain text.
  var FIGURE = /^\s*\[(chart|count|meter):\s*([^\[\]]{1,160})\]\s*$/i;
  var ITEM =
    /^(.{1,24}?)[\s:=]+((?:[0-9]{1,3}(?:,[0-9]{3}){1,4}|[0-9]{1,15})(?:\.[0-9]{1,2})?)([kKmMbBtT]?)$/;
  var PART =
    /^(.{1,24}?)[\s:=]+(?:([0-9]{1,3})%|([0-9]{1,3}(?:,[0-9]{3})?|[0-9]{1,6})\s*(?:of|\/)\s*([0-9]{1,3}(?:,[0-9]{3})?|[0-9]{1,6}))$/i;
  // Between two items: a semicolon, a bar, or a comma that no digit follows
  // (a comma between digits is a part of the number).
  var BETWEEN = /\s*[;|]\s*|,\s+|,(?=[^0-9])/;
  var SCALE = { k: 1e3, m: 1e6, b: 1e9, t: 1e12 };
  var MAX_BARS = 5;
  var MAX_COUNTS = 3;
  var MAX_VALUE = 9;
  // A bar's length is one of this many steps.
  var STEPS = 20;
  // The types that Rust lets through, by a file's first byte.
  var TYPES = { 137: "image/png", 255: "image/jpeg", 82: "image/webp" };
  // A read picture is kept with this many pixels a side at most, and this
  // many are kept.
  var KEPT_SIDE = 1280;
  var MAX_KEPT = 12;
  // A face on a card is a square of this many pixels.
  var FACE = 96;
  // A face on a plate of Stand by, and the most plates.
  var PLATE = 336;
  var MAX_PLATES = 4;
  // The Stage's picture comes and goes in this time.
  var SHOT_MS = 900;
  var packed = {};
  var reader = null;
  var kept = {};
  var order = [];
  // How long the name of a new speaker shows large.
  var INTRO_MS = 5000;
  // How long after a key or a click the Stage stays aside for the person.
  var ASIDE_MS = 8000;
  // The bars of the pulse, one for each look at the clock, and the heights
  // a bar can have above its rest.
  var BEATS = 24;
  var LEVELS = 8;
  // The most that one look counts.
  var MAX_HEARD = 1000000;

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
    var head = el("div", "stage-head");
    var state = el("div", "stage-state");
    var clock = el("div", "stage-clock");
    var pulse = el("div", "stage-pulse");
    var beats = [];
    for (var i = 0; i < BEATS; i++) beats.push(pulse.appendChild(el("div", "stage-beat")));
    head.appendChild(state);
    head.appendChild(clock);
    head.appendChild(pulse);
    layer.appendChild(frame);
    var work = el("div", "stage-work");
    work.appendChild(head);
    layer.appendChild(work);
    var rail = el("div", "stage-rail");
    var word = el("div", "stage-word");
    var cells = el("div", "stage-cells");
    var more = el("div", "stage-more");
    rail.appendChild(word);
    rail.appendChild(cells);
    rail.appendChild(more);
    work.appendChild(rail);
    // The Stage's picture: two canvases that take turns.
    var box = el("div", "stage-shot");
    var shots = [el("canvas", "stage-shot-pic"), el("canvas", "stage-shot-pic")];
    box.appendChild(shots[0]);
    box.appendChild(shots[1]);
    // A figure is drawn as elements and text, in the same place.
    var figures = [el("div", "stage-figure"), el("div", "stage-figure")];
    box.appendChild(figures[0]);
    box.appendChild(figures[1]);
    layer.appendChild(box);
    var cards = el("div", "stage-cards");
    // Stand by: the show's title if the person gave one, the words, then
    // the plates of the cast. The cards come after it, so the last card's
    // row is at the bottom.
    var idle = el("div", "stage-idle");
    var idleTitle = el("div", "stage-idle-title");
    var idleWord = el("div", "stage-idle-word");
    idleWord.textContent = "Stand by";
    var plates = el("div", "stage-plates");
    idle.appendChild(idleTitle);
    idle.appendChild(idleWord);
    idle.appendChild(plates);
    layer.appendChild(idle);
    layer.appendChild(cards);
    // Stand by's picture, over all of the Stage: the person's picture
    // whole, a line that moves, and the words if there are some.
    var still = el("div", "stage-still");
    var stillPic = el("canvas", "stage-still-pic");
    var stillWords = el("div", "stage-still-words");
    still.appendChild(stillPic);
    still.appendChild(el("div", "stage-still-bar"));
    still.appendChild(stillWords);
    layer.appendChild(still);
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
      clockEl: clock,
      beatEls: beats,
      heard: 0,
      levels: [],
      workSince: 0,
      workFor: 0,
      shotEls: shots,
      figureEls: figures,
      // The canvas that shows, or -1, the name of its picture, and when the
      // last change of the picture is over.
      shotOn: -1,
      // The box holds a figure, or held one last: it has a figure's height.
      figured: false,
      shot: null,
      shotUntil: 0,
      // The plates of Stand by, and what they were drawn from.
      platesEl: plates,
      plateKey: "",
      // Stand by's title and words, and its picture: the name that is
      // drawn on the canvas, or null.
      idleTitleEl: idleTitle,
      idleWordEl: idleWord,
      stillEl: still,
      stillPicEl: stillPic,
      stillWordsEl: stillWords,
      still: null,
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
    s.heard = 0;
    s.levels = [];
    s.workSince = 0;
    s.workFor = 0;
    s.platesEl.textContent = "";
    s.plateKey = "";
    if (s.shot !== null) shot(s, null, null);
    unstill(s);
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

  // Takes the names of the broadcast view (main.js). A role whose value is
  // not a list of good names, or holds too many, gets no name.
  function names(cast) {
    given = {};
    Object.keys(ROLES).forEach(function (id) {
      var list = cast && Object.prototype.hasOwnProperty.call(cast, id) ? cast[id] : null;
      if (!Array.isArray(list) || list.length < 1 || list.length > (id === TWO ? 2 : 1)) return;
      var good = list.every(function (n) {
        return typeof n === "string" && NAME.test(n) && n.indexOf("  ") === -1;
      });
      if (good) given[id] = list.slice();
    });
    paintAll();
  }

  // The word on a card: the name that the person gave the role, or the
  // role's own word. `voice` is 0, or 1 for the Host's second name.
  function nameOf(role, voice) {
    var list = given[role];
    return list ? list[voice === 1 && list.length > 1 ? 1 : 0] : ROLES[role];
  }

  // The two names of a Host tab that speaks with two voices, or null.
  function voices(tab) {
    return roleOf(tab) === TWO && given[TWO] && given[TWO].length === 2 ? given[TWO] : null;
  }

  // A role with its names, for the tab menu and the notice.
  function label(id) {
    return given[id] ? ROLES[id] + " (" + given[id].join(", ") + ")" : ROLES[id];
  }

  // The tab menu's list.
  function roles() {
    return Object.keys(ROLES).map(function (id) {
      return { id: id, name: label(id) };
    });
  }

  function roleName(tab) {
    var role = roleOf(tab);
    return role === null || role === "unknown" ? "none" : label(role);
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
    return known ? "This tab is " + label(id) + "." : "This tab has no role.";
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
    var mark = el("div", "stage-mark");
    // A face of the pack is drawn here, in the place of the role's shape.
    var face = el("canvas", "stage-face");
    mark.appendChild(face);
    who.appendChild(mark);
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
      // The Host's second voice is 1 (two names in broadcast.json).
      voice: 0,
      // The picture that a line of the card asked for, and the face that is
      // drawn on the card: names of the pack, or null.
      picture: null,
      // The figure that a line of the card asked for, or null.
      figure: null,
      // The words that a line of the card gave Stand by, or null.
      standby: null,
      face: null,
      faceEl: face,
      // Another speaker than the card before: its name shows large for a time.
      introUntil: !before || before.from !== from ? Date.now() + INTRO_MS : 0,
    };
    s.cards.push(card);
    while (s.cards.length > KEEP) s.cards.shift().el.remove();
    return card;
  }

  function write(card, more) {
    // In a Host tab, a line that shows a picture of the pack or a figure
    // is not text.
    var words = roleOf(card.from) === SHOWS ? shown(card, more) : more;
    card.text = tail(joined(card.text, words));
    // An empty line at the start or the end is not drawn.
    card.textEl.textContent = card.text.trim();
  }

  // Two voices: a line of a Host tab's message that starts with one of the
  // tab's two names and a colon is that host's line. The name can be bold
  // (Markdown), and its letters can be large or small. Nothing else in a
  // message chooses a name, and no name but the person's two is a mark.
  function markOf(line, pair) {
    var start = line.replace(/^\s+/, "");
    for (var v = 0; v < pair.length; v++) {
      var t = start;
      var bold = t.slice(0, 2) === "**";
      if (bold) t = t.slice(2);
      if (t.slice(0, pair[v].length).toLowerCase() !== pair[v].toLowerCase()) continue;
      t = t.slice(pair[v].length);
      if (bold && t.slice(0, 2) === "**") {
        t = t.slice(2);
        bold = false;
      }
      if (t.charAt(0) !== ":") continue;
      t = t.slice(1);
      if (bold && t.slice(0, 2) === "**") t = t.slice(2);
      return { voice: v, rest: t.replace(/^\s+/, "") };
    }
    return null;
  }

  // A batch of a tab with two voices. A batch holds whole lines: each goes
  // to the card of the host that speaks, and a mark of the other host ends
  // that card and starts the next. What comes before the first mark is the
  // first host's. `card` is the message's newest card, or null.
  function speak(s, from, id, text, card, pair) {
    var lines = [];
    function flush() {
      var more = lines.join("\n");
      var none = lines.length === 0 || (!card && more.trim() === "");
      lines = [];
      if (none) return;
      if (!card) card = newCard(s, from, id);
      write(card, more);
    }
    text.split("\n").forEach(function (line) {
      var said = markOf(line, pair);
      if (!said) {
        lines.push(line);
        return;
      }
      flush();
      // The other host's turn: the card that has words or a picture is
      // ended. An empty card takes the mark, and a host goes on in its own.
      var used =
        card && (card.text.trim() !== "" || card.picture !== null || card.figure !== null);
      if (used && card.voice !== said.voice) {
        card.done = true;
        card = null;
      }
      if (!card) card = newCard(s, from, id);
      card.voice = said.voice;
      lines.push(said.rest);
    });
    flush();
    return card;
  }

  // Puts a batch on every Stage that shows this tab, and gives those tabs.
  function message(from, p) {
    if (typeof p.messageId !== "string" || typeof p.text !== "string") return [];
    var pair = voices(from);
    return listeners(from).filter(function (tab) {
      var s = tab.stage;
      var card = cardFor(s, from, p.messageId);
      // The last batch of a message can be empty: it makes no card.
      if (!card && p.text === "") return false;
      if (pair) card = speak(s, from, p.messageId, p.text, card, pair);
      else {
        if (!card) card = newCard(s, from, p.messageId);
        write(card, p.text);
      }
      if (card && p.final === true) card.done = true;
      return card !== null;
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

  // ---- The pictures.

  // Takes the names of the pack and the call that reads one (main.js, with
  // the broadcast view). Every picture that was read is let go, and each
  // Stage's picture fades out: the pack can be another one now. Nothing is
  // drawn here. The view comes with a change of the mode: going off air the
  // cards are forgotten next, so no picture is asked for then. A plate of
  // Stand by can have another face now: the next look draws the plates anew.
  function pack(list, read) {
    packed = {};
    kept = {};
    order = [];
    reader = typeof read === "function" ? read : null;
    if (Array.isArray(list)) {
      list.slice(0, MAX_PACK).forEach(function (name) {
        if (typeof name === "string" && PICTURE.test(name)) packed[name] = true;
      });
    }
    all.forEach(function (tab) {
      tab.stage.cards.forEach(function (c) {
        paintFace(c, null);
      });
      if (tab.stage.shot !== null) shot(tab.stage, null, null);
      tab.stage.plateKey = null;
      unstill(tab.stage);
      tab.stage.still = null;
    });
  }

  // The pack's name for a word: small letters, and a hyphen for each
  // space. Null for a word that is no name of the pack.
  function packName(word) {
    var name = word.trim().toLowerCase().replace(/ +/g, "-");
    return Object.prototype.hasOwnProperty.call(packed, name) ? name : null;
  }

  // The picture that a line asks for, or null: the line is plain text.
  function pictureOf(line) {
    var m = SHOW.exec(line);
    return m ? packName(m[1]) : null;
  }

  // True for a title or for words of Stand by: `most` characters at most.
  function wordsOk(text, most) {
    if (typeof text !== "string" || text.length < 1 || text.length > most) return false;
    if (!/^[A-Za-z0-9]/.test(text) || text.slice(-1) === " " || text.indexOf("  ") !== -1) return false;
    for (var i = 0; i < text.length; i++) {
      if (!/[A-Za-z0-9 ]/.test(text.charAt(i)) && MARKS.indexOf(text.charAt(i)) === -1) return false;
    }
    return true;
  }

  // The words that a line gives Stand by, or null: the line is plain text.
  function saidOf(line) {
    var m = SAYS.exec(line);
    var said = m ? m[1].trim() : "";
    return wordsOk(said, MAX_WORDS) ? said : null;
  }

  // Takes the lines that show a picture or a figure, or give Stand by its
  // words, out of a batch. The card keeps the last one: a picture's name or
  // a figure, never both, and the last words.
  function shown(card, more) {
    return more
      .split("\n")
      .filter(function (line) {
        var said = saidOf(line);
        if (said !== null) {
          card.standby = said;
          return false;
        }
        var name = pictureOf(line);
        var drawn = name === null ? figureOf(line) : null;
        if (name === null && drawn === null) return true;
        card.picture = name;
        card.figure = drawn;
        return false;
      })
      .join("\n");
  }

  // ---- Figures.

  // A value as a number, or NaN: "1,240" is 1240, and "3.2M" is 3200000.
  function amount(digits, scale) {
    var by = scale ? SCALE[scale.toLowerCase()] : 1;
    return parseFloat(digits.replace(/,/g, "")) * by;
  }

  // One item of a chart or a count: its words, its value as it was
  // written, and the number. Null for anything else.
  function itemOf(text) {
    var m = ITEM.exec(text.trim());
    if (!m) return null;
    var n = amount(m[2], m[3]);
    var value = m[2] + m[3];
    if (!isFinite(n) || value.length > MAX_VALUE) return null;
    return { label: m[1].trim(), value: value, n: n, part: 0 };
  }

  // The figure that a line asks for, or null: the line is plain text. A
  // figure is its kind, a key that says when two are the same, and rows
  // with a part from 0 to 1 for the bar.
  function figureOf(line) {
    var m = FIGURE.exec(line);
    if (!m) return null;
    var kind = m[1].toLowerCase();
    var body = m[2].trim();
    var key = "=" + kind + ":" + body.toLowerCase();
    if (kind === "meter") {
      var g = PART.exec(body);
      if (!g) return null;
      var per = g[2] !== undefined;
      var part = per ? amount(g[2], "") / 100 : amount(g[3], "") / amount(g[4], "");
      // 0 of 0 gives no number, and 3 of 0 gives none that has an end.
      if (!isFinite(part)) return null;
      var said = per ? g[2] + "%" : g[3] + " of " + g[4];
      var row = { label: g[1].trim(), value: said, n: part, part: Math.min(1, part) };
      return { kind: kind, key: key, rows: [row] };
    }
    var rows = body.split(BETWEEN).map(itemOf);
    var least = kind === "chart" ? 2 : 1;
    var most = kind === "chart" ? MAX_BARS : MAX_COUNTS;
    if (rows.length < least || rows.length > most || rows.indexOf(null) !== -1) return null;
    var top = 0;
    rows.forEach(function (r) {
      top = Math.max(top, r.n);
    });
    // A chart of nothing but zeros has no bar to draw.
    if (kind === "chart" && !(top > 0)) return null;
    rows.forEach(function (r) {
      r.part = top > 0 ? r.n / top : 0;
    });
    return { kind: kind, key: key, rows: rows };
  }

  // A bar's length is a class of a fixed list, never a number in a style.
  // A value above zero shows one step at least, and only a full value
  // shows a full bar.
  function stepOf(part) {
    if (!(part > 0)) return 0;
    if (part >= 1) return STEPS;
    return Math.min(STEPS - 1, Math.max(1, Math.round(part * STEPS)));
  }

  // Draws a figure in one of the Stage's two figure boxes: for each row its
  // words, its bar (not for a count) and its value. Every word is set as
  // text. The classes are the kind, of three, and the count of the rows.
  function figure(drawn, node) {
    node.textContent = "";
    node.className = "stage-figure f-" + drawn.kind + " n" + drawn.rows.length;
    drawn.rows.forEach(function (r) {
      var row = el("div", "stage-figure-row");
      var label = el("div", "stage-figure-label");
      label.textContent = r.label;
      row.appendChild(label);
      if (drawn.kind !== "count") {
        var track = el("div", "stage-figure-track");
        track.appendChild(el("div", "stage-figure-bar w" + stepOf(r.part)));
        row.appendChild(track);
      }
      var value = el("div", "stage-figure-value");
      value.textContent = r.value;
      row.appendChild(value);
      node.appendChild(row);
    });
  }

  // The picture that is a speaker's face: the one with the speaker's name,
  // or for the first voice the one with the role's own word. Null with none.
  function faceOf(role, voice) {
    var own = packName(nameOf(role, voice));
    return own !== null || voice === 1 ? own : packName(role);
  }

  // ---- Stand by.

  // The speakers on a Stage's Stand by: the hosts of its own tab first, then
  // each other role of the cast once. A tab with no role is on its own and
  // has none. Every word here is of the fixed roles or the person's names.
  function castOf(tab) {
    var list = [];
    if (roleOf(tab) === null) return list;
    var have = {};
    withAll(tab).forEach(function (other) {
      var role = roleOf(other);
      if (role === null || role === "unknown") return;
      var count = voices(other) !== null ? 2 : 1;
      for (var v = 0; v < count; v++) {
        if (have[role + v] || list.length >= MAX_PLATES) continue;
        have[role + v] = true;
        list.push({ role: role, voice: v, name: nameOf(role, v), face: faceOf(role, v) });
      }
    });
    return list;
  }

  // Draws the plates of Stand by: for each speaker the face of the pack in
  // a ring, or the role's shape, and the name. A face that is not read yet
  // shows as the shape, and a later look draws it. The plates are drawn
  // again only when a speaker, a name or a face changed.
  function paintPlates(tab) {
    var s = tab.stage;
    var list = castOf(tab);
    var sources = list.map(function (who) {
      var source = who.face !== null ? picture(who.face) : null;
      if (source === null) who.face = null;
      return source;
    });
    var key = list
      .map(function (who) {
        return who.role + who.voice + ":" + who.name + ":" + who.face;
      })
      .join("|");
    if (key === s.plateKey) return;
    s.plateKey = key;
    s.platesEl.textContent = "";
    list.forEach(function (who, i) {
      // The one word in a plate's class is a role of the fixed table.
      var plate = el("div", "stage-plate r-" + who.role);
      plate.classList.toggle("v-2", who.voice > 0);
      plate.classList.toggle("faced", sources[i] !== null);
      var mark = el("div", "stage-plate-mark");
      if (sources[i] !== null) {
        var face = el("canvas", "stage-plate-face");
        copy(sources[i], face, PLATE);
        mark.appendChild(face);
      }
      var name = el("div", "stage-plate-name");
      name.textContent = who.name;
      plate.appendChild(mark);
      plate.appendChild(name);
      s.platesEl.appendChild(plate);
    });
    // Three or four plates are smaller.
    for (var n = 1; n <= MAX_PLATES; n++) s.platesEl.classList.toggle("n" + n, list.length === n);
  }

  // Takes Stand by as the person set it (main.js, with the broadcast view).
  // Each entry is checked here again. Nothing is drawn here.
  function standby(view) {
    var v = view !== null && typeof view === "object" ? view : {};
    var name = v.picture;
    standBy = {
      title: wordsOk(v.title, MAX_TITLE) ? v.title : null,
      words: wordsOk(v.words, MAX_WORDS) ? v.words : null,
      picture: typeof name === "string" && PICTURE.test(name) ? name : null,
    };
  }

  // Sets an element's words when they are other words.
  function say(node, text) {
    if (node.textContent !== text) node.textContent = text;
  }

  // Stand by's picture goes: it fades out, and then its canvas lets its
  // pixels go.
  function unstill(s) {
    if (!s.stillEl.classList.contains("on")) return;
    s.stillEl.classList.remove("on");
    setTimeout(function () {
      if (s.stillEl.classList.contains("on")) return;
      s.stillPicEl.width = 0;
      s.still = null;
    }, SHOT_MS + 100);
  }

  // The words that a Host gave the next Stand by: those of the newest card
  // that has some, among the cards of the Stage's newest message. A message
  // with two voices is more than one card. A newer message ends the words.
  function saidFor(s) {
    var newest = s.cards[s.cards.length - 1];
    for (var i = s.cards.length - 1; i >= 0; i--) {
      var c = s.cards[i];
      if (c.from !== newest.from || c.id !== newest.id) break;
      if (c.standby !== null) return c.standby;
    }
    return null;
  }

  // Stand by as the person set it. The title and the words are the
  // person's, and a Host's words for this Stand by win. The picture is one
  // of the pack. It is asked for while the Stage is up, so it is read
  // before Stand by, and it fades in and out over the words and the plates.
  // A picture that is not read yet, or that was refused, shows nothing: the
  // words and the plates stay.
  function paintIdle(s, idle) {
    var name = standBy.picture !== null ? standBy.picture : OWN;
    if (!Object.prototype.hasOwnProperty.call(packed, name)) name = null;
    var source = name !== null ? picture(name) : null;
    if (!idle || source === null) unstill(s);
    if (!idle) return;
    var said = saidFor(s);
    if (said === null) said = standBy.words;
    say(s.idleTitleEl, standBy.title !== null ? standBy.title : "");
    say(s.idleWordEl, said !== null ? said : "Stand by");
    say(s.stillWordsEl, said !== null ? said : "");
    s.idleWordEl.classList.toggle("wordy", said !== null && said.length > LONG_WORDS);
    s.layer.classList.toggle("titled", standBy.title !== null);
    if (source === null) return;
    if (s.still !== name) copy(source, s.stillPicEl, 0);
    s.still = name;
    s.stillEl.classList.add("on");
  }

  // A read picture, ready to draw, or null: not read yet, or refused. The
  // first ask starts the read. Rust checked the bytes (the type, the size,
  // no animation). Here they are decoded with no element and no address,
  // and kept small.
  function picture(name) {
    var have = kept[name];
    if (have === undefined && reader !== null) {
      var mine = kept;
      kept[name] = "wait";
      Promise.resolve(name)
        .then(reader)
        .then(function (bytes) {
          // The bytes come as a buffer, or as a list of numbers: Tauri
          // sends the list when the page's calls go over messages, and on
          // Windows they do. A list in a Blob would be its digits as text.
          var data = bytes instanceof ArrayBuffer ? new Uint8Array(bytes) : Uint8Array.from(bytes);
          var type = TYPES[data[0]];
          if (!type) throw new Error("type");
          return createImageBitmap(new Blob([data], { type: type }));
        })
        .then(function (bitmap) {
          var small = shrunk(bitmap);
          bitmap.close();
          // A pack that came since then forgot this read.
          if (kept !== mine) return;
          kept[name] = small;
          order.push(name);
          while (order.length > MAX_KEPT) delete kept[order.shift()];
          paintAll();
        })
        .catch(function () {
          if (kept === mine) kept[name] = "none";
        });
      return null;
    }
    return have && have !== "wait" && have !== "none" ? have : null;
  }

  // A decoded picture as a canvas of KEPT_SIDE pixels a side at most.
  function shrunk(bitmap) {
    var scale = Math.min(1, KEPT_SIDE / Math.max(bitmap.width, bitmap.height));
    var canvas = el("canvas", "");
    canvas.width = Math.max(1, Math.round(bitmap.width * scale));
    canvas.height = Math.max(1, Math.round(bitmap.height * scale));
    canvas.getContext("2d").drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    return canvas;
  }

  // Draws a read picture on a canvas of the page: whole, or as a square of
  // `side` pixels cut from its middle (a face).
  function copy(source, canvas, side) {
    var w = source.width;
    var h = source.height;
    var cut = Math.min(w, h);
    canvas.width = side > 0 ? side : w;
    canvas.height = side > 0 ? side : h;
    var ctx = canvas.getContext("2d");
    if (side > 0) ctx.drawImage(source, (w - cut) / 2, (h - cut) / 2, cut, cut, 0, 0, side, side);
    else ctx.drawImage(source, 0, 0);
  }

  // Draws a card's face once, or takes it off. A face that is not read yet
  // is tried again at the next look, and the role's shape shows till then.
  function paintFace(c, name) {
    var source = name !== null && name !== c.face ? picture(name) : null;
    if (name !== null && name !== c.face && source === null) name = null;
    if (name !== c.face) {
      if (name === null) c.faceEl.width = 0;
      else copy(source, c.faceEl, FACE);
      c.face = name;
    }
    c.el.classList.toggle("faced", c.face !== null);
  }

  // The Stage's picture is that of its newest card that has one, or that
  // card's figure, and a picture that was refused does not count. It stays
  // while that card is on the Stage. Two boxes take turns: one picture
  // fades out while the next fades in, and no change starts before the last
  // one is over. That holds for a figure too, so a Host cannot make the
  // Stage flash with new numbers.
  function paintShot(s, idle, now) {
    var want = null;
    var drawn = null;
    for (var i = s.cards.length - 1; i >= 0 && want === null && drawn === null && !idle; i--) {
      if (s.cards[i].figure !== null) drawn = s.cards[i].figure;
      else if (kept[s.cards[i].picture] !== "none") want = s.cards[i].picture;
    }
    var source = want !== null ? picture(want) : drawn;
    // A picture that is not read yet changes nothing.
    var waits = want !== null && source === null && kept[want] === "wait";
    if (source === null) want = null;
    if (drawn !== null) want = drawn.key;
    // A picture and a figure do not cross: the box has another height for
    // each. The one fades out first, and a later paint brings the other.
    if (want !== null && s.shot !== null && (drawn !== null) !== s.figured) want = null;
    if (!waits && want !== s.shot && now >= s.shotUntil) shot(s, want, source);
    // The box keeps its room until the last picture has faded out.
    s.layer.classList.toggle("pictured", s.shot !== null || now < s.shotUntil);
  }

  // Changes a Stage's picture. The next one is drawn in the box that is
  // not in use, a picture on its canvas and a figure in its element, and
  // the two boxes change places. With no next one the picture only fades
  // out. After its fade a canvas lets its pixels go and a figure its words.
  function shot(s, name, source) {
    var next = -1;
    var isFigure = name !== null && typeof source.kind === "string";
    if (name !== null) {
      next = s.shotOn === 0 ? 1 : 0;
      if (isFigure) figure(source, s.figureEls[next]);
      else copy(source, s.shotEls[next], 0);
    }
    s.shotEls.forEach(function (node, i) {
      node.classList.toggle("on", i === next && !isFigure);
    });
    s.figureEls.forEach(function (node, i) {
      node.classList.toggle("on", i === next && isFigure);
    });
    // A figure's box is as high as its rows, and a picture's has a part
    // of the Stage. The box keeps its height while its last one fades out.
    if (name !== null) s.figured = isFigure;
    s.layer.classList.toggle("figured", s.figured);
    s.shotOn = next;
    s.shot = name;
    s.shotUntil = Date.now() + SHOT_MS;
    setTimeout(function () {
      if (Date.now() < s.shotUntil) return;
      s.shotEls.forEach(function (node) {
        if (!node.classList.contains("on")) node.width = 0;
      });
      s.figureEls.forEach(function (node) {
        if (!node.classList.contains("on")) node.textContent = "";
      });
    }, SHOT_MS + 100);
  }

  // ---- The state frame.

  function paintFrame(s) {
    var layer = s.layer;
    Object.keys(STATES).forEach(function (name) {
      layer.classList.toggle("s-" + name, s.state === name);
    });
    if (s.state !== null) s.stateEl.textContent = STATES[s.state];
    s.clockEl.textContent = clockOf(s, Date.now());
  }

  // ---- The pulse.

  // The word changes. The clock of the work starts when the word turns to
  // Working, and it runs on through a question to the person: work that
  // goes on after an answer is the same work. Done keeps how long it took.
  function turn(s, next) {
    if (next === s.state) return;
    var now = Date.now();
    var going = s.workSince > 0 && (s.state === "working" || s.state === "human");
    if (next === "working" && !going) s.workSince = now;
    if (next === "done") s.workFor = going ? now - s.workSince : 0;
    if (next === "done" || next === "waiting") s.workSince = 0;
    s.state = next;
  }

  // The time of the work as minutes and seconds: it shows while the word is
  // Working, and Done shows how long the work took.
  function clockOf(s, now) {
    var ms = -1;
    if (s.state === "working") ms = now - s.workSince;
    if (s.state === "done" && s.workFor > 0) ms = s.workFor;
    if (!(ms >= 0)) return "";
    var all = Math.floor(ms / 1000);
    var sec = all % 60;
    return Math.min(Math.floor(all / 60), 999) + ":" + (sec < 10 ? "0" : "") + sec;
  }

  // The window says how much a tab's shell wrote (main.js). Only the count
  // is taken, and off air not even that.
  function heard(tab, n) {
    if (!onAir || !tab || !tab.stage || !(n > 0)) return;
    tab.stage.heard = Math.min(tab.stage.heard + n, MAX_HEARD);
  }

  // The height of a bar for a count: none for nothing, and one step more
  // for about three times as much.
  function levelOf(n) {
    if (!(n > 0)) return 0;
    return Math.min(LEVELS, 1 + Math.floor(Math.log2(n) / 1.5));
  }

  // One look at the clock: each tab's count becomes its newest bar.
  function beat() {
    if (!onAir) return;
    all.forEach(function (tab) {
      var s = tab.stage;
      s.levels.push(levelOf(s.heard));
      s.heard = 0;
      while (s.levels.length > BEATS) s.levels.shift();
    });
  }

  // The newest bar is the last one. A bar's height is a class of a fixed
  // list, never a number in a style.
  function paintPulse(s) {
    var rest = BEATS - s.levels.length;
    s.beatEls.forEach(function (node, i) {
      var level = i < rest ? 0 : s.levels[i - rest];
      for (var l = 1; l <= LEVELS; l++) node.classList.toggle("b" + l, level === l);
    });
  }

  // ---- The person at the tab.

  // The cards and the rail are aside: the tab needs a person, the person is
  // still at the keys, or no agent has said a thing since the last key.
  function isAside(s, now) {
    if (s.state === "human") return true;
    if (s.keyAt === 0) return false;
    return now < s.holdUntil || s.last <= s.keyAt;
  }

  // Data that the window sent to the shell with no key (main.js): the text
  // of voice typing, of an input method or of an on-screen keyboard. A reply
  // of the terminal to the program starts with ESC, and it is not the
  // person. Only the code of the first character is read, and nothing of the
  // data is kept.
  function typed(tab, data) {
    if (typeof data !== "string" || data.length === 0 || data.charCodeAt(0) === 27) return;
    person(tab, null);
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
      turn(s, p.state);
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
    // A tab with a role has its Stage from the moment it is on air, and it
    // says Stand by until its first news: on a stream such a tab does not
    // show as it is only because nothing was said yet.
    var up = onAir && wanted && (s.seen || roleOf(tab) !== null);
    s.layer.classList.toggle("up", up);
    if (!up) return;
    s.layer.classList.toggle("aside", isAside(s, Date.now()));
    s.layer.classList.toggle("idle", Date.now() - s.last >= STAND_BY_MS);
    paintRail(s);
    paintFrame(s);
    paintPulse(s);
    var now = Date.now();
    var idle = s.layer.classList.contains("idle");
    paintShot(s, idle, now);
    if (idle) paintPlates(tab);
    paintIdle(s, idle);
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
      // A Host tab with two voices: each host's cards have their own side,
      // and the second host a colour and a shape of its own.
      var two = named && voices(c.from) !== null;
      c.el.classList.toggle("v-1", two && c.voice !== 1);
      c.el.classList.toggle("v-2", two && c.voice === 1);
      c.nameEl.textContent = named ? nameOf(role, c.voice) : "";
      paintFace(c, named ? faceOf(role, c.voice) : null);
      c.el.classList.toggle("live", i === newest && !c.done && !idle);
    });
    fit(s);
  }

  // A card's text is higher than the room that the card has for it.
  function cut(c) {
    return c.textEl.scrollHeight > c.bodyEl.clientHeight + 1;
  }

  // The newest card of another speaker than the newest card's: a card of
  // another tab, or of the other host of a tab with two. -1 with none.
  function alsoOf(s) {
    var newest = s.cards.length - 1;
    for (var i = newest - 1; i >= 0; i--) {
      var c = s.cards[i];
      if (c.from !== s.cards[newest].from || c.voice !== s.cards[newest].voice) return i;
    }
    return -1;
  }

  // The newest card gets the room first. The newest card of the other
  // speaker is whole too: what one host said stays readable when the other
  // answers. A card older than those is one row. While the newest text is
  // cut, the rows go, the oldest first; then the other speaker's card is a
  // row; then it goes too. A text that is higher than the whole room shows
  // its end, under a fade at the top. At Stand by one row stays: the last
  // card, under the plates.
  function fit(s) {
    var newest = s.cards.length - 1;
    if (newest < 0) return;
    var now = s.cards[newest];
    var idle = s.layer.classList.contains("idle");
    var also = idle ? -1 : alsoOf(s);
    s.cards.forEach(function (c, i) {
      c.el.classList.remove("out");
      c.el.classList.remove("long");
      c.el.classList.toggle("now", !idle && (i === newest || i === also));
      c.el.classList.toggle("also", i === also);
      if (idle && i !== newest) c.el.classList.add("out");
    });
    if (idle) return;
    for (var i = 0; i < newest && cut(now); i++) {
      if (i !== also) s.cards[i].el.classList.add("out");
    }
    if (also !== -1 && cut(now)) {
      s.cards[also].el.classList.remove("now");
      s.cards[also].el.classList.remove("also");
    }
    if (also !== -1 && cut(now)) s.cards[also].el.classList.add("out");
    now.el.classList.toggle("long", cut(now));
  }

  function paintAll() {
    all.forEach(paint);
  }

  // Broadcast mode changed. Going off air, every card is forgotten. Going
  // on air, the Stage is on: a Stage that the key turned off in the last
  // show does not stay off for this one.
  function mode(on) {
    onAir = on === true;
    if (!onAir) all.forEach(forget);
    else wanted = true;
    paintAll();
  }

  // The key: the Stage, or the tab as it is. It gives the words to show.
  function flip() {
    if (!onAir) return "The Stage shows on air only.";
    wanted = !wanted;
    paintAll();
    return wanted ? "The Stage is on." : "The Stage is off. The tab shows as it is.";
  }

  // One look at the clock: the pulse takes its counts, then every Stage is
  // drawn.
  function look() {
    beat();
    paintAll();
  }

  setInterval(look, LOOK_MS);
  window.addEventListener("resize", paintAll);

  window.Stage = {
    attach: attach,
    detach: detach,
    card: card,
    mode: mode,
    flip: flip,
    roles: roles,
    roleName: roleName,
    names: names,
    pack: pack,
    standby: standby,
    cast: cast,
    person: person,
    typed: typed,
    heard: heard,
    // For a check of the page.
    state: function () {
      return { onAir: onAir, wanted: wanted, tabs: all.length };
    },
  };
})();
