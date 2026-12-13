// /published (Share > My published apps): the pages you have published at tinker.click, with their addresses;
// open one in your browser or in the app, or take it down.

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { showOverlay } from "../overlays.js";
import { openCached } from "./app-files.js";
import { webSignIn } from "./signin.js";

const needsSignIn = (e) => /Sign in to your Tinker account/.test(String(e?.message ?? e));

/** The published pages; signs in to the web account first when that is wanted. `null` when it ends there. */
async function load() {
  for (;;) {
    try {
      return (await call("published_pages")).pages;
    } catch (e) {
      if (!needsSignIn(e)) return void flash(errText(e), true);
      const res = await webSignIn(false);
      if (!res) return null;
    }
  }
}

export async function cmdPublished() {
  let items = await load();
  if (!items) return;
  let chosen = null; // the app to show once the card has closed
  await showOverlay("published", (card, close) => {
    card.classList.add("wide");
    card.innerHTML = `<div><h2>${L("published.heading")}</h2><p class="sub"></p></div>
      <ul class="lib-list" role="list"></ul>
      <p class="note empty" hidden></p>
      <div class="actions"><button type="button" class="primary done">${L("common.done")}</button></div>`;
    const sub = card.querySelector(".sub");
    const list = card.querySelector(".lib-list");
    const empty = card.querySelector(".empty");

    // First click arms the button, the second does it.
    const confirmable = (btn, label, action) => {
      let timer = 0;
      btn.addEventListener("click", async () => {
        if (!btn.classList.contains("armed")) {
          btn.classList.add("armed");
          btn.textContent = L("common.confirm");
          timer = setTimeout(() => {
            btn.classList.remove("armed");
            btn.textContent = label;
          }, 3000);
          return;
        }
        clearTimeout(timer);
        btn.disabled = true;
        try {
          await action();
        } catch (e) {
          btn.disabled = false;
          flash(errText(e), true);
        }
      });
    };

    const render = () => {
      sub.textContent = items.length ? L("count.published", { n: items.length }) : L("published.sub_none");
      empty.hidden = items.length > 0;
      empty.textContent = L("published.empty");
      list.replaceChildren(
        ...items.map((p) => {
          const li = document.createElement("li");
          li.innerHTML = `<span class="body"><span class="t"></span><span class="p path"></span></span>
            <button type="button" class="open"></button>
            <button type="button" class="inapp"></button>
            <button type="button" class="del"></button>`;
          li.querySelector(".t").textContent = p.title || p.slug;
          const link = li.querySelector(".p");
          link.textContent = p.url || p.slug;
          link.title = p.url || "";
          const browser = li.querySelector(".open");
          const inApp = li.querySelector(".inapp");
          const del = li.querySelector(".del");
          browser.textContent = L("published.browser");
          browser.title = L("published.browser.title");
          inApp.textContent = L("published.in_app");
          inApp.title = L("published.in_app.title");
          del.textContent = L("publish.unpublish");
          del.title = L("published.unpublish.title");
          browser.disabled = !p.url;
          inApp.disabled = p.app_id == null;
          if (p.app_id == null) inApp.title = L("published.in_app.none");
          browser.addEventListener("click", () => call("open_in_system_browser", { url: p.url }).catch((e) => flash(errText(e), true)));
          inApp.addEventListener("click", () => {
            chosen = p.app_id;
            close(null);
          });
          confirmable(del, L("publish.unpublish"), async () => {
            await call("unpublish_page", { slug: p.slug });
            flash(L("publish.unpublished"));
            items = items.filter((x) => x.slug !== p.slug);
            li.classList.add("gone");
            setTimeout(render, 180);
          });
          return li;
        })
      );
    };

    card.querySelector(".done").addEventListener("click", () => close(null));
    render();
    list.querySelector("button:not([disabled])")?.focus();
    return { onEscape: () => close(null) };
  });
  if (chosen != null) await openCached(chosen).catch((e) => flash(errText(e), true));
}
