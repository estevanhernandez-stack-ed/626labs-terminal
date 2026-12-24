// The smoke run of a debug build (src/smoke.rs). No tool can drive a
// WKWebView from outside, so the window drives itself: one fixed scenario,
// and its steps go back to Rust, which writes them to a file and exits.
// Rust says at start whether to run. In every other run, and always in a
// release build, the answer is null and this script does nothing more.
(function () {
  "use strict";

  var SCENARIO = "v1";
  var WHOLE_MS = 45000;
  var MAX_ERRORS = 20;
  var MAX_TEXT = 300;
  // What the shell is told to print, and the line that proves it did. The
  // typed line holds "smoke-%s", so only the output can match.
  var TYPED = "printf 'smoke-%s\\n' 626\r";
  var WANTED = "smoke-626";
  // The bundled faces, by family: how many files each one has (style.css).
  var FACES = { "JetBrains Mono": 4, "Styled Letters": 1 };

  var invoke = window.__TAURI__.core.invoke;
  var page = null; // what main.js gives: its tabs and its own functions
  var steps = [];
  var errors = [];
  var sent = false;

  function noted(text) {
    if (errors.length < MAX_ERRORS) errors.push(String(text).slice(0, MAX_TEXT));
  }
  // This script is the first one of the page, so it hears an error in any
  // other. It listens before Rust has answered, and stops if the answer is
  // that there is no smoke run.
  function onError(e) {
    var file = e.target && (e.target.src || e.target.href);
    if (e.message) noted(e.message + " at " + e.filename + ":" + e.lineno);
    else if (file) noted("did not load: " + file);
  }
  function onRejected(e) {
    noted("unhandled rejection: " + e.reason);
  }
  function onRefused(e) {
    noted("the content policy refused " + e.violatedDirective + ": " + e.blockedURI);
  }
  function listen(on) {
    var call = on ? "addEventListener" : "removeEventListener";
    window[call]("error", onError, true);
    window[call]("unhandledrejection", onRejected);
    document[call]("securitypolicyviolation", onRefused);
  }
  listen(true);

  // The first value of `read` that is not false, or null after `ms`.
  function until(read, ms) {
    var end = Date.now() + ms;
    return new Promise(function (done, failed) {
      (function look() {
        var got;
        try {
          got = read();
        } catch (e) {
          failed(e);
          return;
        }
        if (got) done(got);
        else if (Date.now() >= end) done(null);
        else setTimeout(look, 50);
      })();
    });
  }

  function pause(ms) {
    return new Promise(function (go) {
      setTimeout(go, ms);
    });
  }

  // A tab has its shell and knows its console host.
  function ready(tab) {
    return !!tab && tab.id !== null && tab.hostWord !== null && !tab.closed && !tab.exited;
  }

  function rows(term) {
    var buf = term.buffer.active;
    var all = [];
    for (var y = 0; y < buf.length; y++) {
      var row = buf.getLine(y);
      if (row) all.push(row.translateToString(true));
    }
    return all;
  }

  // The last lines a person would see, for a step that failed.
  function tail(term) {
    var all = rows(term);
    while (all.length && all[all.length - 1] === "") all.pop();
    return JSON.stringify(all.slice(-5));
  }

  function passed(detail) {
    return { ok: true, detail: detail };
  }

  function failed(detail) {
    return { ok: false, detail: detail };
  }

  // One step: `run` gives its result or a promise of it. A throw fails the
  // step and the next one still runs.
  function step(name, run) {
    return new Promise(function (done) {
      done(run());
    })
      .catch(function (e) {
        return failed("threw: " + e);
      })
      .then(function (r) {
        steps.push({ name: name, ok: r.ok === true, detail: String(r.detail) });
      });
  }

  // The proof is what loadFaces got back: one list of faces for each of its
  // requests. The status in document.fonts proves nothing in WKWebView,
  // which builds the faces again, as unloaded, each time the page adds a
  // style sheet (xterm.js adds some when a tab opens).
  function facesStep() {
    if (!page) return failed("the page's script did not start");
    return Promise.race([page.faces, pause(10000)]).then(function (came) {
      if (!came) return failed("loadFaces gave no face in 10 s");
      var seen = {};
      var loaded = {};
      Object.keys(FACES).forEach(function (name) {
        loaded[name] = 0;
      });
      came.forEach(function (list) {
        (list || []).forEach(function (face) {
          var name = face.family.replace(/["']/g, "");
          var one = name + " " + face.weight + " " + face.style;
          if (!(name in loaded) || seen[one] || face.status === "error") return;
          seen[one] = true;
          loaded[name] += 1;
        });
      });
      var said = Object.keys(FACES)
        .map(function (name) {
          return name + " " + loaded[name] + " of " + FACES[name];
        })
        .join(", ");
      var all = Object.keys(FACES).every(function (name) {
        return loaded[name] === FACES[name];
      });
      return all ? passed(said) : failed(said);
    });
  }

  // Both renderers draw, so both pass. The answer says which one did.
  function rendererStep(tab) {
    if (tab.gpu) return passed("webgl");
    var gl = document.createElement("canvas").getContext("webgl2");
    return passed(gl ? "dom (WebGL2 starts, but the renderer did not)" : "dom (no WebGL2)");
  }

  function hostStep(tab) {
    return tab.hostWord === "unix" ? passed(tab.hostWord) : failed(String(tab.hostWord));
  }

  // The text goes in by xterm's own input, so it takes the way of a key
  // press: the tab's onData handler, then pty_write.
  function echoStep(tab) {
    var term = tab.term;
    var began = 0;
    // The prompt first, so the line is typed at a shell that reads.
    return until(function () {
      return rows(term).some(function (l) {
        return l.trim() !== "";
      });
    }, 5000)
      .then(function () {
        began = Date.now();
        term.input(TYPED, true);
        return until(function () {
          return rows(term).some(function (l) {
            return l.trim() === WANTED;
          });
        }, 10000);
      })
      .then(function (found) {
        var screen = term.element.querySelector(".xterm-screen");
        var size =
          term.cols + "x" + term.rows + " cells of " +
          Math.round(screen.offsetWidth / term.cols) + "x" + Math.round(screen.offsetHeight / term.rows) + " px";
        if (!found) return failed("no line " + WANTED + " in 10 s at " + size + ". Last lines: " + tail(term));
        return passed("read " + WANTED + " in " + (Date.now() - began) + " ms at " + size);
      });
  }

  // A second tab by the + button's function, closed by the x's function.
  function secondTabStep() {
    var second = page.newTab();
    return until(function () {
      return ready(second);
    }, 10000).then(function (up) {
      var open = page.tabs().length;
      var said = up ? "" : "no shell in 10 s. Last lines: " + tail(second.term);
      page.closeTab(second);
      var gone = second.closed && page.tabs().indexOf(second) === -1;
      if (!up) return failed(said);
      if (open !== 2 || !gone) return failed(open + " tabs open, then closed: " + gone);
      return passed("opened, got a shell, closed");
    });
  }

  function countStep() {
    var n = page.tabs().length;
    return n === 1 ? passed("1") : failed(String(n));
  }

  function send() {
    if (sent) return;
    sent = true;
    invoke("smoke_report", { steps: steps, errors: errors });
  }

  function scenario() {
    var first = null;
    // The steps that need the first tab fail when it never came.
    function onFirst(run) {
      return function () {
        return first ? run(first) : failed("the first tab got no shell");
      };
    }
    return until(function () {
      return page && ready(page.tabs()[0]);
    }, 15000)
      .then(function (up) {
        first = up ? page.tabs()[0] : null;
        return step("faces", facesStep);
      })
      .then(function () {
        return step("renderer", onFirst(rendererStep));
      })
      .then(function () {
        return step("host", onFirst(hostStep));
      })
      .then(function () {
        return step("echo", onFirst(echoStep));
      })
      .then(function () {
        return step("second-tab", onFirst(secondTabStep));
      })
      .then(function () {
        return step("tab-count", onFirst(countStep));
      })
      .then(function () {
        // What the last step set off has time to fail aloud.
        return pause(500);
      });
  }

  function run() {
    var said = console.error;
    console.error = function () {
      noted("console.error: " + Array.prototype.join.call(arguments, " "));
      said.apply(console, arguments);
    };
    setTimeout(function () {
      steps.push({ name: "time", ok: false, detail: "the scenario did not end in 45 s" });
      send();
    }, WHOLE_MS);
    scenario().then(send);
  }

  invoke("smoke_scenario").then(
    function (answer) {
      if (answer !== SCENARIO) {
        listen(false);
        errors = [];
        return;
      }
      run();
    },
    function () {
      listen(false);
    }
  );

  // main.js calls this once, with its tabs and its own functions.
  window.Smoke = {
    page: function (given) {
      page = given;
    },
  };
})();
