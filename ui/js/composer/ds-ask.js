// The design system question. From a person's second app on, while nothing is on the stage and they
// have neither picked a design system for their new apps nor skipped the question, a strip above the
// message box offers a few as chips, More… (the Design systems card) and Skip it. It never holds a
// request back. The choice is kept with the account (src-tauri/src/commands/design_systems.rs) and
// the model is told about it at the start of each new app (agent/turn.rs).

import { call, canCreateApps, status } from "../core/api.js";
import { app, dock } from "../core/dom.js";
import { errText, L } from "../core/i18n.js";
import { esc } from "../core/util.js";
import { flash } from "../stage/layout.js";
import { cmdDesignSystems } from "../commands/design-systems.js";

/** How many design systems get a chip; the rest are behind More…. */
const CHIPS = 8;

let el = null;
let answered = false; // picked or skipped: not asked again
let seq = 0;

const signedOut = () => status?.auth?.required && !status.auth.signed_in;

function hide() {
  el?.remove();
  el = null;
}

/** Show or hide the strip for what is on the stage now. */
export async function syncDsAsk() {
  const n = ++seq;
  if (answered || app.classList.contains("active") || !canCreateApps() || signedOut()) return hide();
  let choice, list, apps;
  try {
    [choice, list, apps] = await Promise.all([call("get_design_system_choice"), call("get_design_systems"), call("list_app_briefs", { limit: 1 })]);
  } catch {
    return hide(); // the question is optional
  }
  if (n !== seq) return;
  if (choice.selected || choice.skipped) {
    answered = true;
    return hide();
  }
  if (!apps.length || !list.length || app.classList.contains("active")) return hide();
  show(list);
}

function show(list) {
  if (!el) {
    el = document.createElement("div");
    el.id = "ds-ask";
    el.setAttribute("role", "group");
    el.setAttribute("aria-label", L("dsask.question"));
    dock.querySelector(".composer-wrap").before(el);
  }
  el.innerHTML = `<div class="coach-q"><span class="coach-label">${esc(L("dsask.question"))}</span><span class="chips">${list
    .slice(0, CHIPS)
    .map(
      (d) =>
        `<button type="button" class="chip" data-id="${esc(d.id)}" title="${esc(d.about || d.name)}"><span class="ds-dot" style="background:${esc(d.colors[0]?.value || "transparent")}"></span>${esc(d.name)}</button>`
    )
    .join("")}</span></div><div class="coach-actions"><button type="button" class="ds-more">${esc(L("dsask.more"))}</button><button type="button" class="ds-skip">${esc(L("dsask.skip"))}</button></div>`;
  for (const b of el.querySelectorAll("button")) b.addEventListener("mousedown", (e) => e.preventDefault()); // keep the focus in the box
  for (const b of el.querySelectorAll(".chip")) {
    b.addEventListener("click", () => answer({ selected: b.dataset.id }, list.find((d) => d.id === b.dataset.id)?.name));
  }
  el.querySelector(".ds-more").addEventListener("click", async () => {
    await cmdDesignSystems();
    syncDsAsk();
  });
  el.querySelector(".ds-skip").addEventListener("click", () => answer({ skipped: true }));
}

async function answer(args, name) {
  try {
    await call("set_design_system_choice", args);
  } catch (e) {
    return flash(errText(e), true);
  }
  answered = true;
  hide();
  flash(name ? L("dsask.picked", { name }) : L("dsask.skipped"));
}

// The strip follows the stage: gone while an app is up, back when it is empty again.
let wasActive = app.classList.contains("active");
new MutationObserver(() => {
  const active = app.classList.contains("active");
  if (active !== wasActive) (wasActive = active), syncDsAsk();
}).observe(app, { attributes: true, attributeFilter: ["class"] });
// A design system selected in the card answers the question too.
window.addEventListener("tk-ds-choice", () => syncDsAsk());
