// The Status view's "Recent approvals": the last 10 approval bar choices,
// grouped by repo. Every word is set with textContent; nothing is read as
// HTML. The list holds repo names only, never paths.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;

  var ACTIONS = { openFile: 'Open file', openTerminal: 'Open terminal' };
  var KINDS = { oauth: 'connected app', agent: 'agent key' };
  var CHOICES = { once: 'Allowed once', always: 'Always allowed', deny: 'Denied', noAnswer: 'No answer' };
  var last = '';

  function when(ms) {
    var d = new Date(ms);
    return d.toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
  }

  function item(e) {
    var li = document.createElement('li');
    var what = document.createElement('span');
    what.textContent = (ACTIONS[e.action] || e.action) + ', ' + (KINDS[e.senderKind] || 'unknown sender') + ': ';
    var choice = document.createElement('span');
    choice.textContent = CHOICES[e.choice] || e.choice;
    if (e.choice === 'deny' || e.choice === 'noAnswer') choice.className = 'deny';
    if (e.choice === 'always') choice.className = 'always';
    what.appendChild(choice);
    var at = document.createElement('span');
    at.className = 'when';
    at.textContent = when(e.atMs);
    li.appendChild(what);
    li.appendChild(at);
    return li;
  }

  function render(entries) {
    var key = JSON.stringify(entries);
    if (key === last) return;
    last = key;
    var list = el('appr-list');
    while (list.firstChild) list.removeChild(list.firstChild);
    el('appr-none').hidden = entries.length > 0;
    // Groups keep the order of each repo's newest entry.
    var order = [];
    var groups = {};
    entries.forEach(function (e) {
      if (!groups[e.repo]) { groups[e.repo] = []; order.push(e.repo); }
      groups[e.repo].push(e);
    });
    order.forEach(function (repo) {
      var h = document.createElement('p');
      h.className = 'appr-repo';
      h.textContent = repo;
      var ul = document.createElement('ul');
      ul.className = 'appr';
      groups[repo].forEach(function (e) { ul.appendChild(item(e)); });
      list.appendChild(h);
      list.appendChild(ul);
    });
  }

  function refresh() {
    var hash = window.location.hash;
    if (hash !== '' && hash !== '#status') return;
    invoke('recent_approvals').then(render, function () {});
  }
  window.addEventListener('hashchange', refresh);
  setInterval(refresh, 5000);
  refresh();
})();
