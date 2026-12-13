// Help > Send feedback: a few stars and some words about the app, sent to
// the app server (`send_feedback`).

import { call } from "./core/api.js";
import { errText, L } from "./core/i18n.js";
import { flash } from "./stage/layout.js";
import { showOverlay } from "./overlays.js";

function openFeedback() {
  return showOverlay("feedback", (card, close) => {
    card.classList.add("wide-form", "feedback");
    card.innerHTML = `<div><h2></h2><p class="sub"></p></div>
      <div class="fb-stars" role="radiogroup"></div>
      <label><span class="fb-label"></span><textarea class="fb-text" rows="6" maxlength="8000" spellcheck="true"></textarea></label>
      <p class="err" hidden></p>
      <div class="actions"><button type="button" class="cancel">${L("common.close")}<kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="primary send"></button></div>`;
    card.querySelector("h2").textContent = L("feedback.heading");
    card.querySelector(".sub").textContent = L("feedback.rate");
    card.querySelector(".fb-label").textContent = L("feedback.label");
    const ta = card.querySelector("textarea");
    const err = card.querySelector(".err");
    const sendBtn = card.querySelector(".send");
    const closeBtn = card.querySelector(".cancel");
    sendBtn.textContent = L("feedback.send");

    let stars = 0;
    let hover = 0;
    let sending = false;
    const pick = card.querySelector(".fb-stars");
    pick.setAttribute("aria-label", L("feedback.rate"));
    const buttons = [1, 2, 3, 4, 5].map((v) => {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = "★";
      b.setAttribute("role", "radio");
      b.title = L("rating.n_stars", { n: v });
      b.setAttribute("aria-label", b.title);
      b.addEventListener("mouseenter", () => ((hover = v), paint()));
      b.addEventListener("click", () => ((stars = v), paint()));
      pick.append(b);
      return b;
    });
    pick.addEventListener("mouseleave", () => ((hover = 0), paint()));
    function paint() {
      const shown = hover || stars;
      buttons.forEach((b, i) => {
        b.classList.toggle("on", i < shown);
        b.setAttribute("aria-checked", String(i + 1 === stars));
      });
      sendBtn.disabled = sending || (!stars && !ta.value.trim());
    }
    ta.addEventListener("input", paint);

    async function send() {
      if (sendBtn.disabled) return;
      sending = true;
      err.hidden = true;
      closeBtn.disabled = true;
      sendBtn.textContent = L("feedback.sending");
      paint();
      try {
        await call("send_feedback", { stars, message: ta.value });
        close(true);
      } catch (e) {
        err.textContent = errText(e);
        err.hidden = false;
        sending = false;
        closeBtn.disabled = false;
        sendBtn.textContent = L("feedback.send");
        paint();
      }
    }
    sendBtn.addEventListener("click", send);
    closeBtn.addEventListener("click", () => close(null));
    // Enter is a new line; Ctrl+Enter sends.
    ta.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        send();
      }
    });
    paint();
    buttons[0].focus();
    return { onEscape: () => !sending && close(null) };
  });
}

export async function cmdFeedback() {
  if (await openFeedback()) flash(L("feedback.thanks"));
}
