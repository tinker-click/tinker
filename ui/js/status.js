// The backend's status and what depends on it: the language.

import { call, setStatus, status } from "./core/api.js";
import { send } from "./core/dom.js";
import { L } from "./core/i18n.js";
import { front, renderTask, tasks } from "./stage/tasks.js";
import { updateSlash } from "./composer/input.js";
import { syncCustomThemes } from "./custom-themes.js";

export async function refreshStatus() {
  setStatus(await call("get_status"));
  applyLanguage();
  await window.i18n.ready(); // a language not used before is fetched first (see i18n.js)
  syncCustomThemes();
  return status;
}

/** The language in force: the one chosen in /settings, otherwise the operating system's. */
export function applyLanguage() {
  window.i18n.set(status?.language || window.i18n.detect());
}

/** A language's own name, or "Automatic" when none is chosen. */
export function languageName(code) {
  return window.i18n.languages().find((l) => l.code === code)?.name || L("settings.language.auto");
}

// Text built at render time is redrawn when the language changes.
window.i18n.onChange(() => {
  for (const t of tasks.values()) renderTask(t);
  send.setAttribute("aria-label", L(front.busy ? "composer.stop" : "composer.send"));
  updateSlash();
});
