// The Phones view: which phones may answer for the person, and how to add one.
// Every word is set with textContent; nothing is read as HTML. A phone's name
// comes from the phone.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;

  var QUIET = 4; // Light modules around a QR code.
  var listKey = '';
  var qrKey = '';
  var pairing = { state: 'idle' };

  function node(tag, cls, text) {
    var n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text !== undefined) n.textContent = text;
    return n;
  }

  function say(text) { el('ph-status').textContent = text || ''; }

  function renderList(view) {
    var phones = view.phones || [];
    el('ph-damaged').hidden = !view.damaged;
    el('ph-none').hidden = phones.length > 0 || !!view.damaged;
    el('ph-remove-all').hidden = phones.length < 2 && !view.damaged;
    var list = el('ph-list');
    list.textContent = '';
    phones.forEach(function (p) {
      var li = document.createElement('li');
      var info = document.createElement('div');
      info.appendChild(node('div', 'rep-title', p.name));
      info.appendChild(node('div', 'rec-meta', 'paired ' + new Date(p.pairedAtMs).toLocaleDateString()));
      if (p.suspended) {
        info.appendChild(node('div', 'state-suspended',
          'Revoked in the dashboard. Pair it again here to use it.'));
      }
      var remove = node('button', 'quiet', 'Remove');
      remove.type = 'button';
      remove.setAttribute('aria-label', 'Remove ' + p.name);
      remove.addEventListener('click', function () {
        invoke('phones_remove', { id: p.id }).then(function (v) {
          say('Removed.');
          renderList(v);
        }, function (err) { say(String(err)); });
      });
      li.appendChild(info);
      li.appendChild(remove);
      list.appendChild(li);
    });
  }

  function drawQr(rows) {
    var key = rows.join('');
    if (key === qrKey) return;
    qrKey = key;
    var canvas = el('ph-qr');
    var scale = 8;
    var side = (rows.length + 2 * QUIET) * scale;
    canvas.width = side;
    canvas.height = side;
    var g = canvas.getContext('2d');
    g.fillStyle = '#ffffff';
    g.fillRect(0, 0, side, side);
    g.fillStyle = '#000000';
    rows.forEach(function (row, y) {
      for (var x = 0; x < row.length; x++) {
        if (row[x] === '1') g.fillRect((x + QUIET) * scale, (y + QUIET) * scale, scale, scale);
      }
    });
  }

  // The QR code holds a secret: do not leave it in a hidden canvas.
  function wipeQr() {
    if (!qrKey) return;
    qrKey = '';
    el('ph-qr').width = 1;
    el('ph-qr').height = 1;
  }

  function left(expiresAtMs) {
    var s = Math.max(0, Math.ceil((expiresAtMs - Date.now()) / 1000));
    return Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0') + ' left';
  }

  function renderPair(v) {
    var moved = pairing.state !== v.state;
    pairing = v;
    var scan = v.state === 'scan', compare = v.state === 'compare';
    var running = scan || compare || v.state === 'opening';
    el('ph-add').hidden = running;
    el('ph-pair').hidden = v.state === 'idle';
    el('ph-qr').hidden = !scan;
    el('ph-digits').hidden = !compare;
    el('ph-match').hidden = !compare;
    el('ph-left').hidden = !scan && !compare;
    if (scan) drawQr(v.rows); else wipeQr();
    if (scan || compare) el('ph-left').textContent = left(v.expiresAtMs);
    el('ph-digits').textContent = compare ? v.digits.slice(0, 3) + ' ' + v.digits.slice(3) : '';
    el('ph-cancel').textContent = compare ? 'They do not match' : running ? 'Cancel' : 'Close';
    var text = {
      opening: 'Asking the Lab to open a pairing.',
      scan: 'Scan this with the 626 Labs app on the phone. Show it to nobody else.',
      compare: v.name + ' answered. Does the phone show the same 6 digits?',
      paired: v.name + ' is paired.',
      expired: 'The time ran out. Nothing was saved.',
      failed: v.reason
    }[v.state] || '';
    // Set only on a change, so a screen reader says it once.
    if (el('ph-pair-text').textContent !== text) el('ph-pair-text').textContent = text;
    // The window is small: bring the code or the digits into view.
    if (moved && v.state !== 'idle') el('ph-pair').scrollIntoView({ block: 'start' });
  }

  var LOCAL = 'This machine is local only, so phone pairing is off: a phone answers through the Lab.';

  // The lane holds for the life of the Agent, so nothing here comes back.
  function showLocal() {
    el('ph-local').textContent = LOCAL;
    el('ph-local').hidden = false;
    ['ph-add', 'ph-remove-all', 'ph-none', 'ph-damaged', 'ph-pair'].forEach(function (id) {
      el(id).hidden = true;
    });
    el('ph-list').textContent = '';
  }

  function refresh() {
    if (window.location.hash !== '#phones') { wipeQr(); return; }
    invoke('lane_status').then(function (l) {
      if (l.state !== 'lab') { showLocal(); return; }
      showPhones();
    }, function () {});
  }

  function showPhones() {
    invoke('phones_list').then(function (v) {
      var key = JSON.stringify(v);
      if (key === listKey) return;
      listKey = key;
      renderList(v);
    }, function () {});
    invoke('pair_status').then(renderPair, function () {});
  }

  el('ph-add').addEventListener('click', function () {
    say('');
    invoke('pair_start').then(renderPair, function () {});
  });
  el('ph-cancel').addEventListener('click', function () {
    invoke('pair_cancel').then(renderPair, function () {});
  });
  el('ph-match').addEventListener('click', function () {
    if (pairing.state !== 'compare') return;
    invoke('pair_confirm', { token: pairing.token }).then(function (v) {
      renderPair(v);
      refresh();
    }, function () {});
  });
  el('ph-remove-all').addEventListener('click', function () {
    invoke('phones_remove_all').then(function (v) {
      say('Removed all.');
      renderList(v);
    }, function (err) { say(String(err)); });
  });

  window.addEventListener('hashchange', function () { listKey = ''; say(''); refresh(); });
  setInterval(refresh, 1000);
  refresh();
})();
