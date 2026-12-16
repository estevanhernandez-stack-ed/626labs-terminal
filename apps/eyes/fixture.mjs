// Writes copies of index.html that run on a made-up feed, with hostile text in it, to look at by eye.
// node apps/eyes/fixture.mjs <an empty folder>, then open sheet.html there.
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const out = process.argv[2];
if (!out) { console.error("Usage: node fixture.mjs <an empty folder>"); process.exit(2); }
const page = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "index.html"), "utf8");
const START = '<script>\n"use strict";';
if (page.split(START).length !== 2) throw new Error("index.html has changed: the script start was not found once");

function mock(mode) {
  window.INJECTED = 0;
  const iso = min => new Date(Date.now() - min * 60000).toISOString();
  let n = 0;
  const cmd = (command, label, status, min, response, result = null, senderKind = "oauth") =>
    ({ id: "c" + ++n, command, label, senderKind, status, createdAt: iso(min), answeredAt: status === "answered" ? iso(min) : null, response, result });
  const bad = "<img src=x onerror=INJECTED=1>";
  const feed = { machines: [
    { id: "m1", name: "Example-Desktop", online: false, lastSeenAt: iso(190), commands: [cmd("askUser", "askUser", "answered", 700, "[no response]"), cmd("openFile", "openFile", "expired", 900, null)] },
    { id: "m2", name: "Example-Workstation", online: true, lastSeenAt: iso(0), commands: [
      cmd("runRecipe", "status", "delivered", 0.5, null),
      cmd("runRecipe", "run-tests", "answered", 12, "Approved on the machine; started in a new tab.", { exitCode: 101, tail: "running 2 tests\ntest one ... ok\ntest two ... FAILED\n\n" + "a long line ".repeat(14), at: iso(11) }),
      cmd("runRecipe", "status", "answered", 60, "Ran under your approval in a new tab, 6 days left.", { exitCode: 0, tail: "On branch main\nnothing to commit, working tree clean", at: iso(59) }),
      cmd("proposeCommand", bad, "rejected", 200, "<b onclick=1>Denied</b> on the machine.", { exitCode: 1, tail: bad, at: iso(199) }, "agent"),
      cmd("somethingNew", "somethingNew", "answered", 3000, "Done.", { exitCode: "0", tail: 5 }),
    ] },
    { id: "m3", name: bad, online: true, lastSeenAt: iso(0), commands: [] },
  ] };
  const event = mode === "ok" ? { type: "data", result: { payload: feed } } : { type: "error", error: { code: mode, message: "" } };
  window.claude = { use: async () => mode === "none" ? null : {
    watchTool(server, tool, input, handler) { setTimeout(() => handler(event), 10); return () => {}; },
    callTool: async () => ({ payload: feed }),
  } };
  addEventListener("load", () => setTimeout(() => {
    document.title = "injected=" + (window.INJECTED + document.querySelectorAll("#panes img, #panes script, #panes [onclick]").length) + " wide=" + (document.documentElement.scrollWidth > innerWidth);
  }, 600));
}

mkdirSync(out, { recursive: true });
const modes = { ok: "ok", approval: "approval_required", offline: "server_unavailable", none: "none" };
for (const [name, mode] of Object.entries(modes)) {
  const script = "<script>\n(" + mock + ")(" + JSON.stringify(mode) + ");\n</script>\n";
  writeFileSync(join(out, name + ".html"), page.replace(START, () => script + START));
}
const frame = (name, w, h) => `<iframe src="${name}.html" style="border:0;width:${w}px;height:${h}px"></iframe>`;
writeFileSync(join(out, "sheet.html"), '<body style="margin:10px;background:#777;display:flex;gap:12px;align-items:flex-start">' + frame("ok", 380, 1250) + frame("ok", 720, 1250) + '<div style="display:grid;gap:12px">' + frame("approval", 380, 400) + frame("offline", 380, 400) + frame("none", 380, 400) + "</div>");
console.log("Open " + join(out, "sheet.html"));
