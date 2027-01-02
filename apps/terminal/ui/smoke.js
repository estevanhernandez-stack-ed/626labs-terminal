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
        steps.push({ name: name, ok: r.ok === true, skipped: r.skipped === true, detail: String(r.detail) });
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

  // The folder that the tab's shell is in, links resolved, and the name the
  // tab shows. The shell is asked the way echoStep types. The typed line
  // holds "dir-%s", so only the output can match.
  function folderOf(tab) {
    var term = tab.term;
    var start = "dir-626=";
    function answer() {
      var found = rows(term).filter(function (l) {
        return l.indexOf(start) === 0;
      })[0];
      return found ? found.slice(start.length).trim() : null;
    }
    return until(function () {
      return rows(term).some(function (l) {
        return l.trim() !== "";
      });
    }, 5000)
      .then(function () {
        term.input("printf 'dir-%s=%s\\n' 626 \"$(pwd -P)\"\r", true);
        return until(answer, 10000);
      })
      .then(function (folder) {
        if (!folder) return failed("the shell named no folder in 10 s. Last lines: " + tail(term));
        return passed("folder " + folder + ", title " + tab.titleEl.textContent);
      });
  }

  // The tab that a second launch with --dir opens. The script starts that
  // launch when Rust says that the window waits, and it compares the folder.
  function secondLaunchStep() {
    return invoke("smoke_second").then(function (asked) {
      if (!asked) return skipped("no second launch in this run");
      return until(function () {
        var tab = page.tabs()[1];
        return ready(tab) && tab;
      }, 15000).then(function (tab) {
        return tab ? folderOf(tab) : failed("no tab arrived in 15 s");
      });
    });
  }

  // ---- What macOS asks the app to open (opened.rs).

  // The tab that was not there before, once it has its shell.
  function newSince(before) {
    return until(function () {
      var tab = page.tabs().filter(function (t) {
        return before.indexOf(t) === -1;
      })[0];
      return ready(tab) && tab;
    }, 15000);
  }

  // A fixed address goes to the function that an open event calls.
  function openStep(which) {
    if (!window.Keys.isMac()) return skipped("macOS alone has open events");
    var before = page.tabs().slice();
    return invoke("smoke_open", { which: which }).then(function (folder) {
      if (!folder) return skipped("the script's folder is not there");
      return newSince(before).then(function (tab) {
        if (!tab) return failed("no tab arrived in 15 s");
        if (tab.folder !== folder) return failed("the tab is not in the folder that was asked for");
        return folderOf(tab).then(function (said) {
          if (which !== "md" || !said.ok) return said;
          return showing(tab, "second.md").then(function (shown) {
            return shown
              ? passed(said.detail + ", panel second.md")
              : failed("the panel did not show second.md");
          });
        });
      });
    });
  }

  // A real open event, which the script sends with `open -g`.
  function openEventStep() {
    if (!window.Keys.isMac()) return skipped("macOS alone has open events");
    var before = page.tabs().slice();
    return invoke("smoke_event").then(function (asked) {
      if (!asked) return skipped("no real open in this run: it needs --bundle");
      return newSince(before).then(function (tab) {
        if (!tab) return failed("no tab arrived from the open event in 15 s");
        if (lastPart(tab.folder) !== "event-626") return failed("the new tab is in another folder");
        return folderOf(tab);
      });
    });
  }

  function lastPart(folder) {
    return folder.split("/").filter(Boolean).pop();
  }

  // ---- The Markdown panel. The script writes smoke.md and second.md in the
  // first tab's folder; a run without the script has neither.

  var noDocs = null; // why the panel's steps are skipped

  // The panel's status line, when it says that something went wrong.
  function said(doc) {
    return doc.status.hidden ? "" : doc.status.textContent;
  }

  // The panel shows the file `name`, or says why not.
  function showing(tab, name) {
    return until(function () {
      return (tab.doc.view && tab.doc.view.name === name) || said(tab.doc);
    }, 10000).then(function () {
      return !!tab.doc.view && tab.doc.view.name === name;
    });
  }

  // Opens smoke.md the way the MD button's result arrives, by a path that is
  // relative to the tab's folder.
  function mdOpenStep(tab) {
    window.DocPanel.open(tab, "smoke.md", tab.folder || null);
    return showing(tab, "smoke.md").then(function (shown) {
      if (!shown) {
        var why = said(tab.doc);
        if (why === "That file does not exist.") {
          noDocs = "no smoke.md in the tab's folder";
          return skipped(noDocs);
        }
        return failed("smoke.md did not open: " + why);
      }
      var heading = tab.doc.body.querySelector("h1");
      return heading ? passed("heading " + heading.textContent) : failed("no heading");
    });
  }

  function fileLink(tab) {
    return tab.doc.body.querySelector("a.file[data-file]");
  }

  function mdLinkStep(tab) {
    var a = fileLink(tab);
    var target = a ? a.getAttribute("data-file") : null;
    return target === "second.md" ? passed("data-file " + target) : failed("data-file " + target);
  }

  // The block is drawn after the text shows: an svg, or the panel's note.
  function mdDiagramStep(tab) {
    var body = tab.doc.body;
    return until(function () {
      return body.querySelector(".diagram svg, .diagram-note");
    }, 15000).then(function () {
      if (body.querySelector(".diagram svg")) return passed("an svg is in the panel");
      var note = body.querySelector(".diagram-note");
      var detail = body.querySelector(".diagram-detail");
      return failed(note ? note.textContent + " " + (detail ? detail.textContent : "") : "no svg and no note in 15 s");
    });
  }

  // The links that paths.js gives for one buffer row (from 0).
  function linksOf(tab, y) {
    return new Promise(function (done) {
      tab.pathLinks.provideLinks(y + 1, function (links) {
        done(links || []);
      });
    });
  }

  // The shell prints two paths. The path finder is asked for those lines,
  // and a Cmd+click (Ctrl+click) on the second one opens it from the panel's
  // other file.
  function mdPathStep(tab) {
    var term = tab.term;
    var wanted = ["docs-none.md", "./smoke.md"];
    function row(text) {
      return rows(term)
        .map(function (l) {
          return l.trim();
        })
        .lastIndexOf(text);
    }
    term.input("printf '%s\\n' docs-none.md ./smoke.md\r", true);
    return until(function () {
      return row(wanted[0]) !== -1 && row(wanted[1]) !== -1;
    }, 10000).then(function (came) {
      if (!came) return failed("the two lines did not come. Last lines: " + tail(term));
      return Promise.all(
        wanted.map(function (text) {
          return linksOf(tab, row(text));
        })
      ).then(function (found) {
        var links = found[0].concat(found[1]);
        var marked = links.map(function (l) {
          return l.text;
        });
        var note = "marked " + marked.join(" and ");
        var mine = found[1].filter(function (l) {
          return l.text === wanted[1];
        })[0];
        if (!mine) return failed(note);
        var a = fileLink(tab);
        if (a) a.click();
        return showing(tab, "second.md").then(function (second) {
          if (!second) return failed(note + ", the link to second.md did not open: " + said(tab.doc));
          mine.activate(
            { type: "mouseup", ctrlKey: !window.Keys.isMac(), metaKey: window.Keys.isMac() },
            mine.text
          );
          return showing(tab, "smoke.md").then(function (back) {
            if (!back) return failed(note + ", its click did not open it: " + said(tab.doc));
            return passed(note + "; the file link opened second.md, a click on " + mine.text + " opened smoke.md");
          });
        });
      });
    });
  }

  // ---- Save, `mdv` and Quote to tab, in the first tab. For a Unix shell.

  // The new text of smoke.md. Its last line would make a file if a shell ran
  // it (smoke_marker looks for that file).
  var EDITED = "# Saved 626\n\ntouch quote-ran\n";
  var LINE = "touch quote-ran";

  function unixDocs(run) {
    return function (tab) {
      if (!window.Keys.isMac()) return skipped("for macOS");
      return noDocs ? skipped(noDocs) : run(tab);
    };
  }

  // The Edit button, the editor's own setValue, a close of the window (it
  // must be held and asked about), the Save button, the file on disk.
  function editSaveStep(tab) {
    var doc = tab.doc;
    function find(sel) {
      return doc.el.querySelector(sel);
    }
    function editor() {
      var box = find(".doc-edit-code .CodeMirror");
      return doc.edit.active() && box && box.CodeMirror;
    }
    function asked() {
      var ask = find(".doc-edit-ask");
      return !ask.hidden && ask.querySelector(".doc-edit-ask-text").textContent === "This file has unsaved text.";
    }
    function status() {
      return find(".doc-edit-status").textContent;
    }
    doc.editBtn.click();
    return until(editor, 10000).then(function (cm) {
      if (!cm) return failed("no editor: " + said(doc));
      cm.setValue(EDITED);
      if (!doc.edit.unsaved()) return failed("the new text does not count as unsaved");
      return invoke("smoke_close")
        .then(function () {
          return until(asked, 5000);
        })
        .then(function (held) {
          if (!held) return failed("a close of the window did not ask about the unsaved text");
          var cancel = [].filter.call(find(".doc-edit-ask").querySelectorAll("button"), function (b) {
            return b.textContent === "Cancel";
          })[0];
          cancel.click();
          find(".doc-edit-bar .doc-edit-save").click();
          return until(function () {
            return !doc.edit.unsaved() && status() === "Saved.";
          }, 10000).then(function (saved) {
            if (!saved) return failed("no save: " + status());
            return invoke("smoke_disk").then(function (disk) {
              doc.editBtn.click();
              if (disk !== EDITED) return failed("on disk " + JSON.stringify(disk));
              return until(function () {
                return !doc.editing && doc.body.textContent.indexOf(LINE) !== -1;
              }, 10000).then(function (back) {
                if (!back) return failed("the panel did not show the saved text");
                return passed("disk holds the new text " + JSON.stringify(disk) + "; a close was held and asked first");
              });
            });
          });
        });
    });
  }

  // `mdv` typed in the shell: the script on PATH, its two variables and the
  // second launch with --md and --tab.
  function mdvStep(tab) {
    if (tab.doc.view.name !== "smoke.md") return failed("the panel shows " + tab.doc.view.name);
    tab.term.input("mdv second.md\r", true);
    return showing(tab, "second.md").then(function (shown) {
      if (!shown) return failed("second.md did not show. " + said(tab.doc) + " Last lines: " + tail(tab.term));
      return passed("mdv showed second.md in the first tab's panel");
    });
  }

  // The buffer's lines from the last prompt on, wrapped rows joined.
  function inputLine(term) {
    var buf = term.buffer.active;
    var all = [];
    for (var y = 0; y < buf.length; y++) {
      var row = buf.getLine(y);
      if (!row) continue;
      if (row.isWrapped && all.length) all[all.length - 1] += row.translateToString(true);
      else all.push(row.translateToString(true));
    }
    while (all.length && all[all.length - 1] === "") all.pop();
    var at = -1;
    all.forEach(function (l, i) {
      if (l.indexOf("smoke$") === 0) at = i;
    });
    if (at === -1) return "";
    return [all[at].slice("smoke$".length).replace(/^ /, "")].concat(all.slice(at + 1)).join("\n");
  }

  // The fixed line is selected in the panel, then the Quote button and the
  // "Quote to tab" button. Then Enter, as a person would press it.
  function quoteStep(tab) {
    var term = tab.term;
    var doc = tab.doc;
    window.DocPanel.open(tab, "smoke.md", tab.folder || null);
    function atPrompt() {
      return inputLine(term) === "";
    }
    return showing(tab, "smoke.md")
      .then(function (shown) {
        return shown && until(atPrompt, 5000);
      })
      .then(function (ready) {
        if (!ready) return failed("no empty prompt with smoke.md on show. Last lines: " + tail(term));
        var line = [].filter.call(doc.body.querySelectorAll("p"), function (p) {
          return p.textContent === LINE;
        })[0];
        if (!line) return failed("no line " + LINE + " in the panel");
        var range = document.createRange();
        range.selectNodeContents(line);
        window.getSelection().removeAllRanges();
        window.getSelection().addRange(range);
        doc.quoteBtn.click();
        var send = doc.el.querySelector(".doc-quotes-send");
        if (!send) return failed("no quote in the list: " + said(doc));
        send.click();
        return until(function () {
          return inputLine(term).indexOf(LINE) !== -1;
        }, 10000).then(function (came) {
          if (!came) return failed("the quote did not come. Last lines: " + tail(term));
          return pause(500).then(function () {
            var got = inputLine(term);
            return invoke("smoke_marker").then(function (ran) {
              if (ran || got.indexOf("| ") !== 0) return failed("ran: " + ran + ", line " + JSON.stringify(got));
              term.input("\r", true);
              term.input("printf 'quote-%s\\n' 626\r", true);
              return until(function () {
                return rows(term).some(function (l) {
                  return l.trim() === "quote-626";
                });
              }, 10000).then(function (done) {
                if (!done) return failed("the shell did not come back. Last lines: " + tail(term));
                return invoke("smoke_marker").then(function (after) {
                  if (after) return failed("Enter ran the quoted line");
                  return passed("nothing ran, also after Enter; the input line held " + JSON.stringify(got));
                });
              });
            });
          });
        });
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

  // ---- An approval tab (approval.rs). Rust stands in for the Agent with
  // one request for a fixed line (smoke_mac.rs). No step approves it, and no
  // command of the run can: what an approval writes is proven on a real pty.

  var REQUEST_LINE = "printf 'approve-%s\\n' 626";
  // The output of that line, and the start of the line itself: neither may
  // show in its tab.
  var NEVER = "approve-";
  var asked = null; // the request's tab

  function clean(tab) {
    return rows(tab.term).join("\n").indexOf(NEVER) === -1;
  }

  // The bar is there with the line and the folder, the shell is at its prompt
  // with nothing typed, and no button has the focus.
  function approvalBarStep() {
    if (!window.Keys.isMac()) return skipped("for macOS");
    var before = page.tabs().slice();
    return invoke("smoke_propose").then(function (folder) {
      return newSince(before).then(function (tab) {
        if (!tab || !tab.bar) return failed("no approval tab in 15 s");
        asked = tab;
        var term = tab.term;
        return until(function () {
          return rows(term).some(function (l) {
            return l.indexOf("smoke$") === 0;
          });
        }, 10000)
          .then(function (prompt) {
            return prompt && pause(500).then(function () {
              return true;
            });
          })
          .then(function (prompt) {
            if (!prompt) return failed("no prompt. Last lines: " + tail(term));
            return invoke("smoke_request").then(function (request) {
              var bar = tab.bar.el;
              var line = bar.querySelector(".ap-cmd").textContent;
              var where = bar.querySelector(".ap-where").textContent;
              var buttons = tab.bar.buttons.map(function (b) {
                return b.textContent;
              });
              if (line !== REQUEST_LINE) return failed("the bar shows " + JSON.stringify(line));
              if (where !== "in " + folder) return failed("the bar names " + JSON.stringify(where));
              if (buttons.join() !== "Approve once,Deny") return failed("buttons " + buttons);
              if (request.state !== "proposed") return failed("state " + request.state);
              if (request.shell !== "zsh" && request.shell !== "bash") return failed("shell " + request.shell);
              if (!clean(tab)) return failed("the tab holds the line. Last lines: " + tail(term));
              if (document.activeElement !== bar) return failed("the focus is not on the bar");
              if (bar.querySelector("[autofocus]")) return failed("a button has autofocus");
              return passed(
                "bar shows " + line + " in the first tab's folder; shell " + request.shell +
                  "; nothing of it in the tab; the focus is on the bar, not on a button"
              );
            });
          });
      });
    });
  }

  // A script's click and keys on the bar. A trusted click would disable the
  // buttons and say that no Agent is connected, so this sees a lost guard.
  function approvalScriptedClickStep() {
    if (!window.Keys.isMac()) return skipped("for macOS");
    if (!asked) return failed("no approval tab");
    var bar = asked.bar;
    var approve = bar.buttons[0];
    approve.click();
    approve.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    ["Enter", " "].forEach(function (key) {
      [bar.el, approve].forEach(function (on) {
        on.dispatchEvent(new KeyboardEvent("keydown", { key: key, bubbles: true }));
        on.dispatchEvent(new KeyboardEvent("keyup", { key: key, bubbles: true }));
      });
    });
    return pause(500).then(function () {
      return invoke("smoke_request").then(function (request) {
        var off = bar.buttons.filter(function (b) {
          return b.disabled;
        }).length;
        var status = bar.statusEl.textContent;
        if (request.state !== "proposed" || off || status !== "") {
          return failed("state " + request.state + ", " + off + " buttons off, status " + JSON.stringify(status));
        }
        if (!clean(asked)) return failed("the tab holds the line. Last lines: " + tail(asked.term));
        return passed("click() and sent events did nothing: still proposed, buttons on, nothing in the tab");
      });
    });
  }

  // The Agent takes the request back: the bar ends and the tab closes by
  // itself, as on Windows. The tab is read until then.
  function approvalWithdrawStep() {
    if (!window.Keys.isMac()) return skipped("for macOS");
    if (!asked) return failed("no approval tab");
    var tab = asked;
    var bar = tab.bar;
    var seen = false;
    var last = "";
    return invoke("smoke_withdraw").then(function () {
      return until(function () {
        return bar.state === "withdrawn";
      }, 5000).then(function (ended) {
        if (!ended) return failed("the bar did not end: " + bar.state);
        var said = bar.statusEl.textContent;
        var hidden = bar.buttonsEl.hidden;
        return until(function () {
          if (!tab.closed) {
            seen = seen || !clean(tab);
            last = bar.statusEl.textContent;
          }
          return tab.closed;
        }, 12000).then(function (closed) {
          return invoke("smoke_request").then(function (request) {
            if (!closed) return failed("the tab did not close: " + last);
            if (!hidden || request.state !== "withdrawn" || seen) {
              return failed("buttons hidden " + hidden + ", state " + request.state + ", line seen " + seen);
            }
            return passed(
              "bar said " + said + "; its buttons went; the tab closed by itself; nothing of the line was ever in it"
            );
          });
        });
      });
    });
  }

  // ---- A result tab (shell_report/unix.rs). No request and no approval:
  // the window types one harmless line itself and reads what the marks gave.
  // The line prints a mark with no nonce and one with another nonce first.
  var FORGED =
    "printf '\\033]6262;D;;9\\007\\033]6262;D;%032d;9\\007' 0; printf 'result-%s\\n' 626\r";

  function resultStep() {
    if (!window.Keys.isMac()) return skipped("for macOS");
    return invoke("smoke_result_tab").then(function (made) {
      var tab = page.newTab(made.folder, { adopt: made.id, nonce: made.nonce, host: made.host });
      var term = tab.term;
      return until(function () {
        return rows(term).some(function (l) {
          return l.indexOf("smoke$") === 0;
        });
      }, 10000)
        .then(function (prompt) {
          if (!prompt) return null;
          return invoke("pty_write", { id: tab.id, data: FORGED }).then(function () {
            return until(function () {
              return tab.result;
            }, 10000);
          });
        })
        .then(function (result) {
          var last = tail(term);
          page.closeTab(tab);
          if (!result) return failed("no result. Last lines: " + last);
          var output = result.output.trim();
          if (result.exitCode !== 0 || output !== "result-626") {
            return failed("exit " + result.exitCode + ", output " + JSON.stringify(output));
          }
          return passed("exit 0, output result-626; the forged marks did nothing");
        });
    });
  }

  // ---- A closed Claude tab (resume.rs). Rust puts one in the list in
  // memory. No step resumes it: that takes a person's click.

  function resumeListStep() {
    if (!window.Keys.isMac()) return skipped("for macOS");
    return invoke("smoke_closed_session").then(function (folder) {
      var button = document.getElementById("closed-tabs");
      var list = document.getElementById("closed-list");
      function row() {
        return list.querySelector(".closed-row");
      }
      page.refreshClosed();
      return until(row, 5000).then(function (came) {
        if (!came) return failed("no entry in the list");
        button.click();
        var name = row().querySelector(".closed-name").textContent;
        var meta = row().querySelector(".closed-meta").textContent;
        var resume = row().querySelector("button");
        var said = row().textContent + button.textContent;
        var folderName = lastPart(folder);
        if (name !== "Smoke session" || meta.indexOf(folderName + " ") !== 0) {
          return failed("the entry shows " + JSON.stringify(name) + ", " + JSON.stringify(meta));
        }
        if (said.indexOf("/") !== -1) return failed("the entry shows a path: " + said);
        if (resume.textContent !== "Resume") return failed("the button says " + resume.textContent);
        var tabs = page.tabs().length;
        resume.click();
        resume.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
        return pause(1500).then(function () {
          var after = page.tabs().length;
          var kept = !!row() && row().contains(resume) && !resume.disabled;
          button.click();
          // Takes the entry out again, for the steps that follow.
          row().querySelector(".closed-forget").click();
          if (after !== tabs) return failed("a scripted click opened a tab");
          if (!kept) return failed("the entry went, or its button is off");
          return passed(
            "Smoke session in " + folderName + ", no path; a scripted click opened no tab and kept the entry"
          );
        });
      });
    });
  }

  // ---- The window's keys (keys.js).

  // One row: the event's type, its modifiers (c Ctrl, s Shift, a Alt,
  // m Cmd or Win), its key, and the action. The Windows rows are the
  // bindings as they were before keys.js, the odd ones too: a tab key does
  // not look at the Win key, and neither does Alt+Left.
  var KEYS = {
    windows: [
      "keydown cs T new", "keydown cs W close", "keydown c Tab next", "keydown cs Tab prev",
      "keydown c v paste", "keydown cs C copy", "keydown c c copy-or-interrupt",
      "keydown cs M panel", "keydown c s save", "keydown c S save",
      "keydown cs B broadcast", "keydown cs S stage", "keydown cs s stage", "keydown csa S -",
      "keydown cs N window", "keydown cs n window", "keydown c n -", "keydown csa N -", "keydown csm N -",
      "keydown cs G changes", "keydown cs g changes", "keydown c g -", "keydown csa G -", "keydown csm G -", "keydown cs A needs", "keydown cs a needs", "keydown c a -", "keydown csa A -", "keydown csm A -",
      "keydown cs D desk", "keydown cs d desk", "keydown c d -", "keydown csa D -", "keydown csm D -",
      "keydown a ArrowLeft back", "keydown a ArrowRight forward",
      "keydown csm T new", "keydown cm Tab next", "keydown am ArrowLeft back",
      "keydown ca T -", "keydown ca v -", "keydown ca Tab -", "keydown cs V -", "keydown cm v -",
      "keydown cm c -", "keydown c t -", "keydown c w -", "keydown c m -",
      "keydown as ArrowLeft -", "keydown ca ArrowLeft -", "keydown m t -", "keydown m c -",
      "keydown m v -", "keydown - Tab -", "keyup c v -", "keypress c c -",
      "mouseup c - open-path", "mouseup cs - open-path", "mouseup m - -", "mouseup - - -",
      "keydown - Enter -", "keydown c Enter -", "keydown m Enter -",
    ],
    macos: [
      "keydown m t new", "keydown m w close", "keydown c Tab next", "keydown cs Tab prev",
      "keydown ms ] next", "keydown ms } next", "keydown ms [ prev", "keydown ms { prev",
      "keydown m c copy", "keydown m v paste", "keydown ms m panel", "keydown ms M panel",
      "keydown m s save", "keydown m [ back", "keydown m ] forward",
      "keydown ms b broadcast", "keydown ms s stage", "keydown ms S stage", "keydown cs S -",
      "keydown m n window", "keydown ms N -", "keydown cs N -", "keydown mc n -", "keydown ma n -",
      "keydown ms g changes", "keydown ms G changes", "keydown m g -", "keydown cs G -", "keydown msc g -", "keydown msa g -", "keydown ms a needs", "keydown ms A needs", "keydown m a -", "keydown cs A -", "keydown msc a -", "keydown msa a -",
      "keydown ms d desk", "keydown ms D desk", "keydown m d -", "keydown cs D -", "keydown msc d -", "keydown msa d -",
      "keydown c c -", "keydown c v -", "keydown cs C -", "keydown cs T -", "keydown cs W -",
      "keydown cs M -", "keydown c s -", "keydown a ArrowLeft -", "keydown a c -",
      "keydown ma c -", "keydown mc c -", "keydown m k -", "keydown m f -", "keydown m q -",
      "keydown ms w -", "keydown ms c -", "keydown m Tab -", "keyup m v -",
      "mouseup m - open-path", "mouseup c - -", "mouseup - - -",
      "keydown - Enter -", "keydown c Enter -", "keydown m Enter -",
    ],
  };

  function keysStep() {
    var wrong = [];
    var count = 0;
    Object.keys(KEYS).forEach(function (platform) {
      KEYS[platform].forEach(function (row) {
        var part = row.split(" ");
        var mods = part[1];
        var got = window.Keys.action(
          {
            type: part[0],
            key: part[2],
            ctrlKey: mods.indexOf("c") !== -1,
            shiftKey: mods.indexOf("s") !== -1,
            altKey: mods.indexOf("a") !== -1,
            metaKey: mods.indexOf("m") !== -1,
          },
          platform
        );
        count += 1;
        if ((got || "-") !== part[3]) wrong.push(platform + " " + row + ", got " + got);
      });
    });
    return wrong.length ? failed(wrong.join("; ")) : passed(count + " rows of both tables");
  }

  function platformStep() {
    var word = window.Keys.platform;
    var mac = navigator.platform.indexOf("Mac") === 0;
    return word === (mac ? "macos" : "windows") ? passed(word) : failed(word);
  }

  // What macOS says this program runs as: a bundle with its identifier and
  // version, or no bundle. The script knows which one it asked for.
  function bundleStep() {
    if (!window.Keys.isMac()) return skipped("for macOS");
    return invoke("smoke_bundle").then(passed);
  }

  // Which Terminal this is (connected.rs), and whether the window agrees. A
  // plain one holds no link, no list of closed tabs, and no word of the
  // parts it does not have, in its text or in a tooltip.
  var alone = false;
  var WORDS = /\b(agents?|lab|approvals?|recipes?|enroll(ed)?|connect(ed)?)\b/i;
  function aloneStep() {
    return invoke("connected_terminal").then(function (yes) {
      alone = yes === false;
      function there(id) {
        return document.getElementById(id) !== null;
      }
      return until(function () {
        return alone ? !there("closed-tabs") : there("link");
      }, 5000).then(function (ready) {
        if (!alone) {
          return ready && there("closed-tabs")
            ? passed("connected; the link element is there")
            : failed("connected, but the link element or the Resume control is missing");
        }
        var said = [document.body.innerText];
        document.querySelectorAll("[title], [aria-label]").forEach(function (el) {
          said.push(el.getAttribute("title") || "", el.getAttribute("aria-label") || "");
        });
        var hit = WORDS.exec(said.join("\n"));
        if (there("link")) return failed("alone, but a link element is there");
        if (there("closed-tabs") || there("closed-panel")) return failed("alone, but the Resume control is there");
        if (hit) return failed("alone, but the window says " + JSON.stringify(hit[0]));
        return passed("alone; no link element; no Resume control; none of the words in its text, titles or labels");
      });
    });
  }
  // A step of the parts that a plain terminal does not have.
  function connectedOnly(part) {
    return function () {
      return alone ? skipped("alone") : part();
    };
  }

  // The link to the Agent. No Agent runs in a smoke run, so the link is
  // down, and the Terminal made no Agent folder.
  function agentLinkStep() {
    if (!window.Keys.isMac()) return skipped("for macOS");
    return invoke("agent_link_status").then(function (up) {
      if (up) return failed("the link to an Agent is up");
      return invoke("smoke_agent_folder").then(function (there) {
        if (there) return failed("an Agent folder is in the home folder");
        return invoke("smoke_agent_path").then(function (where) {
          return passed("link down; no Agent folder; " + where);
        });
      });
    });
  }

  function cellStep(tab) {
    var screen = tab.term.element.querySelector(".xterm-screen");
    var wide = screen.offsetWidth / tab.term.cols;
    var high = screen.offsetHeight / tab.term.rows;
    var said = Math.round(wide * 100) / 100 + "x" + Math.round(high * 100) / 100 + " px";
    return Math.round(high) === 18 ? passed(said) : failed(said);
  }

  // ---- Copy and paste, by real key presses (smoke_mac.rs), so a Cmd key
  // goes the way of a person's: the page first, then the menu.

  var full = false; // Rust says: the run may take the focus and the clipboard
  var noClipboard = null; // why a full run skips the clipboard steps

  function skipped(why) {
    return { ok: true, skipped: true, detail: why };
  }

  // Why a step that needs a key press or the clipboard is not run, or null.
  function notNow() {
    if (!window.Keys.isMac()) return "the key presses are for macOS";
    return full ? null : "full run only";
  }

  function clip(op, value) {
    return invoke("smoke_clipboard", { op: op, value: value });
  }

  function press(key) {
    return invoke("smoke_key", { key: key });
  }

  // True when `read` (a value or a promise of one) is true within `ms`.
  function eventually(read, ms) {
    var end = Date.now() + ms;
    function look() {
      return Promise.resolve(read()).then(function (got) {
        if (got) return true;
        if (Date.now() >= end) return false;
        return pause(50).then(look);
      });
    }
    return look();
  }

  function clipboardIs(value) {
    return eventually(function () {
      return clip("read").then(function (now) {
        return now === value;
      });
    }, 3000);
  }

  function skippable(run) {
    return function (tab) {
      var why = notNow() || noClipboard;
      return why ? skipped(why) : run(tab);
    };
  }

  function focusNote() {
    return document.hasFocus() ? "" : " (the window is not in front)";
  }

  // What the shell was sent while `run` ran.
  function typedDuring(tab, run) {
    var typed = [];
    var watch = tab.term.onData(function (data) {
      typed.push(data);
    });
    return run().then(function (r) {
      watch.dispose();
      return { result: r, typed: typed.join("") };
    });
  }

  // Cmd+C with a selection copies it, with none leaves the clipboard, and
  // neither it nor a Cmd key with no action types into the shell.
  function copyStep(tab) {
    var term = tab.term;
    var y = rows(term)
      .map(function (l) {
        return l.trim();
      })
      .indexOf(WANTED);
    if (y === -1) return failed("no line " + WANTED + " to select");
    return typedDuring(tab, function () {
      var copied = false;
      var kept = false;
      term.focus();
      term.selectLines(y, y);
      return clip("text", "smoke-before")
        .then(function () {
          return press("c");
        })
        .then(function () {
          return clipboardIs(WANTED);
        })
        .then(function (ok) {
          copied = ok;
          term.clearSelection();
          return clip("text", "smoke-before");
        })
        .then(function () {
          return press("c");
        })
        .then(function () {
          return press("k");
        })
        .then(function () {
          return pause(500);
        })
        .then(function () {
          return clipboardIs("smoke-before");
        })
        .then(function (ok) {
          kept = ok;
          return { copied: copied, kept: kept };
        });
    }).then(function (got) {
      var said =
        "Cmd+C copied the selection: " + got.result.copied +
        ", with none the clipboard stayed: " + got.result.kept +
        ", bytes to the shell: " + got.typed.length;
      var ok = got.result.copied && got.result.kept && got.typed.length === 0;
      return ok ? passed(said) : failed(said + focusNote());
    });
  }

  function pasteStep(tab) {
    var term = tab.term;
    var text = "smoke-paste-626";
    function times() {
      return rows(term).join("\n").split(text).length - 1;
    }
    term.focus();
    tab.pasted = null;
    return clip("text", text)
      .then(function () {
        return press("v");
      })
      .then(function () {
        return eventually(function () {
          return tab.pasted === "text" && times() > 0;
        }, 5000);
      })
      .then(function (came) {
        // Time for a second paste to show itself.
        return pause(400).then(function () {
          var said = "Cmd+V gave " + tab.pasted + ", the text stands " + times() + " time(s) in the tab";
          // Ctrl+U: the line is not run.
          term.input("\x15", true);
          return came && times() <= 1 ? passed(said) : failed(said + focusNote());
        });
      });
  }

  // An image alone: the paste event still comes, and the shell gets Ctrl+V.
  function pasteImageStep(tab) {
    var term = tab.term;
    term.focus();
    tab.pasted = null;
    return clip("image")
      .then(function () {
        return press("v");
      })
      .then(function () {
        return eventually(function () {
          return tab.pasted === "image";
        }, 5000);
      })
      .then(function (came) {
        // zsh takes the next key as it is after Ctrl+V: give it one, then
        // clear the line.
        term.input("x", true);
        term.input("\x15", true);
        return came ? passed("Cmd+V with an image alone sent Ctrl+V") : failed(String(tab.pasted) + focusNote());
      });
  }

  // A text box like the panel's: Cmd+V and Cmd+C are the system's there.
  function textBoxStep(tab) {
    var box = document.createElement("textarea");
    var text = "smoke-box-626";
    document.body.appendChild(box);
    box.focus();
    return typedDuring(tab, function () {
      var got = { pasted: false, copied: false };
      return clip("text", text)
        .then(function () {
          return press("v");
        })
        .then(function () {
          return eventually(function () {
            return box.value === text;
          }, 5000);
        })
        .then(function (ok) {
          got.pasted = ok;
          box.select();
          return clip("text", "smoke-before");
        })
        .then(function () {
          return press("c");
        })
        .then(function () {
          return clipboardIs(text);
        })
        .then(function (ok) {
          got.copied = ok;
          return got;
        });
    }).then(function (all) {
      box.remove();
      tab.term.focus();
      var said =
        "Cmd+V pasted: " + all.result.pasted + ", Cmd+C copied: " + all.result.copied +
        ", bytes to the shell: " + all.typed.length;
      var ok = all.result.pasted && all.result.copied && all.typed.length === 0;
      return ok ? passed(said) : failed(said + focusNote());
    });
  }

  // Cmd+T and Cmd+W as keys: the menu takes neither.
  function shortcutStep(tab) {
    tab.term.focus();
    return press("t")
      .then(function () {
        return eventually(function () {
          return page.tabs().length === 2 && ready(page.tabs()[1]);
        }, 10000);
      })
      .then(function (opened) {
        // With no second tab Cmd+W would close the last one, and the
        // window with it, before the result is sent.
        if (!opened) return failed("Cmd+T opened no tab" + focusNote());
        return press("w")
          .then(function () {
            return eventually(function () {
              return page.tabs().length === 1;
            }, 5000);
          })
          .then(function (closed) {
            var said = "Cmd+T opened a tab: " + opened + ", Cmd+W closed it: " + closed;
            return closed ? passed(said) : failed(said + focusNote());
          });
      });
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
        return step("platform", platformStep);
      })
      .then(function () {
        return step("bundle", bundleStep);
      })
      .then(function () {
        return step("alone", aloneStep);
      })
      .then(function () {
        return step("keys", keysStep);
      })
      .then(function () {
        return step("faces", facesStep);
      })
      .then(function () {
        return step("renderer", onFirst(rendererStep));
      })
      .then(function () {
        return step("host", onFirst(hostStep));
      })
      .then(function () {
        return step("cell", onFirst(cellStep));
      })
      .then(function () {
        return step("echo", onFirst(echoStep));
      })
      .then(function () {
        return step("dir", onFirst(folderOf));
      })
      .then(function () {
        return invoke("smoke_full").then(function (answer) {
          full = answer === true;
        });
      })
      .then(function () {
        if (notNow()) return;
        return clip("keep").then(function (kept) {
          if (kept === null) noClipboard = "the clipboard holds something that is not plain text";
        });
      })
      .then(function () {
        return step("copy", onFirst(skippable(copyStep)));
      })
      .then(function () {
        return step("paste", onFirst(skippable(pasteStep)));
      })
      .then(function () {
        return step("paste-image", onFirst(skippable(pasteImageStep)));
      })
      .then(function () {
        return step("text-box", onFirst(skippable(textBoxStep)));
      })
      .then(function () {
        if (!notNow() && !noClipboard) return clip("restore").catch(function () {});
      })
      .then(function () {
        return step("shortcuts", onFirst(function (tab) {
          return notNow() ? skipped(notNow()) : shortcutStep(tab);
        }));
      })
      .then(function () {
        return step("md-open", onFirst(mdOpenStep));
      })
      .then(function () {
        return step("md-link", onFirst(function (tab) {
          return noDocs ? skipped(noDocs) : mdLinkStep(tab);
        }));
      })
      .then(function () {
        return step("md-diagram", onFirst(function (tab) {
          return noDocs ? skipped(noDocs) : mdDiagramStep(tab);
        }));
      })
      .then(function () {
        return step("md-path", onFirst(function (tab) {
          return noDocs ? skipped(noDocs) : mdPathStep(tab);
        }));
      })
      .then(function () {
        return step("edit-save", onFirst(unixDocs(editSaveStep)));
      })
      .then(function () {
        return step("mdv", onFirst(unixDocs(mdvStep)));
      })
      .then(function () {
        return step("quote", onFirst(unixDocs(quoteStep)));
      })
      .then(function () {
        return step("agent-link", connectedOnly(agentLinkStep));
      })
      .then(function () {
        return step("second-tab", onFirst(secondTabStep));
      })
      .then(function () {
        return step("approval-bar", connectedOnly(onFirst(approvalBarStep)));
      })
      .then(function () {
        return step("approval-scripted-click", connectedOnly(onFirst(approvalScriptedClickStep)));
      })
      .then(function () {
        return step("approval-withdraw", connectedOnly(onFirst(approvalWithdrawStep)));
      })
      .then(function () {
        return step("result-marks", connectedOnly(onFirst(resultStep)));
      })
      .then(function () {
        return step("resume-list", connectedOnly(onFirst(resumeListStep)));
      })
      .then(function () {
        return step("tab-count", onFirst(countStep));
      })
      // These come last: their tabs stay open.
      .then(function () {
        return step("second-launch", onFirst(secondLaunchStep));
      })
      .then(function () {
        return step("open-folder", onFirst(function () {
          return openStep("folder");
        }));
      })
      .then(function () {
        return step("open-md", onFirst(function () {
          return openStep("md");
        }));
      })
      .then(function () {
        return step("open-event", onFirst(openEventStep));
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
