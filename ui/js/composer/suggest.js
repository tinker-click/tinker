// Suggestions and history for the message box.

import { call } from "../core/api.js";
import { input, suggestEl } from "../core/dom.js";
import { L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { autosize, esc, setInput } from "../core/util.js";
import { isBrowsing } from "../stage/browser.js";
import { submit } from "../agent.js";
import { openCached } from "../commands/app-files.js";
import { openPublicApp } from "../commands/discover.js";
import { front } from "../stage/tasks.js";
import { coachAsks, coachMatch, openCoach } from "./coach.js";

export const sg = {
  prompts: [], // distinct earlier prompts, newest first (from the library DB)
  apps: [], // saved apps
  publicApps: [], // apps other people made public that fit what is being typed (asked of the gallery server)
  items: [], // what the dropdown currently shows
  sel: -1, // highlighted suggestion (-1: none)
  hist: -1, // position while browsing history with ↑/↓ (-1: not browsing)
  draft: "", // what was typed before browsing history
  recalled: false, // input text came from history, not typing
};

export async function refreshSuggestData() {
  try {
    const d = await call("get_suggest_data");
    sg.prompts = d.prompts;
    sg.apps = d.apps;
  } catch {
    /* suggestions are optional */
  }
}

const PUBLIC_WAIT = 300; // ms after the last key before asking the server
const PUBLIC_ASKED = 20; // enough to fill the list once they are scored
let publicTimer = 0;
let publicAsked = ""; // what sg.publicApps was asked for, or is being asked for

/** The public apps that fit come from the server, shortly after the typing stops. Your own are already among sg.apps. */
function askPublicApps(value) {
  const q = value.trim().toLowerCase();
  const wanted = q.length < 2 || /^[/\\]/.test(q) || value.includes("\n") ? "" : q;
  if (wanted === publicAsked) return;
  clearTimeout(publicTimer);
  publicAsked = wanted;
  if (!wanted) return void (sg.publicApps = []);
  publicTimer = setTimeout(() => {
    call("list_public_apps", { query: { q: wanted, limit: PUBLIC_ASKED, hide_mine: true } })
      .then(({ apps }) => {
        if (publicAsked !== wanted) return;
        sg.publicApps = apps;
        if (document.activeElement === input && sg.sel === -1) updateSuggestions();
      })
      .catch(() => {
        if (publicAsked === wanted) publicAsked = ""; // offline: ask again at the next key
      });
  }, PUBLIC_WAIT);
}

/** A slash command, typed with "/" or "\". */
export const isCommand = (text) => /^\s*[/\\]/.test(text);

/** Prompts for ↑/↓: this session's submissions (including commands) first. */
export function rememberPrompt(text) {
  sg.prompts = [text, ...sg.prompts.filter((p) => p !== text)];
}

const words = (s) => s.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);

/** 3: starts with the query; 2: every query word starts a word; 1: contains it. */
function matchScore(text, q, qWords) {
  const t = text.toLowerCase();
  if (t.startsWith(q)) return 3;
  const tw = words(text);
  if (qWords.length && qWords.every((w) => tw.some((x) => x.startsWith(w)))) return 2;
  return t.includes(q) ? 1 : 0;
}

/** Bold the query words inside a suggestion (escaped). */
function highlight(text, qWords) {
  if (!qWords.length) return esc(text);
  const re = new RegExp(`(${qWords.map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|")})`, "giu");
  return text
    .split(re)
    .map((part, i) => (i % 2 ? `<b>${esc(part)}</b>` : esc(part)))
    .join("");
}

/** Every word of `name` starts a word of `title`. */
const startsWords = (name, title) => {
  const n = words(name);
  const t = words(title);
  return n.length > 0 && n.every((w) => t.some((x) => x.startsWith(w)));
};

const LIKE_FLAG = /(^|\s)\/like-app(?=\s|$)/gi;

/** The `/like-app` names in a request: `names`; `text`, the request with each one as “like “name””; `request`,
 *  whether anything is asked besides them. A name is in quotes, or else the longest run of words that each start
 *  a word of one saved app's title ("/like-app pomodo but for workouts" names "pomodo"), one word at least. */
export function takeLikeApps(text) {
  const names = [];
  let out = "";
  let rest = "";
  let last = 0;
  LIKE_FLAG.lastIndex = 0;
  for (let m; (m = LIKE_FLAG.exec(text)); ) {
    out += text.slice(last, m.index) + m[1];
    rest += text.slice(last, m.index) + m[1];
    let at = m.index + m[0].length;
    at += /^\s*/.exec(text.slice(at))[0].length;
    const after = text.slice(at);
    let name = "";
    const quoted = /^["“]([^"”]*)["”]?/.exec(after);
    if (quoted) {
      name = quoted[1].trim();
      at += quoted[0].length;
    } else {
      const ws = [...after.matchAll(/\S+/g)];
      let n = 0;
      while (n < ws.length && !ws[n][0].startsWith("/")) {
        const run = ws.slice(0, n + 1).map((w) => w[0]).join(" ");
        if (n > 0 && !sg.apps.some((a) => startsWords(run, a.title))) break;
        n += 1;
      }
      if (n) {
        name = ws.slice(0, n).map((w) => w[0]).join(" ");
        at += ws[n - 1].index + ws[n - 1][0].length;
      }
    }
    if (name) {
      names.push(name);
      out += `like “${name}”`;
    }
    last = at;
    LIKE_FLAG.lastIndex = at;
  }
  out += text.slice(last);
  rest += text.slice(last);
  const request = rest.replace(/(^|\s)\/[\w-]+/g, " ").trim() !== "";
  return { names, text: names.length ? out : text, request };
}

/** After "/like-app " (the caret at the end of a name being typed): your own apps whose title fits, to complete it. */
function likeSuggestions(value) {
  const before = value.slice(0, input.selectionStart ?? value.length);
  const m = /(^|\s)\/like-app\s+(["“]?)([^"”/\n]*)$/i.exec(before);
  if (!m) return null;
  const q = m[3].trimStart().toLowerCase();
  const qWords = words(q);
  const start = before.length - m[2].length - m[3].length;
  const seen = new Set();
  const out = [];
  for (const a of sg.apps) {
    const key = a.title.toLowerCase();
    if (seen.has(key)) continue;
    if (q && /\s$/.test(q) && key === q.trim()) return []; // a whole title, then a space: done
    const score = q ? matchScore(a.title, q.trim(), qWords) : 1;
    if (!score) continue;
    seen.add(key);
    out.push({ kind: "like", text: a.title, start, end: before.length, score, html: highlight(a.title, qWords) });
  }
  return out.sort((a, b) => b.score - a.score).slice(0, 8);
}

/** Put a completed `/like-app` name in the box, quoted when it is more than one word. */
function fillLikeName(item) {
  const name = /^[\p{L}\p{N}-]+$/u.test(item.text) ? item.text : `“${item.text}”`;
  const v = input.value;
  input.value = `${v.slice(0, item.start)}${name} ${v.slice(item.end).trimStart()}`;
  const caret = item.start + name.length + 1;
  input.setSelectionRange(caret, caret);
  autosize();
  updateSuggestions();
}

function computeSuggestions(value) {
  const like = likeSuggestions(value);
  if (like) return like;
  const q = value.trim().toLowerCase();
  if (q.length < 2 || /^[/\\]/.test(q) || value.includes("\n")) return [];
  const qWords = words(q);
  const out = [];
  const seen = new Set();
  // Apps sharing a name collapse into one entry (sg.apps is most recently used first).
  const byTitle = new Map();
  for (const a of sg.apps) {
    const original = a.prompt.split(" → ")[0];
    const score = Math.max(matchScore(a.title, q, qWords), matchScore(original, q, qWords));
    if (!score) continue;
    seen.add(original.toLowerCase());
    const key = a.title.toLowerCase();
    const group = byTitle.get(key);
    if (group) {
      group.count += 1;
      group.score = Math.max(group.score, score + 0.5);
    } else {
      byTitle.set(key, { kind: "app", id: a.id, text: a.title, fill: original, score: score + 0.5, count: 1 });
    }
  }
  for (const g of byTitle.values()) {
    // Several versions: send the name as a request, which shows the choice list.
    if (g.count > 1) Object.assign(g, { kind: "apps", fill: g.text });
    seen.add(g.text.toLowerCase());
    out.push(g);
  }
  // Public apps rank below your own, and never repeat a name already suggested.
  for (const a of sg.publicApps) {
    const original = a.prompt.split(" → ")[0];
    const key = a.title.toLowerCase();
    if (seen.has(key)) continue;
    const score = Math.max(matchScore(a.title, q, qWords), matchScore(original, q, qWords));
    if (!score) continue;
    seen.add(key);
    seen.add(original.toLowerCase());
    out.push({ kind: "public", app: a, text: a.title, fill: original, score: score + 0.25 + Math.min(a.rating || 0, 5) / 100 });
  }
  sg.prompts.forEach((p, i) => {
    const key = p.toLowerCase();
    if (key === q || seen.has(key) || isCommand(p)) return;
    const score = matchScore(p, q, qWords);
    if (score) {
      out.push({ kind: "prompt", text: p, fill: p, score: score - i / 10000 });
      seen.add(key);
    }
  });
  out.sort((a, b) => b.score - a.score);
  // Keep the list short and varied: at most 3 apps, 8 entries in all.
  const apps = out.filter((x) => x.kind !== "prompt").slice(0, 3);
  const prompts = out.filter((x) => x.kind === "prompt").slice(0, 8 - apps.length);
  return [...apps, ...prompts].sort((a, b) => b.score - a.score).map((x) => ({ ...x, html: highlight(x.text, qWords) }));
}

export function renderSuggestions() {
  const wasHidden = suggestEl.hidden;
  suggestEl.hidden = !sg.items.length;
  if (isBrowsing() && wasHidden !== suggestEl.hidden) call("browser_visible", { visible: suggestEl.hidden }).catch(() => {});
  if (suggestEl.hidden) return;
  suggestEl.replaceChildren(
    ...sg.items.map((item, i) => {
      const li = document.createElement("li");
      li.className = i === sg.sel ? "sel" : "";
      li.setAttribute("role", "option");
      const isApp = item.kind !== "prompt" && item.kind !== "coach";
      const tag = item.kind === "apps" ? L("suggest.apps", { n: item.count }) : L(item.kind === "public" ? "suggest.public" : "suggest.app");
      const hint = L(
        item.kind === "app" || item.kind === "public"
          ? "suggest.open"
          : item.kind === "apps"
            ? "suggest.choose"
            : item.kind === "coach"
              ? "suggest.coach_hint"
              : item.kind === "like"
                ? "suggest.like"
                : "suggest.edit"
      );
      const ico = item.kind === "public" ? "◎" : item.kind === "coach" ? "✎" : isApp ? "▦" : "↺";
      li.className += item.kind === "coach" ? " coach" : "";
      li.innerHTML = `<span class="ico">${ico}</span><span class="txt">${item.html}</span>${
        isApp ? `<span class="tag">${tag}</span>` : ""
      }<span class="hint">${hint}</span>`;
      li.addEventListener("mousedown", (e) => {
        e.preventDefault(); // keep focus in the input
        acceptSuggestion(item);
      });
      li.addEventListener("mousemove", () => {
        if (sg.sel !== i) {
          sg.sel = i;
          renderSuggestions();
        }
      });
      return li;
    })
  );
}

export function updateSuggestions() {
  askPublicApps(sg.recalled ? "" : input.value);
  sg.items = sg.recalled ? [] : computeSuggestions(input.value);
  sg.sel = -1;
  renderSuggestions();
  if (!sg.recalled) addCoachRow(input.value);
}

/** The ✎ row (suggest mode), when the prompt coach has questions for a first request: first, before the
 *  apps and earlier prompts, so a long history never pushes it out of sight. */
async function addCoachRow(value) {
  if (coachAsks()) return; // the coach asks when the request is sent instead
  const s = await coachMatch(value);
  if (!s || input.value !== value || document.activeElement !== input) return;
  const row = { kind: "coach", suggestion: s, request: value, html: esc(L("suggest.coach")) };
  sg.items = [row, ...sg.items];
  if (sg.sel >= 0) sg.sel += 1;
  renderSuggestions();
}

export function closeSuggestions() {
  sg.items = [];
  sg.sel = -1;
  renderSuggestions();
}

/** Enter/click: apps open directly (a public one as a copy in your library), prompts are sent, ✎ opens the coach. */
export async function acceptSuggestion(item) {
  if (item.kind === "like") return fillLikeName(item);
  closeSuggestions();
  if (item.kind === "coach") {
    openCoach(item.suggestion, item.request);
  } else if (item.kind === "app") {
    setInput("");
    try {
      await openCached(item.id);
    } catch (e) {
      flash(e, true);
    }
  } else if (item.kind === "public") {
    if (front.busy) return flash(L("msg.still_working_short"), true);
    setInput("");
    try {
      await openPublicApp(item.app);
      refreshSuggestData(); // the copy is now in your library
    } catch (e) {
      flash(e, true);
    }
  } else {
    setInput(item.fill);
    submit();
  }
}

/** Tab: put the suggestion in the box to edit it. */
export function fillSuggestion(item) {
  if (item.kind === "coach" || item.kind === "like") return acceptSuggestion(item);
  input.value = item.fill;
  input.setSelectionRange(item.fill.length, item.fill.length);
  autosize();
  updateSuggestions();
}

/** ↑ (dir 1) / ↓ (dir -1) through earlier prompts; past the newest restores the draft. */
export function browseHistory(dir) {
  if (!sg.prompts.length) return false;
  if (sg.hist === -1) {
    if (dir < 0) return false;
    sg.draft = input.value;
  }
  const next = sg.hist + dir;
  if (next >= sg.prompts.length) return true; // stay on the oldest
  sg.hist = next;
  sg.recalled = next >= 0;
  input.value = next >= 0 ? sg.prompts[next] : sg.draft;
  if (next < 0) sg.hist = -1;
  autosize();
  input.setSelectionRange(input.value.length, input.value.length);
  closeSuggestions();
  return true;
}

export const caretOnFirstLine = () => !input.value.slice(0, input.selectionStart).includes("\n");

export const caretOnLastLine = () => !input.value.slice(input.selectionEnd).includes("\n");
