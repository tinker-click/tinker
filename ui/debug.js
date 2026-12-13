// Debug window: a live view of everything exchanged with the model, and the app's own errors.
import { extract } from "./js/core/wire.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const log = document.getElementById("log");
const count = document.getElementById("count");
const follow = document.getElementById("follow");
const all = []; // every event, for "Copy log"
const requests = new Map(); // request id -> { el, blocks, events, n }
let lastRequest = null;
let turn = null; // requests made during the turn in progress
const rates = document.getElementById("rates");

const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
};
const time = (ts) => {
  const d = new Date(ts);
  return d.toTimeString().slice(0, 8) + "." + String(d.getMilliseconds()).padStart(3, "0");
};
const pretty = (v) => {
  if (typeof v === "string") {
    try {
      return JSON.stringify(JSON.parse(v), null, 2);
    } catch {
      return v;
    }
  }
  return JSON.stringify(v, null, 2);
};
const scroll = () => follow.checked && window.scrollTo(0, document.body.scrollHeight);

function head(tag, ts, extra = "") {
  const h = el("div", "head");
  h.append(el("span", "tag", tag));
  if (extra) h.append(el("span", "muted", extra));
  h.append(el("span", "time", time(ts)));
  return h;
}

function details(summary, text, open = false) {
  const d = el("details");
  d.open = open;
  d.append(el("summary", "", summary), el("pre", "", text));
  return d;
}

/** Jev's answer in a line: how vague, and the likeliest kinds of app. */
function summarize(answer) {
  const a = answer.answers || {};
  const parts = [];
  if (a.generic?.noul !== undefined) parts.push(`too vague ${a.generic.noul.toFixed(2)}`);
  if (a.kind?.probabilities) {
    const top = Object.entries(a.kind.probabilities).sort((x, y) => y[1] - x[1]).slice(0, 3);
    parts.push(`kind ${top.map(([k, p]) => `${k} ${p.toFixed(2)}`).join(", ")} (confidence ${(a.kind.confidence ?? 0).toFixed(2)})`);
  }
  if (a.route?.choice) parts.push(`answer with ${a.route.choice} (confidence ${(a.route.confidence ?? 0).toFixed(2)})`);
  const sections = Object.entries(a).filter(([k]) => k.startsWith("needs_"));
  if (sections.length) parts.push(`tool sections needed ${sections.filter(([, v]) => v.noul >= 0.2).length} of ${sections.length}`);
  // The automatic prompt's questions (core/src/compose.rs), one per part and per tool.
  for (const [prefix, what] of [["part_", "parts"], ["tool_", "tools"]]) {
    const asked = Object.entries(a).filter(([k]) => k.startsWith(prefix));
    if (asked.length) parts.push(`${what} needed ${asked.filter(([, v]) => v.noul >= 0.3).length} of ${asked.length}`);
  }
  return "answer: " + (parts.join(" · ") || "(unread)");
}

function addRequest(ev) {
  const d = ev.data;
  const body = d.body || {};
  const card = el("section", "req");
  const msgs = (body.messages || body.input || []).length;
  const tools = (body.tools || []).length;
  card.append(head(`#${d.id} request`, ev.ts, `${d.wire} · ${d.model} · ${msgs} messages · ${tools} tools`));
  card.append(details(d.url, pretty(body)));
  const stream = el("div", "stream");
  const raw = el("details", "raw-events");
  raw.append(el("summary", "", "Raw events (0)"));
  const events = el("div", "events");
  raw.append(events);
  card.append(stream, raw);
  log.append(card);
  const rec = { stream, events, raw, blocks: new Map(), n: 0, first: 0, last: 0 };
  requests.set(d.id, rec);
  turn?.push(rec);
  lastRequest = rec;
}

function addSse(ev) {
  const d = ev.data;
  const rec = requests.get(d.id);
  if (!rec) return;
  rec.n++;
  rec.first ||= ev.ts;
  rec.last = ev.ts;
  rec.raw.firstChild.textContent = `Raw events (${rec.n})`;
  rec.events.append(el("div", "", (d.event ? d.event + " " : "") + d.data));
  for (const x of extract(d.data)) {
    let b = rec.blocks.get(x.kind + x.key);
    if (!b) {
      const box = el("div", "blk " + x.kind);
      const label = el("div", "label", x.kind === "tool" ? "tool call" : x.kind);
      const pre = el("pre");
      box.append(label, pre);
      rec.stream.append(box);
      b = { label, pre };
      rec.blocks.set(x.kind + x.key, b);
    }
    if (x.name) b.label.textContent = "tool call · " + x.name;
    if (x.text) b.pre.textContent += x.text;
  }
}

// Events/s and words/s over the time spent streaming (first to last event of
// each request), so tool execution between requests doesn't dilute the rate.
function showRates(recs) {
  let events = 0, words = 0, ms = 0;
  for (const r of recs) {
    events += r.n;
    ms += r.last - r.first;
    for (const b of r.blocks.values()) words += (b.pre.textContent.match(/\S+/g) || []).length;
  }
  if (!events) return (rates.textContent = "");
  const secs = Math.max(ms, 1) / 1000;
  rates.textContent = `· ${(events / secs).toFixed(1)} events/s · ${(words / secs).toFixed(1)} words/s`;
}

function add(ev, live = true) {
  all.push(ev);
  const d = ev.data;
  switch (ev.kind) {
    case "request":
      addRequest(ev);
      break;
    case "sse":
      addSse(ev);
      break;
    case "turn_end": {
      if (turn) showRates(turn);
      turn = null;
      break;
    }
    case "user": {
      turn = [];
      const r = el("section", "row user");
      r.append(head("user prompt", ev.ts), el("pre", "body", d.prompt));
      if (d.context) r.append(details("page context sent with it", d.context));
      log.append(r);
      break;
    }
    case "system_prompt": {
      // Which prompt this turn got, and which of its marked sections (see /model-tools).
      const r = el("section", "row system");
      const kb = (n) => (n / 1000).toFixed(1) + "k";
      const marked = d.sections.length + d.left_out.length;
      r.append(head("system prompt", ev.ts,
        `${d.name || d.id} · ${d.auto === false ? "manual" : "composed by the prompt clarifier"} · ${d.sections.length} of ${marked} sections · ${kb(d.sent_chars)} of ${kb(d.chars)} chars · ${d.hash}`));
      r.append(el("pre", "body", `sent: ${d.sections.join(", ") || "(none)"}\nleft out: ${d.left_out.join(", ") || "(none)"}`));
      r.append(details(`tools offered (${d.tools.length})`, d.tools.join("\n")));
      if (d.tools_off.length) r.append(details(`tools off in /model-tools (${d.tools_off.length})`, d.tools_off.join("\n")));
      log.append(r);
      break;
    }
    case "tool_use": {
      // Sections left out although their tools were called; a first turn's unused tools.
      const r = el("section", d.misses.length ? "row error" : "row system");
      const parts = [`${d.called.length} tools called`, `${d.misses.length} missed sections`];
      if (d.unused) parts.push(`${d.unused.length} offered but unused (first turn)`);
      r.append(head("tool use", ev.ts, parts.join(" · ")));
      r.append(el("pre", "body", `called: ${d.called.join(", ") || "(none)"}\nmissed: ${d.misses.join(", ") || "(none)"}`));
      if (d.unused) r.append(details(`unused tools (${d.unused.length})`, d.unused.join("\n")));
      log.append(r);
      break;
    }
    case "tool": {
      const r = el("section", "row tool");
      r.append(head("tool executed", ev.ts, d.name + (d.is_error ? " · error" : "")));
      r.append(details("input", pretty(d.input)), details("result", String(d.result)));
      log.append(r);
      break;
    }
    case "response": {
      const r = el("section", "row response");
      r.append(head("response complete", ev.ts, d.stop));
      log.append(r);
      break;
    }
    case "clarifier": {
      // The prompt clarifier (TypeSafe's Jev, core/src/clarify.rs): a request it was asked about (for
      // the coach's questions, the system prompt to use or the saved apps that fit), what was sent, its
      // answer, and what it picked, or why the usual choice stood (the coach's own rules, the prompt in use).
      const jev = d.path === "jev" || d.path === "remembered";
      const r = el("section", jev ? "row system" : "row error");
      const picked =
        d.for === "prompt" ? "parts and tools"
        : d.for === "library" ? `saved apps that fit: ${d.fits ? d.fits.length : "not said"}`
        : `questions ${d.rule ?? "none"} · prompt ${d.route ?? "usual"}`;
      const said = d.path === "remembered" ? `remembered: ${picked}` : jev ? `prompt clarifier: ${picked}` : `not used: ${d.why}`;
      const parts = [`for ${d.for}`, said, d.model];
      if (d.ms !== undefined) parts.push(`${d.ms} ms`);
      r.append(head("prompt clarifier", ev.ts, parts.join(" · ")));
      r.append(el("pre", "body", `${d.request}  (${d.lang})`));
      if (d.answer) r.append(details(summarize(d.answer), pretty(d.answer)));
      if (d.sent) r.append(details(`sent to ${d.url}`, pretty(d.sent)));
      log.append(r);
      break;
    }
    case "routing": {
      // Which system prompt the request gets (core/src/clarify.rs `pick`): what Jev said, or what
      // decided instead, and whether Jev is asked again for the next request.
      const r = el("section", "row system");
      const prompt = d.route ? { chat: "Chat", scholar: "Scholar", form: "OpenUI", app: "the prompt in use" }[d.route] : "the usual choice";
      const parts = [`→ ${prompt}`, d.asked ? "prompt clarifier asked" : "prompt clarifier not asked", `${d.was} → ${d.now}`];
      r.append(head("prompt routing", ev.ts, parts.join(" · ")));
      r.append(el("pre", "body", `${d.request}\n${d.why}`));
      log.append(r);
      break;
    }
    case "tools": {
      // Which tool sections the request gets (core/src/clarify.rs `pick_tools`): what Jev said of each
      // section the offered tools belong to, the tools left out, and those kept because already used.
      const r = el("section", "row system");
      const out = d.dropped.length ? `${d.dropped.length} left out` : "none left out";
      r.append(head("tools", ev.ts, `${d.offered} offered · ${out} · ${d.asked ? "prompt clarifier asked" : "prompt clarifier not asked"}`));
      const mark = (s) => (s.needed === null ? "?" : s.needed ? "✓" : "✗");
      const lines = [d.request, d.why, "", ...d.sections.map((s) => `${mark(s)} ${s.title}`)];
      if (d.dropped.length) lines.push("", `left out: ${d.dropped.join(", ")}`);
      if (d.kept_called.length) lines.push(`kept (already used): ${d.kept_called.join(", ")}`);
      r.append(el("pre", "body", lines.join("\n")));
      log.append(r);
      break;
    }
    case "compose": {
      // The automatic prompt (core/src/compose.rs): each part of the prompt and each tool, kept (✓) or
      // left out (✗), with Jev's chance that the request needs it and why.
      const r = el("section", "row system");
      const kb = (n) => (n / 1000).toFixed(1) + "k";
      const keptParts = d.parts.filter((p) => p.kept).length;
      r.append(head("prompt composed", ev.ts, [
        d.asked ? "prompt clarifier asked" : "prompt clarifier not asked",
        `${keptParts} of ${d.parts.length} parts`,
        `${d.offered} of ${d.tools.length} tools`,
        `${kb(d.sent_chars)} of ${kb(d.chars)} chars`,
      ].join(" · ")));
      const line = (x) => `${x.kept ? "✓" : "✗"} ${x.p === null ? "    " : x.p.toFixed(2)}  ${x.name}  — ${x.why}`;
      r.append(el("pre", "body", `${d.request}\n${d.why} (needed from ${d.needed})`));
      r.append(details(`parts (${keptParts} of ${d.parts.length} sent)`, d.parts.map(line).join("\n"), true));
      r.append(details(`tools (${d.offered} of ${d.tools.length} offered)`, d.tools.map(line).join("\n")));
      log.append(r);
      break;
    }
    case "tool_request": {
      // The model asked for more tools (core/src/grants.rs): by name (request_tools) or by purpose
      // (find_tools, which asks the prompt clarifier), and what was added.
      const r = el("section", "row system");
      const granted = d.granted || [];
      const what = granted.length ? `added ${granted.join(", ")}` : "nothing added";
      r.append(head("tool request", ev.ts, `${d.by === "name" ? "by name" : "by purpose"} · ${what}`));
      const lines = d.by === "name"
        ? [d.reason || "(no reason)", "", ...(d.decisions || []).map((x) => `${x.added ? "✓" : "✗"} ${x.name}  — ${x.why}`)]
        : [d.purpose, d.why, d.reasonable == null ? "" : `reasonable: ${d.reasonable.toFixed(2)}`,
          ...Object.entries(d.scores || {}).map(([n, p]) => `${p === null ? "    " : p.toFixed(2)}  ${n}`)];
      r.append(el("pre", "body", lines.join("\n")));
      log.append(r);
      break;
    }
    case "coach": {
      // Where a first request's coach questions came from (Jev's view or the coach's own rules).
      const r = el("section", "row system");
      const what = d.rule ? `${d.rule} · ${d.questions} questions` : "no questions";
      r.append(head("coach", ev.ts, `${d.from === "jev" ? "prompt clarifier" : "coach rules"} · ${what}`));
      r.append(el("pre", "body", `${d.request}\n${d.why}`));
      log.append(r);
      break;
    }
    case "error": {
      const r = el("section", "row error");
      r.append(head("error", ev.ts), el("pre", "body", d.message));
      log.append(r);
      break;
    }
    case "local_error": {
      const r = el("section", "row error");
      r.append(head("local error", ev.ts, d.kind), el("pre", "body", d.message));
      if (d.context) r.append(details("context", d.context));
      if (d.stack) r.append(details("stack", d.stack));
      log.append(r);
      break;
    }
    default: {
      const r = el("section", "row");
      r.append(head(ev.kind, ev.ts), el("pre", "body", pretty(d)));
      log.append(r);
    }
  }
  count.textContent = `${all.length} events`;
  if (live) scroll();
}

document.getElementById("raw").addEventListener("change", (e) => document.body.classList.toggle("show-raw", e.target.checked));
document.getElementById("collapse").addEventListener("click", () => document.querySelectorAll("details[open]").forEach((d) => (d.open = false)));
document.getElementById("copy").addEventListener("click", () => navigator.clipboard.writeText(JSON.stringify(all, null, 2)));
document.getElementById("clear").addEventListener("click", async () => {
  await invoke("debug_clear");
  all.length = 0;
  requests.clear();
  rates.textContent = "";
  log.replaceChildren();
  count.textContent = "";
});

// Subscribe first, then replay the backlog, skipping anything already seen.
let seen = -1;
const seenOnce = (ev) => ev.seq > seen && ((seen = ev.seq), true);
const pending = [];
let replayed = false;
await listen("debug://event", (e) => {
  if (!replayed) pending.push(e.payload);
  else if (seenOnce(e.payload)) add(e.payload);
});
for (const ev of await invoke("debug_backlog")) if (seenOnce(ev)) add(ev, false);
replayed = true;
for (const ev of pending) if (seenOnce(ev)) add(ev, false);
scroll();
