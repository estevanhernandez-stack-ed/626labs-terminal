// The Timed approvals view: what may run without a prompt, and until when.
// Every word is set with textContent; nothing is read as HTML. The list
// shows the label, the sender, the folder's last segment, and the time left.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;

  var KINDS = { oauth: 'connected app', agent: 'agent key' };
  var HOUR = 3600000;
  var DAY = 24 * HOUR;

  function node(tag, cls, text) {
    var n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text !== undefined) n.textContent = text;
    return n;
  }

  function say(text) { el('timed-status').textContent = text || ''; }

  // The last segment of a folder path, never the whole path.
  function lastSegment(folder) {
    var parts = String(folder).split(/[\\/]+/).filter(function (p) { return p !== ''; });
    return parts.length ? parts[parts.length - 1] : String(folder);
  }

  function left(expiresAtMs) {
    var ms = expiresAtMs - Date.now();
    if (ms <= 0) return 'expired';
    // Days round UP, the same rule as the Rust side (timed::days_left).
    if (ms >= DAY) {
      var days = Math.ceil(ms / DAY);
      return days + (days === 1 ? ' day' : ' days') + ' left';
    }
    // Under a day: show the hours.
    var hours = Math.floor(ms / HOUR);
    if (hours === 0) return 'less than an hour left';
    return hours + (hours === 1 ? ' hour' : ' hours') + ' left';
  }

  function sender(e) {
    var kind = KINDS[e.senderKind] || 'unknown sender';
    return e.senderName ? e.senderName + ' (' + kind + ')' : kind;
  }

  var last = '';

  function render(view) {
    var entries = view.entries || [];
    el('timed-damaged').hidden = !view.damaged;
    el('timed-none').hidden = entries.length > 0 || !!view.damaged;
    el('timed-revoke-all').hidden = entries.length === 0 && !view.damaged;
    var list = el('timed-list');
    list.textContent = '';
    entries.forEach(function (e) {
      var li = document.createElement('li');
      var info = document.createElement('div');
      var kind = e.subject === 'recipe' ? 'recipe' : 'command';
      info.appendChild(node('div', 'rep-title', e.label));
      info.appendChild(node('div', 'rec-meta', kind + ' from ' + sender(e) + ' in ' + lastSegment(e.folder)));
      info.appendChild(node('div', 'rec-meta', left(e.expiresAtMs)));
      var buttons = document.createElement('div');
      buttons.className = 'actions';
      var revoke = node('button', 'quiet', 'Revoke');
      revoke.type = 'button';
      revoke.addEventListener('click', function () {
        invoke('timed_revoke', { id: e.id }).then(function (v) {
          say('Revoked.');
          render(v);
        }, function (err) { say(String(err)); });
      });
      buttons.appendChild(revoke);
      li.appendChild(info);
      li.appendChild(buttons);
      list.appendChild(li);
    });
  }

  function refresh() {
    if (window.location.hash !== '#timed') return;
    invoke('timed_list').then(function (v) {
      // Redraw when the list changes or the minute turns, not every poll.
      var key = JSON.stringify(v) + Math.floor(Date.now() / 60000);
      if (key === last) return;
      last = key;
      render(v);
    }, function () {});
  }

  el('timed-revoke-all').addEventListener('click', function () {
    invoke('timed_revoke_all').then(function (v) {
      say('Revoked all.');
      render(v);
    }, function (err) { say(String(err)); });
  });

  window.addEventListener('hashchange', function () { last = ''; say(''); refresh(); });
  setInterval(refresh, 5000);
  refresh();
})();
