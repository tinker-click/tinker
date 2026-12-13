// Widget frames: the sandboxed iframes apps run in.

import { widgetSrc } from "../core/widget-src.js";
import { L } from "../core/i18n.js";
import { dropTourCaption, showAnswer, syncPlaceholder, updateThinker } from "../stage/layout.js";
import { front, renderRail, renderTask } from "../stage/tasks.js";
import { layoutSplit, makeBar } from "./split.js";
import { removeFrame } from "./windows.js";
import { refreshCompleted } from "../commands/completed.js";

export function makeFrame(id, label) {
  const f = document.createElement("iframe");
  f.className = "widget";
  // allow-popups: blank second windows (see popups.rs). Never allow-popups-to-escape-sandbox.
  f.setAttribute("sandbox", "allow-scripts allow-same-origin allow-forms allow-modals allow-downloads allow-pointer-lock allow-popups");
  f.setAttribute("allow", "clipboard-write; fullscreen; microphone; camera");
  f.title = label || L("frame.title");
  f.src = widgetSrc(id);
  return f;
}

export function loadWidget(t, id, label) {
  const f = makeFrame(id, label);
  f.addEventListener(
    "load",
    () => {
      requestAnimationFrame(() => f.classList.add("ready"));
      for (const old of t.frameWrap.querySelectorAll("iframe.widget:not(.extra)")) if (old !== f) removeFrame(old);
    },
    { once: true }
  );
  t.frameWrap.appendChild(f);
  f.__bar = makeBar(t, f, false);
  t.widget = f;
  layoutSplit(t);
  t.widgetId = id;
  t.widgetTitle = label || "";
  t.widgetErrors = [];
  t.completed = false; // until the library says (App > Lock)
  refreshCompleted(t);
  showAnswer(t, "");
  dropTourCaption(t);
  if (t === front) {
    updateThinker();
    renderRail();
    syncPlaceholder();
  }
  renderTask(t);
}
