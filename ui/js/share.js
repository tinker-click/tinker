// The app on screen: sharing it, rating it, and its picture for the gallery.

import { call, canCreateApps, status } from "./core/api.js";
import { $, rateBar, shareBtn, shareMenu } from "./core/dom.js";
import { L } from "./core/i18n.js";
import { flash } from "./stage/layout.js";
import { front, isEmpty } from "./stage/tasks.js";
import { showOverlay } from "./overlays.js";
import { discoverBy, ratingText, starsEl, tileHue } from "./commands/discover.js";
import { categoriesByName, categoryLabel, loadCategories } from "./commands/my-apps.js";
import { openPublish, confirmUnpublish } from "./publish.js";

/**
 * The share button beside the message box and its menu: Private, Public (shared with
 * the other people on the TenKts server) or Published for the web. It exists only with
 * a saved app on screen. Changing private / public always asks first.
 */
let shareState = null; // true: public, false: private, null: nothing to share

let shareSeq = 0;

function paintShare() {
  // Without the right to share, a public app can still be made private.
  const on = shareState !== null; // a saved app is on screen; the menu offers what this library allows
  shareBtn.hidden = !on;
  if (!on) closeShareMenu();
  shareBtn.classList.toggle("public", shareState === true);
  shareBtn.title = L("share.button");
  shareBtn.setAttribute("aria-label", L("share.button"));
}

const CHECK = `<svg class="check" data-sf="checkmark" viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12.5l4.5 4.5L19 7.5" /></svg>`;

function closeShareMenu() {
  shareMenu.hidden = true;
  shareBtn.setAttribute("aria-expanded", "false");
}

function openShareMenu() {
  const api = status?.storage === "api";
  const items = [
    { key: "private", on: api && shareState === false, run: () => setPublic(false), able: api },
    { key: "public", on: api && shareState === true, run: () => setPublic(true), able: api && canCreateApps() },
    { key: "web", on: false, run: openPublish, able: true },
  ];
  shareMenu.replaceChildren(
    ...items
      .filter((i) => i.able || i.on)
      .map((i) => {
        const b = document.createElement("button");
        b.type = "button";
        b.dataset.key = i.key;
        b.setAttribute("role", "menuitemradio");
        b.setAttribute("aria-checked", String(i.on));
        b.classList.toggle("on", i.on);
        b.innerHTML = `<span class="label"></span>${CHECK}<span class="desc"></span>`;
        b.querySelector(".label").textContent = L(`share.menu_${i.key}`);
        b.querySelector(".desc").textContent = L(`share.menu_${i.key}_note`);
        b.addEventListener("click", () => {
          closeShareMenu();
          if (!i.on) i.run();
        });
        return b;
      })
  );
  shareMenu.hidden = false;
  shareBtn.setAttribute("aria-expanded", "true");
  shareMenu.querySelector("button")?.focus();
  showPageLink(front.id);
}

/** A published app: its address goes in the description of the web item. Quiet when signed out or offline. */
async function showPageLink(task) {
  let pages;
  try {
    pages = await call("current_app_pages", { task });
  } catch {
    return;
  }
  const page = pages.find((p) => p.url);
  const url = page?.url;
  const desc = shareMenu.querySelector("[data-key=web] .desc");
  if (!url || !desc || shareMenu.hidden || front.id !== task) return;
  const link = document.createElement("span");
  link.className = "page-link";
  link.setAttribute("role", "link");
  link.tabIndex = 0;
  link.textContent = url.replace(/^https?:\/\//, "");
  link.title = url;
  const open = (e) => {
    e.preventDefault();
    e.stopPropagation();
    closeShareMenu();
    call("open_in_system_browser", { url }).catch((err) => flash(err, true));
  };
  link.addEventListener("click", open);
  link.addEventListener("keydown", (e) => e.key === "Enter" && open(e));
  const trash = document.createElement("span");
  trash.className = "page-link page-unpublish";
  trash.setAttribute("role", "link");
  trash.tabIndex = 0;
  trash.textContent = L("publish.unpublish");
  const remove = async (e) => {
    e.preventDefault();
    e.stopPropagation();
    closeShareMenu();
    if (await confirmUnpublish(page)) refreshShare();
  };
  trash.addEventListener("click", remove);
  trash.addEventListener("keydown", (e) => e.key === "Enter" && remove(e));
  desc.replaceChildren(L("share.menu_web_published"), " ", link, " · ", trash);
}

/** Share > Make public: offered when the app on screen is private and this library lets you share it. */
export const canMakePublic = () => shareState === false && status?.storage === "api" && canCreateApps();
export const makePublic = () => setPublic(true);

/** /app-make-public: Share > Make public, saying why not when it can't be. */
export async function cmdMakePublic() {
  if (front.busy) return flash(L("msg.still_working_short"), true);
  await refreshShare();
  if (shareState === null) return flash(L("msg.open_app_first"), true);
  if (shareState) return flash(L("share.already_public"));
  return makePublic();
}

export async function refreshShare() {
  const seq = ++shareSeq;
  let state = null;
  if (!isEmpty(front)) {
    try {
      state = await call("current_app_public", { task: front.id });
    } catch {
      state = null;
    }
  }
  if (seq !== shareSeq) return;
  shareState = state;
  paintShare();
  refreshRate();
}

/**
 * Under the message box: when the app on screen is a copy of someone else's
 * public app, its stars. Clicking one rates the original; once rated, a link
 * beside the stars adds (or edits) a comment.
 */
let rateState = null; // { owner, owner_name, id, rating, ratings, mine: { stars, comment } | null }

let rateSeq = 0;

let rateHover = 0;

async function refreshRate() {
  const seq = ++rateSeq;
  let r = null;
  if (status?.storage === "api" && !isEmpty(front)) {
    try {
      r = await call("current_app_rating", { task: front.id });
    } catch {
      r = null;
    }
  }
  if (seq !== rateSeq) return;
  rateState = r;
  paintRate();
}

/** Keep the row under the message box tall enough for the rating bar, so the stage does not resize when the bar arrives (an app from the gallery shows one). */
export function reserveRateRoom(on) {
  $("meta").classList.toggle("rate-room", on);
}

function paintRate() {
  rateBar.hidden = !rateState;
  reserveRateRoom(!!rateState);
  if (!rateState) return;
  const { rating, ratings, mine, own } = rateState;
  rateBar.classList.toggle("own", !!own);
  rateBar.querySelector(".rate-label").textContent = L(own ? "rating.of_yours" : mine ? "rating.yours" : "rating.rate_it");
  const pick = rateBar.querySelector(".rate-pick");
  if (pick.children.length !== 5) {
    pick.replaceChildren(
      ...[1, 2, 3, 4, 5].map((v) => {
        const b = document.createElement("button");
        b.type = "button";
        b.textContent = "★";
        b.setAttribute("role", "radio");
        b.title = L("rating.n_stars", { n: v });
        b.setAttribute("aria-label", b.title);
        b.addEventListener("mouseenter", () => ((rateHover = v), paintRate()));
        b.addEventListener("focus", () => ((rateHover = v), paintRate()));
        b.addEventListener("click", () => submitRate(v, rateState?.mine?.comment || ""));
        return b;
      })
    );
    pick.addEventListener("mouseleave", () => ((rateHover = 0), paintRate()));
    pick.addEventListener("focusout", () => ((rateHover = 0), paintRate()));
  }
  const shown = own ? Math.round(rating) : rateHover || mine?.stars || 0;
  [...pick.children].forEach((b, i) => {
    b.classList.toggle("on", i < shown);
    b.setAttribute("aria-checked", String(mine?.stars === i + 1));
    b.disabled = !!own;
  });
  rateBar.querySelector(".rate-avg").textContent = ratingText({ rating, ratings });
  const link = rateBar.querySelector(".rate-comment");
  link.hidden = !mine || !!own;
  link.textContent = L(mine?.comment ? "rating.edit_comment" : "rating.add_comment");
  const by = rateBar.querySelector(".rate-by");
  by.hidden = !!own || !rateState.owner_name;
  by.querySelector(".rate-by-label").textContent = L("rating.by");
  const author = by.querySelector(".rate-author");
  author.textContent = rateState.owner_name || "";
  author.title = L("rating.by_title", { name: rateState.owner_name || "" });
}

async function submitRate(stars, comment) {
  const r = rateState;
  if (!r) return;
  try {
    await call("rate_public_app", { owner: r.owner, id: r.id, stars, comment });
    flash(L("rating.saved"));
  } catch (e) {
    flash(e, true);
  }
  await refreshRate();
}

rateBar.querySelector(".rate-comment").addEventListener("click", async () => {
  const r = rateState;
  if (!r?.mine) return;
  const text = await showOverlay("rate-comment", (card, close) => {
    card.classList.add("wide-form");
    card.innerHTML = `<div><h2></h2><p class="sub"></p></div>
      <textarea class="rate-text" rows="4" maxlength="500" spellcheck="true"></textarea>
      <div class="actions"><button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="primary yes">${L("common.save")}</button></div>`;
    card.querySelector("h2").textContent = L("rating.comment_title");
    const stars = card.querySelector(".sub");
    stars.append(starsEl(r.mine.stars));
    const ta = card.querySelector("textarea");
    ta.placeholder = L("rating.comment");
    ta.value = r.mine.comment || "";
    card.querySelector(".cancel").addEventListener("click", () => close(null));
    card.querySelector(".yes").addEventListener("click", () => close(ta.value));
    ta.focus();
    return { onEscape: () => close(null) };
  });
  if (text !== null) await submitRate(r.mine.stars, text);
});

rateBar.querySelector(".rate-author").addEventListener("click", () => {
  const r = rateState;
  if (r?.owner_name) discoverBy(r.owner, r.owner_name);
});

/** Size of the pictures shown on the /discover gallery tiles (16:10, small to keep the gallery light). */
const THUMB_W = 360;

const THUMB_H = 225;

export const thumbWaiters = new Map();

let thumbSeq = 0;

/** A picture of the app on screen, as a JPEG data URL; null when the app cannot be photographed. */
function captureThumb(t) {
  const frame = t.widget;
  if (!frame?.contentWindow) return Promise.resolve(null);
  return new Promise((resolve) => {
    const id = ++thumbSeq;
    const done = (data) => (clearTimeout(timer), thumbWaiters.delete(id), resolve(data));
    const timer = setTimeout(() => done(null), 4000);
    thumbWaiters.set(id, done);
    frame.contentWindow.postMessage({ __tenkts: "capture", id, w: THUMB_W, h: THUMB_H }, "*");
  });
}

/** The App menu's New gallery screenshot: the app on screen becomes the picture of its gallery tile. */
let shooting = false;

export async function takeGalleryShot() {
  if (shareState === null || front.busy || shooting) return;
  shooting = true;
  try {
    const thumb = await captureThumb(front);
    if (!thumb) return flash(L("share.shot_failed"), true);
    await call("set_current_app_thumb", { task: front.id, thumb });
    flash(L("share.shot_saved"));
  } catch (e) {
    flash(e, true);
  } finally {
    shooting = false;
  }
}

/** The end of a new app's first turn: its picture is taken without being asked (the App menu's New gallery screenshot replaces it). */
const SHOT_SETTLE_MS = 900; // the app has just loaded: let it paint

export async function autoGalleryShot(t) {
  await new Promise((r) => setTimeout(r, SHOT_SETTLE_MS));
  if (!t.widget || !t.widgetId || t.busy) return;
  try {
    const thumb = await captureThumb(t);
    if (thumb && t.widget && !t.busy) await call("set_current_app_thumb", { task: t.id, thumb });
  } catch {
    // The picture is a nicety: a failure stays silent.
  }
}

shareBtn.addEventListener("click", () => {
  if (shareState === null || front.busy) return;
  if (shareMenu.hidden) openShareMenu();
  else closeShareMenu();
});

document.addEventListener("pointerdown", (e) => {
  if (!shareMenu.hidden && !shareMenu.contains(e.target) && !shareBtn.contains(e.target)) closeShareMenu();
});

shareMenu.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    closeShareMenu();
    shareBtn.focus();
  }
});

/** Line icons for the categories in the make-public card (24×24, stroked); one the interface does not know gets Other's. */
const CATEGORY_ICONS = {
  games: "M6 11h4M8 9v4M15 12h.01M18 10h.01M17.3 5H6.7a4 4 0 0 0-4 3.6l-.6 6A3 3 0 0 0 5.1 18c1 0 1.6-.5 2.2-1.2l1.2-1.3h7l1.2 1.3c.6.7 1.2 1.2 2.2 1.2a3 3 0 0 0 3-3.4l-.6-6a4 4 0 0 0-4-3.6z",
  stories: "M4 19.5A2.5 2.5 0 0 1 6.5 17H20V3H6.5A2.5 2.5 0 0 0 4 5.5v14zM4 19.5A2.5 2.5 0 0 0 6.5 22H20v-5",
  tools: "M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.8-3.8a6 6 0 0 1-7.9 7.9l-6.9 6.9a2.1 2.1 0 0 1-3-3l6.9-6.9a6 6 0 0 1 7.9-7.9l-3.8 3.8z",
  work: "M4 7h16a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2zM16 21V5a2 2 0 0 0-2-2h-4a2 2 0 0 0-2 2v16",
  office: "M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8zM14 2v6h6M16 13H8M16 17H8M10 9H8",
  music: "M9 18V5l12-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM21 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0z",
  education: "M22 10 12 5 2 10l10 5 10-5zM6 12v5c3 3 9 3 12 0v-5",
  development: "M16 18l6-6-6-6M8 6l-6 6 6 6",
  science: "M9 3h6M10 3v6l-5.5 9.5A1.7 1.7 0 0 0 6 21h12a1.7 1.7 0 0 0 1.5-2.5L14 9V3M7.5 15h9",
  exploration: "M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20zM16.2 7.8l-2.1 6.3-6.3 2.1 2.1-6.3z",
  art: "M12 22a10 10 0 1 1 0-20c5.5 0 10 4 10 9a5 5 0 0 1-5 5h-2a2 2 0 0 0-1.5 3.3c.4.5.5 1.1.2 1.7-.2.6-.9 1-1.7 1zM7.5 12h.01M9.5 7.5h.01M14.5 7.5h.01M17 12h.01",
  other: "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z",
};

/** The SF Symbol each category shows on macOS (js/core/apple-symbols.js). */
const CATEGORY_SYMBOLS = {
  games: "gamecontroller",
  stories: "book",
  tools: "wrench.and.screwdriver",
  work: "briefcase",
  office: "doc.text",
  music: "music.note",
  education: "graduationcap",
  development: "chevron.left.forwardslash.chevron.right",
  science: "flask",
  exploration: "safari",
  art: "paintpalette",
  other: "square.grid.2x2",
};

const lineIcon = (d, sf) => `<svg data-sf="${sf}" viewBox="0 0 24 24" aria-hidden="true"><path d="${d}" /></svg>`;

const GLOBE = lineIcon("M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20zM2 12h20M12 2a15 15 0 0 1 4 10 15 15 0 0 1-4 10 15 15 0 0 1-4-10 15 15 0 0 1 4-10z", "globe");

async function setPublic(makePublic) {
  if (shareState === null || front.busy) return;
  const thumb = makePublic ? await captureThumb(front) : null;
  if (makePublic) await loadCategories();
  const title = front.widgetTitle || "";
  // What the gallery says about it: the description it was given before, else its first request.
  const described = makePublic ? await call("current_app_description", { task: front.id }).catch(() => "") : "";
  // Making it public: a category for the gallery must be picked first; the answer is { category, prompts, description }.
  const answer = await showOverlay("confirm", (card, close) => {
    const actions = `<div class="actions"><button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="primary yes">${L(makePublic ? "share.make_public" : "share.make_private")}<kbd>${L("help.k.enter")}</kbd></button></div>`;
    if (!makePublic) {
      card.innerHTML = `<div><h2></h2><p class="sub"></p></div>${actions}`;
      card.querySelector("h2").textContent = L("share.confirm_private", { title });
      card.querySelector(".sub").textContent = L("share.note_private");
      card.querySelector(".cancel").addEventListener("click", () => close(null));
      const yes = card.querySelector(".yes");
      yes.addEventListener("click", () => close(true));
      yes.focus();
      return { onEnter: () => close(true), onEscape: () => close(null) };
    }
    card.classList.add("share-public");
    card.innerHTML = `<header class="share-head"><span class="share-badge">${GLOBE}</span><div><h2></h2><p class="sub"></p></div></header>
      <div class="share-body">
        <div class="share-side"><h3 class="preview-h"></h3><figure class="share-preview"><div class="share-pic"></div><figcaption><span class="share-title"></span><span class="share-chip"></span></figcaption></figure>
          <label class="share-desc"><span></span><textarea rows="3" maxlength="500"></textarea></label>
          <label class="share-prompts"><input type="checkbox" class="switch" role="switch" /><span></span></label></div>
        <div class="share-side share-cats"><h3></h3><ul class="list" role="listbox"></ul></div>
      </div>${actions}`;
    card.querySelector("h2").textContent = L("share.confirm_public", { title });
    card.querySelector(".sub").textContent = L("share.note_public");
    card.querySelector(".share-title").textContent = title;
    card.querySelector(".preview-h").textContent = L("share.preview_heading");
    // Off unless asked for: the requests that made the app are the owner's to share.
    const prompts = card.querySelector(".share-prompts input");
    card.querySelector(".share-prompts span").textContent = L("share.prompts_public");
    prompts.checked = false;
    // Shown in the gallery whether or not the prompts are; Shift+Enter starts a new line.
    const desc = card.querySelector(".share-desc textarea");
    card.querySelector(".share-desc span").textContent = L("share.description");
    desc.value = described;
    // The gallery tile as others will see it: the picture, or the coloured tile with the initial when there is none.
    const pic = card.querySelector(".share-pic");
    if (thumb) {
      const img = document.createElement("img");
      img.alt = "";
      img.src = thumb;
      pic.append(img);
    } else {
      const hue = tileHue(title);
      pic.classList.add("tile");
      pic.style.background = `linear-gradient(135deg, hsl(${hue} 70% 62%), hsl(${(hue + 40) % 360} 65% 48%))`;
      pic.textContent = [...title.trim()][0]?.toUpperCase() || "?";
    }
    card.querySelector(".cancel").addEventListener("click", () => close(null));
    const yes = card.querySelector(".yes");
    card.querySelector(".share-cats h3").textContent = L("share.category_pick");
    const list = card.querySelector(".share-cats .list");
    const chip = card.querySelector(".share-chip");
    list.setAttribute("aria-label", L("apps.category"));
    list.tabIndex = 0;
    const cats = categoriesByName();
    let choice = null;
    const paint = () => {
      [...list.children].forEach((li, i) => {
        const on = cats[i] === choice;
        li.classList.toggle("sel", on);
        li.setAttribute("aria-selected", String(on));
      });
      chip.textContent = choice ? categoryLabel(choice) : L("share.category_none");
      chip.classList.toggle("set", !!choice);
      yes.disabled = !choice;
      yes.title = choice ? "" : L("share.category_needed");
    };
    list.replaceChildren(
      ...cats.map((c) => {
        const li = document.createElement("li");
        li.setAttribute("role", "option");
        li.innerHTML = `<span class="cat-ico">${lineIcon(CATEGORY_ICONS[c] || CATEGORY_ICONS.other, CATEGORY_SYMBOLS[c] || CATEGORY_SYMBOLS.other)}</span><span class="label"></span><span class="radio"></span>`;
        li.querySelector(".label").textContent = categoryLabel(c);
        li.addEventListener("click", () => ((choice = c), paint()));
        li.addEventListener("dblclick", () => close({ category: c, prompts: prompts.checked, description: desc.value }));
        return li;
      })
    );
    list.addEventListener("keydown", (e) => {
      if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
      e.preventDefault();
      const i = cats.indexOf(choice);
      const n = cats.length;
      choice = cats[i < 0 ? (e.key === "ArrowDown" ? 0 : n - 1) : (i + (e.key === "ArrowDown" ? 1 : n - 1)) % n];
      paint();
      list.children[cats.indexOf(choice)].scrollIntoView({ block: "nearest" });
    });
    const confirm = () =>
      choice ? close({ category: choice, prompts: prompts.checked, description: desc.value }) : flash(L("share.category_needed"), true);
    yes.addEventListener("click", confirm);
    paint();
    list.focus();
    return { onEnter: confirm, onEscape: () => close(null) };
  });
  if (!answer) return;
  try {
    // The category first, so the app reaches the gallery already in it.
    if (makePublic) await call("set_current_app_category", { task: front.id, category: answer.category });
    shareState = await call("set_current_app_public", {
      task: front.id,
      public: makePublic,
      thumb,
      prompts: makePublic && answer.prompts,
      description: makePublic ? answer.description : null,
    });
    paintShare();
    flash(L(makePublic ? "share.now_public" : "share.now_private"));
  } catch (e) {
    flash(e, true);
  }
}
