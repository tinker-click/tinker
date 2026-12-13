// /prompts-show: every earlier request with its follow-ups, newest first, to copy, put back in the message box or delete.
// The document button beside the message box: the prompts that made the app on screen, first to last,
// in a window over the right side of this one (prompts-window.html).

import { call } from "../core/api.js";
import { appPromptsBtn, input } from "../core/dom.js";
import { L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { esc, seconds, setInput, tokens } from "../core/util.js";
import { showOverlay } from "../overlays.js";
import { sg } from "../composer/suggest.js";
import { front } from "../stage/tasks.js";
import { themeTokens } from "../theme-sync.js";

/**
 * /prompts-show: a tree with each conversation's first request and its follow-ups under it, and a filter.
 * Copy puts a prompt on the clipboard, Use sends it to the message box and closes, Delete forgets it
 * (after a second click; on a first request, with its follow-ups).
 */
export async function cmdPromptsShow() {
  let threads;
  try { threads = await call("get_prompt_threads"); } catch (e) { return flash(e, true); }
  if (!threads.length) return flash(L("pshow.none"));
  const costs = new Map(threads.flatMap((t) => Object.entries(t.costs || {})));
  const open = new Set(); // first requests whose follow-ups are shown
  await showOverlay("prompts-show", (card, close) => {
    card.classList.add("wide");
    card.innerHTML = `<div><h2></h2><p class="sub"></p></div>
      <input class="filter" placeholder="${esc(L("picker.filter"))}" spellcheck="false">
      <ul class="lib-list pshow-list"></ul>
      <div class="actions"><button type="button" class="primary done">${L("common.close")}</button></div>`;
    card.querySelector("h2").textContent = L("pshow.heading");
    const sub = card.querySelector(".sub");
    const list = card.querySelector(".pshow-list");
    const box = card.querySelector(".filter");
    const use = (p) => {
      close(null);
      setInput(p);
      input.focus();
      input.setSelectionRange(p.length, p.length);
    };

    /** Forget the prompts in `gone` here, in ↑/↓ and in the suggestions. */
    const forget = (gone) => {
      sg.prompts = sg.prompts.filter((x) => !gone.includes(x));
      threads = threads
        .filter((t) => !gone.includes(t.text))
        .map((t) => ({ ...t, follow_ups: t.follow_ups.filter((f) => !gone.includes(f)) }));
    };

    /** One prompt's row: the text, Copy, Use and Delete (`thread`: a first request, deleted with its follow-ups). */
    const row = (p, { thread = null, shown = false } = {}) => {
      const li = document.createElement("li");
      if (!thread) li.className = "follow";
      const n = thread?.follow_ups.length || 0;
      li.innerHTML = `${thread ? `<button type="button" class="twist" aria-expanded="${shown}"${n ? "" : " disabled"}>${n ? (shown ? "▾" : "▸") : ""}</button>` : ""}
        <div class="body"><span class="p"></span>${n ? `<span class="count">${esc(L("pshow.follow_ups", { n }))}</span>` : ""}</div>
        <button type="button" class="open copy">${L("common.copy")}</button>
        <button type="button" class="open use">${L("pshow.use")}</button>
        <button type="button" class="del">${L("common.delete")}</button>`;
      const text = li.querySelector(".p");
      text.textContent = p;
      text.title = p;
      // What its latest turn took and which model answered, in front of the prompt.
      const cost = costs.get(p);
      if (cost) {
        const c = document.createElement("span");
        c.className = "cost";
        c.textContent = `(${seconds(cost.ms)} / ${tokens(cost.tokens)}${cost.model ? ` / ${cost.model}` : ""})`;
        text.prepend(c, " ");
      }
      li.querySelector(".twist")?.addEventListener("click", () => {
        if (open.has(p)) open.delete(p);
        else open.add(p);
        render();
      });
      const copy = li.querySelector(".copy");
      copy.addEventListener("click", async () => {
        try {
          await navigator.clipboard.writeText(p);
          copy.textContent = L("common.copied");
        } catch {
          copy.textContent = L("common.copy_failed");
        }
        setTimeout(() => (copy.textContent = L("common.copy")), 1500);
      });
      li.querySelector(".use").addEventListener("click", () => use(p));
      const del = li.querySelector(".del");
      if (n) del.title = L("pshow.delete_thread");
      let timer = 0;
      del.addEventListener("click", async () => {
        if (!del.classList.contains("armed")) {
          del.classList.add("armed");
          del.textContent = L("common.confirm");
          timer = setTimeout(() => {
            del.classList.remove("armed");
            del.textContent = L("common.delete");
          }, 3000);
          return;
        }
        clearTimeout(timer);
        del.disabled = true;
        try {
          await call("delete_prompt", { text: p, thread: !!thread });
        } catch (e) {
          del.disabled = false;
          return flash(e, true);
        }
        forget(thread ? [p, ...thread.follow_ups] : [p]);
        li.classList.add("gone");
        setTimeout(() => (threads.length ? render() : close(null)), 180);
      });
      return li;
    };

    const render = () => {
      const q = box.value.trim().toLowerCase();
      const hit = (s) => s.toLowerCase().includes(q);
      const rows = [];
      for (const t of threads) {
        const rootHit = !q || hit(t.text);
        const follows = rootHit ? t.follow_ups : t.follow_ups.filter(hit);
        if (!rootHit && !follows.length) continue;
        // Filtering opens the conversations whose follow-ups match.
        const shown = follows.length > 0 && (open.has(t.text) || !rootHit);
        rows.push(row(t.text, { thread: { ...t, follow_ups: rootHit ? t.follow_ups : follows }, shown }));
        if (shown) rows.push(...follows.map((f) => row(f)));
      }
      sub.textContent = L("pshow.sub", { n: rows.filter((r) => !r.classList.contains("follow")).length });
      list.replaceChildren(...rows);
    };
    box.addEventListener("input", render);
    render();
    card.querySelector(".done").addEventListener("click", () => close(null));
    box.focus();
    return {};
  });
}

/** The frame of the app whose prompts the window over this one shows (a new version is a new frame); null while it is closed. */
let shownFrame = null;

function markShown(frame) {
  shownFrame = frame;
  appPromptsBtn.classList.toggle("on", !!frame);
}

function closeAppPrompts() {
  markShown(null);
  call("prompts_window_dismiss").catch(() => {});
}

/** What that window shows for the app in `t`: its versions' requests, oldest first. Null if it has none. */
async function appPromptsContent(t) {
  const data = await call("app_versions", { task: t.id });
  // A copy from the gallery whose owner made the prompts public: theirs first, credited to them.
  const shared = data.shared_prompts?.prompts?.length ? data.shared_prompts : null;
  const prompts = [];
  for (const v of [...data.versions].sort((a, b) => a.version - b.version)) {
    // The copy's first version only repeats the owner's first prompt.
    if (shared && v.provider === "shared") continue;
    const p = (v.kind === "created" || v.kind === "refined") && v.request.trim();
    if (p && p !== prompts.at(-1)) prompts.push(p);
  }
  if (!shared && !prompts.length && data.prompt) prompts.push(...data.prompt.split(" → ").filter(Boolean));
  if (!shared && !prompts.length) return null;
  const items = shared
    ? [
        { credit: shared.by ? L("appprompts.by", { name: shared.by }) : L("appprompts.by_someone") },
        ...shared.prompts.map((p, i) => ({ p, follow: i > 0 })),
        ...(prompts.length ? [{ credit: L("appprompts.yours") }, ...prompts.map((p) => ({ p, follow: true }))] : []),
      ]
    : prompts.map((p, i) => ({ p, follow: i > 0 }));
  return {
    title: data.title || L("appprompts.title"),
    sub: L("appprompts.sub", { n: (shared?.prompts.length || 0) + prompts.length }),
    items,
    labels: {
      copy: L("common.copy"),
      copied: L("common.copied"),
      copy_failed: L("common.copy_failed"),
      use: L("pshow.use"),
      close: L("common.close"),
    },
    theme: themeTokens(),
    reduced: window.tkThemes.reducedMotion(),
  };
}

/** Show the prompts of the app in `t` in the window over this one, which opens if it is not open yet. */
async function showAppPrompts(t) {
  const frame = t.widget;
  markShown(frame);
  try {
    const content = await appPromptsContent(t);
    if (shownFrame !== frame) return; // another app came to the front, or the button was pressed again
    if (!content) {
      closeAppPrompts();
      return false;
    }
    await call("prompts_window_open", { content });
    return true;
  } catch (e) {
    closeAppPrompts();
    flash(e, true);
  }
}

/** The document button: opens the window, or closes it if it is open. */
export async function cmdAppPrompts() {
  if (shownFrame) return closeAppPrompts();
  if (!front.widget || !front.widgetId) return flash(L("msg.open_app_first"), true);
  if ((await showAppPrompts(front)) === false) flash(L("appprompts.none"));
}

appPromptsBtn.addEventListener("click", cmdAppPrompts);

// The window stays with whatever is on screen: another app or a new version, or none.
appPromptsBtn.addEventListener("front-app", () => {
  if (!shownFrame || shownFrame === front.widget) return;
  if (front.widget && front.widgetId) showAppPrompts(front);
  else closeAppPrompts();
});
const reshow = () => shownFrame && showAppPrompts(front);
window.tkThemes.onChange(reshow);
window.i18n.onChange(reshow);

// From Tauri itself: this runs while core/api.js is still loading (it imports the sign-in commands, and so this file).
const { listen } = window.__TAURI__.event;
listen("prompts://closed", () => markShown(null));
listen("prompts://use", ({ payload: p }) => {
  setInput(p);
  input.focus();
  input.setSelectionRange(p.length, p.length);
});
