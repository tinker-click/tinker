// Zooming the windows on the stage (Ctrl/⌘ + and −, Ctrl/⌘ 0 to reset).

import { tasksEl } from "../core/dom.js";
import { L } from "../core/i18n.js";
import { showHint } from "../stage/layout.js";

// Each window is laid out at its box divided by the zoom and scaled back up
// (layoutSplit and tasks.css read --zoom), so the app inside sees a smaller
// viewport drawn larger: what a browser's own zoom does, 100vh included.

const STEPS = [0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];
const KEY = "stage.zoom";

let zoom = 1;
try {
  const saved = Number(localStorage.getItem(KEY));
  if (STEPS.includes(saved)) zoom = saved;
} catch {
  // Only a convenience.
}
tasksEl.style.setProperty("--zoom", String(zoom));

/** Zoom the stage's windows one step in (+1) or out (-1), or back to 100% (0). */
export function stepZoom(dir) {
  const at = STEPS.indexOf(zoom);
  const next = dir === 0 ? 1 : STEPS[Math.min(Math.max(at + dir, 0), STEPS.length - 1)];
  if (next !== zoom) {
    zoom = next;
    tasksEl.style.setProperty("--zoom", String(zoom));
    try {
      if (zoom === 1) localStorage.removeItem(KEY);
      else localStorage.setItem(KEY, String(zoom));
    } catch {
      // Only a convenience.
    }
  }
  showHint(L("zoom.hint", { pct: Math.round(zoom * 100) }));
}
