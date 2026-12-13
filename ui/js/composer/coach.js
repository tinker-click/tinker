// The prompt coach, for a short first request. Each picked choice adds a sentence to the request in
// the box, which stays the person's to edit. The rules are in core/coach/ (see core/src/coach.rs).
// Two ways to offer the questions, chosen in /settings (`coach_ask`):
// - suggest (default): a ✎ row in the suggestions opens a strip of questions under the message box;
//   sending is up to the person.
// - ask: sending a short first request opens the questions as buttons above the message box instead,
//   and the request goes only once every single-choice question is answered (Send), or with "Do it
//   anyway". "Anything else?" questions (several choices) are never required.

import { call, status } from "../core/api.js";
import { dock, form, input } from "../core/dom.js";
import { L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { autosize, esc } from "../core/util.js";
import { front, isEmpty } from "../stage/tasks.js";

let seq = 0;
let st = null; // the open strip: { el, s (the suggestion), base (the request as typed), picks: [[question, option]], text (what the box holds), ask, composing }
let pass = false; // the next send goes through without asking (Send, Do it anyway)

/** The coach asks before sending (/settings) instead of suggesting while typing. */
export const coachAsks = () => status?.coach_ask === true;

/** The questions for what is in the box, when it would be the task's first request; null otherwise (and with /coach off).
 *  The backend may ask the server's prompt clarifier first (src-tauri/src/clarifier.rs): while typing it waits for a
 *  pause, so it is not asked at every key; `sending` gives it longer to answer. */
export async function coachMatch(text, sending = false) {
  const n = ++seq;
  if (st || status?.coach === false || !isEmpty(front) || !text.trim() || /^\s*[/\\]/.test(text) || text.includes("\n")) return null;
  if (!sending) {
    await new Promise((r) => setTimeout(r, 300));
    if (n !== seq) return null;
  }
  try {
    const s = await call("coach_match", { request: text, lang: window.i18n.lang(), waitMs: sending ? 1200 : null });
    return n === seq ? s : null;
  } catch {
    return null; // the coach is optional
  }
}

/** Before a request is sent (agent.js): false holds it back. In ask mode a short first request opens
 *  the questions; while they are open it goes only once they are answered. Flags (/r, /w, /open-ui…)
 *  are left alone, as the sentences would follow them. */
export async function coachGate(text) {
  if (pass) {
    pass = false;
    return true;
  }
  if (st?.ask) {
    if (input.value !== st.text) return closeCoach(), true; // the box moved on
    await st.composing;
    if (!complete()) {
      st.tried = true;
      render();
      flash(L("coach.answer_first"), true);
      return false;
    }
    closeCoach();
    return true;
  }
  if (!coachAsks() || /(^|\s)[/\\][\w-]/.test(text)) return true;
  const s = await coachMatch(text, true);
  if (!s || input.value.trim() !== text) return true;
  openCoach(s, text, true);
  return false;
}

/** The strip for `request`, with what the request already says picked; `ask`: above the box, with Send and Do it anyway. */
export function openCoach(s, request, ask = false) {
  closeCoach();
  const picks = [];
  for (const q of s.questions) {
    for (const o of q.options) {
      if (o.chosen && (q.multi || !picks.some(([pq]) => pq === q.id))) picks.push([q.id, o.id]);
    }
  }
  st = { el: document.createElement("div"), s, base: request.trim(), picks, text: input.value, ask, tried: false, composing: null };
  st.el.id = "coach";
  st.el.classList.toggle("ask", ask);
  st.el.setAttribute("role", "group");
  st.el.setAttribute("aria-label", L("coach.aria"));
  st.el.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      closeCoach();
      input.focus();
    }
  });
  const wrap = dock.querySelector(".composer-wrap");
  if (ask) wrap.before(st.el);
  else wrap.after(st.el);
  render();
  compose();
}

/** Close the strip, leaving the box as it is. True when it was open. */
export function closeCoach() {
  if (!st) return false;
  st.el.remove();
  st = null;
  return true;
}

const picked = (q, o) => st.picks.some(([pq, po]) => pq === q && po === o);

/** A question is asked when it has no `after`, or one of its `after` choices is picked. */
const asked = (q) => !q.after.length || q.after.some((a) => st.picks.some(([pq, po]) => `${pq}.${po}` === a));

/** Ask mode: a single-choice question that is asked needs an answer. */
const missing = (q) => !q.multi && asked(q) && !st.picks.some(([pq]) => pq === q.id);
const complete = () => !st.s.questions.some(missing);

function toggle(q, o) {
  const was = picked(q.id, o.id);
  st.picks = st.picks.filter(([pq, po]) => (q.multi ? !(pq === q.id && po === o.id) : pq !== q.id));
  if (!was) st.picks.push([q.id, o.id]);
  // Picks of a question that is no longer asked go too.
  st.picks = st.picks.filter(([pq]) => asked(st.s.questions.find((x) => x.id === pq)));
  render();
  compose();
}

/** Send what the box holds, past the gate (Send, Do it anyway). */
async function sendNow() {
  await st?.composing;
  closeCoach();
  pass = true;
  form.requestSubmit();
}

function render() {
  const actions = st.ask
    ? `<div class="coach-actions"><button type="button" class="primary coach-send"${complete() ? "" : " disabled"}>${esc(L("coach.send"))}</button>` +
      `<button type="button" class="coach-anyway">${esc(L("coach.anyway"))}</button></div>`
    : "";
  st.el.innerHTML = `${st.s.questions
    .filter(asked)
    .map(
      (q) => `<div class="coach-q${st.ask && st.tried && missing(q) ? " missing" : ""}"><span class="coach-label">${esc(q.text)}</span><span class="chips">${q.options
        .map(
          (o) =>
            `<button type="button" class="chip" data-q="${esc(q.id)}" data-o="${esc(o.id)}" aria-pressed="${picked(q.id, o.id)}" title="${esc(o.adds)}">${esc(o.label)}</button>`
        )
        .join("")}</span></div>`
    )
    .join("")}${actions}<button type="button" class="coach-close" aria-label="${esc(L("coach.close"))}" title="${esc(L("coach.close"))}">✕</button>`;
  for (const b of st.el.querySelectorAll("button")) b.addEventListener("mousedown", (e) => e.preventDefault()); // keep the focus in the box
  for (const b of st.el.querySelectorAll(".chip")) {
    b.addEventListener("click", () => {
      if (input.value !== st.text || !isEmpty(front)) return closeCoach(); // the box moved on
      const q = st.s.questions.find((x) => x.id === b.dataset.q);
      toggle(q, q.options.find((x) => x.id === b.dataset.o));
    });
  }
  st.el.querySelector(".coach-send")?.addEventListener("click", () => complete() && sendNow());
  st.el.querySelector(".coach-anyway")?.addEventListener("click", () => sendNow());
  st.el.querySelector(".coach-close").addEventListener("click", () => {
    closeCoach();
    input.focus();
  });
}

/** Put the request with the picked choices' sentences in the box. */
function compose() {
  const mine = st;
  mine.composing = (async () => {
    let text;
    try {
      text = await call("coach_compose", { request: mine.base, suggestion: mine.s, picked: mine.picks });
    } catch {
      return;
    }
    if (st !== mine || input.value !== mine.text) return;
    mine.text = text;
    input.value = text;
    autosize();
    input.setSelectionRange(text.length, text.length);
    input.scrollTop = input.scrollHeight;
  })();
}
