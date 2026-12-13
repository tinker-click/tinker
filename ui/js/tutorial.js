// The Tutorial chip on /welcome: a brief animation on the real main screen. A pointer shows where to type,
// the text types itself, a real app made earlier appears (Solar System, see src-tauri/samples), gets
// changed, and the share button lights up. Nothing here needs a model. Any key or click stops it.

import { call } from "./core/api.js";
import { L } from "./core/i18n.js";
import { esc, setInput } from "./core/util.js";
import { dock, input, send, shareBtn, stage } from "./core/dom.js";
import { setActive, setCaption } from "./stage/layout.js";
import { front } from "./stage/tasks.js";
import { pushTheme } from "./theme-sync.js";
import { makeFrame } from "./widgets/frames.js";

const TYPE_MS = 120; // per letter: slow enough to read along
const TYPE_LONG_MS = 70; // per letter for the longer second request, which would drag at TYPE_MS
const TYPED_COLOR = "#dc2626"; // the demo text is red, so it is clear it is not the person typing
const GAP_ABOVE = 26; // from a bubble above what it points at: its pointer, and a little air
const GAP_BELOW = 34; // the same below, with room for the mouse pointer too

const reduced = () => window.tkThemes.reducedMotion();

let run = null; // { stop } while playing
let mock = null; // the app left on the stage
let pointer = null;
let bubble = null;
let shareWasHidden = true;
let usedActive = false;

/** Put the screen back as it was before the tutorial. */
export function clearTutorial() {
  run?.stop();
  run = null;
  document.body.classList.remove("tutoring");
  input.style.color = "";
  pointer?.remove();
  bubble?.remove();
  pointer = bubble = null;
  restoreScreen();
}

/** Remove the sample app and put the screen back to the empty one. */
function restoreScreen() {
  if (mock) {
    mock.remove();
    mock = null;
    shareBtn.hidden = shareWasHidden;
    shareBtn.classList.remove("onboard-pulse");
    setInput("");
    if (usedActive) setActive(false);
    usedActive = false;
    setCaption(front);
  }
}

/** Play the tutorial; `onEnd` runs once the screen is back as it was (finished or stopped early). */
export async function playTutorial(onEnd) {
  clearTutorial();
  let stopped = false;
  const stopWaiters = new Set();
  const wait = (ms) =>
    new Promise((resolve) => {
      const t = setTimeout(() => (stopWaiters.delete(resolve), resolve()), reduced() ? Math.min(ms, 600) : ms);
      stopWaiters.add(() => (clearTimeout(t), resolve()));
    });
  const stop = () => {
    stopped = true;
    document.removeEventListener("keydown", onKey, true);
    document.removeEventListener("pointerdown", onDown, true);
    for (const w of [...stopWaiters]) w();
  };
  const abort = () => {
    clearTutorial();
    onEnd?.(false);
  };
  const onKey = (e) => {
    e.preventDefault();
    e.stopPropagation();
    abort();
  };
  const onDown = (e) => {
    e.preventDefault();
    e.stopPropagation();
    abort();
  };
  document.addEventListener("keydown", onKey, true);
  document.addEventListener("pointerdown", onDown, true);
  run = { stop };
  document.body.classList.add("tutoring");

  pointer = document.createElement("div");
  pointer.id = "tut-pointer";
  pointer.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 3l14 8-6 2 4 7-3 1.5-4-7-5 4z"/></svg><i></i>`;
  bubble = document.createElement("div");
  bubble.id = "tut-bubble";
  bubble.setAttribute("role", "status");
  document.body.append(pointer, bubble);

  const centre = (el) => {
    const r = el.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2, r };
  };
  const pointAt = async (el, say, { click = false, below = false } = {}) => {
    const { x, y, r } = centre(el);
    pointer.style.setProperty("--x", `${x}px`);
    pointer.style.setProperty("--y", `${y}px`);
    pointer.classList.add("on");
    if (say) {
      bubble.textContent = say;
      const { offsetWidth: w, offsetHeight: h } = bubble;
      const left = Math.min(Math.max(x, w / 2 + 8), innerWidth - w / 2 - 8);
      const under = below || r.top - GAP_ABOVE - h < 8; // no room above: under it instead
      bubble.classList.toggle("below", under);
      bubble.style.left = `${left}px`;
      bubble.style.top = `${under ? r.bottom + GAP_BELOW : r.top - GAP_ABOVE - h}px`;
      bubble.style.setProperty("--tip", `${Math.min(Math.max(x - left + w / 2, 22), w - 46)}px`);
      bubble.classList.remove("on");
      void bubble.offsetWidth;
      bubble.classList.add("on");
    }
    await wait(900);
    if (click && !stopped) {
      pointer.classList.remove("click");
      void pointer.offsetWidth;
      pointer.classList.add("click");
      await wait(350);
    }
  };
  const typeInto = async (text, ms = TYPE_MS) => {
    input.style.color = TYPED_COLOR;
    for (let i = 1; i <= text.length && !stopped; i++) {
      setInput(text.slice(0, i));
      await wait(reduced() ? 0 : ms);
    }
  };

  // The app, served while the request types itself. `#demo` is the version after the change.
  const appId = call("tutorial_app", { task: front.id }).catch(() => null);
  const showApp = async (demo) => {
    const id = await appId;
    if (!id || stopped || !mock) return;
    const f = makeFrame(id, L("tutorial.app_title"));
    if (demo) f.src += "#demo";
    f.addEventListener(
      "load",
      () => {
        pushTheme(f);
        requestAnimationFrame(() => f.classList.add("ready"));
        for (const old of mock?.querySelectorAll("iframe") ?? []) if (old !== f) setTimeout(() => old.remove(), 300);
      },
      { once: true }
    );
    mock.append(f);
  };

  // 1. Say what you want, in the message box.
  setInput("");
  await pointAt(input, L("tutorial.say.type"));
  if (stopped) return;
  await typeInto(L("tutorial.1.example"));
  await wait(600);
  if (stopped) return;

  // 2. Send it; the app is built.
  await pointAt(send, L("tutorial.say.send"), { click: true });
  if (stopped) return;
  setInput("");
  input.style.color = "";
  shareWasHidden = shareBtn.hidden;
  usedActive = true;
  setActive(true);
  mock = document.createElement("div");
  mock.id = "tut-app";
  stage.append(mock);
  showApp(false);
  pointer.classList.remove("on");
  setCaption(front, { activity: L("activity.thinking") });
  await wait(1400);
  if (stopped) return;
  setCaption(front, { html: `<span class="onboard-say">${esc(L("tutorial.say.built"))}</span>` });
  mock.classList.add("built");
  bubble.classList.remove("on");
  await wait(2800);
  if (stopped) return;

  // 3. Ask for a change in the same box.
  await pointAt(input, L("tutorial.say.change"));
  if (stopped) return;
  await typeInto(L("tutorial.3.example"), TYPE_LONG_MS);
  await wait(500);
  if (stopped) return;
  await pointAt(send, "", { click: true });
  if (stopped) return;
  setInput("");
  input.style.color = "";
  showApp(true);
  mock.classList.add("smaller");
  pointer.classList.remove("on");
  bubble.classList.remove("on");
  await wait(5000); // the Earth turning up close
  if (stopped) return;

  // 4. Share it.
  shareBtn.hidden = false;
  shareBtn.classList.remove("onboard-pulse");
  void shareBtn.offsetWidth;
  shareBtn.classList.add("onboard-pulse");
  await wait(250);
  await pointAt(shareBtn, L("tutorial.say.share"), { click: true });
  if (stopped) return;
  mock.classList.add("shared");
  await wait(2600);
  if (stopped) return;

  // 5. Back on the first screen: where to find more apps.
  bubble.classList.remove("on");
  pointer.classList.remove("on");
  restoreScreen();
  await wait(900);
  if (stopped) return;
  const chips = document.querySelector("#onboard .chips");
  const more = document.querySelector('#onboard [data-chip="more"]');
  if (chips && more) {
    await pointAt(chips, L("tutorial.say.examples"), { below: true });
    if (stopped) return;
    await wait(1800);
    if (stopped) return;
    await pointAt(more, L("tutorial.say.more"), { below: true });
    if (stopped) return;
    await wait(2800);
    if (stopped) return;
  }

  // 6. When ready: sign up.
  const start = document.querySelector('#onboard [data-chip="start"]');
  if (start) {
    await pointAt(start, L("tutorial.say.start"), { below: true });
    if (stopped) return;
    await wait(3200);
    if (stopped) return;
  }

  clearTutorial();
  onEnd?.(false);
}
