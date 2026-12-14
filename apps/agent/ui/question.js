// The Question view: a free-text askUser waits here for up to 60 seconds.
// Text is set with textContent only; nothing from the Lab is read as HTML.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;
  var token = null;

  function render(q) {
    var open = !!q;
    el('question-none').hidden = open;
    ['question-from', 'question-text', 'question-answer', 'question-send'].forEach(function (id) {
      el(id).hidden = !open;
    });
    if (!open) { token = null; return; }
    if (q.token !== token) {
      token = q.token;
      el('question-from').textContent = q.title;
      el('question-text').textContent = q.question;
      el('question-answer').value = '';
      el('question-answer').focus();
    }
  }

  el('question-send').addEventListener('click', function () {
    if (token === null) return;
    invoke('answer_question', { token: token, text: el('question-answer').value })
      .then(function () { render(null); }, function () {});
  });

  setInterval(function () {
    if (window.location.hash !== '#question') return;
    invoke('pending_question').then(render, function () {});
  }, 500);
})();
