// Tasks: each is its own conversation, in front on the stage or parked in the rail.

import { call, canChat, setStatus, status } from "../core/api.js";
import {
  $,
  app,
  browserEl,
  input,
  pauseBtn,
  askChatBtn,
  appPromptsBtn,
  closeAppBtn,
  presentBtn,
  rail,
  railList,
  send,
  stage,
  tasksEl,
} from "../core/dom.js";
import { L } from "../core/i18n.js";
import { applyReply } from "./replies.js";
import { applyCaption, applyRemark, flash, presenting, setActive, setPresenting, syncPlaceholder, ui, updateThinker } from "./layout.js";
import { hostOf, setInput } from "../core/util.js";
import { refreshShare } from "../share.js";
import { browserOwner, restoreBrowser, setBrowserOwner } from "./browser.js";
import { closeSuggestions } from "../composer/suggest.js";
import { cmdClear } from "../commands/conversation.js";
import { dragOnto, layoutSplit, windowsOf } from "../widgets/split.js";

// Each task is its own conversation. The task in front fills the stage. With
// multitasking on (/mode), the others are parked in the rail on the left as
// live, scaled-down views and keep running. Task views never move in the DOM
// (moving an iframe reloads it): they all live in #tasks and are placed over
// the stage or over their rail slot with a transform.

let nextTaskId = 1;

export const tasks = new Map(); // id → task

let lastStage = null; // last measured stage rect (the stage is hidden while idle)

export function createTask() {
  const el = document.createElement("div");
  el.className = "task";
  el.innerHTML = `<div class="answer" hidden></div><div class="frame-wrap"></div><div class="web-note" hidden></div>`;
  tasksEl.appendChild(el);
  const t = {
    id: nextTaskId++,
    el,
    answer: el.querySelector(".answer"),
    frameWrap: el.querySelector(".frame-wrap"),
    webNote: el.querySelector(".web-note"),
    slot: null, // its rail entry while parked
    busy: false,
    streamed: "",
    widget: null,
    undo: null, // what /app-delete removed, while Undo is offered
    extras: [], // windows 1, 2, … of the screen (split_ui, apps_open)
    tree: null, // how the windows are tiled (store/src/screen.rs), once there are extras
    pending: null, // {beside, side}: room kept for the next window (a split button, "/w below 1")
    selected: null, // the selected window (an iframe): an app opened or created goes there; window 0 when null
    followWindow: null, // the window number a /w request is for: it becomes the selected one when it opens
    columns: 4, // windows to a row (set by the host with each layout change)
    split: 50, // the main window's width in percent while split
    widgetId: "",
    widgetTitle: "",
    widgetErrors: [],
    autoFixes: 0, // automatic repairs since the user last typed something
    fixTimer: 0,
    answerText: "",
    choiceId: null, // pending "pick a saved app" request
    browserUrl: null, // page shown in the browser view, if any
    fresh: true, // no request sent since creation or /clear
    firstPrompt: "", // the request that started this conversation (for /rebuild)
    stats: false, // the /stats report is on screen (not in the library, so not publishable)
    statsTurn: false, // a /stats request is running
    cap: { activity: "", html: "", error: false }, // its caption line
    flashTimer: 0,
    draft: "", // unsent composer text while parked
    closing: false,
    loading: false, // showing the thinking animation while My apps or the gallery loads
    queue: Promise.resolve(), // its agent events, handled in order
  };
  tasks.set(t.id, t);
  return t;
}

export let front = createTask(); // the task on the stage

export const multitask = () => !!status?.multitask;

/** Nothing to come back to: no content and not working. */
export const isEmpty = (t) => !t.busy && !t.widget && !t.answerText && !t.browserUrl && !t.choiceId;

export const parked = () => [...railList.children].map((s) => s.task);

export function taskLabel(t) {
  return t.widgetTitle || t.firstPrompt || (t.browserUrl ? hostOf(t.browserUrl) : "") || L("task.new");
}

/** Park the front task in the rail (most recent first) and bring `t` forward. */
export function switchTo(t) {
  if (t === front) return;
  const prev = front;
  prev.draft = input.value;
  if (browserOwner === prev) call("browser_visible", { visible: false }).catch(() => {});
  front = t;
  if (prev.closing || (isEmpty(prev) && !prev.draft.trim())) dropTask(prev);
  else park(prev);
  if (t.slot) {
    t.slot.remove();
    t.slot = null;
  }
  t.el.classList.remove("paused", "hover");
  t.el.inert = false;
  document.body.classList.toggle("busy", t.busy);
  send.setAttribute("aria-label", L(t.busy ? "composer.stop" : "composer.send"));
  setInput(t.draft);
  t.draft = "";
  syncPlaceholder();
  closeSuggestions();
  applyCaption();
  applyRemark();
  applyReply(true);
  setActive(!isEmpty(t));
  browserEl.hidden = !t.browserUrl;
  browserEl.classList.remove("loading");
  if (t.browserUrl) restoreBrowser(t);
  renderRail();
  updateThinker();
  layoutTasks(true);
  input.focus();
}

function park(t) {
  t.el.classList.add("paused");
  t.el.inert = true;
  const slot = document.createElement("div");
  slot.className = "slot";
  slot.tabIndex = 0;
  slot.setAttribute("role", "button");
  slot.innerHTML = `<div class="thumb"></div><div class="slot-bar"><span class="slot-state" aria-hidden="true"></span>
    <span class="slot-title"></span><button type="button" class="slot-close" title="${L("task.close")}" aria-label="${L("task.close")}">✕</button></div>`;
  slot.task = t;
  slot.addEventListener("click", (e) => {
    if (slot.dragged) return void (slot.dragged = false); // the press was a drag, not a click
    if (!e.target.closest(".slot-close")) switchTo(t);
  });
  slot.addEventListener("pointerdown", (e) => dragFromRail(t, slot, e));
  slot.addEventListener("keydown", (e) => {
    if (e.target === slot && (e.key === "Enter" || e.key === " ")) (e.preventDefault(), switchTo(t));
  });
  slot.querySelector(".slot-close").addEventListener("click", () => closeTask(t));
  slot.addEventListener("mouseenter", () => t.el.classList.add("hover"));
  slot.addEventListener("mouseleave", () => t.el.classList.remove("hover"));
  railList.prepend(slot);
  t.slot = slot;
  renderTask(t);
}

/** A set-aside task that shows one app and nothing else: it can be dragged into a window. */
const singleApp = (t) => !!t.widget && !!t.widgetId && !t.extras.length && !t.busy && !t.browserUrl;

/**
 * A press on a rail slot that moves a few pixels drags the task's app onto a window of the front task:
 * it goes there in place of what that window showed, and the set-aside task is gone. Only a single app can be dragged.
 */
function dragFromRail(t, slot, e) {
  slot.dragged = false;
  if (e.button !== 0 || e.target.closest(".slot-close")) return;
  const move = (ev) => {
    if (Math.hypot(ev.clientX - e.clientX, ev.clientY - e.clientY) < 6) return;
    stop();
    slot.dragged = true;
    if (!singleApp(t)) return flash(L("task.drag_single"), true);
    dragOnto(front, slot, ev, taskLabel(t), (to) => takeApp(t, to));
  };
  const stop = () => {
    slot.removeEventListener("pointermove", move);
    slot.removeEventListener("pointerup", stop);
    slot.removeEventListener("pointercancel", stop);
  };
  slot.addEventListener("pointermove", move);
  slot.addEventListener("pointerup", stop);
  slot.addEventListener("pointercancel", stop);
}

/** Put set-aside task t's app in window `to` of the front task, which then is the selected one; t is closed. */
async function takeApp(t, to) {
  const into = front;
  if (into.busy) return flash(L("msg.still_working_short"), true);
  if (to === 0) into.selected = null;
  into.followWindow = to || null;
  try {
    await call("take_app", { task: into.id, to, from: t.id, widget: t.widgetId, title: t.widgetTitle || taskLabel(t) });
    dropTask(t);
  } catch (err) {
    into.followWindow = null;
    flash(err, true);
  }
}

/**
 * The set-aside arrow on window f of task t. The only window of a screen: the whole task is set aside, and its
 * conversation with it. One of several: its app becomes a task of its own in the rail, and the window stays, empty.
 */
export async function setAsideWindow(t, f) {
  const wins = windowsOf(t);
  const index = wins.indexOf(f);
  if (index < 0) return;
  if (wins.length === 1) return newTask();
  const aside = createTask();
  park(aside);
  renderRail();
  layoutTasks(false);
  try {
    await call("set_aside_app", { task: t.id, index, into: aside.id, widget: t.widgetId ?? null, title: t.widgetTitle || "" });
  } catch (err) {
    dropTask(aside);
    flash(err, true, t);
  }
}

/** Forget a task entirely (stops its turn and closes its dialogs). */
export function dropTask(t) {
  tasks.delete(t.id);
  clearTimeout(t.flashTimer);
  if (browserOwner === t) {
    setBrowserOwner(null);
    call("browser_close").catch(() => {});
  }
  t.slot?.remove();
  t.el.remove();
  call("close_task", { task: t.id }).catch(() => {});
  renderRail();
  layoutTasks(true);
}

/** Set the front task aside and start an empty one. In single-task mode this is /clear. */
export function newTask() {
  if (!multitask()) return cmdClear().catch((e) => flash(e, true));
  if (isEmpty(front)) return input.focus();
  switchTo(createTask());
}

export function closeTask(t) {
  if (t !== front) return dropTask(t);
  t.closing = true;
  switchTo(parked()[0] || createTask());
}

/** Ctrl+Tab: swap with the most recently parked task. */
export function swapTask() {
  const next = parked()[0];
  if (next) switchTo(next);
}

// The set-aside tasks are kept on this machine (their saved app, or the web page
// they show) so a restart brings the rail back as it was.
const PARKED_KEY = "tenkts.parked";
let restoring = true; // nothing is saved until the saved rail has been put back
let saveTimer = 0;

function saveParkedSoon() {
  if (restoring) return;
  clearTimeout(saveTimer);
  saveTimer = setTimeout(saveParked, 400);
}

async function saveParked() {
  const list = [];
  for (const t of parked()) {
    // A task at work cannot be asked (nor one whose app is still loading): it keeps the app it had.
    if (t.widget) t.appId = await call("task_app", { task: t.id }).catch(() => t.appId ?? null);
    if (t.appId != null) list.push({ app: t.appId });
    else if (t.browserUrl) list.push({ url: t.browserUrl });
  }
  try {
    if (list.length) localStorage.setItem(PARKED_KEY, JSON.stringify(list));
    else localStorage.removeItem(PARKED_KEY);
  } catch {}
}

/** At start-up: put the tasks that were set aside back in the rail. */
export async function restoreParked() {
  let list = [];
  try {
    list = JSON.parse(localStorage.getItem(PARKED_KEY) || "[]");
  } catch {}
  if (!Array.isArray(list) || !multitask()) list = [];
  try {
    // Oldest first, so the most recent ends up on top of the rail as before.
    for (const e of list.reverse()) {
      const t = createTask();
      park(t);
      if (e.url) {
        t.browserUrl = e.url;
        t.fresh = false;
        renderTask(t);
        continue;
      }
      try {
        const opened = await call("open_from_cache", { task: t.id, id: e.app });
        t.firstPrompt = opened.prompt || opened.title;
        t.fresh = false;
        t.appId = e.app;
        renderTask(t);
      } catch {
        dropTask(t); // no longer in the library
      }
    }
  } finally {
    restoring = false;
    renderRail();
    layoutTasks(false);
  }
}

const APP_NAME = document.title; // "Tinker.click", from index.html

export function renderRail() {
  saveParkedSoon();
  const open = front.widget && front.widgetTitle.trim();
  const title = open ? `${APP_NAME} - ${open}` : APP_NAME;
  if (document.title !== title) {
    document.title = title;
    // The native window title does not follow the page's on its own.
    window.__TAURI__?.window?.getCurrentWindow().setTitle(title).catch(() => {});
  }
  const any = railList.children.length > 0;
  rail.hidden = !any;
  app.classList.toggle("has-rail", any);
  pauseBtn.hidden = !multitask() || isEmpty(front);
  askChatBtn.hidden = isEmpty(front) || !canChat();
  appPromptsBtn.hidden = !front.widget || !front.widgetId;
  appPromptsBtn.dispatchEvent(new Event("front-app")); // its window follows (commands/prompts-show.js)
  presentBtn.hidden = isEmpty(front);
  closeAppBtn.hidden = isEmpty(front);
  refreshShare();
  if (presenting() && isEmpty(front)) setPresenting(false);
}

/** Refresh a task's rail entry and its "web page" placeholder. */
export function renderTask(t) {
  t.webNote.hidden = !t.browserUrl;
  if (t.browserUrl) t.webNote.textContent = `🌐 ${hostOf(t.browserUrl)}`;
  if (!t.slot) return;
  saveParkedSoon();
  const name = taskLabel(t);
  t.slot.querySelector(".slot-title").textContent = name;
  t.slot.title = name;
  t.slot.classList.toggle("busy", t.busy && !t.choiceId);
  t.slot.classList.toggle("waiting", !!t.choiceId);
  t.slot.classList.toggle("error", !t.busy && t.cap.error);
}

function stageRect() {
  if (ui.active) {
    const r = stage.getBoundingClientRect();
    if (r.width && r.height) lastStage = { left: r.left, top: r.top, width: r.width, height: r.height };
  }
  return (
    lastStage || {
      left: 16,
      top: 50,
      width: Math.max(320, innerWidth - 32),
      height: Math.max(200, innerHeight - 190),
    }
  );
}

/** Place every task view: the front one over the stage, the others over their rail thumbnails. */
export function layoutTasks(animate = false) {
  const S = stageRect();
  rail.style.setProperty("--stage-ar", `${S.width} / ${S.height}`);
  for (const t of tasks.values()) {
    let x = S.left;
    let y = S.top;
    let s = 1;
    if (t !== front && t.slot) {
      const r = t.slot.querySelector(".thumb").getBoundingClientRect();
      x = r.left;
      y = r.top;
      s = r.width / S.width;
    }
    t.el.classList.toggle("anim", animate && !window.tkThemes.reducedMotion());
    t.el.style.width = S.width + "px";
    t.el.style.height = S.height + "px";
    t.el.style.setProperty("--s", s);
    t.el.style.transform = `translate(${x}px, ${y}px) scale(${s})`;
  }
}

new ResizeObserver(() => {
  const before = JSON.stringify(lastStage);
  stageRect();
  if (JSON.stringify(lastStage) !== before) layoutTasks(false);
}).observe(stage);

new ResizeObserver(() => layoutTasks(false)).observe(rail);

railList.addEventListener("scroll", () => layoutTasks(false), { passive: true });

addEventListener("resize", () => layoutTasks(false));

$("rail-new").addEventListener("click", newTask);

pauseBtn.addEventListener("click", newTask);

closeAppBtn.addEventListener("click", () => closeTask(front));

/** /mode: turn multitasking on or off. Turning it off closes the parked tasks. */
export async function setMultitask(on) {
  if (!on && railList.children.length) {
    const live = parked().filter((t) => !isEmpty(t)).length;
    const msg = L("mode.close_parked", { n: live });
    if (live && !(await confirm(msg))) return false;
    for (const t of parked()) dropTask(t);
  }
  setStatus(await call("set_multitask", { enabled: on }));
  renderRail();
  layoutSplit(front);
  return true;
}
