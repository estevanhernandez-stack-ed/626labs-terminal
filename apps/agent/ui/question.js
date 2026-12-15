// The Question view. Two kinds of askUser wait here for up to 50 seconds:
// free text (no options), and a question with buttons whose toast body was
// clicked. Text is set with textContent only; nothing from the Lab is read
// as HTML. A button answers with its index, never its text.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;
  var token = null;
  var sentUntil = 0;
  var SENT_MS = 4000;

  // Says what happened to the answer for a few seconds, then the view goes
  // back to "No question is waiting." `ok` is false when the question had
  // already closed (answered elsewhere or timed out).
  function sent(ok, label) {
    el('question-sent').textContent = !ok
      ? 'This question had already closed. Your answer was not sent.'
      : label ? 'Sent: ' + label + '.' : 'Answer sent.';
    sentUntil = Date.now() + SENT_MS;
    render(null);
  }

  function renderOptions(q) {
    var box = el('question-options');
    while (box.firstChild) box.removeChild(box.firstChild);
    q.options.forEach(function (label, index) {
      var b = document.createElement('button');
      b.type = 'button';
      b.textContent = label;
      b.addEventListener('click', function () {
        if (token !== q.token) return;
        invoke('choose_answer', { token: q.token, index: index })
          .then(function (ok) { sent(ok, label); }, function () { sent(false); });
      });
      box.appendChild(b);
    });
    if (box.firstChild) box.firstChild.focus();
  }

  function render(q) {
    var open = !!q;
    var buttons = open && q.options && q.options.length > 0;
    var showSent = !open && Date.now() < sentUntil;
    el('question-sent').hidden = !showSent;
    el('question-none').hidden = open || showSent;
    el('question-from').hidden = !open;
    el('question-text').hidden = !open;
    el('question-answer').hidden = !open || buttons;
    el('question-send').hidden = !open || buttons;
    el('question-options').hidden = !buttons;
    if (!open) { token = null; return; }
    if (q.token !== token) {
      token = q.token;
      el('question-from').textContent = q.title;
      el('question-text').textContent = q.question;
      if (buttons) {
        renderOptions(q);
      } else {
        el('question-answer').value = '';
        el('question-answer').focus();
      }
    }
  }

  el('question-send').addEventListener('click', function () {
    if (token === null) return;
    invoke('answer_question', { token: token, text: el('question-answer').value })
      .then(function (ok) { sent(ok); }, function () { sent(false); });
  });

  setInterval(function () {
    if (window.location.hash !== '#question') return;
    invoke('pending_question').then(render, function () {});
  }, 500);
})();
