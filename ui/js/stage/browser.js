// The browser view: a native webview placed over the stage.

import { call } from "../core/api.js";
import { $, browserEl, browserUrl, browserView, input } from "../core/dom.js";
import { flash, setActive, showAnswer, updateThinker } from "./layout.js";
import { front, renderRail, renderTask } from "./tasks.js";
import { current } from "../overlays.js";

export let browserOwner = null; // the task whose page the native browser view shows

/** Set `browserOwner` (other modules cannot assign an imported binding). */
export function setBrowserOwner(value) {
  browserOwner = value;
  return value;
}

// There is one native browser view. It belongs to one task at a time: it is
// hidden while that task is parked, and a resumed task that had a page open
// gets it back (reloading its page if another task used the view meanwhile).

export const isBrowsing = () => !!front.browserUrl && browserOwner === front;

/** The stage rectangle the native browser webview should cover. */
function browserRect() {
  const r = browserView.getBoundingClientRect();
  // Inset by the 1px border so the rounded frame stays visible.
  return { x: r.left + 1, y: r.top + 1, width: Math.max(1, r.width - 2), height: Math.max(1, r.height - 2) };
}

const nextFrame = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));

export async function openBrowser(t, url) {
  showAnswer(t, "");
  if (t !== front) {
    // A parked task opened a page: show it when the task comes back.
    t.browserUrl = url;
    return renderTask(t);
  }
  setActive(true);
  browserEl.hidden = false;
  updateThinker();
  await nextFrame(); // let layout settle before measuring
  try {
    const opened = await call("browser_open", { url, rect: browserRect() });
    browserOwner = t;
    t.browserUrl = opened;
    if (front === t) browserUrl.value = opened;
    if (current || front !== t) call("browser_visible", { visible: false }).catch(() => {});
  } catch (e) {
    if (!t.browserUrl && front === t) browserEl.hidden = true;
    flash(e, true, t);
  }
  renderTask(t);
  renderRail();
  updateThinker();
}

/** A resumed task had a page open: give it the browser view back. */
export async function restoreBrowser(t) {
  browserUrl.value = t.browserUrl;
  browserUrl.title = "";
  await nextFrame();
  if (front !== t || !t.browserUrl) return;
  try {
    if (browserOwner === t) {
      await call("browser_bounds", { rect: browserRect() });
      if (!current) await call("browser_visible", { visible: true });
    } else {
      await call("browser_open", { url: t.browserUrl, rect: browserRect() });
      browserOwner = t;
      if (current || front !== t) call("browser_visible", { visible: false }).catch(() => {});
    }
  } catch (e) {
    flash(e, true, t);
  }
}

export function closeBrowser(t) {
  if (t === front) {
    browserEl.hidden = true;
    browserEl.classList.remove("loading");
  }
  if (t.browserUrl) {
    t.browserUrl = null;
    if (browserOwner === t) {
      browserOwner = null;
      call("browser_close").catch(() => {});
    }
    renderTask(t);
  }
  if (t === front) updateThinker();
}

new ResizeObserver(() => {
  if (isBrowsing()) call("browser_bounds", { rect: browserRect() }).catch(() => {});
}).observe(browserView);

$("browser-form").addEventListener("submit", (e) => {
  e.preventDefault();
  if (browserUrl.value.trim()) openBrowser(front, browserUrl.value);
});

for (const b of browserEl.querySelectorAll("[data-nav]")) {
  b.addEventListener("click", () => call("browser_nav", { action: b.dataset.nav }).catch((e) => flash(e, true)));
}

$("browser-close").addEventListener("click", () => {
  closeBrowser(front);
  input.focus();
});
