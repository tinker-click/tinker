// The first thing a new installation shows (and /welcome again): a big animation of what the app does, in the
// look of the tinker.click site. Words rise from behind a line, the orb (intro-orb.js) carries three lines as a lens,
// the kinds of app roll by, a request becomes an app on a card. Everything is drawn here, nothing needs a model.
// It ends on a choice: the tour (onboarding.js) or the empty screen.

import { app, overlay } from "./core/dom.js";
import { L } from "./core/i18n.js";
import { esc } from "./core/util.js";
import { startOrb } from "./intro-orb.js";

const TYPE_MS = 85; // per letter of a request, slow enough to read along
const RULE_MS = 563; // the line drawing itself before the first word
const WORD_MS = 750; // one word rising from the line and falling back (see intro-rise in intro.css)
const LINE_MS = 2375; // one line gliding through the lens
const TICKER_MS = 3500;
const OUT_MS = 350; // the fade when it ends
const FONT_WAIT_MS = 800; // the longest it waits for the fonts

const reduced = () => window.tkThemes.reducedMotion();

const SHARE_ICON = `<svg data-sf="square.and.arrow.up" viewBox="0 0 24 24"><circle cx="18" cy="5" r="2.5"/><circle cx="6" cy="12" r="2.5"/><circle cx="18" cy="19" r="2.5"/><path d="M8.2 10.8l7.6-4.4M8.2 13.2l7.6 4.4"/></svg>`;
const SEND_ICON = `<svg data-sf="arrow.up" viewBox="0 0 24 24"><path d="M12 19V5M5 12l7-7 7 7"/></svg>`;
const SPARK_ICON = `<svg viewBox="0 0 24 24"><path d="M12 3c.6 4.7 3.3 7.4 8 8-4.7.6-7.4 3.3-8 8-.6-4.7-3.3-7.4-8-8 4.7-.6 7.4-3.3 8-8z"/></svg>`;
const PLAY_ICON = `<svg viewBox="0 0 24 24"><path d="M7.5 5.5l11 6.5-11 6.5z"/></svg>`;
const TROPHY_ICON = `<svg viewBox="0 0 24 24"><path d="M8 4h8v5a4 4 0 0 1-8 0zM12 13v4M8.5 20h7M16 5.5h3a3 3 0 0 1-3 3.5M8 5.5H5a3 3 0 0 0 3 3.5"/></svg>`;
const FISH_ICON = `<svg viewBox="0 0 24 24"><path d="M2.5 12c3.2-5.2 9.3-6 13.6-1.6L20.5 7v10l-4.4-3.4C11.8 18 5.7 17.2 2.5 12z"/></svg>`;
const STAR_ICON = `<svg viewBox="0 0 24 24"><path d="M12 3.2l2.7 5.5 6 .9-4.3 4.2 1 6-5.4-2.8-5.4 2.8 1-6-4.3-4.2 6-.9z"/></svg>`;
const HEART_ICON = `<svg viewBox="0 0 24 24"><path d="M12 20s-7.5-4.6-7.5-10.2A4.2 4.2 0 0 1 12 7.3a4.2 4.2 0 0 1 7.5 2.5C19.5 15.4 12 20 12 20z"/></svg>`;
const CAT_ICON = `<svg viewBox="0 0 24 24"><path d="M5 4l3.6 3.2a9 9 0 0 1 6.8 0L19 4v9.5a7 7 0 0 1-14 0z"/></svg>`;

const STEPS = ["ask", "get", "change", "share"];
const WORDS = ["ask", "build", "change", "share"];
const STEP_COLORS = ["--node-1", "--node-1", "--node-3", "--node-4"];
const LINE_COLORS = ["--node-1", "--node-3", "--node-4"];

/** A title with its last word picked out, like the site's steps. */
const accentLast = (text) => {
  const at = text.lastIndexOf(" ");
  return at < 0 ? `<em>${esc(text)}</em>` : `${esc(text.slice(0, at))} <em>${esc(text.slice(at + 1))}</em>`;
};
/** The tagline, with what follows its last comma picked out. */
const accentTail = (text) => {
  const at = text.lastIndexOf(",");
  return at < 0 ? esc(text) : `${esc(text.slice(0, at + 1))} <em>${esc(text.slice(at + 2))}</em>`;
};
const tickerRow = (key, hollow) => {
  const items = L(key).split("|").map((w) => `<span>${esc(w)}<i></i></span>`).join("");
  return `<div class="row${hollow ? " hollow" : ""}">${items.repeat(4)}</div>`;
};

let playing = false;

/** Resolves with what the person picked: "tour" or "skip", or with `account`, "create" or "signin".
 *  Null when it is already on screen. `account`: the last screen also offers a new account and signing in
 *  (the desktop, without an account; the phones' pages leave it out). */
export async function playIntro({ account = false } = {}) {
  if (playing) return null;
  playing = true;
  const el = build(account);
  document.body.append(el);
  app.inert = overlay.inert = true; // a card that opens meanwhile (a new version, say) waits underneath
  const orb = startOrb(el.querySelector(".intro-orb"), el, !reduced());
  let skip = null;
  const skipped = new Promise((_, reject) => (skip = reject));
  skipped.catch(() => {});

  const onKey = (e) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    if (el.dataset.scene === "end") el.querySelector("[data-pick=skip]").click();
    else skip();
  };
  document.addEventListener("keydown", onKey, true);
  el.querySelector(".intro-skip").addEventListener("click", () => skip());
  el.querySelector(".intro-skip").focus({ preventScroll: true });

  // The words should not rise in a fallback face; a moment is enough, the files are local.
  const fonts = Promise.all(["1em Anton", "500 1em Geist"].map((f) => document.fonts.load(f))).catch(() => {});
  await Promise.race([fonts, new Promise((r) => setTimeout(r, FONT_WAIT_MS))]);

  const counters = new Set();
  try {
    if (!reduced()) await timeline(el, orb, counters, skipped);
  } catch {
    // Skip intro: straight to the choice.
  }
  for (const t of counters) clearInterval(t);
  const pick = await ending(el, orb);
  document.removeEventListener("keydown", onKey, true);
  el.classList.add("out");
  app.inert = overlay.inert = false;
  setTimeout(() => {
    orb.stop();
    el.remove();
  }, reduced() ? 0 : OUT_MS);
  playing = false;
  return pick;
}

function build(account) {
  const el = document.createElement("div");
  el.id = "intro";
  el.setAttribute("role", "dialog");
  el.setAttribute("aria-modal", "true");
  el.setAttribute("aria-label", L("intro.aria"));
  const says = STEPS.map((k) => `<li>${esc(L(`intro.say.${k}`))}</li>`).join("");
  const line = (i) => `<b style="--c:var(${LINE_COLORS[i]})">${esc(L(`intro.line.${i + 1}`))}</b>`;
  const lines = [0, 1, 2].map(line).join("");
  el.innerHTML = `<canvas class="intro-orb" aria-hidden="true"></canvas>
    <div class="intro-open" aria-hidden="true">
      <div class="stack">${WORDS.map((k, i) => `<span style="--d:${RULE_MS + i * WORD_MS}ms">${esc(L(`intro.word.${k}`))}</span>`).join("")}</div>
      <i class="rule"></i>
    </div>
    <div class="intro-lens" aria-hidden="true"><div class="plain">${lines}</div><div class="glass">${lines}</div></div>
    <div class="intro-ticker" aria-hidden="true">${tickerRow("intro.ticker.1")}${tickerRow("intro.ticker.2", true)}</div>
    <div class="intro-live">
      <div class="stage" aria-hidden="true">
        <div class="ghost left"><b></b><span><i></i><i></i><i></i><i></i></span><u>♥</u></div>
        <div class="ghost right"><b></b><span><i></i><i></i><i></i><i></i></span><u>♥</u></div>
        <div class="card">
          <div class="body">
            <div class="head">
              <div><small>${esc(L("intro.app.eyebrow"))}</small><strong>${esc(L("intro.app.title"))}</strong></div>
              <span class="badge"></span>
            </div>
            <div class="seg"><span class="on">${PLAY_ICON}${esc(L("intro.app.play"))}</span><span>${TROPHY_ICON}${esc(L("intro.app.scores"))}</span></div>
            <div class="tiles">
              <div class="tile" style="--t:#2b4dff;--i:0;--z:70px;--v:.62">${FISH_ICON}<small>${esc(L("intro.app.score"))}</small><b data-score>0</b><u><i></i></u></div>
              <div class="tile" style="--t:#7a3cff;--i:1;--z:110px;--v:.38">${STAR_ICON}<small>${esc(L("intro.app.level"))}</small><b>3 / 8</b><u><i></i></u></div>
              <div class="tile" style="--t:#f2541b;--i:2;--z:50px">${HEART_ICON}<small>${esc(L("intro.app.lives"))}</small><b>♥♥♥</b></div>
              <div class="tile cat" style="--t:#0f9f72;--i:3;--z:90px">${CAT_ICON}<small>${esc(L("intro.app.cat"))}</small><b><span class="hat">🎩</span>🐱</b></div>
            </div>
          </div>
          <div class="prompt">${SPARK_ICON}<span class="typed"></span><i class="caret"></i><b class="send">${SEND_ICON}</b></div>
        </div>
      </div>
      <ol class="steps">${STEPS.map((k, i) => `<li><small>0${i + 1}</small><h3>${accentLast(L(`intro.say.${k}`))}</h3><p>${esc(L(`intro.body.${k}`))}</p><u><i></i></u></li>`).join("")}</ol>
    </div>
    <div class="intro-end">
      <div class="mark"></div>
      <i class="rule"></i>
      <div class="grid">
        <div class="statement">
          <h2>${accentTail(L("intro.end.tagline"))}</h2>
          <ul class="says">${says}</ul>
          <p>${esc(L("intro.end.sub"))}</p>
          <div class="acts">
            <button type="button" class="primary" data-pick="tour">${esc(L("intro.end.tour"))}<span aria-hidden="true">+</span></button>
            ${account ? `<button type="button" class="secondary" data-pick="create">${esc(L("intro.end.create"))}</button>
            <button type="button" class="secondary" data-pick="signin">${esc(L("intro.end.signin"))}</button>` : ""}
            <button type="button" class="secondary" data-pick="skip">${esc(L("intro.end.skip"))}</button>
          </div>
        </div>
        <div class="orb-spot" aria-hidden="true"></div>
      </div>
    </div>
    <button type="button" class="intro-skip">${esc(L("onboard.skip"))}</button>`;
  el.querySelector(".mark").append(document.querySelector("#title .wordmark").cloneNode(true));
  return el;
}

/** The animation; rejects the moment the person skips it. */
async function timeline(el, orb, counters, skipped) {
  const wait = (ms) => Promise.race([new Promise((r) => setTimeout(r, ms)), skipped]);
  const scene = (name) => (el.dataset.scene = name);

  // 1. A line draws itself, and the words rise from behind it, one at a time.
  orb.set({ alpha: 0 }, true);
  await wait(60);
  scene("open");
  await wait(RULE_MS + WORDS.length * WORD_MS + 100);

  // 2. The orb arrives, and the lines glide through it, in colour.
  const lens = el.querySelector(".intro-lens");
  const box = lens.getBoundingClientRect();
  const R = Math.min(innerWidth, innerHeight) * 0.3;
  lens.style.setProperty("--r", `${R}px`);
  fitLines(lens);
  scene("lens");
  const centre = { x: box.left + box.width / 2, y: box.top + box.height / 2 };
  orb.set({ ...centre, R: R * 0.4, band: 1, alpha: 0, scatter: 0 }, true);
  orb.set({ R, alpha: 1 });
  for (const [i, color] of LINE_COLORS.entries()) {
    orb.tint(color);
    glide(lens, i);
    await wait(LINE_MS);
  }

  // 3. The strands fly apart, and the kinds of app roll by.
  orb.set({ scatter: 1, alpha: 0 });
  scene("ticker");
  await wait(TICKER_MS);

  // 4. A request becomes an app.
  scene("live");
  const live = el.querySelector(".intro-live");
  live.querySelector(".stage").prepend(el.querySelector(".intro-orb")); // in the panel, behind the card
  const card = live.querySelector(".card");
  const typed = live.querySelector(".typed");
  const prompt = live.querySelector(".prompt");
  const items = [...live.querySelectorAll(".steps li")];
  const badge = live.querySelector(".badge");
  const type = async (text) => {
    prompt.classList.add("typing");
    for (let i = 1; i <= text.length; i++) {
      typed.textContent = text.slice(0, i);
      await wait(TYPE_MS);
    }
    prompt.classList.remove("typing");
  };
  const step = (n, ms) => {
    live.dataset.step = n;
    items.forEach((li, i) => {
      li.classList.toggle("on", i === n);
      li.classList.toggle("done", i < n);
    });
    items[n].querySelector("u i").animate([{ transform: "scaleX(0)" }, { transform: "scaleX(1)" }], { duration: ms, fill: "both" });
    orb.tint(STEP_COLORS[n]);
  };
  /** Where the orb goes: above the box on the first step, around the app after that. */
  const haloTo = (around, alpha = 1) => {
    const r = card.getBoundingClientRect();
    const size = around ? Math.max(r.width, r.height) * 0.52 : r.width * 0.24;
    orb.set({ x: r.left + r.width / 2, y: around ? r.top + r.height / 2 : r.top - size - 18, R: size, band: 0, alpha, scatter: 0 });
  };

  // Ask.
  step(0, 3200);
  await wait(50);
  orb.set({ scatter: 1, alpha: 0, band: 0 }, true);
  haloTo(false);
  await wait(650);
  await type(L("onboard.prompt.cat-catch"));
  await wait(450);

  // Build: the box opens into the app, which turns flat as its parts settle.
  typed.textContent = L("intro.ask.building");
  step(1, 3400);
  live.classList.add("built");
  await wait(120);
  haloTo(true, 0.75);
  const shown = live.querySelector("[data-score]");
  let n = 0;
  const up = setInterval(() => {
    n = Math.min(n + 31, 1240);
    shown.textContent = n.toLocaleString();
    if (n === 1240) clearInterval(up);
  }, 34);
  counters.add(up);
  await wait(3400);

  // Change: the same box, and the app answers.
  typed.textContent = "";
  step(2, 3900);
  await type(L("intro.ask.change"));
  await wait(300);
  typed.textContent = "";
  live.classList.add("hatted");
  badge.textContent = "V2";
  await wait(1500);

  // Share: other people's cards slide in beside it.
  step(3, 3000);
  live.classList.add("shared");
  prompt.classList.add("link");
  prompt.querySelector(".send").innerHTML = SHARE_ICON;
  typed.textContent = "tinker.click/you/cat";
  badge.textContent = "✓";
  await wait(600);
  haloTo(true, 0.45);
  await wait(2400);
}

/** Every line fits inside the window, however long it is in this language. */
function fitLines(lens) {
  const lines = lens.querySelectorAll(".plain b");
  const widest = Math.max(...[...lines].map((b) => b.offsetWidth));
  const size = parseFloat(getComputedStyle(lines[0]).fontSize);
  if (widest > innerWidth * 0.9) lens.style.setProperty("--size", `${(size * innerWidth * 0.9) / widest}px`);
}

/** One line through the lens: from the right, a rest in the middle, away to the left. */
function glide(lens, i) {
  const frames = [
    { transform: "translate(-50%, -50%) translateX(70vw)", opacity: 0, easing: "cubic-bezier(0.16, 1, 0.3, 1)" },
    { transform: "translate(-50%, -50%)", opacity: 1, offset: 0.34, easing: "linear" },
    { transform: "translate(-50%, -50%) translateX(-2vw)", opacity: 1, offset: 0.72, easing: "cubic-bezier(0.7, 0, 0.84, 0)" },
    { transform: "translate(-50%, -50%) translateX(-70vw)", opacity: 0 },
  ];
  for (const b of lens.querySelectorAll(`b:nth-child(${i + 1})`)) b.animate(frames, { duration: LINE_MS + 150, fill: "both" });
}

/** The last screen, as the site opens: the name rises from its line. Resolves with the button pressed. */
function ending(el, orb) {
  el.dataset.scene = "end";
  el.prepend(el.querySelector(".intro-orb"));
  const end = el.querySelector(".intro-end");
  const spot = end.querySelector(".orb-spot").getBoundingClientRect();
  orb.tint("--ink");
  orb.set({ x: spot.left + spot.width / 2, y: spot.top + spot.height / 2, R: spot.width / 2, band: 0, alpha: 1, scatter: 0 }, reduced());
  orb.frame();
  end.querySelector("[data-pick=tour]").focus({ preventScroll: true });
  return new Promise((resolve) => {
    for (const b of end.querySelectorAll("[data-pick]")) b.addEventListener("click", () => resolve(b.dataset.pick), { once: true });
  });
}
