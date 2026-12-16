// 626 Labs Remote: each enrolled machine with its newest request, and one button that proposes the recipe "status" there.
// Nothing here approves a request. Approvals happen on the machine only.
const RECIPE = "status", STALE = 1800000, HOLD = 900000, WAIT = 180000, GAP = 8;
const M = Modifier, P = ColorProvider, { Normal, SemiBold, Bold } = FontWeight;
const K = { ground: P("#FFD04A", "#3D3008"), ink: P("#231A00", "#FFFFFF"), soft: P("#655116", "#C5C1B5"), box: P("#FFE59B", "#302506"), accent: P("#231A00", "#FFD04A"), onAccent: P("#FFD04A", "#3D3008") };
const WORDS = { pending: "Pending", delivered: "Pending", "": "No status" };
const say = (text, size, weight, color, m = M, more) => Text(String(text), m, { fontSize: size, fontWeight: weight, color, letterSpacing: 0, maxLines: 1, overflow: TextOverflow.Ellipsis, ...more });
const fits = (room, pitch, ctx) => Math.max(1, Math.floor(room / (pitch * Math.min(ctx.fontScale, 1.2)) + (ctx.fontScale > 1 ? 0.15 : 0)));
const seen = r => { if (!r.text) return r.data; try { return JSON.parse(r.text); } catch { return r.data; } };
const statusWord = s => WORDS[s] ?? s[0].toUpperCase() + s.slice(1, 24);
const agoOf = ms => { const n = Math.round(ms / 60000); return (n < 60 ? n + "m" : n < 1440 ? Math.floor(n / 60) + "h" : Math.floor(n / 1440) + "d") + " ago"; };
const isSent = (ctx, m) => ctx.now < (ctx.state.sent[m.id] ?? 0);   // tapped, and not loaded since: the machine's answer is not known yet
const isWaiting = (ctx, m) => !!m.last && m.last.label === RECIPE && statusWord(m.last.status) === "Pending" && ctx.now < (m.last.at ?? 0) + WAIT;   // the feed says so. WAIT is longer than the approval bar stays open

// The button of one online machine: run, or after a tap read the feed again for the answer. One line where it is wide, else two lines: the act, then the machine.
const runButton = (ctx, m, w, fill, ink, mod) => {
  const s = ctx.state, look = isSent(ctx, m) || isWaiting(ctx, m), armed = s.armed && s.armed.id === m.id && ctx.now < s.armed.until, wide = w >= 270, size = wide ? 15 : 13;
  const words = look ? say("See result", size, SemiBold, null) : armed ? say("Tap again", size, SemiBold, null)
    : wide ? Row(say("Run status on ", 15, SemiBold, null), say(m.name, 15, SemiBold, null, M.weight(1, false)))
    : Column({ horizontalAlignment: Alignment.CenterHorizontally }, w >= 102
      ? [say("Run status on", 13, SemiBold, null), say(m.name, 13, SemiBold, null)]
      : say("Run status", 13, SemiBold, null));   // the narrowest cell: the plate beside it has the name, TalkBack says it
  const says = (look ? "See result from " : armed ? "Tap again, run status on " : "Run status on ") + m.name;
  return Button(mod.height(44).semantics({ contentDescription: says }), { onClick: look ? action("refresh") : action("run", { id: m.id }), shape: CircleShape, colors: ButtonDefaults.buttonColors({ containerColor: fill, contentColor: ink }), contentPadding: PaddingValues({ horizontal: wide ? 14 : w < 102 ? 4 : 6 }) }, words);
};

// The words of one machine: its name, Online or Offline, its newest request and that request's status. w and h are their room.
const facts = (ctx, m, w, h, ink, mod) => {
  const s = ctx.state, waits = !isSent(ctx, m) && isWaiting(ctx, m), sent = isSent(ctx, m) || waits, err = s.err && s.err.id === m.id ? s.err.text : null;
  const lean = h < 78, broad = w >= 270, size = broad ? 15 : 13, thin = w < 110, big = thin ? 17 : h >= 100 || (broad && h >= 78) ? 28 : 20;
  const old = ctx.now - s.at >= STALE ? agoOf(ctx.now - s.at) : null, word = m.online ? "Online" : "Offline";
  const state = old ? (w >= 120 ? word + " " + old : old) : word;
  const [a, b] = sent ? [!waits ? "Sent to" : w >= 270 ? "Pending. Approve on" : "Approve on", m.name] : err ? ["Not sent", err] : m.last ? [m.last.label, statusWord(m.last.status)] : ["No requests yet", null];
  const ownFirst = sent || err || !m.last;   // the widget's own words keep their width, the data gives way
  const stop = (size, mod) => Row(mod, say(b, size, SemiBold, ink, M.weight(1, false)), sent ? say(".", size, SemiBold, ink) : null);   // the name in a Text of its own
  const one = Row(M.fillMaxWidth(), { horizontalArrangement: Arrangement.spacedBy(sent ? 4 : 8) },
    say(a, size, Normal, ink, ownFirst ? M : M.weight(1)), b ? (ownFirst ? stop(size, M.weight(1)) : say(b, size, SemiBold, ink)) : null);
  const two = [say(a, 13, Normal, ink), b ? stop(13, M) : null];
  return Column(mod, { verticalArrangement: lean ? Arrangement.Center : Arrangement.SpaceBetween },
    lean && thin && sent ? null : Column({ verticalArrangement: Arrangement.spacedBy(lean ? 0 : 2) }, say(m.name, 15, SemiBold, ink),
      lean && (sent || err) ? null : say(state, lean ? 13 : old ? 17 : big, lean ? Normal : Bold, ink)),
    broad ? one : lean && !sent && !err ? (w >= 130 && m.last ? one : say(b ?? a, 13, SemiBold, ink)) : Column(two));
};

// The plate of one machine: dark when it is online, pale when it is offline. w and h are its outer size.
const plate = (ctx, m, w, h, mod) => {
  const on = m.online, ink = on ? K.onAccent : K.ink, flat = h < 100, pad = flat || h < 140 || w < 130 ? 10 : 14;
  const base = mod.background(on ? K.accent : K.box, RoundedCornerShape(16)).padding(pad);
  if (flat) return Row(base, { verticalAlignment: Alignment.CenterVertically, horizontalArrangement: Arrangement.spacedBy(GAP) },
    facts(ctx, m, w - 2 * pad - (on ? 108 + GAP : 0), h - 2 * pad, ink, M.weight(1)), on ? runButton(ctx, m, 108, K.onAccent, K.accent, M.width(108)) : null);
  return Column(base, { verticalArrangement: Arrangement.spacedBy(GAP) },
    facts(ctx, m, w - 2 * pad, h - 2 * pad - (on ? 44 + GAP : 0), ink, M.fillMaxWidth().weight(1)), on ? runButton(ctx, m, w - 2 * pad, K.onAccent, K.accent, M.fillMaxWidth()) : null);
};

widget = {
  initialState: { machines: null, at: 0, sent: {}, armed: null, err: null },
  refreshMinutes: 15,
  leftOut: { small: ["refresh"] },
  async load(ctx) {
    const d = seen(await connector.call("machine_feed", { limit: 3 }));
    if (!d || !Array.isArray(d.machines)) throw new Error("The feed has no list of machines");
    ctx.state.machines = d.machines.filter(m => m && typeof m.id === "string").slice(0, 20).map(m => {
      const c = Array.isArray(m.commands) ? m.commands[0] : null;   // the newest comes first
      return { id: m.id, name: String(m.name || "Machine").slice(0, 60), online: m.online === true, last: c ? { label: String(c.label || c.command || "Request").slice(0, 80), status: String(c.status || ""), at: Date.parse(c.createdAt) || 0 } : null };
    });
    ctx.state.at = ctx.now; ctx.state.sent = {}; ctx.state.err = null;
  },
  actions: {
    async refresh(ctx) { await widget.load(ctx); },
    async run(ctx, a) {
      const s = ctx.state, m = (s.machines ?? []).find(x => x.id === a.id);
      if (!m || !m.online || isSent(ctx, m) || isWaiting(ctx, m)) return;   // just sent: a second tap sends nothing
      try {
        const r = await connector.call("propose_on_machine", { machine: m.id, recipe: RECIPE });
        if (r.text && !r.text.includes("commandId")) throw new Error(r.text);
        s.armed = null; s.err = null; s.sent = { ...s.sent, [m.id]: ctx.now + HOLD };
      } catch (e) {
        if (e.confirm) { s.armed = { id: m.id, until: ctx.now + 20000 }; return; }
        s.armed = null;
        if (e.declined) return;
        s.err = { id: m.id, text: String(e.message || "Refused").replace(/\s+/g, " ").slice(0, 120) };
      }
    },
  },
  timeline(ctx) {
    const s = ctx.state, out = [];
    if (s.armed && s.armed.until > ctx.now) out.push({ at: s.armed.until, state: { armed: null } });
    for (const until of new Set(Object.values(s.sent))) if (until > ctx.now) out.push({ at: until, state: {} });
    for (const m of s.machines ?? []) if (isWaiting(ctx, m)) out.push({ at: m.last.at + WAIT, state: {} });
    if (s.at) for (const min of [30, 60, 120, 240]) if (s.at + min * 60000 > ctx.now) out.push({ at: s.at + min * 60000, state: {} });
    return out.sort((a, b) => a.at - b.at);
  },
  render(ctx) {
    const s = ctx.state, W = ctx.width, H = ctx.height, f = ctx.size, list = s.machines ?? [], n = list.length;
    const root = kid => Surface({ color: K.ground, contentColor: K.ink }, kid);
    const again = IconButton(M.size(32), { onClick: action("refresh") }, Icon("arrowClockwise", M.size(20), { tint: K.ink, contentDescription: "Refresh" }));
    const none = mod => Column(mod.background(K.box, RoundedCornerShape(16)).padding(12), { verticalArrangement: Arrangement.spacedBy(6, Alignment.CenterVertically), horizontalAlignment: Alignment.CenterHorizontally },
      H >= 160 ? Icon("computer", M.size(20), { tint: K.ink }) : null,
      say(s.machines ? "No machines" : ctx.loadError ? "No feed now" : "Asking the Lab", W < 150 ? 13 : 15, SemiBold, K.ink, M, { maxLines: 2, textAlign: TextAlign.Center }));

    // Small: one machine fills the view, the first one on top, its button under the plate. The others are a scroll away.
    if (f === "small") {
      const pad = H < 180 || W < 150 ? 10 : 14, cell = m => {
        const on = m.online, h = H - 32 - (on ? 44 + GAP : 0);
        return Column(M.fillMaxWidth().fillParentMaxHeight(1), { verticalArrangement: Arrangement.spacedBy(GAP) },
          facts(ctx, m, W - 32 - 2 * pad, h - 2 * pad, on ? K.onAccent : K.ink, M.fillMaxWidth().weight(1).background(on ? K.accent : K.box, RoundedCornerShape(16)).padding(pad)),
          on ? runButton(ctx, m, W - 32, K.accent, K.onAccent, M.fillMaxWidth()) : null);
      };
      return root(Column(M.fillMaxSize().padding(16), n ? LazyColumn(M.fillMaxWidth().weight(1), items(list, { key: m => m.id }, cell)) : none(M.fillMaxWidth().weight(1))));
    }

    // The larger sizes: every machine, a plate each, in one list that scrolls. Wide has 2 side by side, and Refresh at its end.
    const wide = f === "wide", flat = wide && H < 160, v = flat ? 12 : 16, side = wide && (!flat || W >= 330);
    const listW = W - 32 - (side ? 32 + GAP : 0), cols = wide && !flat && n > 1 && listW >= 290 ? 2 : 1;
    const listH = H - 2 * v + (flat ? 0 : GAP) - (wide ? 0 : 32 + GAP), rows = Math.ceil(n / cols), k = flat ? 1 : Math.min(rows || 1, fits(listH, 160, ctx));
    const groups = Array.from({ length: rows }, (_, i) => list.slice(i * cols, (i + 1) * cols));
    const w = (listW - (cols - 1) * GAP) / cols, h = listH / k - (flat ? 0 : GAP);
    const body = mod => !n ? none(flat ? mod : mod.padding({ bottom: GAP }))
      : LazyColumn(mod, items(groups, { key: g => g[0].id }, g => Row(M.fillMaxWidth().fillParentMaxHeight(1 / k).padding({ bottom: flat ? 0 : GAP }), { horizontalArrangement: Arrangement.spacedBy(GAP) },
        g.map(m => plate(ctx, m, g.length < cols ? listW : w, h, M.weight(1).fillMaxHeight())))));
    const page = M.fillMaxSize().padding({ start: 16, end: 16, top: v, bottom: flat ? v : v - GAP });
    if (wide) return root(Row(page, { horizontalArrangement: Arrangement.spacedBy(GAP) }, body(M.weight(1).fillMaxHeight()), side ? again : null));
    const head = n > 1 && W >= 150 ? (W >= 250 ? "Remote · " : "") + n + " machines" : "Remote";
    return root(Column(page, { verticalArrangement: Arrangement.spacedBy(GAP) },
      Row(M.fillMaxWidth().padding({ start: 4 }), { verticalAlignment: Alignment.CenterVertically }, say(head, 15, Normal, K.soft, M.weight(1)), again),
      body(M.fillMaxWidth().weight(1))));
  },
};
