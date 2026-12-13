// The model's reply after it changed an open app: a note that floats over the bottom of the app instead of
// pushing it up. It shows one line, fades after a while, and folds into a badge by the menu button that
// opens the earlier replies. A reply that asks something stays until it is dismissed.

import { L } from "../core/i18n.js";
import { md } from "../core/util.js";
import { front } from "./tasks.js";

const SHOW_MS = 8000;
const HEAD_MAX = 120;

const wrap = document.querySelector(".composer-wrap");

const note = document.createElement("div");
note.id = "reply-note";
note.hidden = true;
note.setAttribute("role", "status");
note.innerHTML = `
  <div class="rn-head">
    <span class="rn-text"></span>
    <button type="button" class="rn-more" aria-expanded="false"><span class="rn-more-label"></span><svg data-sf="chevron.right" viewBox="0 0 24 24" aria-hidden="true"><path d="M9 6l6 6-6 6"/></svg></button>
    <button type="button" class="rn-close"><svg data-sf="xmark" viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg></button>
  </div>
  <div class="rn-body md" hidden></div>
  <div class="rn-timer"></div>`;

const badge = document.createElement("button");
badge.type = "button";
badge.id = "replies-btn";
badge.hidden = true;
badge.setAttribute("aria-haspopup", "dialog");
badge.setAttribute("aria-expanded", "false");

const drawer = document.createElement("div");
drawer.id = "replies";
drawer.hidden = true;
drawer.setAttribute("role", "dialog");
drawer.innerHTML = `<div class="rp-title"></div><ol class="rp-list"></ol>`;

wrap.append(note, badge, drawer);

const headEl = note.querySelector(".rn-text");
const moreBtn = note.querySelector(".rn-more");
const closeBtn = note.querySelector(".rn-close");
const bodyEl = note.querySelector(".rn-body");
const timerEl = note.querySelector(".rn-timer");

/** The first sentence of the reply as plain text, and whether there is more to read. */
function summarize(text) {
  const box = document.createElement("div");
  box.innerHTML = md(text);
  const all = box.textContent.replace(/\s+/g, " ").trim();
  const first = (box.firstElementChild || box).textContent.replace(/\s+/g, " ").trim();
  let head = first.match(/^.+?[.!?…](?=\s|$)/)?.[0] || first;
  if (head.length > HEAD_MAX) head = head.slice(0, HEAD_MAX).replace(/\s+\S*$/, "") + "…";
  const paras = text.trim().split(/\n\s*\n/);
  const ask = /\?\s*$/.test(paras[paras.length - 1] || "");
  return { head, more: all.length > head.length + 3, ask };
}

/** A new reply on an open app: it replaces the one showing, which stays in the history. */
export function showReply(t, text) {
  retireReply(t);
  if (!text) return;
  const r = { text, at: new Date(), seen: false, ...summarize(text) };
  t.replies = [...(t.replies || []), r];
  t.reply = r;
  t.replyOpen = false;
  t.replyPinned = r.ask; // a question waits for an answer
  if (t === front) applyReply(true);
}

/** Put the showing reply away (a new turn starts, the app closes). The person moved on, so it counts as read. */
export function retireReply(t, { forget = false } = {}) {
  if (t.reply) t.reply.seen = true;
  t.reply = null;
  if (forget) t.replies = [];
  if (t === front) applyReply();
}

let timer = 0;
let deadline = 0;
let left = 0;

function stopTimer() {
  clearTimeout(timer);
  timer = 0;
}

function runTimer(ms) {
  stopTimer();
  left = ms;
  deadline = performance.now() + ms;
  timer = setTimeout(fade, ms);
}

/** The reply's time ran out unread: it folds into the badge. */
function fade() {
  stopTimer();
  front.reply = null;
  applyReply();
}

/** Show the front task's reply (or none), and the badge for its earlier ones. `fresh`: start the timer over. */
export function applyReply(fresh = false) {
  const t = front;
  const r = t.reply;
  stopTimer();
  if (r) {
    headEl.textContent = r.head;
    moreBtn.hidden = !r.more;
    moreBtn.setAttribute("aria-expanded", String(!!t.replyOpen));
    moreBtn.querySelector(".rn-more-label").textContent = L(t.replyOpen ? "reply.less" : "reply.more");
    closeBtn.title = L("reply.dismiss");
    closeBtn.setAttribute("aria-label", closeBtn.title);
    bodyEl.hidden = !t.replyOpen;
    if (t.replyOpen) bodyEl.innerHTML = md(r.text);
    note.classList.toggle("open", !!t.replyOpen);
    note.classList.toggle("ask", r.ask);
    note.classList.toggle("pinned", !!t.replyPinned);
    note.classList.remove("paused");
    if (!t.replyPinned) {
      // Restart the bar's animation with the new duration.
      timerEl.style.animation = "none";
      void timerEl.offsetWidth;
      timerEl.style.animation = "";
      note.style.setProperty("--rn-ms", `${SHOW_MS}ms`);
      runTimer(SHOW_MS);
    }
    if (note.hidden || fresh) {
      note.hidden = false;
      note.classList.remove("show");
      requestAnimationFrame(() => note.classList.add("show"));
    }
  } else if (!note.hidden) {
    note.classList.remove("show");
    const gone = () => !front.reply && (note.hidden = true);
    if (window.tkThemes.reducedMotion()) gone();
    else setTimeout(gone, 260);
  }
  syncBadge();
  if (!drawer.hidden) renderDrawer();
}

function syncBadge() {
  const t = front;
  const list = t.replies || [];
  const unseen = list.filter((r) => !r.seen).length;
  badge.hidden = !list.length || !!t.reply;
  badge.textContent = unseen ? String(unseen) : "";
  badge.classList.toggle("quiet", !unseen);
  const label = unseen ? L(unseen === 1 ? "reply.unread.one" : "reply.unread.other", { n: unseen }) : L("reply.history");
  badge.title = label;
  badge.setAttribute("aria-label", label);
  if (badge.hidden) closeDrawer();
}

/** Pin the reply: it stays until dismissed. */
function pin() {
  const t = front;
  if (!t.reply || t.replyPinned) return;
  t.replyPinned = true;
  t.reply.seen = true;
  stopTimer();
  note.classList.add("pinned");
}

note.addEventListener("click", (e) => {
  if (!e.target.closest("button, a")) pin();
});

moreBtn.addEventListener("click", () => {
  const t = front;
  t.replyOpen = !t.replyOpen;
  pin();
  applyReply();
});

closeBtn.addEventListener("click", () => {
  if (front.reply) front.reply.seen = true;
  front.reply = null;
  applyReply();
});

// Pointer or keyboard focus on the note holds its time.
const hold = () => {
  if (!timer) return;
  left = Math.max(0, deadline - performance.now());
  stopTimer();
  note.classList.add("paused");
};
const release = () => {
  if (!note.classList.contains("paused") || note.matches(":hover, :focus-within")) return;
  note.classList.remove("paused");
  if (front.reply && !front.replyPinned) runTimer(Math.max(left, 1500));
};
note.addEventListener("pointerenter", hold);
note.addEventListener("focusin", hold);
note.addEventListener("pointerleave", release);
note.addEventListener("focusout", () => setTimeout(release));

/* ---------- the earlier replies ---------- */

const timeFmt = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });

function renderDrawer() {
  const list = [...(front.replies || [])].reverse();
  drawer.querySelector(".rp-title").textContent = L("reply.history");
  drawer.setAttribute("aria-label", L("reply.history"));
  drawer.querySelector(".rp-list").replaceChildren(
    ...list.map((r) => {
      const li = document.createElement("li");
      li.classList.toggle("unseen", !r.seen);
      const time = document.createElement("time");
      time.dateTime = r.at.toISOString();
      time.textContent = timeFmt.format(r.at);
      const body = document.createElement("div");
      body.className = "md";
      body.innerHTML = md(r.text);
      li.append(time, body);
      return li;
    })
  );
}

function openDrawer() {
  renderDrawer();
  drawer.hidden = false;
  badge.setAttribute("aria-expanded", "true");
  requestAnimationFrame(() => drawer.classList.add("show"));
  // Read once they have been on screen.
  for (const r of front.replies || []) r.seen = true;
  badge.textContent = "";
  badge.classList.add("quiet");
}

function closeDrawer() {
  if (drawer.hidden) return;
  drawer.hidden = true;
  drawer.classList.remove("show");
  badge.setAttribute("aria-expanded", "false");
  syncBadge();
}

badge.addEventListener("click", () => (drawer.hidden ? openDrawer() : closeDrawer()));

document.addEventListener(
  "keydown",
  (e) => {
    if (e.key !== "Escape" || drawer.hidden) return;
    e.preventDefault();
    e.stopPropagation();
    closeDrawer();
    badge.focus();
  },
  true
);

document.addEventListener("pointerdown", (e) => {
  if (!drawer.hidden && !drawer.contains(e.target) && !badge.contains(e.target)) closeDrawer();
});

// A click in the app goes to its frame, not this page: the window loses focus instead.
window.addEventListener("blur", closeDrawer);

window.i18n.onChange(() => applyReply());
