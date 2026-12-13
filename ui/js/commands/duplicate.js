// /app-duplicate and the App menu's Duplicate...: copy the app on screen under a new name, and show the copy.

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { front } from "../stage/tasks.js";
import { showOverlay } from "../overlays.js";
import { openCached } from "./app-files.js";

const hasApp = () => !!(front.widget && front.widgetId);

/** The copy must not keep the original's name. */
const sameName = (a, b) => a.trim().toLowerCase() === (b || "").trim().toLowerCase();

async function duplicate(t, name) {
  const copy = await call("duplicate_current_app", { task: t.id, title: name });
  await openCached(copy.id);
  flash(L("duplicate.done", { name: copy.title }));
}

/** /app-duplicate New name copies it at once; /app-duplicate alone asks for the name. */
export async function cmdDuplicate(arg) {
  const t = front;
  if (!hasApp()) return flash(L("msg.open_app_first"), true);
  const name = (arg || "").trim();
  if (!name) return cmdDuplicateDialog();
  if (sameName(name, t.widgetTitle)) return flash(L("duplicate.same_name"), true);
  try {
    await duplicate(t, name);
  } catch (e) {
    flash(errText(e), true);
  }
}

/** The App menu's Duplicate...: a card with a new name for the copy (the original's, marked as a copy), Cancel and Duplicate. */
export async function cmdDuplicateDialog() {
  const t = front;
  if (!hasApp()) return flash(L("msg.open_app_first"), true);
  const original = t.widgetTitle || "";
  const name = await showOverlay("duplicate", (card, close) => {
    card.classList.add("rename");
    card.innerHTML = `<div><h2></h2></div>
      <input class="rename-input" type="text" maxlength="80" autocomplete="off" spellcheck="false" />
      <p class="rename-error" role="alert" hidden></p>
      <div class="actions"><button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="primary yes"><span></span><kbd>${L("help.k.enter")}</kbd></button></div>`;
    card.querySelector("h2").textContent = L("duplicate.title");
    card.querySelector(".yes span").textContent = L("duplicate.button");
    const input = card.querySelector(".rename-input");
    input.value = L("duplicate.copy_name", { title: original });
    input.setAttribute("aria-label", L("duplicate.title"));
    const error = card.querySelector(".rename-error");
    error.textContent = L("duplicate.same_name");
    const yes = card.querySelector(".yes");
    const sync = () => {
      const same = sameName(input.value, original);
      error.hidden = !same;
      yes.disabled = !input.value.trim() || same;
    };
    input.addEventListener("input", sync);
    sync();
    const go = () => !yes.disabled && close(input.value);
    yes.addEventListener("click", go);
    card.querySelector(".cancel").addEventListener("click", () => close(null));
    input.focus();
    input.select();
    return { onEnter: go, onEscape: () => close(null) };
  });
  if (name === null || name === undefined) return;
  try {
    await duplicate(t, name);
  } catch (e) {
    flash(errText(e), true);
  }
}
