// Small helpers: escaping, a little Markdown, host names, relative times, the message box.

import { input, send } from "./dom.js";
import { L } from "./i18n.js";
import { front } from "../stage/tasks.js";
import { updateSlash } from "../composer/input.js";
import { closeCoach } from "../composer/coach.js";

export { esc, md } from "./md.js";

export function hostOf(url) {
  try {
    return new URL(url).host.replace(/^www\./, "");
  } catch {
    return String(url);
  }
}

export function autosize() {
  input.style.height = "auto";
  input.style.height = Math.min(input.scrollHeight, 200) + "px";
  send.disabled = !front.busy && !input.value.trim();
}

export function setInput(v) {
  closeCoach(); // the box holds something else now
  input.value = v;
  autosize();
  updateSlash();
}

export function ago(unixSeconds) {
  const s = Math.max(0, Date.now() / 1000 - unixSeconds);
  if (s < 90) return L("time.now");
  if (s < 3600) return L("time.min", { n: Math.round(s / 60) });
  if (s < 86400) return L("time.hour", { n: Math.round(s / 3600) });
  if (s < 86400 * 30) return L("time.day", { n: Math.round(s / 86400) });
  return new Date(unixSeconds * 1000).toLocaleDateString(window.i18n.lang());
}

/** How long something took, short: "2.4 s", "24 s", "3 min 05 s". */
export function seconds(ms) {
  const s = Math.max(0, ms) / 1000;
  if (s < 10) return `${s.toFixed(1)} s`;
  if (s < 60) return `${Math.round(s)} s`;
  const r = Math.round(s);
  return `${Math.floor(r / 60)} min ${String(r % 60).padStart(2, "0")} s`;
}

/** A token count in thousands ("ttk"): "25.5 ttk", "0.3 ttk"; under 50, "0 tk". */
export function tokens(n) {
  return n < 50 ? "0 tk" : `${(n / 1000).toFixed(1)} ttk`;
}
