// The Recipes view: named commands for a folder, written on this machine
// only. Every check runs again in Rust (recipes_save); the errors shown here
// come from that check. Text is set with textContent only.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;

  var recipes = [];
  var editing = -1;
  var params = [];

  function say(text) { el('rec-status').textContent = text || ''; }

  function node(tag, cls, text) {
    var n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text !== undefined) n.textContent = text;
    return n;
  }

  function renderList() {
    var list = el('rec-list');
    list.textContent = '';
    el('rec-none').hidden = recipes.length > 0;
    recipes.forEach(function (r, i) {
      var li = document.createElement('li');
      var info = document.createElement('div');
      info.appendChild(node('div', 'rep-title', r.title + (r.admin ? ' (admin)' : '') + (r.returnResult ? ' (sends its result back)' : '')));
      info.appendChild(node('div', 'rec-meta', r.name + ' in ' + r.folder));
      info.appendChild(node('div', 'rec-meta', r.command));
      var buttons = document.createElement('div');
      buttons.className = 'actions';
      var edit = node('button', 'quiet', 'Edit');
      edit.type = 'button';
      edit.addEventListener('click', function () { startEdit(i); });
      var del = node('button', 'quiet', 'Delete');
      del.type = 'button';
      del.addEventListener('click', function () { remove(i); });
      buttons.appendChild(edit);
      buttons.appendChild(del);
      li.appendChild(info);
      li.appendChild(buttons);
      list.appendChild(li);
    });
  }

  function renderParams() {
    var box = el('rec-params');
    box.textContent = '';
    params.forEach(function (p, i) {
      var row = document.createElement('div');
      row.className = 'rec-param';
      var name = document.createElement('input');
      name.type = 'text';
      name.maxLength = 40;
      name.placeholder = 'name';
      name.value = p.name;
      name.setAttribute('aria-label', 'Parameter name');
      name.addEventListener('input', function () { p.name = name.value; });
      var kind = document.createElement('select');
      kind.setAttribute('aria-label', 'Parameter kind');
      [['choice', 'Choice'], ['text', 'Text']].forEach(function (k) {
        var o = document.createElement('option');
        o.value = k[0];
        o.textContent = k[1];
        kind.appendChild(o);
      });
      kind.value = p.kind;
      var choices = document.createElement('input');
      choices.type = 'text';
      choices.placeholder = 'choices, separated by commas';
      choices.value = p.choices;
      choices.disabled = p.kind !== 'choice';
      choices.setAttribute('aria-label', 'Choices');
      choices.addEventListener('input', function () { p.choices = choices.value; });
      kind.addEventListener('change', function () {
        p.kind = kind.value;
        choices.disabled = p.kind !== 'choice';
      });
      var drop = node('button', 'quiet', 'Remove');
      drop.type = 'button';
      drop.addEventListener('click', function () { params.splice(i, 1); renderParams(); });
      [name, kind, choices, drop].forEach(function (n) { row.appendChild(n); });
      box.appendChild(row);
    });
  }

  function fromParams() {
    return params.map(function (p) {
      var out = { name: p.name.trim(), kind: p.kind };
      if (p.kind === 'choice') {
        out.choices = p.choices.split(',').map(function (s) { return s.trim(); })
          .filter(function (s) { return s.length > 0; });
      }
      return out;
    });
  }

  function clearForm() {
    editing = -1;
    el('rec-name').value = '';
    el('rec-title').value = '';
    el('rec-folder').value = '';
    el('rec-command').value = '';
    el('rec-admin').checked = false;
    el('rec-return').checked = false;
    params = [];
    renderParams();
    el('rec-form-title').textContent = 'New recipe';
    el('rec-save').textContent = 'Save recipe';
    el('rec-cancel').hidden = true;
  }

  function startEdit(i) {
    var r = recipes[i];
    editing = i;
    el('rec-name').value = r.name;
    el('rec-title').value = r.title;
    el('rec-folder').value = r.folder;
    el('rec-command').value = r.command;
    el('rec-admin').checked = !!r.admin;
    el('rec-return').checked = !!r.returnResult;
    params = r.params.map(function (p) {
      return { name: p.name, kind: p.kind, choices: (p.choices || []).join(', ') };
    });
    renderParams();
    el('rec-form-title').textContent = 'Edit recipe';
    el('rec-save').textContent = 'Save changes';
    el('rec-cancel').hidden = false;
    say('');
  }

  function persist(list, done) {
    say('Saving.');
    invoke('recipes_save', { list: list }).then(function (v) {
      recipes = v.recipes;
      el('rec-damaged').hidden = true;
      renderList();
      done();
    }, function (err) {
      say('Not saved: ' + String(err) + '.');
    });
  }

  function remove(i) {
    var r = recipes[i];
    if (!window.confirm('Delete the recipe "' + r.title + '"?')) return;
    var list = recipes.slice();
    list.splice(i, 1);
    persist(list, function () {
      if (editing === i) clearForm();
      else if (editing > i) editing -= 1;
      say('Deleted.');
    });
  }

  function load() {
    invoke('recipes_list').then(function (v) {
      recipes = v.recipes;
      el('rec-damaged').hidden = !v.damaged;
      renderList();
    }, function () {
      say('Recipes are not available.');
    });
  }

  el('rec-param-add').addEventListener('click', function () {
    params.push({ name: '', kind: 'choice', choices: '' });
    renderParams();
  });

  el('rec-folder-check').addEventListener('click', function () {
    invoke('recipes_check_folder', { path: el('rec-folder').value }).then(function (resolved) {
      say('Folder is allowed: ' + resolved);
    }, function (err) {
      say('Folder refused: ' + String(err) + '.');
    });
  });

  el('rec-save').addEventListener('click', function () {
    var recipe = {
      name: el('rec-name').value.trim(),
      title: el('rec-title').value,
      folder: el('rec-folder').value.trim(),
      command: el('rec-command').value,
      params: fromParams(),
      admin: el('rec-admin').checked,
      returnResult: el('rec-return').checked
    };
    var list = recipes.slice();
    if (editing >= 0) list[editing] = recipe; else list.push(recipe);
    persist(list, function () {
      clearForm();
      say('Saved.');
    });
  });

  el('rec-cancel').addEventListener('click', function () {
    clearForm();
    say('');
  });

  function onShow() {
    if (window.location.hash === '#recipes' && editing < 0) load();
  }
  window.addEventListener('hashchange', onShow);
  clearForm();
  onShow();
})();
