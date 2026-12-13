// Overlays: pickers, forms, information cards and approval dialogs.

import { call, setStatus, status } from "./core/api.js";
import { card, input, overlay, passwordField, wireEyes } from "./core/dom.js";
import { errText, L } from "./core/i18n.js";
import { esc } from "./core/util.js";
import { taskLabel, tasks } from "./stage/tasks.js";
import { isBrowsing } from "./stage/browser.js";

let overlayChain = Promise.resolve();

export let current = null; // { kind, close, id }

export const cancelledApprovals = new Set(); // approval ids whose task stopped

/**
 * Queue a modal card. `build(card, close, signal)` fills the card and may return
 * { onEscape, onEnter } handlers. Resolves with the value passed to close(),
 * or with null right away if `skip()` says the card is no longer wanted.
 * `card` is the same element for every overlay: listeners added to it (or to
 * window) take `{ signal }`, which aborts on close, or they pile up and run again
 * on the next card.
 */
export function showOverlay(kind, build, { id, skip } = {}) {
  const run = () =>
    new Promise((resolve) => {
      if (skip?.()) return resolve(null);
      let handlers = {};
      const life = new AbortController();
      const onKey = (e) => {
        // An icon button (the password eye, the reload and folder buttons of /connectors) takes Enter itself.
        if (e.key === "Enter" && e.target.closest?.(".icon-btn")) return;
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          handlers.onEscape ? handlers.onEscape() : close(null);
        } else if (e.key === "Enter" && !e.shiftKey && handlers.onEnter) {
          e.preventDefault();
          e.stopPropagation();
          handlers.onEnter();
        }
      };
      const close = (value) => {
        if (current?.close !== close) return;
        current = null;
        life.abort();
        document.removeEventListener("keydown", onKey, true);
        overlay.hidden = true;
        card.replaceChildren();
        if (isBrowsing()) call("browser_visible", { visible: true }).catch(() => {});
        resolve(value);
        if (!current) input.focus();
      };
      current = { kind, close, id, dismiss: () => (handlers.onEscape ? handlers.onEscape() : close(null)) };
      if (isBrowsing()) call("browser_visible", { visible: false }).catch(() => {});
      card.className = ""; // per-overlay modifiers (e.g. .wide) never leak
      card.replaceChildren();
      overlay.hidden = false;
      document.addEventListener("keydown", onKey, true);
      handlers = build(card, close, life.signal) || {};
    });
  const p = overlayChain.then(run);
  overlayChain = p.catch(() => {});
  return p;
}

/** Close the open card as Escape would (a card with its own Escape handler, like /art, undoes what it previewed). Cards that need an answer stay. */
export async function dismissOverlay() {
  for (let i = 0; i < 3 && current && !["approval", "system", "lock", "signin"].includes(current.kind); i++) {
    const before = current;
    before.dismiss();
    await Promise.resolve();
    if (current === before) break; // it kept itself open (it asked something first)
  }
}

overlay.addEventListener("mousedown", (e) => {
  // Clicking outside dismisses simple cards, but never approvals or the editor.
  if (e.target === overlay && current && !["approval", "system", "lock", "signin", "connector", "art"].includes(current.kind)) current.close(null);
});

/**
 * `onRemove(item)` makes items with `removable: true` show an ✕ that deletes them without closing the list.
 * `multi` lets several be ticked (a click or Space ticks one) and resolves with their values, in list order,
 * when `submitLabel`'s button or Enter is pressed; Enter with none ticked takes the highlighted one.
 */
export function picker({ heading, sub = "", items, currentValue, filter = false, allowCustom = false, customHint = "", onRemove, multi = false, submitLabel = L("common.save") }) {
  items = [...items];
  return showOverlay("picker", (card, close) => {
    if (multi) card.classList.add("picker-multi");
    card.innerHTML = `<div><h2></h2><p class="sub"></p></div>
      ${filter ? `<input class="filter" placeholder="${esc(L("picker.filter"))}" spellcheck="false">` : ""}
      <ul class="list" role="listbox"${multi ? ' aria-multiselectable="true"' : ""}></ul>
      ${multi ? `<div class="actions"><button type="button" class="all"></button><button type="button" class="cancel">${esc(L("common.cancel"))}</button><button type="button" class="primary ok"></button></div>` : ""}
      <div class="foot">${esc(L(multi ? "picker.foot_multi" : "picker.foot"))}</div>`;
    card.querySelector("h2").textContent = heading;
    const subEl = card.querySelector(".sub");
    subEl.textContent = sub;
    subEl.hidden = !sub;
    const list = card.querySelector(".list");
    const box = card.querySelector(".filter");
    let shown = items;
    let sel = Math.max(0, items.findIndex((i) => i.value === currentValue));
    const chosen = new Set();
    const ok = card.querySelector(".ok");
    const all = card.querySelector(".all");
    const finish = () => close(items.filter((i) => chosen.has(i.value)).map((i) => i.value));
    const toggle = (item) => {
      chosen.has(item.value) ? chosen.delete(item.value) : chosen.add(item.value);
      render();
    };
    if (multi) {
      card.querySelector(".cancel").addEventListener("click", () => close(null));
      ok.addEventListener("click", finish);
      // Ticks every app the filter shows, or clears them when they are all ticked.
      all.addEventListener("click", () => {
        const every = shown.length && shown.every((i) => chosen.has(i.value));
        for (const i of shown) every ? chosen.delete(i.value) : chosen.add(i.value);
        render();
        (box || card).focus();
      });
    }

    const render = () => {
      const q = (box?.value || "").trim();
      const ql = q.toLowerCase();
      shown = ql ? items.filter((i) => (i.label + " " + (i.detail || "") + " " + i.value).toLowerCase().includes(ql)) : items;
      if (allowCustom && q && !shown.some((i) => i.value === q)) shown = [...shown, { value: q, label: q, detail: customHint }];
      sel = Math.min(sel, Math.max(0, shown.length - 1));
      list.replaceChildren(
        ...shown.map((item, i) => {
          const li = document.createElement("li");
          li.className = i === sel ? "sel" : "";
          li.setAttribute("role", "option");
          if (multi) li.setAttribute("aria-selected", String(chosen.has(item.value)));
          li.innerHTML = `<span class="label"></span><span class="detail"></span><span class="check"></span>`;
          li.querySelector(".label").textContent = item.label;
          li.querySelector(".detail").textContent = item.detail || "";
          li.querySelector(".check").textContent = !multi && item.value === currentValue ? "✓" : "";
          if (multi) {
            // The row's click ticks it; the box only shows the state.
            const tick = document.createElement("input");
            tick.type = "checkbox";
            tick.tabIndex = -1;
            tick.checked = chosen.has(item.value);
            tick.setAttribute("aria-hidden", "true");
            li.prepend(tick);
          }
          if (item.swatch) {
            const img = document.createElement("img");
            img.className = "swatch";
            img.alt = "";
            img.src = item.swatch;
            li.prepend(img);
          }
          if (onRemove && item.removable) {
            const x = document.createElement("button");
            x.type = "button";
            x.className = "remove";
            x.textContent = "✕";
            x.title = L("picker.delete", { label: item.label });
            x.setAttribute("aria-label", L("picker.delete", { label: item.label }));
            x.addEventListener("click", (e) => {
              e.stopPropagation();
              if (onRemove(item) === false) return;
              items = items.filter((o) => o !== item);
              if (item.value === currentValue) currentValue = undefined;
              render();
            });
            li.append(x);
          }
          li.addEventListener("click", () => (multi ? toggle(item) : close(item.value)));
          li.addEventListener("mousemove", () => {
            if (sel !== i) {
              sel = i;
              render();
            }
          });
          return li;
        })
      );
      list.children[sel]?.scrollIntoView({ block: "nearest" });
      if (multi) {
        ok.textContent = chosen.size ? `${submitLabel} (${chosen.size})` : submitLabel;
        ok.disabled = !chosen.size;
        all.textContent = L(shown.length && shown.every((i) => chosen.has(i.value)) ? "picker.select_none" : "picker.select_all");
        all.disabled = !shown.length;
      }
    };
    const move = (d) => {
      if (!shown.length) return;
      sel = (sel + d + shown.length) % shown.length;
      render();
    };
    const keys = (e) => {
      if (e.key === "ArrowDown") (e.preventDefault(), move(1));
      if (e.key === "ArrowUp") (e.preventDefault(), move(-1));
      // Space ticks the highlighted one, unless it is part of what is being typed in the filter.
      if (multi && e.key === " " && !box?.value && shown[sel]) (e.preventDefault(), toggle(shown[sel]));
    };
    (box || card).addEventListener("keydown", keys);
    if (box) box.addEventListener("input", () => ((sel = 0), render()));
    else card.tabIndex = -1;
    render();
    (box || card).focus();
    if (multi) return { onEnter: () => (chosen.size ? finish() : shown[sel] && close([shown[sel].value])) };
    return { onEnter: () => shown[sel] && close(shown[sel].value) };
  });
}

export function formCard({ heading, sub = "", note = "", fields, submitLabel = L("common.save") }) {
  return showOverlay("form", (card, close) => {
    card.innerHTML = `<div><h2></h2><p class="sub"></p></div><div class="fields"></div>
      <p class="note"></p><div class="actions"><button type="button" class="cancel">${L("common.cancel")}</button>
      <button type="button" class="primary ok"></button></div>`;
    card.querySelector("h2").textContent = heading;
    card.querySelector(".sub").textContent = sub;
    card.querySelector(".note").textContent = note;
    card.querySelector(".ok").textContent = submitLabel;
    const wrap = card.querySelector(".fields");
    wrap.style.cssText = "display:flex;flex-direction:column;gap:12px";
    const inputs = fields.map((f) => {
      const label = document.createElement("label");
      label.textContent = f.label;
      const el = document.createElement("input");
      el.className = "text";
      el.type = f.type || "text";
      el.value = f.value || "";
      el.placeholder = f.placeholder || "";
      el.spellcheck = false;
      el.autocomplete = "off";
      label.appendChild(el);
      if (f.type === "password") {
        // The show/hide eye: this same input, moved into the wrapper that carries the button.
        label.insertAdjacentHTML("beforeend", passwordField(""));
        label.lastElementChild.prepend(el);
      }
      wrap.appendChild(label);
      return el;
    });
    wireEyes(wrap);
    const submit = () => close(Object.fromEntries(fields.map((f, i) => [f.name, f.raw ? inputs[i].value : inputs[i].value.trim()])));
    card.querySelector(".ok").addEventListener("click", submit);
    card.querySelector(".cancel").addEventListener("click", () => close(null));
    inputs[0]?.focus();
    return { onEnter: submit };
  });
}

export function infoCard(heading, html, cls = "") {
  return showOverlay("info", (card, close) => {
    if (cls) card.className = cls;
    card.innerHTML = `<h2></h2>${html}<div class="actions"><button type="button" class="primary">${L("common.close")}</button></div>`;
    card.querySelector("h2").textContent = heading;
    const btn = card.querySelector("button");
    btn.addEventListener("click", () => close(null));
    btn.focus();
    return { onEnter: () => close(null) };
  });
}

/**
 * The server keeps the model until the person confirms their address. Verified! asks it
 * again (no timer does); Resend email mails a new link. Resolves true once confirmed.
 */
export function confirmEmailCard() {
  return showOverlay("info", (card, close) => {
    card.innerHTML = `<div><h2></h2><p class="sub"></p></div><p class="note" aria-live="polite"></p>
      <div class="actions"><button type="button" class="resend"></button><button type="button" class="primary verified"></button></div>`;
    card.querySelector("h2").textContent = L("confirm.heading");
    card.querySelector(".sub").textContent = L("err.unconfirmed");
    card.querySelector(".resend").textContent = L("confirm.resend");
    card.querySelector(".verified").textContent = L("confirm.verified");
    const note = card.querySelector(".note");
    const say = (text, error = false) => {
      note.textContent = text;
      note.className = error ? "err" : "note";
    };
    const buttons = [...card.querySelectorAll("button")];
    const busy = async (work) => {
      buttons.forEach((b) => (b.disabled = true));
      try {
        await work();
      } catch (e) {
        say(errText(e), true);
      } finally {
        buttons.forEach((b) => (b.disabled = false));
      }
    };
    const verified = () =>
      busy(async () => {
        setStatus(await call("check_confirmation"));
        if (!status.unconfirmed) return close(true);
        say(L("confirm.not_yet"), true);
      });
    card.querySelector(".verified").addEventListener("click", verified);
    card.querySelector(".resend").addEventListener("click", () =>
      busy(async () => {
        await call("resend_confirmation", { language: window.i18n.lang() });
        say(L("confirm.sent"));
      })
    );
    card.querySelector(".verified").focus();
    return { onEnter: verified };
  });
}

export async function askApproval(req) {
  const decision = await showOverlay(
    "approval",
    (card, close) => {
      card.innerHTML = `<div><span class="pill"></span><h2></h2></div><pre class="detail"></pre>
        <div class="actions"><button type="button" data-d="deny">${L("approval.deny")}<kbd>${L("help.k.esc")}</kbd></button>
        <button type="button" data-d="session"></button>
        <button type="button" class="primary" data-d="once">${L("approval.once")}<kbd>${L("help.k.enter")}</kbd></button></div>`;
      const who = L(req.origin === "widget" ? "approval.widget" : "approval.host");
      const t = tasks.get(req.task);
      // With several tasks, say which one is asking.
      card.querySelector(".pill").textContent = t && tasks.size > 1 ? `${taskLabel(t)} · ${who}` : who;
      card.querySelector("h2").textContent = req.title;
      card.querySelector(".detail").textContent = req.detail;
      const sessionBtn = card.querySelector('[data-d="session"]');
      sessionBtn.textContent = req.session_label;
      sessionBtn.hidden = !req.session_label; // sending mail is confirmed every time
      for (const b of card.querySelectorAll("button")) b.addEventListener("click", () => close(b.dataset.d));
      card.querySelector('[data-d="once"]').focus();
      return { onEscape: () => close("deny"), onEnter: () => close("once") };
    },
    { id: req.id, skip: () => cancelledApprovals.has(req.id) }
  );
  if (decision) await call("resolve_approval", { id: req.id, decision }).catch(() => {});
}
