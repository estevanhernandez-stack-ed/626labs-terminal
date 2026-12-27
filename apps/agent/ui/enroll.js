// The enrollment part of the Status view. Text is set with textContent only:
// nothing from the Lab is ever read as HTML.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) {
    el('enroll-text').textContent = 'The Agent could not be reached from this window.';
    return;
  }

  function render(v) {
    var text = el('enroll-text'), code = el('enroll-code'), help = el('enroll-help');
    var start = el('enroll-start'), reset = el('enroll-reset');
    code.hidden = true; help.hidden = true; start.hidden = true; reset.hidden = true;
    start.textContent = 'Enroll this machine';
    // The wall's card already says that this machine is local.
    text.hidden = v.state === 'localOnly';
    switch (v.state) {
      case 'notEnrolled':
        text.textContent = 'This machine is not enrolled.';
        start.hidden = false;
        break;
      case 'starting':
        text.textContent = 'Asking the Lab for a code.';
        break;
      case 'waiting':
        text.textContent = 'Waiting for approval. The code expires at ' +
          new Date(v.expiresAt).toLocaleTimeString() + '.';
        code.textContent = v.code;
        code.hidden = false; help.hidden = false; reset.hidden = false;
        break;
      case 'enrolled':
        text.textContent = 'Enrolled as ' + v.name + '.';
        reset.hidden = false;
        break;
      case 'expired':
        text.textContent = 'The code expired before approval.';
        start.hidden = false;
        break;
      case 'failed':
        text.textContent = 'Enrollment failed: ' + v.reason + '.';
        start.hidden = false; reset.hidden = false;
        break;
      // The key is not known to be gone. "Try again" reads it once more and
      // writes nothing. Only a reset removes it.
      case 'keyUnread':
        text.textContent = 'This machine is enrolled, but ' + v.reason +
          '. Try again first: a reset removes the key for good.';
        start.textContent = 'Try again';
        start.hidden = false; reset.hidden = false;
        break;
      case 'localOnly':
        text.textContent = '';
        break;
    }
  }

  var CONNECTION = {
    stopped: 'Not connected to the Lab.',
    connecting: 'Connecting to the Lab.',
    connected: 'Connected to the Lab.',
    reconnecting: 'Reconnecting to the Lab.',
    revoked: 'This machine was revoked in the dashboard. Reset enrollment to enroll it again.'
  };

  function renderConnection(enrolled) {
    var line = el('conn-text');
    if (!enrolled) { line.hidden = true; return; }
    invoke('connection_status').then(function (c) {
      line.textContent = CONNECTION[c.state] || '';
      line.hidden = false;
    }, function () {});
  }

  function refresh() {
    invoke('enrollment_status').then(function (v) {
      render(v);
      renderConnection(v.state === 'enrolled');
    }, function () {});
  }

  el('enroll-start').addEventListener('click', function () {
    invoke('start_enrollment').then(render, function () {});
  });
  el('enroll-reset').addEventListener('click', function () {
    if (window.confirm('Reset enrollment? This removes the machine key from Credential Manager. To use this machine again, enroll it with a new code.')) {
      invoke('reset_enrollment').then(render, function () {});
    }
  });

  refresh();
  setInterval(refresh, 1000);
})();
