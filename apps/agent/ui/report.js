// The report window. The Agent turns the report's Markdown into HTML in
// Rust and cleans it through an allowlist (report.rs); this page only places
// that HTML. Title and sender are set with textContent.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;

  var KINDS = { oauth: 'connected app', agent: 'agent key' };
  var shown = '';

  function when(ms) {
    return new Date(ms).toLocaleString(undefined, {
      month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit'
    });
  }

  function render(r) {
    if (!r) {
      shown = '';
      el('report-title').textContent = 'No report open';
      el('report-meta').textContent = 'This report was deleted, or none is open. Reports in the tray lists the kept ones.';
      el('report-body').textContent = '';
      return;
    }
    if (r.id === shown) return;
    shown = r.id;
    document.title = '626 Labs Agent: ' + r.title;
    el('report-title').textContent = r.title;
    var from = r.senderName ? r.senderName + ' (' + (KINDS[r.senderKind] || 'unknown sender') + ')' : (KINDS[r.senderKind] || 'unknown sender');
    el('report-meta').textContent = 'From ' + from + ', ' + when(r.atMs) + '.';
    // Cleaned HTML from report.rs: no script, no links, no images, no
    // attributes beyond the allowlist. The CSP blocks script either way.
    el('report-body').innerHTML = r.html;
    window.scrollTo(0, 0);
  }

  function refresh() {
    invoke('current_report').then(render, function () {});
  }
  window.addEventListener('report-changed', refresh);
  window.addEventListener('focus', refresh);
  refresh();
})();
