// The Question view. Two kinds of askUser wait here for up to 50 seconds
// (75 seconds from arrival once the person starts typing a free-text answer):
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
  // The countdown shows in the last 15 seconds.
  var COUNTDOWN_MS = 15000;
  // The token whose typing the Agent has heard about (once per question).
  var heldFor = null;
  // A free-text question closed while text sat in the box: keep the text
  // on screen, read-only, until the next question.
  var expired = false;

  // Says what happened to the answer for a few seconds, then the view goes
  // back to "No question is waiting." `ok` is false when the question had
  // already closed (answered elsewhere or timed out).
  function sent(ok, label) {
    expired = false;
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
    // Not on a Mac: the window comes to the front by itself there, and an
    // Enter meant for another app must never press a button.
    if (box.firstChild && !/^Mac/.test(navigator.platform)) box.firstChild.focus();
  }

  function countdown(q) {
    var c = el('question-countdown');
    var left = q && q.closesInMs;
    var show = typeof left === 'number' && left <= COUNTDOWN_MS;
    c.hidden = !show;
    if (show) c.textContent = 'Closing in ' + Math.max(0, Math.ceil(left / 1000)) + ' s.';
  }

  function render(q) {
    var open = !!q;
    var buttons = open && q.options && q.options.length > 0;
    if (!open && token !== null && !el('question-answer').hidden && el('question-answer').value.trim() !== '' && Date.now() >= sentUntil) {
      expired = true;
    }
    if (open) expired = false;
    var showSent = !open && Date.now() < sentUntil;
    el('question-sent').hidden = !showSent;
    el('question-none').hidden = open || showSent || expired;
    el('question-from').hidden = !open && !expired;
    el('question-text').hidden = !open && !expired;
    el('question-answer').hidden = (!open && !expired) || buttons;
    el('question-answer').readOnly = expired;
    el('question-send').hidden = !open || buttons;
    el('question-options').hidden = !buttons;
    el('question-expired').hidden = !expired;
    countdown(open && !buttons ? q : null);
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

  // The draft goes to the Agent at most once a second, so a question that
  // runs out of time keeps what was typed in its Missed entry.
  var draftTimer = null;
  el('question-answer').addEventListener('input', function () {
    if (token === null) return;
    if (heldFor !== token) {
      heldFor = token;
      invoke('question_typing', { token: token }).then(function () {}, function () {});
    }
    if (draftTimer) return;
    var t = token;
    draftTimer = setTimeout(function () {
      draftTimer = null;
      invoke('question_draft', { token: t, text: el('question-answer').value }).then(function () {}, function () {});
    }, 1000);
  });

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
