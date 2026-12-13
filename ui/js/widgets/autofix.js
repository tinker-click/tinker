// Auto-fix: a widget's errors go back to the model.

import { status } from "../core/api.js";
import { L } from "../core/i18n.js";
import { setCaption } from "../stage/layout.js";
import { tasks } from "../stage/tasks.js";
import { startTurn } from "../agent.js";
import { current } from "../overlays.js";

export const MAX_AUTO_FIXES = 3;

// Errors the model cannot repair by changing the code.
const UNFIXABLE = [/ResizeObserver loop/i, /^Script error\.?$/i, /user denied/i, /NotAllowedError|NotFoundError|Permission denied/i, /not set up/i, /turned off/i, /\/connectors/, /locked/i, /signed_out/i];

/**
 * /auto-fix: when the app on screen reports errors, wait for the burst to end
 * and the model to be idle, then ask the model to repair it. The errors travel
 * with the message (see startTurn). At most MAX_AUTO_FIXES in a row.
 */
export function scheduleAutoFix(t, waited = 0) {
  clearTimeout(t.fixTimer);
  // A completed app stays as it is, errors and all (App > Lock).
  if (!status?.auto_fix || !status.ready || t.completed || t.autoFixes >= MAX_AUTO_FIXES) return;
  const fixable = t.widgetErrors.filter((m) => !UNFIXABLE.some((re) => re.test(m)));
  if (!fixable.length) return;
  const frame = t.widget;
  t.fixTimer = setTimeout(async () => {
    if (!tasks.has(t.id) || t.widget !== frame || !status?.auto_fix || t.completed) return;
    if (t.busy || current) {
      // Still rendering, or a dialog is open: look again shortly.
      if (waited < 30) scheduleAutoFix(t, waited + 1);
      return;
    }
    t.autoFixes += 1;
    t.widgetErrors = fixable;
    const run = startTurn(t, "Fix the errors this app reported.", { skipCache: true });
    setCaption(t, { activity: L("activity.fixing", { n: t.autoFixes, max: MAX_AUTO_FIXES }) });
    await run;
  }, 1500);
}
