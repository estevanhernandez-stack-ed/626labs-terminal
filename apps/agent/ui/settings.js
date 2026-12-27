// The Settings view: this machine, allowed folders and the sender table.
// policy.json changes only from here. Text is set with textContent only.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;

  var ACTIONS = [
    ['showNotification', 'Show a notification'],
    ['askUser', 'Ask a question'],
    ['openFile', 'Open a file in an allowed folder'],
    ['openTerminal', 'Open a terminal at a folder'],
    ['showReport', 'Show a report'],
    ['proposeCommand', 'Propose a command (you approve it at this machine)'],
    ['runRecipe', 'Run a named recipe (you approve it at this machine)']
  ];
  var KINDS = ['connectedApps', 'agentKeys'];
  var STATUS = {
    read: '',
    createdDefault: 'These are the starting settings. Save to keep them.',
    damaged: 'policy.json could not be read, so every command is refused. Save to write new settings.'
  };
  var folders = [];
  var senders = null;
  var dirty = false;

  function say(text) { el('set-status').textContent = text; }

  function renderFolders() {
    var list = el('set-folders');
    list.textContent = '';
    if (!folders.length) {
      var none = document.createElement('li');
      none.className = 'help';
      none.textContent = 'No folders: every file and terminal command is refused.';
      list.appendChild(none);
    }
    folders.forEach(function (f, i) {
      var li = document.createElement('li');
      var name = document.createElement('span');
      name.textContent = f;
      var remove = document.createElement('button');
      remove.type = 'button';
      remove.className = 'quiet';
      remove.textContent = 'Remove';
      remove.addEventListener('click', function () {
        folders.splice(i, 1);
        dirty = true;
        renderFolders();
      });
      li.appendChild(name);
      li.appendChild(remove);
      list.appendChild(li);
    });
  }

  function renderSenders() {
    var body = el('set-senders');
    body.textContent = '';
    ACTIONS.forEach(function (a) {
      var tr = document.createElement('tr');
      var th = document.createElement('th');
      th.textContent = a[1];
      tr.appendChild(th);
      KINDS.forEach(function (k) {
        var td = document.createElement('td');
        var box = document.createElement('input');
        box.type = 'checkbox';
        box.checked = !!senders[k][a[0]];
        box.setAttribute('aria-label', a[1] + ', ' + (k === 'connectedApps' ? 'connected apps' : 'your agent keys'));
        box.addEventListener('change', function () {
          senders[k][a[0]] = box.checked;
          dirty = true;
        });
        td.appendChild(box);
        tr.appendChild(td);
      });
      body.appendChild(tr);
    });
  }

  function load() {
    invoke('get_settings').then(function (v) {
      folders = v.allowedFolders.slice();
      senders = JSON.parse(JSON.stringify(v.senders));
      dirty = false;
      renderFolders();
      renderSenders();
      say(STATUS[v.policyStatus] || '');
    }, function () {
      say('Settings are not available: the Agent home folder could not be found.');
    });
  }

  function machine() {
    invoke('enrollment_status').then(function (v) {
      var enrolled = v.state === 'enrolled';
      el('set-machine').textContent = enrolled
        ? 'Enrolled as ' + v.name + '.'
        : v.state === 'localOnly' ? 'Local only. See the Status view.'
        : v.state === 'keyUnread' ? 'Enrolled, but the machine key could not be read. See the Status view.'
        : 'Not enrolled. Enroll from the Status view.';
      el('set-reset').hidden = !enrolled;
      if (!enrolled) { el('set-connection').textContent = ''; return; }
      invoke('connection_status').then(function (c) {
        var words = { stopped: 'Not connected.', connecting: 'Connecting.', connected: 'Connected.',
          reconnecting: 'Reconnecting.', revoked: 'Revoked in the dashboard.' };
        el('set-connection').textContent = words[c.state] || '';
      }, function () {});
    }, function () {});
  }

  el('set-folder-add').addEventListener('click', function () {
    var input = el('set-folder-new');
    var value = input.value.trim();
    if (!value) return;
    folders.push(value);
    input.value = '';
    dirty = true;
    renderFolders();
  });

  el('set-save').addEventListener('click', function () {
    if (!senders) return;
    say('Saving.');
    invoke('save_settings', { change: { allowedFolders: folders, senders: senders } })
      .then(function (v) {
        folders = v.allowedFolders.slice();
        senders = JSON.parse(JSON.stringify(v.senders));
        dirty = false;
        renderFolders();
        renderSenders();
        say('Saved. The next command uses these settings.');
      }, function (err) {
        say('Not saved: ' + String(err) + '.');
      });
  });

  el('set-reset').addEventListener('click', function () {
    if (window.confirm('Reset enrollment? This removes the machine key from Credential Manager. To use this machine again, enroll it with a new code.')) {
      invoke('reset_enrollment').then(machine, function () {});
    }
  });

  function onShow() {
    if (window.location.hash !== '#settings') return;
    if (!dirty) load();
    machine();
  }
  window.addEventListener('hashchange', onShow);
  onShow();
  setInterval(function () { if (window.location.hash === '#settings') machine(); }, 2000);
})();
