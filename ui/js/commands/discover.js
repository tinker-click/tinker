// /discover: apps other people on the server made public.

import { call, status } from "../core/api.js";
import { L } from "../core/i18n.js";
import { flash, whileLoading } from "../stage/layout.js";
import { ago, esc } from "../core/util.js";
import { front } from "../stage/tasks.js";
import { refreshShare, reserveRateRoom } from "../share.js";
import { closeBrowser } from "../stage/browser.js";
import { showOverlay } from "../overlays.js";
import { cmdClear } from "./conversation.js";
import { publicThumbCache, CATEGORIES, categoriesByName, categoryOf, categoryLabel, loadCategories, lastCategory, sortSelect } from "./my-apps.js";
import { keptWindow, openCached } from "./app-files.js";

/** Remembered per computer: the gallery/list choice and "hide my apps". Never fatal when storage is blocked. */
export const discoverPref = {
  get: (k, d) => {
    try {
      return localStorage.getItem(`discover.${k}`) ?? d;
    } catch {
      return d;
    }
  },
  set: (k, v) => {
    try {
      localStorage.setItem(`discover.${k}`, v);
    } catch {}
  },
};

/** The design system filter's last value, for as long as the app runs (as `lastCategory`). */
let lastDesign = "";

const PAGE = 40; // how many apps to ask the server for at a time
const FILTER_WAIT = 250; // ms after the last key before asking again

/** A stable colour for an app's tile in the gallery. */
export function tileHue(text) {
  let h = 0;
  for (const c of text) h = (h * 31 + c.codePointAt(0)) % 360;
  return h;
}

/** Five stars filled to `avg` (0 to 5). */
export function starsEl(avg) {
  const el = document.createElement("span");
  el.className = "stars";
  el.setAttribute("role", "img");
  const fill = document.createElement("i");
  fill.style.width = `${Math.max(0, Math.min(5, avg)) * 20}%`;
  el.append(fill);
  return el;
}

/** "4.5 (12)", or "No ratings yet". */
export function ratingText(a) {
  return a.ratings ? L("rating.summary", { avg: a.rating.toFixed(1), n: a.ratings }) : L("rating.none");
}

/** One rating in a list of them: who, their stars, when, and their comment. */
function reviewItem(r) {
  const li = document.createElement("li");
  li.innerHTML = `<div class="rwho"><b></b><span></span></div><p></p>`;
  li.querySelector("b").textContent = r.mine ? L("discover.you") : r.user_name;
  li.querySelector(".rwho span").textContent = ago(r.updated);
  li.querySelector(".rwho").insertBefore(starsEl(r.stars), li.querySelector(".rwho span"));
  const p = li.querySelector("p");
  p.textContent = r.comment;
  p.hidden = !r.comment;
  return li;
}

/**
 * /discover: the apps made public on the server, yours included. A large
 * window with a gallery or a list (your choice, remembered) and a switch to
 * hide your own. The server does the filtering and the sorting and answers a
 * page at a time, the next when you scroll near the end. Opening someone else's
 * app copies it into your library; opening your own opens the original.
 */
export function cmdDiscover() {
  return discover(null);
}

/** The gallery showing only the public apps of one person (`owner` is their id). */
export function discoverBy(owner, name) {
  return discover({ owner, name });
}

async function discover(by) {
  if (front.busy) return flash(L("msg.still_working_short"), true);
  const first = await whileLoading(front, async () => {
    await loadCategories();
    return call("list_public_apps", { query: { limit: PAGE, sort: discoverPref.get("sort.discover", ""), owner: by?.owner || "", hide_mine: discoverPref.get("hide_mine", "0") === "1" } });
  });
  const { ratings } = first;
  if (!first.all) return flash(L("discover.empty"), true);
  // Pictures come from the copy kept here; only new or changed ones are fetched (below).
  const kept = publicThumbCache.load();
  const keyOf = (a) => `${a.owner}/${a.id}`;
  const usePic = (a) => {
    if (a.thumb_rev && kept[keyOf(a)]?.rev === a.thumb_rev) a.thumb = kept[keyOf(a)].data;
  };
  // The design systems the apps use (kept on each by its last turn).
  const designs = [...first.designs].sort((a, b) => a.localeCompare(b));
  const picked = await showOverlay("discover", (card, close) => {
    card.classList.add("wide", "discover");
    card.innerHTML = `<div class="dhead"><div><h2>${L("discover.heading")}</h2><p class="sub"></p></div>
        <button type="button" class="dclose" aria-label="${esc(L("common.close"))}">✕</button></div>
      <div class="dbar">
        <input class="filter" placeholder="${esc(L("discover.filter"))}" spellcheck="false">
        <select class="catfilter" aria-label="${esc(L("apps.category"))}">
          <option value="">${esc(L("apps.category.all"))}</option>
          ${categoriesByName().map((c) => `<option value="${c}">${esc(categoryLabel(c))}</option>`).join("")}
        </select>
        <select class="designfilter" aria-label="${esc(L("apps.design"))}"${designs.length ? "" : " hidden"}>
          <option value="">${esc(L("apps.design.all"))}</option>
          ${designs.map((d) => `<option value="ds:${esc(d)}">${esc(d)}</option>`).join("")}
          <option value="none">${esc(L("apps.design.none"))}</option>
        </select>
        ${sortSelect("discover", ratings ? [] : ["rating", "ratings"])}
        <span class="dby" hidden><span></span><button type="button" aria-label="${esc(L("discover.by_clear"))}" title="${esc(L("discover.by_clear"))}"><span data-sf="xmark" aria-hidden="true">✕</span></button></span>
        <label class="dhide"><input type="checkbox"><span>${L("discover.hide_mine")}</span></label>
        <span class="dview" role="group">
          <button type="button" data-view="gallery" title="${esc(L("discover.view_gallery"))}" aria-label="${esc(L("discover.view_gallery"))}"><svg data-sf="square.grid.2x2" viewBox="0 0 24 24" aria-hidden="true"><rect x="4" y="4" width="7" height="7" rx="1.5" /><rect x="13" y="4" width="7" height="7" rx="1.5" /><rect x="4" y="13" width="7" height="7" rx="1.5" /><rect x="13" y="13" width="7" height="7" rx="1.5" /></svg></button>
          <button type="button" data-view="list" title="${esc(L("discover.view_list"))}" aria-label="${esc(L("discover.view_list"))}"><svg data-sf="list.bullet" viewBox="0 0 24 24" aria-hidden="true"><path d="M5 7h14M5 12h14M5 17h14" /></svg></button>
        </span>
      </div>
      <ul class="dlist" role="list"></ul>
      <p class="note empty" hidden></p>
      <div class="dreviews" hidden></div>`;
    const sub = card.querySelector(".sub");
    const box = card.querySelector(".filter");
    const catFilter = card.querySelector(".catfilter");
    if (CATEGORIES.includes(lastCategory.discover)) catFilter.value = lastCategory.discover;
    const designFilter = card.querySelector(".designfilter");
    if (designs.length && [...designFilter.options].some((o) => o.value === lastDesign)) designFilter.value = lastDesign;
    const sort = card.querySelector(".sort");
    const hide = card.querySelector(".dhide input");
    const list = card.querySelector(".dlist");
    const empty = card.querySelector(".empty");
    const views = card.querySelectorAll(".dview button");
    const panel = card.querySelector(".dreviews");
    const main = [card.querySelector(".dbar"), list, empty];
    let view = discoverPref.get("view", "gallery") === "list" ? "list" : "gallery";
    hide.checked = discoverPref.get("hide_mine", "0") === "1";
    const byChip = card.querySelector(".dby");
    byChip.hidden = !by;
    if (by) byChip.querySelector("span").textContent = L("discover.by", { name: by.name });
    byChip.querySelector("button").addEventListener("click", () => {
      by = null;
      byChip.hidden = true;
      reload();
      box.focus();
    });

    const paintPic = (li, data) => {
      const tile = li.querySelector(".tile");
      tile.style.background = `center / cover url("${data}")`;
      tile.classList.add("pic");
      li.querySelector(".initial").hidden = true;
    };
    let wantPic = () => {}; // set below, once the pictures can be fetched
    // What the server has answered so far for the filters as they are.
    let apps = [];
    let next = null;
    let total = 0;
    let seq = 0; // the answer to the last question is the only one wanted
    const query = () => ({
      limit: PAGE,
      q: box.value.trim(),
      category: catFilter.value,
      design: designFilter.value,
      owner: by?.owner || "",
      sort: sort.value,
      hide_mine: hide.checked,
    });
    const take = (page, more) => {
      const had = new Set(more ? apps.map(keyOf) : []); // apps move while you scroll: never one twice
      const fresh = page.apps.filter((a) => !had.has(keyOf(a)));
      for (const a of fresh) usePic(a);
      apps = more ? [...apps, ...fresh] : fresh;
      next = page.next;
      total = page.total;
      if (more) {
        list.append(...fresh.map(tile));
        wanted();
      } else {
        render();
        list.scrollTop = 0;
      }
      paintCount();
    };
    /** Ask again from the top: a filter or the order changed. */
    const reload = async () => {
      const mine = ++seq;
      try {
        const page = await call("list_public_apps", { query: query() });
        if (mine === seq && card.isConnected) take(page, false);
      } catch (e) {
        if (mine === seq) flash(String(e), true);
      }
    };
    let filterTimer = 0;
    const reloadSoon = () => {
      clearTimeout(filterTimer);
      filterTimer = setTimeout(reload, FILTER_WAIT);
    };
    let loadingMore = false;
    const more = async () => {
      if (!next || loadingMore) return;
      loadingMore = true;
      const mine = seq;
      try {
        const page = await call("list_public_apps", { query: { ...query(), cursor: next } });
        if (mine === seq && card.isConnected) take(page, true);
      } catch {
        // Offline: try again in a while, not at once.
        setTimeout(() => mine === seq && card.isConnected && wanted(), 5000);
      } finally {
        loadingMore = false;
      }
    };
    const paintCount = () => {
      sub.textContent = L("discover.sub", { n: L("count.apps", { n: total }) });
      empty.hidden = total > 0;
      empty.textContent = L(first.all === first.mine && hide.checked ? "discover.only_mine" : "discover.no_match");
    };
    // A tile coming into view asks for its picture, and the last one for the next page.
    let lastTile = null;
    const seen = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (!e.isIntersecting) continue;
          seen.unobserve(e.target);
          if (e.target === lastTile) more();
          const a = e.target.app;
          if (a.thumb_rev && !a.thumb) wantPic(a);
        }
      },
      { root: list, rootMargin: "400px" }
    );
    const wanted = () => {
      lastTile = next ? list.lastElementChild : null;
      if (lastTile) seen.observe(lastTile);
    };
    const tile = (a) => {
          const li = document.createElement("li");
          li.tabIndex = 0;
          li.innerHTML = `<span class="tile"><span class="initial"></span></span>
            <span class="body"><span class="t"></span><span class="rate"></span><span class="by"></span><span class="p"></span></span>`;
          const rate = li.querySelector(".rate");
          if (ratings) {
            rate.append(starsEl(a.rating), Object.assign(document.createElement("span"), { textContent: ratingText(a) }));
            rate.title = L("rating.open");
            rate.addEventListener("click", (e) => (e.stopPropagation(), reviews(a)));
            const com = document.createElement("button");
            com.type = "button";
            com.className = "dcom";
            com.title = L("rating.comments");
            com.setAttribute("aria-label", com.title);
            com.innerHTML = `<svg data-sf="bubble.left" viewBox="0 0 24 24" aria-hidden="true"><path d="M20 12a8 8 0 0 1-11.6 7.1L4 20l1-4.4A8 8 0 1 1 20 12z" /></svg>`;
            com.addEventListener("click", (e) => (e.stopPropagation(), comments(a, com)));
            com.addEventListener("keydown", (e) => e.stopPropagation()); // Enter here is the button's, not the app's
            li.append(com);
          } else {
            rate.hidden = true;
          }
          const hue = tileHue(a.title);
          li.querySelector(".tile").style.background = `linear-gradient(135deg, hsl(${hue} 70% 62%), hsl(${(hue + 40) % 360} 65% 48%))`;
          li.querySelector(".initial").textContent = [...(a.title.trim() || "?")][0].toUpperCase();
          if (a.thumb) paintPic(li, a.thumb);
          else if (a.thumb_rev) seen.observe(li);
          li.pic = (data) => paintPic(li, data);
          li.app = a;
          a.li = li;
          li.querySelector(".t").textContent = a.title;
          const chip = document.createElement("span");
          chip.className = "catchip";
          chip.textContent = categoryLabel(categoryOf(a));
          li.querySelector(".t").append(chip);
          li.querySelector(".by").textContent = [a.mine ? L("discover.you") : a.owner_name, ago(a.updated)].filter(Boolean).join(" · ");
          li.classList.toggle("mine", a.mine);
          const p = li.querySelector(".p");
          // What its owner wrote about it; else its first request, empty when they keep
          // the requests that made it to themselves.
          p.textContent = a.description || a.prompt.split(" → ")[0];
          p.hidden = !p.textContent;
          li.title = a.description || a.prompt;
          const open = () => close(a);
          li.addEventListener("click", open);
          li.addEventListener("keydown", (e) => {
            if (e.key === "Enter") (e.preventDefault(), e.stopPropagation(), open());
          });
          return li;
    };
    const render = () => {
      list.className = `dlist ${view}`;
      for (const b of views) b.setAttribute("aria-pressed", String(b.dataset.view === view));
      seen.disconnect();
      list.replaceChildren(...apps.map(tile));
      wanted();
    };
    /** A card over the gallery with every comment left on one app. */
    let pop = null;
    let popSeq = 0;
    const closePop = () => {
      if (!pop) return;
      pop.remove();
      pop = null;
      popSeq++;
      if (opener?.isConnected) opener.focus();
    };
    let opener = null;
    const comments = async (a, from) => {
      closePop();
      const seq = ++popSeq;
      let items;
      try {
        items = await call("list_app_ratings", { owner: a.owner, id: a.id });
      } catch (e) {
        return flash(String(e), true);
      }
      if (seq !== popSeq || !card.isConnected) return;
      const said = items.filter((r) => r.comment?.trim());
      const shade = document.createElement("div");
      shade.className = "dcomments";
      shade.innerHTML = `<div class="dcbox" role="dialog" aria-modal="true">
          <div class="dchead"><div><h3></h3><div class="rsum"></div></div><button type="button" class="dclose" aria-label="${esc(L("common.close"))}">✕</button></div>
          <ul class="rlist" role="list"></ul></div>`;
      shade.querySelector("h3").textContent = a.title;
      shade.querySelector(".dcbox").setAttribute("aria-label", `${L("rating.comments")}: ${a.title}`);
      shade.querySelector(".rsum").append(starsEl(a.rating), Object.assign(document.createElement("span"), { textContent: ratingText(a) }));
      const ul = shade.querySelector(".rlist");
      for (const r of said) ul.append(reviewItem(r));
      if (!said.length) ul.append(Object.assign(document.createElement("p"), { className: "note", textContent: L("rating.no_comments") }));
      shade.querySelector(".dclose").addEventListener("click", closePop);
      shade.addEventListener("mousedown", (e) => e.target === shade && closePop());
      card.append(shade);
      pop = shade;
      opener = from;
      shade.querySelector(".dclose").focus();
    };

    /** Ratings and comments of one app, with a form to leave yours. */
    const reviews = async (a) => {
      for (const el of main) el.hidden = true;
      card.querySelector(".dhead .sub").hidden = true;
      panel.hidden = false;
      const back = () => {
        panel.hidden = true;
        card.querySelector(".dhead .sub").hidden = false;
        for (const el of main) el.hidden = false;
        render();
      };
      let mine = null;
      const draw = async () => {
        panel.replaceChildren();
        let items;
        try {
          items = await call("list_app_ratings", { owner: a.owner, id: a.id });
        } catch (e) {
          flash(String(e), true);
          return back();
        }
        mine = items.find((r) => r.mine) || null;
        // Signed out, the reviews cannot be read (rating asks to sign in): the list's own stars stand.
        const signedOut = status?.auth?.required && !status.auth.signed_in;
        if (!signedOut) {
          const n = items.length;
          a.rating = n ? items.reduce((t, r) => t + r.stars, 0) / n : 0;
          a.ratings = n;
        }
        const avg = a.rating;
        const head = document.createElement("div");
        head.className = "rhead";
        head.innerHTML = `<button type="button" class="rback"></button><h3></h3><div class="rsum"></div>`;
        head.querySelector(".rback").textContent = `← ${L("common.back")}`;
        head.querySelector(".rback").addEventListener("click", back);
        head.querySelector("h3").textContent = a.title;
        head.querySelector(".rsum").append(starsEl(avg), Object.assign(document.createElement("span"), { textContent: ratingText(a) }));
        const open = document.createElement("button");
        open.type = "button";
        open.className = "ropen";
        open.textContent = L("common.open");
        open.addEventListener("click", () => close(a));
        head.append(open);
        panel.append(head);

        if (!a.mine) {
          let stars = mine?.stars || 0;
          const form = document.createElement("div");
          form.className = "rform";
          form.innerHTML = `<strong></strong><div class="rpick" role="radiogroup"></div>
            <textarea rows="3" maxlength="500" spellcheck="true"></textarea>
            <div class="ractions"><button type="button" class="rsave primary"></button><button type="button" class="rremove"></button></div>`;
          form.querySelector("strong").textContent = L(mine ? "rating.yours" : "rating.leave");
          const pick = form.querySelector(".rpick");
          const text = form.querySelector("textarea");
          const save = form.querySelector(".rsave");
          const remove = form.querySelector(".rremove");
          text.placeholder = L("rating.comment");
          text.value = mine?.comment || "";
          save.textContent = L("common.save");
          remove.textContent = L("rating.remove");
          remove.hidden = !mine;
          const buttons = [1, 2, 3, 4, 5].map((v) => {
            const b = document.createElement("button");
            b.type = "button";
            b.setAttribute("role", "radio");
            b.textContent = "★";
            b.title = L("rating.n_stars", { n: v });
            b.setAttribute("aria-label", b.title);
            b.addEventListener("click", () => ((stars = v), paint()));
            pick.append(b);
            return b;
          });
          const paint = () => {
            buttons.forEach((b, i) => {
              b.classList.toggle("on", i < stars);
              b.setAttribute("aria-checked", String(i + 1 === stars));
            });
            save.disabled = !stars;
          };
          paint();
          const send = async (value, comment) => {
            save.disabled = remove.disabled = true;
            try {
              await call("rate_public_app", { owner: a.owner, id: a.id, stars: value, comment });
              flash(L(value ? "rating.saved" : "rating.removed"));
            } catch (e) {
              flash(String(e), true);
            }
            await draw();
          };
          save.addEventListener("click", () => send(stars, text.value));
          remove.addEventListener("click", () => send(0, ""));
          panel.append(form);
        }

        const ul = document.createElement("ul");
        ul.className = "rlist";
        ul.setAttribute("role", "list");
        for (const r of items) ul.append(reviewItem(r));
        if (!items.length) {
          const none = document.createElement("p");
          none.className = "note";
          none.textContent = L("rating.empty");
          ul.append(none);
        }
        panel.append(ul);
      };
      await draw();
    };

    for (const b of views)
      b.addEventListener("click", () => {
        view = b.dataset.view;
        discoverPref.set("view", view);
        render();
      });
    hide.addEventListener("change", () => {
      discoverPref.set("hide_mine", hide.checked ? "1" : "0");
      reload();
    });
    box.addEventListener("input", reloadSoon);
    catFilter.addEventListener("change", () => {
      lastCategory.discover = catFilter.value;
      reload();
    });
    designFilter.addEventListener("change", () => {
      lastDesign = designFilter.value;
      reload();
    });
    sort.addEventListener("change", () => {
      discoverPref.set("sort.discover", sort.value);
      reload();
    });
    card.querySelector(".dclose").addEventListener("click", () => close(null));
    // The first answer did not know about the filters remembered until the app closes.
    if (catFilter.value || designFilter.value) reload();
    else take(first, false);
    box.focus();
    // Escape closes the comments card first, then the gallery.
    const handlers = { onEscape: () => (pop ? closePop() : close(null)) };
    // Fetch only the pictures that come into view and the local copy lacks or has out of date, a few at a time.
    const missing = [];
    let fetching = 0;
    let unsaved = false;
    const fetchPics = async () => {
      fetching++;
      for (let a; (a = missing.shift()); ) {
        if (!card.isConnected) break;
        if (!a.li?.isConnected) continue; // the filters moved on
        try {
          const data = await call("public_app_thumb", { owner: a.owner, id: a.id });
          if (!data) continue;
          a.thumb = data;
          delete kept[keyOf(a)]; // to the end: the last kept are the ones that stay
          kept[keyOf(a)] = { rev: a.thumb_rev, data };
          unsaved = true;
          a.li?.pic(data);
        } catch {}
      }
      fetching--;
      if (fetching || !unsaved) return;
      unsaved = false;
      const mine = apps.find((a) => a.mine);
      if (mine) kept._me = mine.owner;
      publicThumbCache.save(kept);
    };
    wantPic = (a) => {
      missing.push(a);
      if (fetching < 3) fetchPics();
    };
    return handlers;
  });
  if (!picked) return;
  await openPublicApp(picked);
}

/** Open a public app: your own opens the original, someone else's is copied into your library. */
export async function openPublicApp(picked) {
  if (picked.mine) return openCached(picked.id);
  if (picked.thumb === undefined) {
    const kept = publicThumbCache.load()[`${picked.owner}/${picked.id}`];
    picked = { ...picked, thumb: picked.thumb_rev && kept?.rev === picked.thumb_rev ? kept.data : null };
  }
  const t = front;
  // On a screen with several windows the app goes to the selected one and the others stay.
  const into = keptWindow(t);
  if (into == null && !t.fresh) await cmdClear();
  // Someone else's app brings the rating bar: make room for it now, not after the app has loaded.
  if (!picked.mine) reserveRateRoom(true);
  let opened;
  try {
    opened = await call("open_public_app", { task: t.id, owner: picked.owner, id: picked.id, prompt: picked.prompt, by: picked.owner_name ?? null, thumb: picked.thumb ?? null, window: into });
  } catch (e) {
    refreshShare();
    throw e;
  }
  closeBrowser(t);
  if (!into) t.firstPrompt = opened.prompt || opened.title;
  t.fresh = false;
  refreshShare();
}
