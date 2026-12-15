// The Reports view: the kept reports, newest first. Every word is set with
// textContent. A click opens the report in the report window.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;

  var KINDS = { oauth: 'connected app', agent: 'agent key', session: 'session on this machine' };
  var last = '';

  function when(ms) {
    return new Date(ms).toLocaleString(undefined, {
      month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit'
    });
  }

  function render(list) {
    var key = JSON.stringify(list);
    if (key === last) return;
    last = key;
    var ul = el('rep-list');
    ul.textContent = '';
    el('rep-none').hidden = list.length > 0;
    el('rep-clear').hidden = list.length === 0;
    list.forEach(function (r) {
      var li = document.createElement('li');
      var open = document.createElement('button');
      open.type = 'button';
      open.className = 'link';
      var title = document.createElement('span');
      title.className = 'rep-title';
      title.textContent = r.title;
      var meta = document.createElement('span');
      meta.className = 'when';
      meta.textContent = (r.senderName || KINDS[r.senderKind] || 'unknown sender') + ', ' + when(r.atMs);
      open.appendChild(title);
      open.appendChild(meta);
      open.addEventListener('click', function () { invoke('show_report', { id: r.id }); });
      var del = document.createElement('button');
      del.type = 'button';
      del.className = 'quiet';
      del.textContent = 'Delete';
      del.addEventListener('click', function () {
        invoke('delete_report', { id: r.id }).then(refresh);
      });
      li.appendChild(open);
      li.appendChild(del);
      ul.appendChild(li);
    });
  }

  function refresh() {
    if (window.location.hash !== '#reports') return;
    invoke('list_reports').then(render, function () {});
  }
  el('rep-clear').addEventListener('click', function () {
    invoke('delete_all_reports').then(refresh);
  });
  window.addEventListener('hashchange', refresh);
  setInterval(refresh, 5000);
  refresh();
})();
