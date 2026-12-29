// The update question of the Status view. It shows after a person clicks the
// menu's update item while Terminal 626 is on air (updater.rs). The install
// takes a person's click, and no button here is ever given the focus. Text is
// set with textContent only.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;

  function render(question) {
    el('update-ask').hidden = !question;
    el('update-question').textContent = question || '';
  }

  function refresh() {
    invoke('update_question').then(render, function () {});
  }

  function answer(yes) {
    return function (event) {
      if (!event.isTrusted) return;
      invoke('answer_update', { yes: yes }).then(refresh, function () {});
    };
  }

  el('update-yes').addEventListener('click', answer(true));
  el('update-no').addEventListener('click', answer(false));

  refresh();
  setInterval(refresh, 1000);
})();
