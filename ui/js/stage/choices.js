// Library choices: several saved apps look like the request; the user picks one or builds anew.

import { call } from "../core/api.js";
import { L } from "../core/i18n.js";
import { flash, setCaption, showAnswer, updateThinker } from "./layout.js";
import { ago } from "../core/util.js";
import { front, renderTask } from "./tasks.js";
import { closeBrowser } from "./browser.js";

/** Several saved apps look like the request: let the user pick one or build anew. With `like` (a `/like-app` name
 *  several apps fit), which one was meant, or none, which stops the request. */
export function showChoices(t, { id, options, like = null }) {
  closeBrowser(t);
  t.choiceId = id;
  const wrap = document.createElement("div");
  wrap.className = "choices";
  wrap.innerHTML = `<p class="choices-head"></p><div class="choice-list"></div>`;
  const list = wrap.querySelector(".choice-list");
  wrap.querySelector(".choices-head").textContent = like ? L("choices.like_head", { name: like }) : L("choices.head");

  const pick = (appId) => {
    if (t.choiceId !== id) return;
    t.choiceId = null;
    t.frameWrap.hidden = false;
    showAnswer(t, "");
    if (!like) setCaption(t, { activity: L(appId ? "activity.opening" : "activity.building_new") });
    call("resolve_choice", { id, appId }).catch((e) => flash(e, true, t));
  };

  const button = (cls, html, onClick) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = cls;
    b.innerHTML = html;
    b.addEventListener("click", onClick);
    list.appendChild(b);
    return b;
  };
  options.forEach((o, i) => {
    const b = button(
      "choice",
      `<span class="n">${i + 1}</span><span class="body"><span class="t"></span><span class="p"></span></span>`,
      () => pick(o.id)
    );
    b.querySelector(".t").textContent = o.title;
    const first = o.prompt.split(" → ")[0];
    const uses = o.use_count > 1 ? ` · ${L("time.opened", { n: o.use_count })}` : "";
    b.querySelector(".p").textContent = `“${first}” · ${ago(o.created_at)}${uses}`;
  });
  button("choice new", `<span class="n">+</span><span class="body"><span class="t">${L(like ? "choices.like_none" : "choices.new")}</span></span>`, () =>
    pick(null)
  );

  wrap.addEventListener("keydown", (e) => {
    const n = Number(e.key);
    if (n >= 1 && n <= options.length) (e.preventDefault(), pick(options[n - 1].id));
    else if (e.key.toLowerCase() === "n") (e.preventDefault(), pick(null));
    else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const all = [...list.children];
      const i = all.indexOf(document.activeElement);
      all[(i + (e.key === "ArrowDown" ? 1 : -1) + all.length) % all.length].focus();
    }
  });

  t.answer.replaceChildren(wrap);
  t.answer.hidden = false;
  t.frameWrap.hidden = true; // the list replaces whatever app is on screen
  if (t === front) {
    updateThinker();
    list.firstElementChild?.focus();
  }
  renderTask(t);
}
