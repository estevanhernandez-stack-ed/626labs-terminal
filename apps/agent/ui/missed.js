// The Missed view: questions and approval prompts nobody answered in time.
// Every word is set with textContent. A missed approval offers Dismiss
// only: it is never granted late.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;
  var ACTIONS = { openFile: 'open a file', openTerminal: 'open a terminal' };
  var STATES = { dismissed: 'dismissed', answered: 'answered late' };
  var last = '';

  function when(ms) {
    return new Date(ms).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
  }

  function line(text, cls) {
    var p = document.createElement('div');
    if (cls) p.className = cls;
    p.textContent = text;
    return p;
  }

  function render(list) {
    var key = JSON.stringify(list);
    if (key === last) return;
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
        if (m.draft) info.appendChild(line('Your unsent text: ' + m.draft, 'when'));
      } else {
        info.appendChild(line('Refused: no one approved it in time.', 'when'));
      }
      info.appendChild(line(when(m.atMs) + (STATES[m.state] ? ', ' + STATES[m.state] : ''), 'when'));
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
