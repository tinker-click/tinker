// Keyboard shortcuts.

import { call } from "../core/api.js";
import { input } from "../core/dom.js";
import { flash, presenting, setPresenting, showHint } from "../stage/layout.js";
import { L } from "../core/i18n.js";
import { front, multitask, newTask, swapTask } from "../stage/tasks.js";
import { cancelRoom } from "../widgets/split.js";
import { closeBrowser, isBrowsing } from "../stage/browser.js";
import { current } from "../overlays.js";
import { cmdClear } from "../commands/conversation.js";
import { cmdHelp, isAvailable } from "../commands/registry.js";
import { cmdListApps } from "../commands/my-apps.js";
import { stepZoom } from "../widgets/zoom.js";

export function handleShortcut(key) {
  if (key === "F11") call("toggle_fullscreen").then((full) => full && showHint(L("fullscreen.hint"))).catch(() => {});
  else if (key === "quit") call("quit").catch(() => {});
  else if (key === "focus") {
    // Ctrl+L toggles: textbox first, then (from the textbox) the app. From inside the app it returns to the textbox.
    const app = front.widget;
    if (document.activeElement === input && app && !current) {
      app.focus();
      app.contentWindow?.focus();
    } else input.focus();
  }
  else if (key === "new" && !current) newTask();
  else if (key === "clear" && !current && isAvailable("/clear")) cmdClear().catch((e) => flash(e, true));
  else if (key === "swap" && !current && multitask()) swapTask();
  else if (key === "zoom-in") stepZoom(1);
  else if (key === "zoom-out") stepZoom(-1);
  else if (key === "zoom-reset") stepZoom(0);
}

/** Ctrl/⌘ with + (or =), − and 0 zoom the stage's windows; the widget runtime forwards the same keys. */
export function zoomKey(e) {
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return "";
  if (e.key === "+" || e.key === "=") return "zoom-in";
  if (e.key === "-" || e.key === "_") return "zoom-out";
  if (e.key === "0") return "zoom-reset";
  return "";
}

document.addEventListener("keydown", (e) => {
  // Autofill and IME events can arrive without a key.
  if (!e.key) return;
  const k = e.key.toLowerCase();
  const mod = e.ctrlKey || e.metaKey;
  if (e.key === "F11") (e.preventDefault(), handleShortcut("F11"));
  else if (e.key === "F10") (e.preventDefault(), setPresenting(!presenting()));
  else if (e.key === "Escape" && presenting() && !current) setPresenting(false);
  else if (mod && k === "q") (e.preventDefault(), handleShortcut("quit"));
  else if (mod && k === "l") (e.preventDefault(), handleShortcut("focus"));
  // Ctrl+O from the textbox opens /my-apps.
  else if (mod && k === "o" && !current && document.activeElement === input) (e.preventDefault(), cmdListApps().catch((err) => flash(err, true)));
  else if (mod && k === "n") (e.preventDefault(), handleShortcut("new"));
  else if (e.ctrlKey && e.key === "Tab") (e.preventDefault(), handleShortcut("swap"));
  else if (zoomKey(e)) (e.preventDefault(), handleShortcut(zoomKey(e)));
  else if (mod && k === "r") (e.preventDefault(), handleShortcut("clear"));
  // A reload would lose the session token; block it.
  else if (e.key === "F5") e.preventDefault();
  else if (e.key === "Escape" && !current && front.busy) call("cancel", { task: front.id }).catch(() => {});
  else if (e.key === "Escape" && !current && isBrowsing()) closeBrowser(front);
  else if (e.key === "Escape" && !current && front.pending) cancelRoom(front);
  // "?" outside any text field opens /help instead of being typed into the textbox.
  else if (e.key === "?" && !current && !mod && !e.altKey && !e.target.closest?.("textarea, input, select, [contenteditable]")) {
    e.preventDefault();
    cmdHelp().catch((err) => flash(err, true));
  }
  else if (!current && !mod && !e.altKey && e.key.length === 1 && document.activeElement === document.body) input.focus();
});

document.addEventListener("contextmenu", (e) => {
  if (!e.target.closest("textarea, input, .md")) e.preventDefault();
});
