// The Missed view: questions and approval prompts nobody answered in time.
// Every word is set with textContent. A missed approval offers Dismiss
// only: it is never granted late. A missed question can still be answered
// within 24 h: the Agent checks it and sends it to the Lab as a late answer.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;
  var ACTIONS = { openFile: 'open a file', openTerminal: 'open a terminal' };
  var STATES = { dismissed: 'dismissed', answered: 'answered late' };
  var last = '';
  // Typed text in this window, by command id. Kept across the 3 s refresh
  // so a redraw never wipes it. Never stored.
  var typed = {};
  var notes = {};
  var busy = {};

  function when(ms) {
    return new Date(ms).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
  }

  function line(text, cls) {
    var p = document.createElement('div');
    if (cls) p.className = cls;
    p.textContent = text;
    return p;
  }

  function typing() {
    var a = document.activeElement;
    return a && a.tagName === 'TEXTAREA' && el('missed-list').contains(a);
  }

  function send(m, text) {
    busy[m.commandId] = true;
    notes[m.commandId] = 'Sending...';
    last = '';
    render(current);
    invoke('send_late_answer', { commandId: m.commandId, text: text }).then(function (words) {
      busy[m.commandId] = false;
      delete typed[m.commandId];
      notes[m.commandId] = words;
      last = '';
      refresh();
    }, function (words) {
      busy[m.commandId] = false;
      notes[m.commandId] = String(words);
      last = '';
      render(current);
    });
  }

  function lateBox(m) {
    var box = document.createElement('div');
    box.className = 'late';
    box.appendChild(line('Answer late, until ' + when(m.lateUntilMs) + '. The asker reads it as new information.', 'when'));
    var row = document.createElement('div');
    row.className = 'actions';
    if (m.options && m.options.length) {
      m.options.forEach(function (o) {
        var b = document.createElement('button');
        b.type = 'button';
        b.textContent = o;
        b.disabled = !!busy[m.commandId];
        b.addEventListener('click', function () { send(m, o); });
        row.appendChild(b);
      });
    } else {
      var t = document.createElement('textarea');
      t.rows = 2;
      t.maxLength = 1000;
      t.value = typed[m.commandId] !== undefined ? typed[m.commandId] : (m.draft || '');
      t.setAttribute('aria-label', 'Late answer');
      t.addEventListener('input', function () { typed[m.commandId] = t.value; });
      box.appendChild(t);
      var s = document.createElement('button');
      s.type = 'button';
      s.textContent = 'Send answer';
      s.disabled = !!busy[m.commandId];
      s.addEventListener('click', function () { send(m, t.value); });
      row.appendChild(s);
    }
    box.appendChild(row);
    return box;
  }

  var current = [];
  function render(list) {
    current = list;
    var key = JSON.stringify(list) + JSON.stringify(notes) + JSON.stringify(busy);
    if (key === last || typing()) return;
    last = key;
    var ul = el('missed-list');
    ul.textContent = '';
    el('missed-none').hidden = list.length > 0;
    list.forEach(function (m) {
      var li = document.createElement('li');
      var info = document.createElement('div');
      var head = m.kind === 'approval'
        ? 'Approval: ' + m.sender + ' asked to ' + (ACTIONS[m.action] || m.action) + ' in ' + (m.repo || 'a folder outside the allowed folders')
        : 'Question from ' + m.sender;
      info.appendChild(line(head, 'rep-title'));
      if (m.kind === 'question') {
        info.appendChild(line(m.question));
        if (m.options && m.options.length) info.appendChild(line('Choices: ' + m.options.join(', '), 'when'));
        if (m.draft && !m.lateUntilMs) info.appendChild(line('Your unsent text: ' + m.draft, 'when'));
      } else {
        info.appendChild(line('Refused: no one approved it in time.', 'when'));
      }
      info.appendChild(line(when(m.atMs) + (STATES[m.state] ? ', ' + STATES[m.state] : ''), 'when'));
      if (m.lateUntilMs) info.appendChild(lateBox(m));
      if (notes[m.commandId]) {
        var n = line(notes[m.commandId], 'when');
        n.setAttribute('role', 'status');
        info.appendChild(n);
      }
      li.appendChild(info);
      if (m.state === 'missed') {
        var b = document.createElement('button');
        b.type = 'button';
        b.className = 'quiet';
        b.textContent = 'Dismiss';
        b.addEventListener('click', function () {
          invoke('dismiss_missed', { commandId: m.commandId }).then(refresh, function () {});
        });
        li.appendChild(b);
      }
      ul.appendChild(li);
    });
  }

  function refresh() {
    if (window.location.hash !== '#missed') return;
    invoke('list_missed').then(render, function () {});
  }

  window.addEventListener('hashchange', refresh);
  setInterval(refresh, 3000);
  refresh();
})();
