// /export-as-app and App > Add to Start menu…: a shortcut that starts the app on
// screen like a program of its own, in its own window with its own taskbar icon
// (app_shortcut.rs). Windows only for now.

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { front } from "../stage/tasks.js";
import { showOverlay } from "../overlays.js";

/** Only the Windows app makes shortcuts. */
export const canExportAsApp = () => !!window.__TAURI_INTERNALS__ && navigator.userAgent.includes("Windows");

/** The first character a person sees in `name` (a letter, or a whole emoji). */
function initial(name) {
  const text = name.trim();
  if (!text) return "T";
  const first = typeof Intl.Segmenter === "function"
    ? new Intl.Segmenter().segment(text)[Symbol.iterator]().next().value.segment
    : Array.from(text)[0];
  return first.toLocaleUpperCase();
}

/** The app's icon: its initial on the theme's accent, as a 256-pixel PNG data URL. */
function drawIcon(name) {
  const size = 256;
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = size;
  const g = canvas.getContext("2d");
  const css = getComputedStyle(document.documentElement);
  const accent = css.getPropertyValue("--accent").trim() || "#2563eb";
  const fg = css.getPropertyValue("--accent-fg").trim() || "#fff";
  g.fillStyle = accent;
  g.beginPath();
  g.roundRect(8, 8, size - 16, size - 16, 52);
  g.fill();
  const ch = initial(name);
  const emoji = /\p{Extended_Pictographic}/u.test(ch);
  g.fillStyle = fg;
  g.textAlign = "center";
  g.textBaseline = "middle";
  g.font = `${emoji ? 150 : 160}px "Segoe UI Emoji", "Segoe UI", system-ui, sans-serif`;
  g.fillText(ch, size / 2, size / 2 + (emoji ? 8 : 10));
  return canvas.toDataURL("image/png");
}

export async function cmdExportAsApp() {
  const t = front;
  if (!(t.widget && t.widgetId)) return flash(L("msg.open_app_first"), true);
  if (!canExportAsApp()) return flash(L("appexport.windows_only"), true);
  const choice = await showOverlay("app-export", (card, close) => {
    card.classList.add("rename", "app-export");
    card.innerHTML = `<div><h2></h2></div>
      <div class="app-export-row"><img class="app-export-icon" alt="" width="56" height="56" />
      <input class="rename-input" type="text" maxlength="80" autocomplete="off" spellcheck="false" /></div>
      <label class="app-export-check"><input type="checkbox" class="start" checked /> <span></span></label>
      <label class="app-export-check"><input type="checkbox" class="desk" /> <span></span></label>
      <p class="app-export-note"></p>
      <div class="actions">
      <button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="primary yes"></button></div>`;
    card.querySelector("h2").textContent = L("appexport.title");
    const input = card.querySelector(".rename-input");
    const icon = card.querySelector(".app-export-icon");
    const start = card.querySelector(".start");
    const desk = card.querySelector(".desk");
    const yes = card.querySelector(".yes");
    input.value = t.widgetTitle || "";
    input.setAttribute("aria-label", L("appexport.name"));
    start.nextElementSibling.textContent = L("appexport.start_menu");
    desk.nextElementSibling.textContent = L("appexport.desktop");
    card.querySelector(".app-export-note").textContent = L("appexport.note");
    yes.innerHTML = `${L("appexport.create")}<kbd>${L("help.k.enter")}</kbd>`;
    const sync = () => {
      icon.src = drawIcon(input.value || t.widgetTitle || "");
      yes.disabled = !input.value.trim() || !(start.checked || desk.checked);
    };
    for (const el of [input, start, desk]) el.addEventListener("input", sync);
    sync();
    const go = () =>
      !yes.disabled && close({ name: input.value.trim(), startMenu: start.checked, desktop: desk.checked, icon: icon.src });
    yes.addEventListener("click", go);
    card.querySelector(".cancel").addEventListener("click", () => close(null));
    input.focus();
    input.select();
    return { onEnter: go, onEscape: () => close(null) };
  });
  if (!choice) return;
  try {
    await call("app_shortcut_create", {
      task: t.id,
      name: choice.name,
      icon: choice.icon.slice(choice.icon.indexOf(",") + 1),
      startMenu: choice.startMenu,
      desktop: choice.desktop,
    });
    flash(L(choice.startMenu ? "appexport.done_start" : "appexport.done_desktop", { name: choice.name }));
  } catch (e) {
    flash(errText(e), true);
  }
}
