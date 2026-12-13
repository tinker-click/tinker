// /my-apps, /app-delete and /purge-deleted-apps, and undoing a deletion.

import { call } from "../core/api.js";
import { caption } from "../core/dom.js";
import { L } from "../core/i18n.js";
import { flash, setCaption, whileLoading } from "../stage/layout.js";
import { ago, esc } from "../core/util.js";
import { front } from "../stage/tasks.js";
import { closeBrowser } from "../stage/browser.js";
import { showOverlay } from "../overlays.js";
import { refreshSuggestData } from "../composer/suggest.js";
import { cmdClear } from "./conversation.js";
import { openCached } from "./app-files.js";
import { discoverPref, tileHue } from "./discover.js";

/** The last pictures fetched for /my-apps, kept on this computer. Never fatal when storage is blocked or full. */
export const thumbCache = {
  key: "myapps.thumbs",
  load() {
    try {
      return JSON.parse(localStorage.getItem(this.key) || "{}") || {};
    } catch {
      return {};
    }
  },
  /** Libraries and the gallery have no end, so only the last 200 stay; when even those do not fit, the older half goes. */
  save(t) {
    const pics = Object.keys(t).filter((k) => k !== "_me");
    let drop = Math.max(0, pics.length - 200);
    for (;;) {
      for (const k of pics.splice(0, drop)) delete t[k];
      try {
        localStorage.setItem(this.key, JSON.stringify(t));
        return;
      } catch {
        if (!pics.length) break;
        drop = Math.ceil(pics.length / 2);
      }
    }
    try {
      localStorage.removeItem(this.key);
    } catch {}
  },
};

/** Which picture each copy in `thumbCache` is, by app id (`app_thumb_revs`). */
const thumbRevs = { ...thumbCache, key: "myapps.thumb_revs" };

/** Pictures of public apps kept on this computer, by "owner/id": { rev, data }. A picture is fetched only when its rev changed. */
export const publicThumbCache = { ...thumbCache, key: "discover.thumbs" };

/** An app of yours was deleted: drop its pictures from the copies kept on this computer. */
function forgetThumb(id) {
  const mine = thumbCache.load();
  if (id in mine) (delete mine[id], thumbCache.save(mine));
  const shared = publicThumbCache.load();
  const key = `${shared._me}/${id}`;
  if (shared._me && key in shared) (delete shared[key], publicThumbCache.save(shared));
}

/** The categories an app can be in: the ids in the library's `categories` table, in order. An app with none is in "other". */
export let CATEGORIES = ["other"];
export const categoryOf = (a) => (CATEGORIES.includes(a.category) ? a.category : "other");

/** Fetch the list of categories (call before building a category menu). Keeps the last list if the library cannot be asked. */
export async function loadCategories() {
  try {
    const ids = await call("list_categories");
    if (Array.isArray(ids) && ids.length) CATEGORIES = ids;
  } catch {}
}

/** The name of a category: its translation, or the id itself for one the interface has no name for. */
/** The category last picked in each window ("" for all), kept until the app closes. */
export const lastCategory = { apps: "", discover: "" };

export const categoryLabel = (c) => {
  const text = L(`apps.category.${c}`);
  return text === `apps.category.${c}` ? c : text;
};

/** The categories for a filter menu or the make-public card: by name in the interface's language, with "other" last. */
export const categoriesByName = () =>
  [...CATEGORIES].sort((a, b) => (a === "other") - (b === "other") || categoryLabel(a).localeCompare(categoryLabel(b), window.i18n.lang()));

/** The orders a window can show its apps in, by id: a compare function. The first is the window's default. */
const byName = (a, b) => a.title.localeCompare(b.title, undefined, { sensitivity: "base" });
export const SORTS = {
  apps: {
    recent: (a, b) => b.last_used_at - a.last_used_at,
    used: (a, b) => b.use_count - a.use_count || b.last_used_at - a.last_used_at,
    newest: (a, b) => b.created_at - a.created_at,
    name: byName,
  },
  discover: {
    recent: (a, b) => b.updated - a.updated,
    rating: (a, b) => (b.rating || 0) - (a.rating || 0) || (b.ratings || 0) - (a.ratings || 0) || b.updated - a.updated,
    ratings: (a, b) => (b.ratings || 0) - (a.ratings || 0) || (b.rating || 0) - (a.rating || 0),
    name: byName,
  },
};

/** The Sort menu of a window ("apps" or "discover"); `skip` leaves out orders that mean nothing here. */
export function sortSelect(win, skip = []) {
  const ids = Object.keys(SORTS[win]).filter((s) => !skip.includes(s));
  const saved = discoverPref.get(`sort.${win}`, ids[0]);
  return `<select class="sort" title="${esc(L("apps.sort"))}" aria-label="${esc(L("apps.sort"))}">
    ${ids.map((s) => `<option value="${s}"${s === saved ? " selected" : ""}>${esc(L(`apps.sort.${win}.${s}`))}</option>`).join("")}
  </select>`;
}

const APPS_PAGE = 60; // how many apps to ask the library for at a time
const APPS_FILTER_WAIT = 250; // ms after the last key before asking again

/** Browse saved apps and delete the ones you don't want. The library does the filtering and the sorting and answers a page at a time. */
export async function cmdListApps() {
  const first = await whileLoading(front, async () => {
    await loadCategories();
    return call("list_apps_page", {
      query: { limit: APPS_PAGE, category: lastCategory.apps, kind: discoverPref.get("apps.show", ""), sort: discoverPref.get("sort.apps", "") },
    });
  });
  let apps = first.apps;
  let next = first.next;
  let total = first.total;
  let all = first.all;
  // Pictures show from the local copy at once; the fresh set replaces it a moment later.
  let thumbs = thumbCache.load();
  await showOverlay("library", (card, close) => {
    card.classList.add("wide", "discover");
    card.innerHTML = `<div class="dhead"><div><h2>${L("apps.heading")}</h2><p class="sub"></p></div>
        <button type="button" class="dclose" aria-label="${esc(L("common.close"))}">✕</button></div>
      <div class="dbar">
        <input class="filter" placeholder="${esc(L("apps.filter"))}" spellcheck="false">
        <select class="catfilter" aria-label="${esc(L("apps.category"))}">
          <option value="">${esc(L("apps.category.all"))}</option>
          ${categoriesByName().map((c) => `<option value="${c}">${esc(categoryLabel(c))}</option>`).join("")}
        </select>
        <select class="kind" aria-label="${esc(L("apps.show"))}" title="${esc(L("apps.show"))}">
          ${["all", "mine", "downloaded"].map((k) => `<option value="${k}">${esc(L(`apps.show.${k}`))}</option>`).join("")}
        </select>
        ${sortSelect("apps")}
        <span class="dview" role="group">
          <button type="button" data-view="gallery" title="${esc(L("discover.view_gallery"))}" aria-label="${esc(L("discover.view_gallery"))}"><svg data-sf="square.grid.2x2" viewBox="0 0 24 24" aria-hidden="true"><rect x="4" y="4" width="7" height="7" rx="1.5" /><rect x="13" y="4" width="7" height="7" rx="1.5" /><rect x="4" y="13" width="7" height="7" rx="1.5" /><rect x="13" y="13" width="7" height="7" rx="1.5" /></svg></button>
          <button type="button" data-view="list" title="${esc(L("discover.view_list"))}" aria-label="${esc(L("discover.view_list"))}"><svg data-sf="list.bullet" viewBox="0 0 24 24" aria-hidden="true"><path d="M5 7h14M5 12h14M5 17h14" /></svg></button>
        </span>
      </div>
      <div class="dsections"></div>
      <p class="note empty" hidden></p>`;
    const sub = card.querySelector(".sub");
    const box = card.querySelector(".filter");
    const catFilter = card.querySelector(".catfilter");
    if (CATEGORIES.includes(lastCategory.apps)) catFilter.value = lastCategory.apps;
    const sort = card.querySelector(".sort");
    const kind = card.querySelector(".kind");
    kind.value = discoverPref.get("apps.show", "all");
    if (!kind.value) kind.value = "all";
    const wrap = card.querySelector(".dsections");
    const empty = card.querySelector(".empty");
    const views = card.querySelectorAll(".dview button");
    let view = discoverPref.get("view", "gallery") === "list" ? "list" : "gallery";

    // A confirmation drawn over this window (a second overlay would queue behind it).
    let answer = null;
    const askDelete = (a) =>
      new Promise((resolve) => {
        const veil = document.createElement("div");
        veil.className = "dconfirm";
        veil.innerHTML = `<div class="box" role="alertdialog" aria-modal="true"><h3></h3><p class="sub"></p>
          <div class="actions"><button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
          <button type="button" class="primary yes danger">${L("common.delete")}</button></div></div>`;
        veil.querySelector("h3").textContent = L("apps.delete.heading", { title: a.title });
        veil.querySelector(".sub").textContent = L("apps.delete.note");
        const done = (yes) => {
          answer = null;
          veil.remove();
          resolve(yes);
        };
        answer = done;
        veil.querySelector(".cancel").addEventListener("click", () => done(false));
        veil.querySelector(".yes").addEventListener("click", () => done(true));
        veil.addEventListener("mousedown", (e) => e.target === veil && done(false));
        card.append(veil);
        veil.querySelector(".cancel").focus();
      });

    // Pictures show from the local copy; a tile whose copy is missing or out of date asks for
    // its own when it comes near the view, a few at a time.
    let revs = null; // what the library has, by app id; null until it answers
    let keptRevs = thumbRevs.load();
    const stalePic = (id) => revs && revs[id] && (revs[id] !== keptRevs[id] || !thumbs[id]);
    const tiles = new Map();
    const waiting = new Set();
    let fetching = false;
    const fetchPics = async () => {
      if (fetching) return;
      fetching = true;
      while (waiting.size && card.isConnected) {
        const ids = [...waiting].slice(0, 12);
        for (const id of ids) waiting.delete(id);
        try {
          const got = await call("app_thumbs", { ids });
          for (const id of ids) {
            if (!got[id]) continue;
            thumbs[id] = got[id];
            keptRevs[id] = revs[id];
            tiles.get(id)?.pic(got[id]);
          }
        } catch {}
      }
      fetching = false;
      thumbCache.save({ ...thumbs });
      thumbRevs.save({ ...keptRevs });
    };
    // Near the end of the list, the next page too.
    let lastTile = null;
    const seen = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (!e.isIntersecting) continue;
          seen.unobserve(e.target);
          if (e.target === lastTile) more();
          if (stalePic(e.target.appId)) waiting.add(e.target.appId);
        }
        fetchPics();
      },
      { root: wrap, rootMargin: "400px" }
    );
    let seq = 0; // the answer to the last question is the only one wanted
    const query = () => ({ limit: APPS_PAGE, q: box.value.trim(), category: catFilter.value, kind: kind.value, sort: sort.value });
    const reload = async () => {
      const mine = ++seq;
      try {
        const page = await call("list_apps_page", { query: query() });
        if (mine !== seq || !card.isConnected) return;
        ({ apps, next, total, all } = page);
        wrap.scrollTop = 0;
        render();
      } catch (e) {
        if (mine === seq) flash(e, true);
      }
    };
    let filterTimer = 0;
    const reloadSoon = () => {
      clearTimeout(filterTimer);
      filterTimer = setTimeout(reload, APPS_FILTER_WAIT);
    };
    let loadingMore = false;
    const more = async () => {
      if (next == null || loadingMore) return;
      loadingMore = true;
      const mine = seq;
      try {
        const page = await call("list_apps_page", { query: { ...query(), offset: next } });
        if (mine !== seq || !card.isConnected) return;
        const had = new Set(apps.map((a) => a.id)); // apps move while you scroll: never one twice
        apps = [...apps, ...page.apps.filter((a) => !had.has(a.id))];
        ({ next, total, all } = page);
        render();
      } catch {
        setTimeout(() => mine === seq && card.isConnected && lastTile && seen.observe(lastTile), 5000); // offline: in a while
      } finally {
        loadingMore = false;
      }
    };

    const tileFor = (a) => {
      const li = document.createElement("li");
      li.tabIndex = 0;
      tiles.set(a.id, li);
      li.innerHTML = `<span class="tile"><span class="initial"></span></span>
        <span class="body"><span class="t"></span><span class="by"></span><span class="p"></span></span>
        <span class="foot"><select class="cat" title="${esc(L("apps.category"))}" aria-label="${esc(L("apps.category"))}">
          ${CATEGORIES.map((c) => `<option value="${c}">${esc(categoryLabel(c))}</option>`).join("")}
        </select>
        <button type="button" class="del" title="${esc(L("apps.delete.title"))}" aria-label="${esc(L("apps.delete.title"))}">✕</button></span>`;
      const cat = li.querySelector(".cat");
      cat.value = categoryOf(a);
      // A click or key on the picker must not open the app.
      for (const ev of ["click", "keydown"]) cat.addEventListener(ev, (e) => e.stopPropagation());
      cat.addEventListener("change", async () => {
        const was = categoryOf(a);
        try {
          await call("set_app_category", { id: a.id, category: cat.value });
          a.category = cat.value;
          if (catFilter.value) reload(); // it may have left the filtered category
        } catch (err) {
          cat.value = was;
          flash(err, true);
        }
      });
      const hue = tileHue(a.title);
      li.querySelector(".tile").style.background = `linear-gradient(135deg, hsl(${hue} 70% 62%), hsl(${(hue + 40) % 360} 65% 48%))`;
      li.querySelector(".initial").textContent = [...(a.title.trim() || "?")][0].toUpperCase();
      li.pic = (data) => {
        const tile = li.querySelector(".tile");
        tile.style.background = `center / cover url("${data}")`;
        tile.classList.add("pic");
        li.querySelector(".initial").hidden = true;
      };
      if (thumbs[a.id]) li.pic(thumbs[a.id]);
      li.appId = a.id;
      if (stalePic(a.id)) seen.observe(li);
      li.querySelector(".t").textContent = a.title;
      if (a.public) {
        const globe = document.createElement("span");
        globe.className = "pubmark";
        globe.title = L("apps.public");
        globe.setAttribute("role", "img");
        globe.setAttribute("aria-label", L("apps.public"));
        globe.innerHTML = `<svg data-sf="globe" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9" /><path d="M3 12h18M12 3c3 3.2 3 14.8 0 18M12 3c-3 3.2-3 14.8 0 18" /></svg>`;
        li.querySelector(".t").append(globe);
      }
      if (a.completed) {
        // Locked (App > Lock): frozen until unlocked with App > Edit.
        const done = document.createElement("span");
        done.className = "pubmark donemark";
        done.title = L("apps.completed");
        done.setAttribute("role", "img");
        done.setAttribute("aria-label", L("apps.completed"));
        done.innerHTML = `<svg data-sf="lock.fill" viewBox="0 0 24 24" aria-hidden="true"><rect x="5" y="11" width="14" height="10" rx="2" /><path d="M8 11V8a4 4 0 0 1 8 0v3" /></svg>`;
        li.querySelector(".t").append(done);
        li.classList.add("completed");
      }
      li.querySelector(".by").textContent =
        (a.use_count > 1 ? `${L("time.opened", { n: a.use_count })} · ` : "") + ago(a.last_used_at);
      li.querySelector(".p").textContent = a.prompt.split(" → ")[0];
      li.title = a.prompt;
      const openApp = async () => {
        close(null);
        try { await openCached(a.id); } catch (e) { flash(e, true); }
      };
      li.addEventListener("click", openApp);
      li.addEventListener("keydown", (e) => {
        if (e.key === "Enter" && e.target === li) (e.preventDefault(), e.stopPropagation(), openApp());
      });
      const del = li.querySelector(".del");
      del.addEventListener("click", async (e) => {
        e.stopPropagation();
        if (!(await askDelete(a))) return;
        del.disabled = true;
        try {
          await call("delete_app", { id: a.id });
          forgetThumb(a.id);
          apps = apps.filter((x) => x.id !== a.id);
          total -= 1;
          all -= 1;
          li.classList.add("gone");
          setTimeout(render, 180);
        } catch (err) {
          del.disabled = false;
          flash(err, true);
        }
      });
      return li;
    };

    const render = () => {
      sub.textContent = L("apps.sub", { count: L("count.apps", { n: all }) });
      empty.textContent = L(all ? "apps.no_match" : "apps.empty");
      for (const b of views) b.setAttribute("aria-pressed", String(b.dataset.view === view));
      const sections = [
        ["apps.mine", apps.filter((a) => !a.downloaded), ""],
        ["apps.downloaded", apps.filter((a) => a.downloaded), ""],
      ].filter(([, items]) => items.length);
      empty.hidden = sections.length > 0;
      seen.disconnect();
      wrap.replaceChildren(
        ...sections.flatMap(([key, items, kind]) => {
          const h = document.createElement("h3");
          h.className = "dsec";
          h.textContent = L(key);
          const ul = document.createElement("ul");
          ul.className = `dlist ${view} ${kind}`;
          ul.setAttribute("role", "list");
          ul.append(...items.map(tileFor));
          return [h, ul];
        })
      );
      lastTile = next == null ? null : wrap.querySelector("ul:last-of-type li:last-child");
      if (lastTile) seen.observe(lastTile);
    };

    for (const b of views)
      b.addEventListener("click", () => {
        view = b.dataset.view;
        discoverPref.set("view", view);
        render();
      });
    box.addEventListener("input", reloadSoon);
    catFilter.addEventListener("change", () => {
      lastCategory.apps = catFilter.value;
      reload();
    });
    sort.addEventListener("change", () => {
      discoverPref.set("sort.apps", sort.value);
      reload();
    });
    kind.addEventListener("change", () => {
      discoverPref.set("apps.show", kind.value);
      reload();
    });
    card.querySelector(".dclose").addEventListener("click", () => close(null));
    render();
    box.focus();
    call("app_thumb_revs")
      .then((r) => {
        revs = r;
        // The library lists every saved app, private or public: only deleted ones drop out.
        for (const id of Object.keys(thumbs)) if (!r[id]) (delete thumbs[id], delete keptRevs[id]);
        if (card.isConnected) render();
      })
      .catch(() =>
        // A server from before fingerprints has only all the pictures at once.
        call("app_thumbs")
          .then((t) => {
            thumbCache.save({ ...t });
            // Redraw only if something differs from what is already showing.
            const same = Object.keys(t).length === Object.keys(thumbs).length && Object.keys(t).every((k) => thumbs[k] === t[k]);
            thumbs = t;
            if (!same && card.isConnected) render();
          })
          .catch(() => {})
      );
    // Esc dismisses the confirmation first, then the window.
    return { onEscape: () => (answer ? answer(false) : close(null)) };
  });
}

/** /app-delete: delete the app on screen (it can be undone); an older version, if any, becomes current. */
export const UNDO_MS = 15000;

export const undoHtml = (u) =>
  ` <button type="button" class="undo-delete" data-app="${u.app_id}" data-version="${u.version_id ?? ""}">${L("common.undo")}</button>`;

caption.addEventListener("click", (e) => {
  const b = e.target.closest(".undo-delete");
  if (b) undoDelete(front, Number(b.dataset.app), b.dataset.version ? Number(b.dataset.version) : null).catch((err) => flash(err, true));
});

async function undoDelete(t, appId, versionId) {
  const opened = await call("undo_delete_app", { task: t.id, appId, versionId });
  closeBrowser(t);
  t.firstPrompt = opened.prompt || opened.title;
  t.fresh = false;
}

export async function cmdDeleteApp() {
  const t = front;
  if (!t.widget || !t.widgetId) return flash(L("msg.open_app_first"), true);
  if (t.busy) return flash(L("msg.still_working"), true);
  const out = await call("delete_current_app", { task: t.id });
  t.undo = out; // consumed by the next "opened from library" note (agent://done)
  closeBrowser(t);
  if (out.promoted == null) {
    // Nothing older to fall back to: the app is gone from the library; empty the screen.
    await cmdClear();
    setCaption(t, { html: `${esc(L("apps.deleted_note", { title: out.title }))}${undoHtml(out)}` });
    t.flashTimer = setTimeout(() => !t.busy && setCaption(t), UNDO_MS);
  } else {
    t.fresh = false; // the previous version arrives as a fresh conversation (agent://render + done)
  }
  refreshSuggestData();
}

/** /purge-deleted-apps: apps and versions deleted with /app-delete; restore them or delete them for good. */
export async function cmdPurgeDeleted() {
  let items = await call("deleted_apps");
  const key = (d) => `${d.app_id}:${d.version_id ?? ""}`;
  await showOverlay("purge", (card, close) => {
    card.classList.add("wide");
    card.innerHTML = `<div><h2>${L("purge.heading")}</h2><p class="sub"></p></div>
      <ul class="lib-list" role="list"></ul>
      <p class="note empty" hidden></p>
      <div class="actions"><button type="button" class="del-all" title="${esc(L("purge.delete_all.title"))}">${L("purge.delete_all")}</button><button type="button" class="primary done">${L("common.done")}</button></div>`;
    const sub = card.querySelector(".sub");
    const list = card.querySelector(".lib-list");
    const empty = card.querySelector(".empty");
    const all = card.querySelector(".del-all");

    // First click arms a button, the second does it.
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
          flash(e, true);
        }
      });
    };

    const render = () => {
      sub.textContent = items.length ? L("purge.sub", { n: items.length }) : L("purge.sub_none");
      empty.hidden = items.length > 0;
      empty.textContent = L("purge.empty");
      all.hidden = !items.length;
      all.disabled = false;
      all.classList.remove("armed");
      all.textContent = L("purge.delete_all");
      list.replaceChildren(
        ...items.map((d) => {
          const li = document.createElement("li");
          li.innerHTML = `<span class="body"><span class="t"></span><span class="p"></span></span>
            <button type="button" class="open" title="${esc(L("purge.restore.title"))}">${L("purge.restore")}</button>
            <button type="button" class="del" title="${esc(L("purge.forever.title"))}">${L("purge.forever")}</button>`;
          const what = d.version_id == null ? (d.versions > 1 ? L("purge.kind.app_versions", { n: d.versions }) : L("purge.kind.app")) : L("purge.kind.version", { n: d.version });
          li.querySelector(".t").textContent = d.title;
          const p = li.querySelector(".p");
          p.textContent = L("purge.row", { what, prompt: d.prompt, ago: ago(d.deleted_at) });
          p.title = d.prompt;
          const drop = () => {
            items = items.filter((x) => key(x) !== key(d));
            li.classList.add("gone");
            setTimeout(render, 180);
          };
          li.querySelector(".open").addEventListener("click", async (e) => {
            const btn = e.currentTarget;
            btn.disabled = true;
            try {
              await call("restore_deleted_app", { appId: d.app_id, versionId: d.version_id });
              drop();
              refreshSuggestData();
            } catch (err) {
              btn.disabled = false;
              flash(err, true);
            }
          });
          confirmable(li.querySelector(".del"), L("purge.forever"), async () => {
            await call("purge_deleted_app", { appId: d.app_id, versionId: d.version_id });
            drop();
          });
          return li;
        })
      );
    };

    confirmable(all, L("purge.delete_all"), async () => {
      await call("purge_all_deleted_apps");
      items = [];
      render();
    });
    card.querySelector(".done").addEventListener("click", () => close(null));
    render();
    list.querySelector("button")?.focus();
    return {};
  });
}
