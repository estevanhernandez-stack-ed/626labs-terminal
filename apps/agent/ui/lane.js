// The lane part of the Status view: the first-run question, the wall (the lane
// and its switch), and how to repair a damaged lane file. Text is set with
// textContent only. A choice and a switch take a person's click: nothing is
// chosen for them, and no button here is ever given the focus.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;

  var LOCAL = 'This machine is local only. To connect it to the Lab, quit the Agent, remove lane.json from the Agent home and start it again.';
  var RESTART = 'Saved. Quit the Agent and start it again to connect this Mac to the Lab. Until then it is local only.';

  // The lane file was damaged at start: it has no switch, and LOCAL says what
  // to do.
  var damaged = false;

  function render(v) {
    el('lane-ask').hidden = v.state !== 'ask';
    var line = el('lane-text');
    line.textContent = damaged ? LOCAL : v.state === 'restart' ? RESTART : '';
    line.hidden = !line.textContent;
  }

  function renderWall(w) {
    el('wall').hidden = !w;
    if (!w) return;
    damaged = w.damaged;
    var ask = w.question;
    el('wall-state').textContent = w.state;
    var button = el('wall-switch');
    button.textContent = w.button || '';
    button.hidden = !w.button || !!ask;
    el('wall-ask').hidden = !ask;
    el('wall-caution').hidden = !(ask && ask.caution);
    el('wall-question').textContent = ask ? ask.text : '';
    el('wall-yes').textContent = ask ? ask.yes : '';
    var note = el('wall-note');
    note.textContent = w.note || '';
    note.hidden = !w.note;
  }

  function refresh() {
    invoke('wall_status')
      .then(renderWall)
      .then(function () { return invoke('lane_status'); })
      .then(render, function () {});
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

  function turn(click) {
    return function (event) {
      if (!event.isTrusted) return;
      invoke('switch_lane', { click: click }).then(refresh, function () {});
    };
  }

  el('lane-local').addEventListener('click', choose('local'));
  el('lane-lab').addEventListener('click', choose('lab'));
  el('wall-switch').addEventListener('click', turn('switch'));
  el('wall-yes').addEventListener('click', turn('yes'));
  el('wall-no').addEventListener('click', turn('no'));

  refresh();
  setInterval(refresh, 1000);
})();
