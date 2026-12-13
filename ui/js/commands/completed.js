// /app-lock, /app-edit and the App menu's Lock and Edit.
// A locked app stays as it is, errors and all: no request, auto-fix, undo or other
// version changes it (the library refuses, see `SqliteStore::ensure_editable`) until it is
// edited again (App > Edit). Its state is kept on the task as `completed`.

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash, syncPlaceholder } from "../stage/layout.js";
import { front, renderTask } from "../stage/tasks.js";

const hasApp = () => !!(front.widget && front.widgetId);

/** Ask the library whether the app now on `t` is completed (after it is shown). */
export async function refreshCompleted(t) {
  const shown = t.widgetId;
  const completed = await call("current_app_completed", { task: t.id }).catch(() => false);
  if (t.widgetId !== shown) return; // another app came meanwhile: its own call answers
  t.completed = !!completed;
  if (t === front) syncPlaceholder();
}

async function mark(completed) {
  const t = front;
  if (!hasApp()) return flash(L("msg.open_app_first"), true);
  if (!!t.completed === completed) return flash(L(completed ? "completed.already" : "completed.already_editable"));
  try {
    t.completed = await call("set_current_app_completed", { task: t.id, completed });
    clearTimeout(t.fixTimer); // no repair is waiting for a frozen app
    renderTask(t);
    if (t === front) syncPlaceholder();
    flash(L(completed ? "completed.done" : "completed.editable_done", { name: t.widgetTitle || "" }));
  } catch (e) {
    flash(errText(e), true);
  }
}

export const cmdLock = () => mark(true);
export const cmdEdit = () => mark(false);
