// The lane part of the Status view: the first-run question, and the line of a
// local machine. Text is set with textContent only. A choice takes a person's
// click: nothing is chosen for them.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;

  var LOCAL = 'This machine is local only. To connect it to the Lab, quit the Agent, remove lane.json from the Agent home and start it again.';
  var RESTART = 'Saved. Quit the Agent and start it again to connect this Mac to the Lab. Until then it is local only.';

  function render(v) {
    el('lane-ask').hidden = v.state !== 'ask';
    var line = el('lane-text');
    line.textContent = v.state === 'local' ? LOCAL : v.state === 'restart' ? RESTART : '';
    line.hidden = !line.textContent;
  }

  function refresh() {
    invoke('lane_status').then(render, function () {});
  }

  function choose(choice) {
    return function (event) {
      if (!event.isTrusted) return;
      invoke('choose_lane', { choice: choice }).then(render, function (words) {
        el('lane-msg').textContent = String(words);
        el('lane-msg').hidden = false;
      });
    };
  }

  el('lane-local').addEventListener('click', choose('local'));
  el('lane-lab').addEventListener('click', choose('lab'));

  refresh();
  setInterval(refresh, 1000);
})();
