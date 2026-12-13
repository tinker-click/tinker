// The page layout: idle or docked, busy, the caption and answer, the full-screen app.

import {
  app,
  browserEl,
  caption,
  dock,
  input,
  peekBtn,
  presentBtn,
  remark,
  send,
  stage,
  thinker,
  title,
  unpresentBtn,
} from "../core/dom.js";
import { errText, L, rawErr } from "../core/i18n.js";
import { autosize, esc, md } from "../core/util.js";
import { front, isEmpty, layoutTasks, renderRail, renderTask } from "./tasks.js";
import { layoutSplit } from "../widgets/split.js";
import { retireReply } from "./replies.js";

export const ui = {
  active: false, // docked layout: something is on the stage
};

/** Show only the app, with a small button to come back. */
export function setPresenting(on) {
  if (on && isEmpty(front)) return;
  const was = presenting();
  document.body.classList.toggle("presenting", on);
  unpresentBtn.hidden = !on;
  if (on && !was) showHint(L("present.hint"));
  layoutTasks(false);
  if (on) unpresentBtn.focus();
  else input.focus();
}

/** A small note at the top that fades away, e.g. how to leave presenting or full screen. */
export function showHint(text) {
  document.querySelector(".present-hint")?.remove();
  const el = document.createElement("div");
  el.className = "present-hint";
  el.setAttribute("role", "status");
  el.textContent = text;
  document.body.append(el);
  el.addEventListener("animationend", () => el.remove());
}

export const presenting = () => document.body.classList.contains("presenting");

presentBtn.addEventListener("click", () => setPresenting(true));

unpresentBtn.addEventListener("click", () => setPresenting(false));

/** Move between the centered idle layout and the docked layout (FLIP animation). */
export function setActive(on) {
  if (ui.active === on) return;
  const els = [
    { el: title, scale: true },
    { el: dock, scale: false },
  ];
  const first = els.map(({ el }) => el.getBoundingClientRect());
  ui.active = on;
  app.classList.toggle("active", on);
  if (window.tkThemes.reducedMotion()) return;
  els.forEach(({ el, scale }, i) => {
    const f = first[i];
    const l = el.getBoundingClientRect();
    const s = scale && l.height ? f.height / l.height : 1;
    el.animate(
      [
        { transformOrigin: "0 0", transform: `translate(${f.left - l.left}px, ${f.top - l.top}px) scale(${s})` },
        { transformOrigin: "0 0", transform: "none" },
      ],
      { duration: 360, easing: "cubic-bezier(.2,.8,.2,1)" }
    );
  });
  // the wordmark fades away once it reaches the top (#app.active #title is transparent), and returns when centered again
  title.animate(on ? [{ opacity: 1 }, { opacity: 1, offset: 0.45 }, { opacity: 0 }] : [{ opacity: 0 }, { opacity: 1 }], {
    duration: on ? 800 : 360,
  });
  if (on) stage.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 260, delay: 140, fill: "backwards" });
}

export function setBusy(t, on) {
  t.busy = on;
  t.peeking = false; // each turn starts behind the veil again
  if (t === front) {
    document.body.classList.toggle("busy", on);
    send.setAttribute("aria-label", L(on ? "composer.stop" : "composer.send"));
    autosize();
    updateThinker();
    renderRail();
  }
  if (on) flashStopHint(t);
  renderTask(t);
}

const HINT_MS = 3000;

/** When a turn starts, briefly tell over the orb how to stop it; a model remark that arrives meanwhile takes its place. */
function flashStopHint(t) {
  const hint = L("composer.esc_hint");
  clearTimeout(t.hintTimer);
  t.remarkText = hint;
  if (t === front) applyRemark();
  t.hintTimer = setTimeout(() => {
    if (t.remarkText === hint) hideRemark(t);
  }, HINT_MS);
}

/** The orb shows while the front task works, whenever nothing else occupies the stage. */
export function updateThinker() {
  const t = front;
  const stageFree = !t.widget && t.answer.hidden && !t.browserUrl && browserEl.hidden && !t.choiceId;
  thinker.classList.toggle("on", (t.busy || t.loading) && stageFree);
  // Over an open app the orb becomes a veil: the app fades and stops taking input.
  const over = (t.busy || t.loading) && !stageFree && !t.choiceId && !t.peeking;
  thinker.classList.toggle("over", over);
  if (over) thinker.classList.add("on");
  t.el.inert = over;
  syncPeek(over);
}

const PEEK_EVERY_MS = 15000;
const PEEK_SHOW_MS = 4000;
let peekTimer = null;

/** Every 15 s behind the veil, a soft offer to lift it while the work goes on shows for a moment. */
function syncPeek(over) {
  if (!over) {
    clearTimeout(peekTimer);
    peekTimer = null;
    peekBtn.classList.remove("show");
    peekBtn.hidden = true;
    return;
  }
  if (peekTimer) return;
  const wait = (ms) => {
    peekTimer = setTimeout(() => {
      peekBtn.hidden = false;
      requestAnimationFrame(() => peekBtn.classList.add("show"));
      peekTimer = setTimeout(fade, PEEK_SHOW_MS);
    }, ms);
  };
  // It stays while the pointer or keyboard focus is on it.
  const fade = () => {
    if (peekBtn.matches(":hover, :focus-visible")) return (peekTimer = setTimeout(fade, 500));
    peekBtn.classList.remove("show");
    wait(PEEK_EVERY_MS - PEEK_SHOW_MS);
  };
  wait(PEEK_EVERY_MS);
}

peekBtn.addEventListener("click", () => {
  front.peeking = true;
  updateThinker();
  input.focus();
});

/** How long work may take before the start screen makes way for the orb. */
const RAISE_AFTER_MS = 300;

/** Show the orb while `fn` reads from the network or stores dropped files (opening My apps or the gallery, a large photo made smaller); the task is not busy meanwhile. On the start screen the stage, and the orb on it, is hidden: if the work takes more than a moment, the stage comes up for it and goes again after, unless something is on it by then. */
export async function whileLoading(t, fn) {
  t.loading = true;
  if (t === front) updateThinker();
  let raised = false;
  const raise = setTimeout(() => {
    if (t !== front || ui.active) return;
    raised = true;
    setActive(true);
  }, RAISE_AFTER_MS);
  try {
    return await fn();
  } finally {
    clearTimeout(raise);
    t.loading = false;
    if (t === front) updateThinker();
    if (raised && t === front && isEmpty(t)) setActive(false);
  }
}

export function setCaption(t, { activity = "", html = "", error = false } = {}) {
  clearTimeout(t.flashTimer);
  t.cap = { activity, html, error };
  if (t === front) applyCaption();
  renderTask(t);
}

/** Drop the tour's "sign up" message when an app opens: it belongs to the request that asked for it. */
export function dropTourCaption(t) {
  if (t.cap.html.includes("data-onboard")) setCaption(t);
}

/** Show the front task's caption in the dock; when it empties it fades and folds away instead of vanishing. */
const CAPTION_LEAVE_MS = 380;
let captionLeave = null;

export function applyCaption() {
  const { activity, html, error } = front.cap;
  clearTimeout(captionLeave);
  const fill = () => {
    caption.querySelector(".activity").textContent = activity;
    caption.querySelector(".text").innerHTML = html;
    caption.classList.toggle("error", error);
  };
  if (activity || html || front.busy) {
    caption.classList.remove("leaving");
    fill();
    caption.hidden = false;
    return;
  }
  if (caption.hidden || window.tkThemes.reducedMotion()) {
    fill();
    caption.hidden = true;
    return;
  }
  // The old text stays while it fades.
  caption.classList.add("leaving");
  captionLeave = setTimeout(() => {
    fill();
    caption.hidden = true;
    caption.classList.remove("leaving");
  }, CAPTION_LEAVE_MS);
}

export function flash(message, error = false, t = front) {
  setCaption(t, { html: esc(errText(message)), error });
  // Refused for want of credit: offer the billing page, when the server sells credit. Loaded only then, so the
  // layout does not pull in the cards.
  if (error && rawErr(message).startsWith("You are out of Tinker credit."))
    import("../commands/billing.js").then((m) => m.offerCredit()).catch(console.error);
  if (!error) t.flashTimer = setTimeout(() => !t.busy && setCaption(t), 5000);
}

export function showAnswer(t, text) {
  t.answerText = text || "";
  t.answer.innerHTML = text ? `<div class="md">${md(text)}</div>` : "";
  t.answer.hidden = !text;
  if (t === front) updateThinker();
}

const ONE_LINE_MAX = 200;

/** A short reply with no line breaks: often a "let me look that up" before the real work. */
const isOneLiner = (s) => {
  const line = s.trim();
  return line.length <= ONE_LINE_MAX && !line.includes("\n");
};

export function renderStream(t) {
  if (t.widget) {
    const tail = t.streamed.length > 280 ? "…" + t.streamed.slice(-280) : t.streamed;
    t.cap.html = esc(tail);
    if (t === front) caption.querySelector(".text").textContent = tail;
  } else if (t.busy && isOneLiner(t.streamed)) {
    // While the turn still works, a one-line reply shows over the orb: on the stage the waiting veil would cover it.
    if (!t.answer.hidden) showAnswer(t, "");
    showRemark(t, t.streamed.trim());
  } else {
    hideRemark(t);
    showAnswer(t, t.streamed);
  }
}

const REMARK_MS = 10000;

/** Show a one-line reply over the orb; it closes by itself after a while. */
function showRemark(t, text) {
  if (t.remarkSpent || !text) return;
  t.remarkText = text;
  t.remarkTimer ??= setTimeout(() => {
    t.remarkSpent = true;
    hideRemark(t);
  }, REMARK_MS);
  if (t === front) applyRemark();
}

export function hideRemark(t) {
  clearTimeout(t.remarkTimer);
  t.remarkTimer = null;
  t.remarkText = "";
  if (t === front) applyRemark();
}

/** A new piece of the reply (after a tool call) may show its own remark. */
export function restartRemark(t) {
  clearTimeout(t.remarkTimer);
  t.remarkTimer = null;
  t.remarkSpent = false;
}

/** Show the front task's remark, or fade it out (the text stays while it fades). */
export function applyRemark() {
  const text = front.remarkText;
  if (text) remark.textContent = text;
  remark.classList.toggle("show", !!text);
}

/** The message box invites a change when an app is open, and something new otherwise. */
export function syncPlaceholder() {
  input.placeholder = L(!front.widget ? "composer.placeholder" : front.completed ? "composer.placeholder_completed" : "composer.placeholder_app");
}

window.i18n.onChange(syncPlaceholder);

export function clearStage(t) {
  t.frameWrap.replaceChildren();
  t.widget = null;
  t.extras = [];
  t.tree = null;
  t.pending = null;
  t.room = null;
  t.gutters?.clear();
  layoutSplit(t);
  t.widgetId = "";
  t.widgetTitle = "";
  t.widgetErrors = [];
  t.completed = false;
  t.stats = false;
  showAnswer(t, ""); // also refreshes the orb
  retireReply(t, { forget: true }); // the replies were about the app that closed
  if (t === front) syncPlaceholder();
}
