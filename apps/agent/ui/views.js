// Shows the section named by the URL hash (#status or #settings).
// External file: the window's CSP (default-src 'self') blocks inline script.
(function () {
  function show() {
    var want = window.location.hash.replace('#', '') || 'status';
    var views = document.querySelectorAll('[data-view]');
    var found = false;
    views.forEach(function (v) {
      if (v.id === want) found = true;
    });
    views.forEach(function (v) {
      v.hidden = found ? v.id !== want : v.id !== 'status';
    });
  }
  window.addEventListener('hashchange', show);
  show();
})();
