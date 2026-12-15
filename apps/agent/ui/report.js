// The report window. The Agent turns the report's Markdown into HTML in
// Rust and cleans it through an allowlist (report.rs); this page only places
// that HTML and asks the bundled Mermaid to draw each diagram block. Title
// and sender are set with textContent.
(function () {
  var invoke = window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke;
  var el = function (id) { return document.getElementById(id); };
  if (!invoke) return;

  var KINDS = { oauth: 'connected app', agent: 'agent key', session: 'session on this machine' };
  var shown = '';
  // Report viewer spec: at most 20 diagrams a report, 50,000 characters each.
  var MAX_DIAGRAMS = 20;
  var MAX_TEXT = 50000;
  var drawn = 0;

  var mermaid = window.mermaid;
  if (mermaid) {
    // Strict: no click handlers, no links, output cleaned by Mermaid itself.
    // htmlLabels off: labels are SVG text, never HTML.
    mermaid.initialize({
      startOnLoad: false,
      securityLevel: 'strict',
      htmlLabels: false,
      flowchart: { htmlLabels: false },
      maxTextSize: MAX_TEXT,
      // No error diagram is drawn into the page; the source stays instead.
      suppressErrorRendering: true,
      theme: 'base',
      themeVariables: {
        darkMode: true,
        background: '#0f1f31',
        mainBkg: '#192e44',
        nodeBorder: '#17d4fa',
        clusterBkg: '#0f1f31',
        edgeLabelBackground: '#0f1f31',
        actorBkg: '#192e44',
        actorBorder: '#17d4fa',
        actorTextColor: '#ffffff',
        signalColor: '#a4aebd',
        signalTextColor: '#c4cdda',
        noteBkgColor: '#223a54',
        noteTextColor: '#ffffff',
        primaryColor: '#192e44',
        primaryBorderColor: '#17d4fa',
        primaryTextColor: '#ffffff',
        secondaryColor: '#223a54',
        tertiaryColor: '#192e44',
        lineColor: '#a4aebd',
        textColor: '#c4cdda',
        fontFamily: 'Segoe UI, system-ui, sans-serif'
      }
    });
  }

  // Strict mode stops click callbacks but still draws a `click ... "url"`
  // as a link. A report links to nothing: unwrap every <a> and drop every
  // href Mermaid wrote, keeping the words.
  var XLINK = 'http://www.w3.org/1999/xlink';
  function unlink(root) {
    // An <a> in the SVG carries the node's place (transform), so it becomes
    // a <g> with the same attributes, less the link ones.
    Array.prototype.slice.call(root.querySelectorAll('a')).forEach(function (a) {
      var g = document.createElementNS('http://www.w3.org/2000/svg', 'g');
      Array.prototype.slice.call(a.attributes).forEach(function (at) {
        var n = at.name.toLowerCase();
        if (n === 'href' || n === 'xlink:href' || n === 'target' || n.indexOf('on') === 0) return;
        g.setAttribute(at.name, at.value);
      });
      while (a.firstChild) g.appendChild(a.firstChild);
      a.parentNode.replaceChild(g, a);
    });
    Array.prototype.slice.call(root.querySelectorAll('*')).forEach(function (n) {
      n.removeAttribute('href');
      n.removeAttributeNS(XLINK, 'href');
      n.removeAttribute('onclick');
    });
  }

  // Nothing in a report navigates, even if a link slipped past both layers.
  document.addEventListener('click', function (e) {
    var t = e.target;
    while (t && t !== document) {
      if (t.tagName && t.tagName.toLowerCase() === 'a') {
        e.preventDefault();
        return;
      }
      t = t.parentNode;
    }
  }, true);

  function cannotDraw(pre, why) {
    var note = document.createElement('p');
    note.className = 'help';
    note.textContent = why;
    pre.parentNode.insertBefore(note, pre.nextSibling);
  }

  // Each pre.mermaid holds the escaped source (report.rs). Mermaid reads it
  // as text and returns an SVG; anything it cannot draw stays as source.
  function drawDiagrams(forId) {
    var blocks = Array.prototype.slice.call(document.querySelectorAll('#report-body pre.mermaid'));
    var chain = Promise.resolve();
    blocks.forEach(function (pre, i) {
      chain = chain.then(function () {
        if (shown !== forId) return;
        if (!mermaid) return cannotDraw(pre, 'This diagram could not be drawn.');
        if (i >= MAX_DIAGRAMS) return cannotDraw(pre, 'This diagram could not be drawn: a report holds at most 20.');
        var source = pre.textContent;
        if (source.length > MAX_TEXT) return cannotDraw(pre, 'This diagram could not be drawn: it is over 50,000 characters.');
        drawn += 1;
        var id = 'report-diagram-' + drawn;
        // Mermaid draws in a scratch element; one left by a failed draw goes.
        var tidy = function () {
          ['d' + id, id].forEach(function (x) {
            var left = document.getElementById(x);
            if (left && !el('report-body').contains(left)) left.parentNode.removeChild(left);
          });
        };
        return mermaid.render(id, source).then(function (out) {
          tidy();
          if (shown !== forId) return;
          var figure = document.createElement('div');
          figure.className = 'diagram';
          figure.innerHTML = out.svg;
          unlink(figure);
          pre.parentNode.replaceChild(figure, pre);
        }, function () {
          tidy();
          cannotDraw(pre, 'This diagram could not be drawn.');
        });
      });
    });
    return chain;
  }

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
    drawDiagrams(r.id);
  }

  function refresh() {
    invoke('current_report').then(render, function () {});
  }
  window.addEventListener('report-changed', refresh);
  window.addEventListener('focus', refresh);
  refresh();
})();
