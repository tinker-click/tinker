// /rename and the App menu's Rename...: give the app on screen a new name.

import { call, canUseModel } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { front, renderRail, renderTask } from "../stage/tasks.js";
import { showOverlay } from "../overlays.js";

const hasApp = () => !!(front.widget && front.widgetId);

/** Save the name, and show it wherever the app's title is on screen. */
async function save(t, name) {
  const title = await call("rename_current_app", { task: t.id, title: name });
  t.widgetTitle = title;
  renderTask(t);
  if (t === front) renderRail();
  return title;
}

async function suggest(t) {
  return call("suggest_app_name", { task: t.id });
}

/** /rename New name sets it; /rename alone asks the model for one. */
export async function cmdRename(arg) {
  const t = front;
  if (!hasApp()) return flash(L("msg.open_app_first"), true);
  try {
    let name = (arg || "").trim();
    if (!name) {
      flash(L("rename.thinking"));
      name = await suggest(t);
    }
    flash(L("rename.done", { name: await save(t, name) }));
  } catch (e) {
    flash(errText(e), true);
  }
}

/** The App menu's Rename...: a card with the current name, Suggest, Cancel and Save. */
export async function cmdRenameDialog() {
  const t = front;
  if (!hasApp()) return flash(L("msg.open_app_first"), true);
  const name = await showOverlay("rename", (card, close) => {
    card.classList.add("rename");
    card.innerHTML = `<div><h2></h2></div>
      <input class="rename-input" type="text" maxlength="80" autocomplete="off" spellcheck="false" />
      <p class="rename-error" role="alert" hidden></p>
      <div class="actions"><button type="button" class="suggest"></button>
      <button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="primary yes">${L("common.save")}<kbd>${L("help.k.enter")}</kbd></button></div>`;
    card.querySelector("h2").textContent = L("rename.title");
    const input = card.querySelector(".rename-input");
    input.value = t.widgetTitle || "";
    input.setAttribute("aria-label", L("rename.title"));
    const error = card.querySelector(".rename-error");
    const yes = card.querySelector(".yes");
    const ask = card.querySelector(".suggest");
    ask.textContent = L("rename.suggest");
    ask.hidden = !canUseModel();
    const sync = () => (yes.disabled = !input.value.trim());
    input.addEventListener("input", sync);
    sync();
    ask.addEventListener("click", async () => {
      ask.disabled = true;
      error.hidden = true;
      try {
        input.value = await suggest(t);
        sync();
        input.focus();
        input.select();
      } catch (e) {
        error.textContent = errText(e);
        error.hidden = false;
      } finally {
        ask.disabled = false;
      }
    });
    const go = () => !yes.disabled && close(input.value);
    yes.addEventListener("click", go);
    card.querySelector(".cancel").addEventListener("click", () => close(null));
    input.focus();
    input.select();
    return { onEnter: go, onEscape: () => close(null) };
  });
  if (name === null || name === undefined) return;
  try {
    await save(t, name);
  } catch (e) {
    flash(errText(e), true);
  }
}
