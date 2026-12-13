// /clear, /clear-all, /rebuild and /stats.

import { call, status } from "../core/api.js";
import { L } from "../core/i18n.js";
import { clearStage, flash, setActive, setBusy, setCaption, setPresenting } from "../stage/layout.js";
import { dropTask, front, parked, renderRail } from "../stage/tasks.js";
import { closeBrowser } from "../stage/browser.js";
import { confirmEmail, startTurn } from "../agent.js";
import { refreshStatus } from "../status.js";

export async function cmdClear() {
  const t = front;
  closeBrowser(t);
  await call("new_conversation", { task: t.id });
  setBusy(t, false);
  clearStage(t);
  setCaption(t);
  setActive(false);
  t.fresh = true;
  t.firstPrompt = "";
  renderRail();
}

/** /clear-all: close every task, the ones set aside too, and start over with one empty screen. */
export async function cmdClearAll() {
  for (const t of parked()) dropTask(t);
  await cmdClear();
  setPresenting(false);
}

/** Start over with the same request, skipping the library. */
export async function cmdRebuild() {
  const t = front;
  const prompt = t.firstPrompt;
  if (!prompt) return flash(L("msg.nothing_to_rebuild"), true);
  await refreshStatus();
  if (status.unconfirmed) return confirmEmail();
  if (!status.ready) return flash(L("msg.connect_first"), true);
  closeBrowser(t);
  await call("new_conversation", { task: t.id });
  clearStage(t);
  t.fresh = true;
  await startTurn(t, prompt, { skipCache: true });
}

/** /stats: the model draws a dashboard of how TenKts has been performing, and analyses it. */
export async function cmdStats() {
  const t = front;
  if (t.busy) return flash(L("msg.still_working"), true);
  await refreshStatus();
  if (status.unconfirmed) return confirmEmail();
  if (!status.ready) return flash(L("msg.connect_first"), true);
  closeBrowser(t);
  await call("new_conversation", { task: t.id });
  clearStage(t);
  t.fresh = true;
  await startTurn(t, "Show my usage statistics", { stats: true });
}
