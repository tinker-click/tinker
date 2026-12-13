// /privacy-log: what was sent to the model while a database had privacy on (set in /connectors), as it was
// sent, with the placeholders that stood in for personal data marked; the real values can be shown here, on
// screen only. The log is kept on this computer.

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { ago, esc } from "../core/util.js";
import { showOverlay } from "../overlays.js";

/** The order counts are listed in: the most personal first. */
const ORDER = ["name", "email", "phone", "id", "iban", "card", "address", "postal", "birth", "ip", "value", "text", "withheld", "rows_withheld", "groups_withheld"];

/** "12 names, 4 emails", or "nothing hidden". */
function countsText(counts) {
  const rank = (k) => (ORDER.includes(k) ? ORDER.indexOf(k) : ORDER.length);
  const keys = Object.keys(counts || {}).sort((a, b) => rank(a) - rank(b));
  const parts = keys.filter((k) => counts[k] > 0).map((k) => L(`plog.n.${k}`, { n: counts[k] }));
  return parts.length ? parts.join(", ") : L("plog.none_hidden");
}

/** Did this entry hide anything: a placeholder, a withheld value, rows or groups left out? */
const hidSomething = (e) => Object.values(e.counts || {}).some((n) => n > 0);

/** "Only what hid something", kept for the next time on this computer (it may not be: then it starts off). */
const ONLY_HID = "tk.privacyLog.onlyHid";
function rememberedOnlyHid() {
  try {
    return localStorage.getItem(ONLY_HID) === "1";
  } catch {
    return false;
  }
}
function rememberOnlyHid(on) {
  try {
    localStorage.setItem(ONLY_HID, on ? "1" : "0");
  } catch {
    /* not kept: fine */
  }
}

function kindText(e) {
  if (e.kind === "tool") return L("plog.kind.tool", { source: e.source });
  if (e.kind === "app") return L("plog.kind.app");
  if (e.kind === "chat") return L("plog.kind.chat");
  if (e.kind === "name") return L("plog.kind.name");
  if (e.kind === "explain") return L("plog.kind.explain");
  if (e.kind === "clarifier") return L("plog.kind.clarifier");
  return L("plog.kind.request");
}

/** Color JSON from `at` (a `{` or `[`) to its matching close, or the end: `cls[i]` is the class of character i. */
function lexJson(t, at, cls) {
  let i = at;
  let depth = 0;
  while (i < t.length) {
    const c = t[i];
    if (c === '"') {
      let j = i + 1;
      while (j < t.length && t[j] !== '"') j += t[j] === "\\" ? 2 : 1;
      j = Math.min(j + 1, t.length);
      let k = j;
      while (k < t.length && /\s/.test(t[k])) k++;
      cls.fill(t[k] === ":" ? "hl-attr" : "hl-string", i, j);
      i = j;
    } else if (c === "{" || c === "[") {
      depth++;
      cls[i++] = "hl-punct";
    } else if (c === "}" || c === "]") {
      cls[i++] = "hl-punct";
      if (--depth <= 0) return i;
    } else if (c === "," || c === ":") {
      cls[i++] = "hl-punct";
    } else {
      const m = /^(?:-?\d[\d.eE+-]*|true|false|null)/.exec(t.slice(i, i + 32));
      if (m && !/\w/.test(t[i - 1] || "")) {
        cls.fill(/^[a-z]/.test(m[0]) ? "hl-literal" : "hl-number", i, i + m[0].length);
        i += m[0].length;
      } else i++;
    }
  }
  return i;
}

/**
 * The JSON color of each character of `t`, or null: JSON starts with `{` or `[` at the start of a line and its close
 * ends a line (or the text, cut short), so prose such as "[1] Sales chart" stays as it is.
 */
function jsonClasses(t) {
  const cls = new Array(t.length).fill(null);
  const start = /(?:^|\n)[ \t]*(?=[{[]\s*(?:["{[\]}\d-]|true|false|null))/g;
  let m;
  while ((m = start.exec(t))) {
    const at = m.index + m[0].length;
    const end = lexJson(t, at, cls);
    if (!/^[ \t]*(?:\r?\n|$)/.test(t.slice(end, end + 64)) && end < t.length) cls.fill(null, at, end);
    start.lastIndex = Math.max(end, at + 1);
  }
  return cls;
}

/** Where `query` (lower case) is in `text`, as a flag for each character. */
function hitFlags(text, query) {
  const flags = new Array(text.length).fill(false);
  const lower = text.toLowerCase();
  if (!query || lower.length !== text.length) return flags;
  for (let i = lower.indexOf(query); i >= 0; i = lower.indexOf(query, i + query.length)) flags.fill(true, i, i + query.length);
  return flags;
}

/**
 * An entry's parts as lines of pieces: `{text, cls, hit}` for text (its JSON color, and whether `query` matches it),
 * `{part, hit}` for a placeholder. The placeholders are left out of the JSON reading (a real value may have quotes in
 * it): they are always values.
 */
function entryLines(parts, query) {
  const cls = jsonClasses(parts.map((p) => (p.kind ? "x".repeat(p.text.length) : p.text)).join(""));
  const hits = hitFlags(parts.map((p) => p.text).join(""), query);
  const lines = [[]];
  let off = 0;
  for (const p of parts) {
    const end = off + p.text.length;
    if (p.kind) {
      lines.at(-1).push({ part: p, hit: hits.slice(off, end).some(Boolean) });
      off = end;
      continue;
    }
    for (let i = off; i < end; ) {
      if (p.text[i - off] === "\n") {
        lines.push([]);
        i++;
        continue;
      }
      let j = i + 1;
      while (j < end && cls[j] === cls[i] && hits[j] === hits[i] && p.text[j - off] !== "\n") j++;
      lines.at(-1).push({ text: p.text.slice(i - off, j - off), cls: cls[i], hit: hits[i] });
      i = j;
    }
    off = end;
  }
  return lines;
}

/** One piece of a line as a node: a placeholder's mark (`data-ph` says which), or text colored and highlighted. */
function pieceNode(piece) {
  if (piece.part) {
    const p = piece.part;
    const mark = document.createElement("mark");
    mark.className = `plog-mark${p.real ? " real" : ""}${piece.hit ? " hit" : ""}`;
    mark.dataset.ph = p.placeholder || "[withheld]";
    mark.textContent = p.text;
    mark.title = p.placeholder ? L("plog.sent_as", { placeholder: p.placeholder }) : L("plog.withheld");
    return mark;
  }
  let node = document.createTextNode(piece.text);
  if (piece.cls) {
    const span = document.createElement("span");
    span.className = piece.cls;
    span.append(node);
    node = span;
  }
  if (piece.hit) {
    const hit = document.createElement("mark");
    hit.className = "plog-hit";
    hit.append(node);
    node = hit;
  }
  return node;
}

/** Lines kept around each line that hid something, and the fewest lines worth folding away. */
const CONTEXT = 2;
const FOLD_MIN = 6;

/**
 * The entry's lines to show. With `fold`, only the lines with a placeholder or a search match and `CONTEXT` lines around
 * them, the others folded into a button that shows them (`opened` keeps which, by their first line; `onOpen` redraws).
 */
function linesNode(lines, { fold, opened, onOpen }) {
  const wanted = lines.map((l) => l.some((p) => p.part || p.hit));
  const show = wanted.map(() => !fold || !wanted.some(Boolean));
  if (fold) {
    wanted.forEach((w, i) => {
      if (w) show.fill(true, Math.max(0, i - CONTEXT), Math.min(lines.length, i + CONTEXT + 1));
    });
  }
  const out = document.createDocumentFragment();
  const addLine = (i) => {
    out.append(...lines[i].map(pieceNode));
    if (i < lines.length - 1) out.append("\n");
  };
  for (let i = 0; i < lines.length; ) {
    if (show[i]) {
      addLine(i++);
      continue;
    }
    let j = i;
    while (j < lines.length && !show[j]) j++;
    if (j - i < FOLD_MIN || opened.has(i)) {
      for (let k = i; k < j; k++) addLine(k);
    } else {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "plog-fold";
      btn.textContent = L("plog.fold", { n: j - i });
      const from = i;
      btn.addEventListener("click", () => {
        opened.add(from);
        onOpen();
      });
      out.append(btn, j < lines.length ? "\n" : "");
    }
    i = j;
  }
  return out;
}

/** Each placeholder in an entry once, with how often it appears and its real value when shown: the most frequent first. */
function replacements(parts) {
  const rows = new Map();
  for (const p of parts) {
    if (!p.kind) continue;
    const key = p.placeholder || "[withheld]";
    const row = rows.get(key) || { key, withheld: !p.placeholder, real: p.real ? p.text : null, n: 0 };
    row.n++;
    rows.set(key, row);
  }
  return [...rows.values()].sort((a, b) => b.n - a.n);
}

export async function cmdPrivacyLog() {
  let data;
  try {
    data = await call("privacy_log");
  } catch (e) {
    return flash(errText(e), true);
  }
  await showOverlay("privacy-log", (card, close) => {
    card.classList.add("wide");
    card.innerHTML = `<div><h2>${L("plog.heading")}</h2><p class="sub"></p><p class="note off" hidden></p></div>
      <div class="plog-filters">
        <input class="filter plog-search" type="search" placeholder="${esc(L("plog.search"))}" spellcheck="false" autocomplete="off">
        <label class="toggle plog-hid"><input type="checkbox"><span>${esc(L("plog.only_hidden"))}</span></label>
      </div>
      <ul class="lib-list plog-list" role="list"></ul>
      <p class="note empty" hidden></p>
      <div class="plog-entry" hidden>
        <div class="plog-head"><span class="what"></span><label class="toggle plog-reveal"><input type="checkbox"><span><strong>${L("plog.reveal")}</strong><span class="desc">${L("plog.reveal.note")}</span></span></label></div>
        <section class="plog-reps" hidden>
          <div class="plog-reps-head"><strong>${esc(L("plog.reps"))}</strong>
            <span class="plog-nav" hidden><button type="button" class="prev" title="${esc(L("plog.prev"))}" aria-label="${esc(L("plog.prev"))}">‹</button><span class="at"></span><button type="button" class="next" title="${esc(L("plog.next"))}" aria-label="${esc(L("plog.next"))}">›</button></span></div>
          <div class="plog-rep head" aria-hidden="true"><span>${esc(L("plog.reps.sent"))}</span><span>${esc(L("plog.reps.real"))}</span><span>${esc(L("plog.reps.times"))}</span></div>
          <div class="plog-reps-list" role="list"></div>
          <p class="plog-also" hidden></p>
        </section>
        <label class="toggle plog-foldall"><input type="checkbox" checked><span>${esc(L("plog.fold_only"))}</span></label>
        <pre class="plog-text"></pre>
      </div>
      <div class="actions">
        <button type="button" class="clear">${L("plog.clear")}</button>
        <button type="button" class="back" hidden>${L("plog.back")}</button>
        <button type="button" class="primary done">${L("common.done")}</button>
      </div>`;
    const sub = card.querySelector(".sub");
    const off = card.querySelector(".off");
    const list = card.querySelector(".plog-list");
    const empty = card.querySelector(".empty");
    const pane = card.querySelector(".plog-entry");
    const what = card.querySelector(".what");
    const pre = card.querySelector(".plog-text");
    const reveal = card.querySelector(".plog-reveal input");
    const reps = card.querySelector(".plog-reps");
    const repsList = card.querySelector(".plog-reps-list");
    const also = card.querySelector(".plog-also");
    const nav = card.querySelector(".plog-nav");
    const navAt = nav.querySelector(".at");
    const foldAll = card.querySelector(".plog-foldall input");
    const back = card.querySelector(".back");
    const clear = card.querySelector(".clear");
    const filters = card.querySelector(".plog-filters");
    const search = card.querySelector(".plog-search");
    const onlyHid = card.querySelector(".plog-hid input");
    onlyHid.checked = rememberedOnlyHid();
    let shown = null; // the entry open now
    let query = ""; // what is searched for, in lower case
    let hits = null; // the ids whose text has `query` in it
    let asked = 0; // the latest search asked, so an older answer is dropped
    // The entry open now, as fetched and in lines; the folds opened in it; the placeholder picked in the list and
    // which of its places is in view.
    let entry = null;
    let lines = [];
    const opened = new Set();
    let picked = null;
    let at = 0;

    /** An entry's kind, model, tool and prompt, for the search. */
    const about = (e) => `${kindText(e)} ${e.model} ${e.source} ${e.prompt || ""}`.toLowerCase();
    const matching = () =>
      data.entries.filter((e) => (!onlyHid.checked || hidSomething(e)) && (!query || about(e).includes(query) || hits?.has(e.id)));

    const showList = () => {
      shown = null;
      pane.hidden = true;
      back.hidden = true;
      list.hidden = false;
      filters.hidden = !data.entries.length;
      clear.hidden = !data.entries.length;
      empty.textContent = data.entries.length ? L("plog.no_match") : L("plog.empty");
      empty.hidden = list.children.length > 0;
    };

    const drawList = () => {
      list.replaceChildren(
        ...matching().map((e) => {
          const li = document.createElement("li");
          li.innerHTML = `<span class="body"><span class="t"></span><span class="p q" hidden></span><span class="p"></span></span><button type="button" class="open"></button>`;
          li.querySelector(".t").textContent = kindText(e);
          if (e.prompt) {
            const q = li.querySelector(".q");
            q.hidden = false;
            q.textContent = e.prompt;
            q.title = e.prompt;
          }
          li.querySelector(".p").textContent = `${ago(e.at)} · ${e.model} · ${countsText(e.counts)}`;
          const btn = li.querySelector(".open");
          btn.textContent = L("plog.view");
          btn.addEventListener("click", () => open(e));
          return li;
        })
      );
      showList();
    };

    onlyHid.addEventListener("change", () => {
      rememberOnlyHid(onlyHid.checked);
      drawList();
    });

    let typing = 0;
    search.addEventListener("input", () => {
      clearTimeout(typing);
      typing = setTimeout(async () => {
        const q = search.value.trim().toLowerCase();
        const n = ++asked;
        let found = null;
        if (q) {
          try {
            found = new Set(await call("privacy_log_search", { query: q }));
          } catch (e) {
            flash(errText(e), true);
          }
        }
        if (n !== asked) return;
        query = q;
        hits = found;
        if (!shown) drawList();
      }, 200);
    });

    /** The marks of the picked placeholder, in order. */
    const pickedMarks = () => [...pre.querySelectorAll("mark.plog-mark")].filter((m) => m.dataset.ph === picked);

    /** Put the picked placeholder's place `i` (wrapping round) in view, its other places marked too. */
    const go = (i, scroll = true) => {
      const marks = pickedMarks();
      pre.querySelectorAll("mark.plog-mark.picked, mark.plog-mark.current").forEach((m) => m.classList.remove("picked", "current"));
      if (!marks.length) return void (nav.hidden = true);
      at = (i + marks.length) % marks.length;
      marks.forEach((m) => m.classList.add("picked"));
      marks[at].classList.add("current");
      nav.hidden = false;
      navAt.textContent = L("plog.at", { i: at + 1, n: marks.length });
      if (scroll) pre.scrollTop = Math.max(0, marks[at].offsetTop - pre.offsetTop - pre.clientHeight / 3);
    };

    const pick = (key) => {
      picked = key;
      repsList.querySelectorAll(".plog-rep").forEach((r) => r.setAttribute("aria-current", String(r.dataset.ph === key)));
      go(0);
    };

    /** The text, folded or not; the picked placeholder kept marked without moving the view. */
    const paint = () => {
      const top = pre.scrollTop;
      pre.replaceChildren(linesNode(lines, { fold: foldAll.checked, opened, onOpen: paint }));
      pre.scrollTop = top;
      if (picked) go(at, false);
    };

    /** The list of what was replaced: one row per placeholder, its real value once shown; rows and groups left out below. */
    const drawReps = () => {
      const rows = replacements(entry.parts);
      if (picked && !rows.some((r) => r.key === picked)) picked = null;
      repsList.replaceChildren(
        ...rows.map((r) => {
          const row = document.createElement("button");
          row.type = "button";
          row.className = "plog-rep";
          row.setAttribute("role", "listitem");
          row.dataset.ph = r.key;
          row.setAttribute("aria-current", String(r.key === picked));
          row.innerHTML = `<span class="ph"></span><span class="real"></span><span class="n"></span>`;
          row.querySelector(".ph").textContent = r.key;
          const real = row.querySelector(".real");
          if (r.withheld) real.textContent = L("plog.withheld");
          else if (!reveal.checked) real.textContent = "—";
          else real.textContent = r.real ?? L("plog.reps.unknown");
          real.classList.toggle("muted", r.withheld || !reveal.checked || r.real == null);
          row.querySelector(".n").textContent = String(r.n);
          row.addEventListener("click", () => (picked === r.key ? go(at + 1) : pick(r.key)));
          return row;
        })
      );
      const left = Object.fromEntries(["rows_withheld", "groups_withheld"].filter((k) => entry.counts?.[k] > 0).map((k) => [k, entry.counts[k]]));
      also.hidden = !Object.keys(left).length;
      also.textContent = also.hidden ? "" : L("plog.also", { what: countsText(left) });
      reps.hidden = !rows.length && also.hidden;
      if (!picked) nav.hidden = true;
    };

    /** Fetch the entry open now and show it. `flip`: the real values were just shown or hidden, so the view stays
     * where it was and the marks flash, to show what changed. */
    const draw = async ({ flip = false } = {}) => {
      try {
        entry = await call("privacy_log_entry", { id: shown.id, reveal: reveal.checked });
      } catch (e) {
        return flash(errText(e), true);
      }
      what.textContent = `${kindText(entry)} · ${entry.model} · ${ago(entry.at)} · ${countsText(entry.counts)}`;
      lines = entryLines(entry.parts, query);
      drawReps();
      if (!flip) pre.scrollTop = 0;
      paint();
      if (flip) {
        pre.querySelectorAll("mark.plog-mark").forEach((m) => m.classList.add("flash"));
        setTimeout(() => pre.querySelectorAll("mark.plog-mark.flash").forEach((m) => m.classList.remove("flash")), 1200);
        return;
      }
      // The first match in view.
      const hit = pre.querySelector(".plog-hit, .plog-mark.hit");
      if (hit) pre.scrollTop = Math.max(0, hit.offsetTop - pre.offsetTop - pre.clientHeight / 3);
    };

    const open = (e) => {
      shown = e;
      entry = null;
      lines = [];
      opened.clear();
      picked = null;
      at = 0;
      reveal.checked = false;
      foldAll.checked = true;
      list.hidden = true;
      empty.hidden = true;
      filters.hidden = true;
      clear.hidden = true;
      pane.hidden = false;
      back.hidden = false;
      draw();
    };

    const render = () => {
      const n = data.entries.length;
      const total = countsText(data.total);
      sub.textContent = n ? L("plog.sub", { count: L("count.plog", { n }), total, days: data.keep_days }) : L("plog.sub_none", { days: data.keep_days });
      off.hidden = data.on;
      off.textContent = L("plog.off");
      drawList();
    };

    // First click arms the button, the second clears.
    let timer = 0;
    clear.addEventListener("click", async () => {
      if (!clear.classList.contains("armed")) {
        clear.classList.add("armed");
        clear.textContent = L("common.confirm");
        timer = setTimeout(() => {
          clear.classList.remove("armed");
          clear.textContent = L("plog.clear");
        }, 3000);
        return;
      }
      clearTimeout(timer);
      try {
        await call("privacy_log_clear");
      } catch (e) {
        return flash(errText(e), true);
      }
      clear.classList.remove("armed");
      clear.textContent = L("plog.clear");
      data = { ...data, entries: [], total: {} };
      search.value = "";
      query = "";
      hits = null;
      flash(L("plog.cleared"));
      render();
    });
    reveal.addEventListener("change", () => shown && draw({ flip: true }));
    foldAll.addEventListener("change", () => entry && paint());
    nav.querySelector(".prev").addEventListener("click", () => go(at - 1));
    nav.querySelector(".next").addEventListener("click", () => go(at + 1));
    back.addEventListener("click", showList);
    card.querySelector(".done").addEventListener("click", () => close(null));
    render();
    return { onEscape: () => (shown ? showList() : close(null)) };
  });
}
