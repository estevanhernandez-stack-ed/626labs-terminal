// The Sessions view: start a Remote Control session in a repo, list the
// sessions this Agent started, stop one or all. Every word is set with
// textContent. The Agent checks the folder and the mode again in Rust.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;

  // A Mac session has no console of its own: claude cannot ask there.
  var mac = /^Mac/.test(navigator.platform);
  if (mac) {
    var help = document.querySelectorAll('#sessions p.help');
    help[0].textContent = 'Start a Claude Code Remote Control session in a repo, then follow it in the Claude app. Only this window can start one. No console opens on a Mac. The first time in a repo, run claude remote-control there once in a Terminal tab and answer its questions.';
    help[1].textContent = 'With this on, each reply the session finishes shows here as its report, with a notification. The Claude app may list the session under an older name for the same repo.';
  }

  var MODES = { default: 'ask for each action', acceptEdits: 'accept file edits', plan: 'plan only', auto: 'auto' };
  var last = '';
  var busy = false;

  function when(ms) {
    return new Date(ms).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
  }

  function say(text) {
    el('ses-msg').textContent = text || '';
    el('ses-msg').hidden = !text;
  }

  function loadRepos() {
    invoke('session_repos').then(function (repos) {
      var sel = el('ses-repo');
      var keep = sel.value;
      sel.textContent = '';
      repos.forEach(function (r) {
        var o = document.createElement('option');
        o.value = r.path;
        o.textContent = r.name;
        sel.appendChild(o);
      });
      if (keep) sel.value = keep;
      el('ses-norepo').hidden = repos.length > 0;
      el('ses-start').disabled = repos.length === 0;
    }, function () {});
  }

  function render(list) {
    var key = JSON.stringify(list);
    if (key === last) return;
    last = key;
    var ul = el('ses-list');
    ul.textContent = '';
    el('ses-none').hidden = list.length > 0;
    el('ses-stop-all').hidden = !list.some(function (s) { return s.running; });
    list.forEach(function (s) {
      var li = document.createElement('li');
      var info = document.createElement('div');
      var title = document.createElement('span');
      title.className = 'rep-title';
      title.textContent = s.name + ' ';
      var state = document.createElement('span');
      state.className = s.running ? 'state-running' : 'when';
      state.textContent = s.running ? 'running' : (s.exitCode === null || s.exitCode === undefined ? 'ended' : 'ended (' + s.exitCode + ')');
      title.appendChild(state);
      var meta = document.createElement('div');
      meta.className = 'when';
      meta.textContent = s.repo + ', ' + (MODES[s.mode] || s.mode) + (s.reports ? ', replies as reports' : '') + ', ' + when(s.startedAtMs);
      info.appendChild(title);
      info.appendChild(meta);
      li.appendChild(info);
      if (s.running) {
        var stop = document.createElement('button');
        stop.type = 'button';
        stop.className = 'quiet';
        stop.textContent = 'Stop';
        stop.addEventListener('click', function () { invoke('stop_session', { id: s.id }).then(refresh); });
        li.appendChild(stop);
      }
      ul.appendChild(li);
    });
  }

  function refresh() {
    if (window.location.hash !== '#sessions') return;
    invoke('list_sessions').then(render, function () {});
  }

  el('ses-start').addEventListener('click', function () {
    if (busy) return;
    var folder = el('ses-repo').value;
    if (!folder) return;
    busy = true;
    el('ses-start').disabled = true;
    say('Starting.');
    invoke('start_session', { folder: folder, mode: el('ses-mode').value, reports: el('ses-reports').checked }).then(function (s) {
      say('Started ' + s.name + (mac
        ? '. Open it in the Claude app. If it ends at once, run claude remote-control in a Terminal tab in that repo and answer its questions.'
        : '. Answer any prompt in its console, then open it in the Claude app.'));
    }, function (e) {
      say('Not started: ' + e + '.');
    }).then(function () {
      busy = false;
      el('ses-start').disabled = false;
      refresh();
    });
  });
  el('ses-stop-all').addEventListener('click', function () {
    invoke('stop_all_sessions').then(refresh);
  });
  window.addEventListener('hashchange', function () {
    if (window.location.hash === '#sessions') { loadRepos(); refresh(); }
  });
  setInterval(refresh, 3000);
  if (window.location.hash === '#sessions') { loadRepos(); refresh(); }
})();
