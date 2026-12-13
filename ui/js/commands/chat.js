// File > Ask a question: a small chat with the model about the app on screen, Tinker, or anything else.
// The questions are listed on the left, newest at the top; the one picked shows with its answer on the right.
// Answers come in text under the Chat system prompt (`chat_ask`); the app on screen goes with each question.
// The chat is kept in the library (`chat_load`; `chat_ask` saves each answer), so it outlasts quitting; the cross
// beside a question deletes it (`chat_delete`), New chat empties it all (`chat_clear`). The speech bubble in the box
// beside the message box opens it too.

import { call } from "../core/api.js";
import { askChatBtn } from "../core/dom.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { esc, md } from "../core/util.js";
import { current, showOverlay } from "../overlays.js";
import { front } from "../stage/tasks.js";
import { currentScreen } from "./app-files.js";

let turns = []; // { question, answer, error, busy }
let picked = null; // the turn on the right
let redraw = null; // set while the card is open

export async function cmdChat() {
  // The saved chat, unless a question is still waiting for its answer.
  if (!turns.some((t) => t.busy)) {
    try {
      turns = await call("chat_load");
    } catch (e) {
      flash(errText(e), true);
    }
    picked = turns.at(-1) ?? null;
  }
  await showOverlay("chat", (card, close, signal) => {
    card.classList.add("wide", "chat-card");
    card.innerHTML = `<div class="chat-head"><div><h2>${L("chat.heading")}</h2><p class="sub"></p></div>
        <div class="chat-tools"><button type="button" class="new">${L("chat.new")}</button>
        <button type="button" class="close" aria-label="${esc(L("common.close"))}" title="${esc(L("common.close"))}">✕</button></div></div>
      <div class="chat-body">
        <ul class="chat-list" role="list"></ul>
        <div class="chat-main">
          <div class="chat-thread"></div>
          <form class="chat-ask">
            <textarea rows="2" placeholder="${L("chat.placeholder")}"></textarea>
            <button type="submit" class="primary">${L("chat.ask")}</button>
          </form>
        </div>
      </div>`;
    const sub = card.querySelector(".sub");
    const list = card.querySelector(".chat-list");
    const thread = card.querySelector(".chat-thread");
    const box = card.querySelector("textarea");
    const screen = currentScreen();
    sub.textContent = screen?.kind === "widget" && screen.title ? L("chat.sub_app", { title: screen.title }) : L("chat.sub");

    const render = () => {
      list.replaceChildren(
        ...turns.map((t) => {
          const li = document.createElement("li");
          const b = document.createElement("button");
          b.type = "button";
          b.textContent = t.question;
          b.title = t.question;
          b.classList.toggle("on", t === picked);
          b.classList.toggle("busy", !!t.busy);
          b.addEventListener("click", () => ((picked = t), render()));
          const x = document.createElement("button");
          x.type = "button";
          x.className = "chat-del";
          x.textContent = "✕";
          x.title = L("chat.delete");
          x.setAttribute("aria-label", L("chat.delete"));
          x.disabled = turns.some((o) => o.busy); // saving the answer would bring it back
          x.addEventListener("click", () => remove(t));
          li.append(b, x);
          return li;
        }).reverse()
      );
      if (!turns.length) {
        const li = document.createElement("li");
        li.className = "none";
        li.textContent = L("chat.empty");
        list.append(li);
      }
      thread.replaceChildren();
      if (!picked) return;
      const q = document.createElement("div");
      q.className = "chat-q";
      q.textContent = picked.question;
      const a = document.createElement("div");
      a.className = "chat-a";
      if (picked.busy) (a.classList.add("busy"), (a.textContent = L("chat.thinking")));
      else if (picked.error) (a.classList.add("err"), (a.textContent = picked.error));
      else a.innerHTML = md(picked.answer);
      thread.append(q, a);
    };

    const remove = async (turn) => {
      if (!(await confirm(L("chat.delete_confirm"))) || turns.some((t) => t.busy)) return;
      try {
        // A question that failed was never saved.
        if (!turn.error) await call("chat_delete", { question: turn.question, answer: turn.answer });
      } catch (e) {
        return flash(errText(e), true);
      }
      turns = turns.filter((t) => t !== turn);
      if (picked === turn) picked = turns.at(-1) ?? null;
      render();
    };

    const ask = async () => {
      const question = box.value.trim();
      if (!question || turns.some((t) => t.busy)) return;
      box.value = "";
      const turn = { question, answer: "", busy: true };
      turns.push(turn);
      picked = turn;
      render();
      try {
        turn.answer = await call("chat_ask", { task: front.id, screen: currentScreen(), question, language: window.i18n.lang() });
      } catch (e) {
        turn.error = errText(e);
      }
      turn.busy = false;
      redraw?.();
    };

    card.querySelector(".chat-ask").addEventListener("submit", (e) => (e.preventDefault(), ask()));
    box.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey) (e.preventDefault(), ask());
    });
    card.querySelector(".new").addEventListener("click", async () => {
      if (turns.some((t) => t.busy)) return;
      try {
        await call("chat_clear");
      } catch (e) {
        return flash(errText(e), true);
      }
      turns = [];
      picked = null;
      render();
      box.focus();
    });
    card.querySelector(".close").addEventListener("click", () => close(null));
    redraw = render;
    signal.addEventListener("abort", () => (redraw = null));
    render();
    box.focus();
    return { onEscape: () => close(null) };
  });
}

askChatBtn.addEventListener("click", () => !current && cmdChat());
