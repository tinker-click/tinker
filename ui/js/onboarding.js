// The first-run tour (/welcome), the second phase after the intro (intro.js): example chips under the message box,
// and samples made earlier that appear before any model is connected. Connecting a model is the reward at the end, not a gate.

import { call, listen, status } from "./core/api.js";
import { app, dock, input, shareBtn } from "./core/dom.js";
import { errText, L } from "./core/i18n.js";
import { showOverlay } from "./overlays.js";
import { flash, setActive, setBusy, setCaption, syncPlaceholder, ui } from "./stage/layout.js";
import { esc, setInput } from "./core/util.js";
import { front, tasks } from "./stage/tasks.js";
import { cmdClear } from "./commands/conversation.js";
import { cmdDiscover, discoverPref } from "./commands/discover.js";
import { webSignIn } from "./commands/signin.js";
import { refreshStatus } from "./status.js";
import { playIntro } from "./intro.js";
import { clearTutorial, playTutorial } from "./tutorial.js";

/** The samples (see src-tauri/samples) the chips can play; the others are only known by id. */
const SAMPLES = [
  { id: "fireworks", icon: "🎆" },
  { id: "cat-catch", icon: "🐟" },
  { id: "loan", icon: "📈" },
  { id: "split", icon: "🧾" },
];
const sampleById = (id) => SAMPLES.find((s) => s.id === id);

/** The chips, in order: Tutorial (an animated tour), two random samples, More... (the /discover gallery), and Get started (sign in to the web server). */
const chips = () => {
  const picked = [...SAMPLES].sort(() => Math.random() - 0.5).slice(0, 2); // two of them, a different pair each time
  return [
    { kind: "tutorial", icon: "🎓" },
    ...picked.map((s) => ({ kind: "sample", id: s.id })),
    { kind: "more", icon: "🖼️" },
    { kind: "start" },
  ];
};

const EXAMPLES = 8; // onboard.example.1 … 8, typed into the placeholder in turn

const TYPER_MS = 15000; // how long the examples keep typing in the message box
const SAMPLE_TYPE_MS = 70; // per letter, as a sample's request types itself
const SAMPLE_ENTER_MS = 500; // the pause before it is sent
const THINK_MS = 2500; // the thinking pause before a sample appears
const HONEST_MS = 2000; // how long the sample shows before the caption explains it
const INTRO_DELAY_MS = 500; // the empty screen, before the intro on the first start

const reduced = () => window.tkThemes.reducedMotion();
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/** Remembered per computer, like the /discover choices. */
const pref = {
  get: (k) => discoverPref.get(`onboard.${k}`, ""),
  set: (k, v) => discoverPref.set(`onboard.${k}`, v),
};

const tour = {
  active: false,
  sample: null, // the sample on screen: { id, title }
  skipped: false, // the person passed on the tour at the end of the intro
};

let chipsEl = null;
let typer = null;
let refineHint = false;

/** At start-up: for everyone without a server account, the tour (the chips under the message box), and on
 *  the very first start the intro before it. Once an account exists, or with `--host-local` or
 *  "I want to run offline" (the library is a file here, the server is never contacted), the screen is plain. */
export function maybeStartTour() {
  if (status?.has_account || status?.offline) return void revealScreen();
  if (pref.get("intro")) return void startTour();
  pref.set("intro", "1");
  setTimeout(() => {
    // Something already under way in that half second keeps the screen: the chips, not a full-screen animation.
    if (front.fresh && !front.busy) introThenTour();
    else {
      revealScreen();
      startTour();
    }
  }, INTRO_DELAY_MS);
}

// A computer that has not seen the intro yet: first-start.js hid the screen before its first paint; it comes back
// once the intro covers it (or start-up decides there is none). The timer is a safety net in case start-up never
// gets that far.
const INTRO_COVER_MAX_MS = 8000;
const revealScreen = () => document.documentElement.classList.remove("intro-pending");
if (document.documentElement.classList.contains("intro-pending")) setTimeout(revealScreen, INTRO_COVER_MAX_MS);

/** The intro fades in (intro-fade in intro.css): the screen underneath comes back once it is fully opaque, not
 *  through the fade, however late its first frames are. No fade (reduced motion): at once. */
function revealAfterFadeIn() {
  const fade = document.getElementById("intro")?.getAnimations().find((a) => a.animationName === "intro-fade");
  if (!fade) return revealScreen();
  fade.finished.then(revealScreen, revealScreen); // cancelled (the intro gone): the screen comes back too
}

/** /welcome: the intro again, from an empty screen. */
export async function cmdWelcome() {
  if (front.busy) return;
  if (!front.fresh) await cmdClear();
  await introThenTour();
}

/** The intro, then what the person picked at its end: the tour with its tutorial, the plain screen, or
 *  (without an account) the create-an-account or sign-in card, with the chips underneath.
 *  Skipping counts for this run; the next start shows the chips again, until there is an account. */
async function introThenTour() {
  clearTutorial();
  const playing = playIntro({ account: !status?.has_account && !status?.offline });
  revealAfterFadeIn(); // the intro is on the page by now (it is added before playIntro first waits)
  const pick = await playing;
  if (!pick) return;
  if (pick === "tour") {
    startTour();
    await runTutorial();
  } else if (pick === "create" || pick === "signin") {
    startTour();
    await getStarted(pick === "create");
  } else {
    tour.skipped = true;
  }
  input.focus();
}

async function runTutorial() {
  if (front.busy) return;
  if (!front.fresh) await cmdClear();
  stopTyper(); // the default placeholder while the tutorial types its own example
  playTutorial(tutorialEnded);
}

/** After the tutorial (finished or stopped): the screen is as it was, with the chips. */
function tutorialEnded() {
  if (tour.active && !ui.active) startTyper();
  input.focus();
}

function startTour() {
  clearTutorial();
  tour.active = true;
  tour.sample = null;
  renderChips();
  startTyper();
  document.body.classList.add("touring");
  setCaption(front);
}

/** End the tour for this run; the next start shows it again until there is an account. */
function endTour() {
  clearTutorial();
  tour.active = false;
  document.body.classList.remove("touring");
  stopTyper();
  chipsEl?.remove();
  chipsEl = null;
}

// ---- the chips under the message box

function renderChips() {
  chipsEl?.remove();
  chipsEl = document.createElement("div");
  chipsEl.id = "onboard";
  chipsEl.innerHTML = `<div class="chips" role="group" aria-label="${esc(L("onboard.chips_aria"))}">${chips().map(
    (c) => {
      const sample = c.kind === "sample" ? sampleById(c.id) : null;
      const icon = sample ? sample.icon : c.icon;
      const label = sample ? L(`onboard.chip.${sample.id}`) : L(`onboard.chip.${c.kind}`);
      return `<button type="button" class="chip${c.kind === "start" ? " start" : ""}" data-chip="${sample ? "" : c.kind}" data-sample="${sample ? sample.id : ""}">${icon ? `<span class="ic" aria-hidden="true">${icon}</span>` : ""}<span>${esc(label)}</span></button>`;
    }
  ).join("")}</div>`;
  for (const b of chipsEl.querySelectorAll("[data-sample]:not([data-sample=''])")) b.addEventListener("click", () => playSample(sampleById(b.dataset.sample)));
  chipsEl.querySelector('[data-chip="tutorial"]').addEventListener("click", runTutorial);
  chipsEl.querySelector('[data-chip="more"]').addEventListener("click", () => cmdDiscover());
  // Create account...: the sign-in card for a web account (email and password, or a new account). No restart.
  chipsEl.querySelector('[data-chip="start"]').addEventListener("click", () => getStarted());
  dock.append(chipsEl);
}

// ---- the placeholder that types examples

/** The example numbers in a random order; a new round never starts with the last one shown. */
function shuffled(last) {
  const order = Array.from({ length: EXAMPLES }, (_, i) => i + 1);
  for (let i = order.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [order[i], order[j]] = [order[j], order[i]];
  }
  if (order[0] === last) [order[0], order[order.length - 1]] = [order[order.length - 1], order[0]];
  return order;
}

function startTyper() {
  stopTyper();
  if (document.body.classList.contains("tutoring")) return;
  if (reduced()) {
    input.placeholder = L(`onboard.example.${shuffled(0)[0]}`);
    return;
  }
  let order = [];
  let last = 0;
  let text = "";
  let pos = 0;
  let pause = 0;
  let closing = false;
  const stopAt = Date.now() + TYPER_MS;
  typer = setInterval(() => {
    if (pause > 0) return void pause--;
    if (pos === 0) {
      if (Date.now() >= stopAt) {
        // Enough examples: the last line typed is the default text.
        closing = true;
        text = L("composer.placeholder");
      } else {
        if (!order.length) order = shuffled(last);
        last = order.shift();
        text = L(`onboard.example.${last}`);
      }
    }
    pos++;
    input.placeholder = text.slice(0, pos) + (pos < text.length ? "▍" : "");
    if (pos >= text.length) {
      if (closing) return stopTyper();
      pos = 0;
      pause = 45; // about 2 s on the finished line
    }
  }, 45);
}

function stopTyper() {
  clearInterval(typer);
  typer = null;
  syncPlaceholder();
}

// ---- a sample, made earlier

async function playSample(s) {
  const t = front;
  if (t.busy) return;
  if (!t.fresh) await cmdClear();
  const prompt = L(`onboard.prompt.${s.id}`);
  stopTyper();
  // The request types itself, then goes like any other.
  if (reduced()) setInput(prompt);
  else {
    for (let i = 1; i <= prompt.length; i++) {
      setInput(prompt.slice(0, i));
      await wait(SAMPLE_TYPE_MS);
    }
    await wait(SAMPLE_ENTER_MS); // a beat before "pressing Enter"
  }
  setInput("");
  setActive(true);
  setBusy(t, true);
  setCaption(t, { activity: L("activity.thinking") });
  await wait(THINK_MS);
  const finished = turnDone(t);
  let opened;
  try {
    opened = await call("open_sample", { task: t.id, sample: s.id, prompt });
  } catch (e) {
    setBusy(t, false);
    setCaption(t, { html: esc(errText(e)), error: true });
    return;
  }
  t.firstPrompt = opened.prompt;
  t.fresh = false;
  tour.sample = { id: s.id, title: opened.title };
  await finished;
  await wait(HONEST_MS);
  if (front === t && t.widgetTitle === opened.title && !t.busy && status?.ready) explainSample(t);
}

/** Resolves when the task's current turn has been shown (its agent://done has run). */
const doneWaiters = new Map(); // task id → resolve

function turnDone(t) {
  return new Promise((resolve) => doneWaiters.set(t.id, resolve));
}

/** Under a sample, once a model is connected: it was made earlier, and what to try changing. */
function explainSample(t) {
  const id = tour.sample?.id;
  if (!id) return;
  setCaption(t, { html: `<span class="onboard-say">${esc(L("onboard.made_earlier"))} ${esc(L("onboard.try", { example: L(`onboard.refine.${id}`) }))}</span>` });
}

/** Anonymous, a request to make or change an app: a card that asks for an account first
 *  (Create account, or "I already have an account" to sign in). The text stays in the box. */
async function askToSignUp() {
  const pick = await showOverlay("account-needed", (card, close) => {
    card.className = "signin";
    card.innerHTML = `<div class="head"><h2>${esc(L("onboard.account.heading"))}</h2><p class="sub">${esc(L("onboard.account.needed"))}</p></div>
      <div class="actions stack"><button type="button" class="primary" data-pick="create">${esc(L("onboard.account.create"))}</button></div>
      <div class="foot center"><button type="button" class="link" data-pick="signin">${esc(L("onboard.account.have"))}</button></div>
      <div class="foot center"><button type="button" class="link" data-pick="offline">${esc(L("onboard.account.offline"))}</button></div>`;
    for (const b of card.querySelectorAll("[data-pick]")) b.addEventListener("click", () => close(b.dataset.pick));
    card.querySelector('[data-pick="create"]').focus();
    return { onEnter: () => close("create") };
  });
  if (pick === "offline") {
    // The library stays on this computer for good: saved, then the app starts again.
    try {
      await call("set_app_mode", { mode: "local", url: "" });
    } catch (e) {
      flash(errText(e), true);
    }
  } else if (pick) await getStarted(pick === "create");
}

/** Create account...: the create-an-account card for the web server, or (`register` false) the sign-in card. No restart. */
async function getStarted(register = true) {
  try {
    if (await webSignIn(register)) {
      // An account now exists: the chips have done their job.
      await refreshStatus();
      endTour();
    }
  } catch (e) {
    flash(errText(e), true);
  }
}

// ---- signing up, the end of the tour

/** Anonymous (not signed in to the library's server, or touring with no account and no model):
 *  a typed request (to change an app or make something new) asks for an account instead. */
export function tourTakesRequest() {
  const signedOut = status?.auth?.required && !status.auth.signed_in;
  const touring = (tour.active || tour.skipped) && !status?.has_account && !status?.ready;
  if (!signedOut && !touring) return false;
  askToSignUp();
  return true;
}

// ---- later: the first thing made with a model points at sharing

const nudgeTasks = new Set(); // tasks showing something a model just made

/** Listen for turns; called at start-up after agent.js has wired its own handlers, so these run after them. */
export function wireTour() {
  listen("agent://render", (e) => {
    if (e.payload?.cached) return;
    if (tour.active) endTour(); // /welcome while connected: the first real app ends it
    if (pref.get("nudge") === "1") nudgeTasks.add(e.payload?.task);
  });
  listen("agent://done", (e) => {
    const t = tasks.get(e.payload?.task);
    if (!t) return;
    const waiter = doneWaiters.get(t.id);
    doneWaiters.delete(t.id);
    const nudge = nudgeTasks.delete(t.id);
    // Behind agent.js's handler in the task's queue, so the turn is on screen first.
    setTimeout(() => {
      t.queue = t.queue.then(() => {
        waiter?.();
        if (nudge) nudgeShare(t);
      });
    });
  });
}

function nudgeShare(t) {
  if (pref.get("nudge") !== "1" || !t.widget) return;
  pref.set("nudge", "");
  const server = status?.storage === "api";
  const note = `<span class="onboard-say">${esc(L(server ? "onboard.share_server" : "onboard.share_local"))}</span>`;
  setCaption(t, { html: (t.cap.html ? `${t.cap.html} ` : "") + note });
  if (server && t === front) {
    shareBtn.classList.remove("onboard-pulse");
    void shareBtn.offsetWidth; // restart the animation
    shareBtn.classList.add("onboard-pulse");
    setTimeout(() => shareBtn.classList.remove("onboard-pulse"), 4000);
  }
}

// The chips and the typing examples belong to the empty screen.
new MutationObserver(() => {
  if (!tour.active) {
    // The "try: make it purple" hint after connecting lasts until the screen is cleared.
    if (!ui.active && refineHint) {
      refineHint = false;
      syncPlaceholder();
    }
    return;
  }
  if (ui.active) stopTyper();
  else if (!typer) startTyper();
}).observe(app, { attributes: true, attributeFilter: ["class"] });

window.i18n.onChange(() => {
  if (!tour.active) return;
  renderChips();
  if (typer) startTyper();
});
