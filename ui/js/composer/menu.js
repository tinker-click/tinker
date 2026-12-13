// The command menu (the button left of the message box).

import { call, status } from "../core/api.js";
import { $, input, slash } from "../core/dom.js";
import { L } from "../core/i18n.js";
import { setInput } from "../core/util.js";
import { isBrowsing } from "../stage/browser.js";
import { flash } from "../stage/layout.js";
import { front } from "../stage/tasks.js";
import { openCached } from "../commands/app-files.js";
import { cmdDiscover, openPublicApp, tileHue } from "../commands/discover.js";
import { cmdListApps, publicThumbCache, thumbCache } from "../commands/my-apps.js";
import { cmdFiles } from "../commands/files.js";
import { submit } from "../agent.js";
import { closeSuggestions, refreshSuggestData, sg } from "./suggest.js";
import { useFile } from "./attachments.js";
import { fileIcon, folderIcon } from "./fileicon.js";
import { COMMANDS, commandSections, isAvailable } from "../commands/registry.js";
import { shownName } from "../commands/aliases.js";

const cmdMenu = $("cmdmenu");

const menuBtn = $("menu-btn");

/** The hamburger's own menu: the last files added, then my last apps beside the latest public ones. */
const panelMenu = $("panelmenu");

/** Commands that work without a model: the menu shows only these until a provider is logged in. */
const LOGGED_OUT = new Set(["/model-login", "/tinker-login", "/theme", "/settings", "/go-offline", "/my-apps", "/discover", "/open-app", "/import-app", "/import-apps", "/import-all", "/import-local-db", "/go-online", "/help", "/welcome", "/quit"]);

/** Sections for the menu: the most-used commands first once a provider is logged in; before that, only what works without one. */
function menuSections() {
  const sections = commandSections();
  if (!status?.logged_in) {
    return sections
      .map(([title, names]) => [title, names.filter((n) => LOGGED_OUT.has(n))])
      .filter(([, names]) => names.length);
  }
  // Working comes right after Most useful once a model is set up.
  const working = sections.findIndex(([title]) => title === L("help.section.working"));
  if (working > 0) sections.unshift(...sections.splice(working, 1));
  sections.unshift([L("menu.frequent"), ["/my-apps", "/discover", "/new", "/close", "/files", "/go-online", "/help"].filter(isAvailable)]);
  return sections;
}

/** Open and not on its way out (a closing menu is still shown while it animates). */
const isOpen = (el) => !el.hidden && !el.classList.contains("closing");

/** Show a menu with its opening animation (restarted when it was still closing). */
function showMenu(el) {
  if (el.classList.contains("closing")) {
    el.classList.remove("closing");
    el.hidden = true;
    void el.offsetWidth;
  }
  el.hidden = false;
}

/** Hide a menu after its closing animation. */
function hideMenu(el) {
  el.classList.add("closing");
  const done = (e) => {
    if (e && e.target !== el) return; // an item's own animation
    clearTimeout(timer);
    el.removeEventListener("animationend", done);
    if (!el.classList.contains("closing")) return; // reopened meanwhile
    el.classList.remove("closing");
    el.hidden = true;
  };
  const timer = setTimeout(done, 400); // in case the animation never runs
  el.addEventListener("animationend", done);
}

/** True while the menu was opened by typing "/" (rather than the button), so it follows the input. */
let fromSlash = false;

export const cmdMenuFromSlash = () => isOpen(cmdMenu) && fromSlash;

export function closeCmdMenu() {
  if (!isOpen(cmdMenu)) return;
  fromSlash = false;
  hideMenu(cmdMenu);
  menuBtn.setAttribute("aria-expanded", String(isOpen(panelMenu)));
  if (isBrowsing()) call("browser_visible", { visible: true }).catch(() => {});
}

export function openCmdMenu(typedSlash = false) {
  if (isOpen(cmdMenu)) return;
  fromSlash = typedSlash;
  cmdMenu.replaceChildren(
    ...menuSections().flatMap(([title, names]) => {
      const h = document.createElement("li");
      h.className = "group";
      h.textContent = title;
      const items = names.map((n) => COMMANDS.find((c) => c.name === n)).filter(Boolean).map((c) => {
        const li = document.createElement("li");
        li.setAttribute("role", "option");
        li.innerHTML = `<span class="name"></span><span class="desc"></span>`;
        li.querySelector(".name").textContent = shownName(c);
        li.querySelector(".desc").textContent = L("cmd." + c.name);
        li.addEventListener("mousedown", (e) => {
          e.preventDefault();
          // A prompt being written stays in the box (/files can add a file's name to it); a typed "/..." does not.
          const keep = fromSlash ? "" : input.value;
          closeCmdMenu();
          closePanelMenu();
          setInput(c.name);
          submit({ keep });
        });
        return li;
      });
      return [h, ...items];
    })
  );
  closeSuggestions();
  if (!typedSlash && !slash.hidden) setInput("");
  showMenu(cmdMenu);
  placeCmdMenu();
  cmdMenu.scrollTop = 0;
  menuBtn.setAttribute("aria-expanded", "true");
  if (isBrowsing()) call("browser_visible", { visible: false }).catch(() => {});
}

/** Fit the room the menu has: below the composer on the start screen, above it otherwise,
    where it stacks on top of the hamburger's panel when that is open too. */
function placeCmdMenu() {
  if (!isOpen(cmdMenu)) return;
  const active = $("app").classList.contains("active");
  const stack = active && isOpen(panelMenu) ? panelMenu.offsetHeight + 8 : 0;
  cmdMenu.style.bottom = stack ? `calc(100% + ${stack + 8}px)` : "";
  const wrap = cmdMenu.parentElement.getBoundingClientRect();
  const room = active ? wrap.top - 8 - stack : window.innerHeight - wrap.bottom - 8;
  cmdMenu.style.maxHeight = `${Math.max(120, Math.min(520, room - 16))}px`;
}

menuBtn.addEventListener("mousedown", (e) => e.preventDefault());

let myThumbs = {}; // screenshots by app id
let publicThumbs = {}; // by "owner/id": { rev, data }
let publicApps = []; // the newest few from the gallery server (others' apps only)

/** The first `n` characters of a name, then "..." only when it is longer. */
const shortName = (name, n = 5) => [...name].slice(0, n).join("") + ([...name].length > n ? "..." : "");

/** `gone`: when given, asked first; when it answers true the item is no longer there and the menu stays open. */
function panelItem(content, title, onPick, label = "", gone = null) {
  const el = document.createElement("div");
  el.className = "pitem";
  el.setAttribute("role", "menuitem");
  el.setAttribute("aria-label", title);
  el.title = title;
  el.append(content);
  if (label) {
    const name = document.createElement("span");
    name.className = "pname";
    name.textContent = label;
    el.append(name);
  }
  el.addEventListener("mousedown", async (e) => {
    e.preventDefault();
    if (gone && (await gone())) return;
    closePanelMenu();
    closeCmdMenu();
    Promise.resolve(onPick()).catch((e2) => flash(e2, true));
  });
  return el;
}

/** An app's screenshot, or a coloured tile until (or unless) it has one. */
function appTile(title, pic) {
  const tile = document.createElement("span");
  tile.className = "ptile";
  const hue = tileHue(title);
  tile.style.background = pic ? `center / cover url("${pic}")` : `linear-gradient(135deg, hsl(${hue} 70% 62%), hsl(${(hue + 40) % 360} 65% 48%))`;
  return tile;
}

/** `keepOpen`: the "more…" link changes the panel itself rather than going elsewhere, so the menus stay open. */
function panelGrid(kind, items, emptyKey, titleKey, loading, onMore, moreKey = "menu.more", keepOpen = false) {
  const g = document.createElement("div");
  g.className = `pgrid ${kind}`;
  if (items.length && !loading) g.append(...items);
  else {
    const e = document.createElement("div");
    e.className = "pempty";
    e.textContent = L(loading ? "menu.loading" : emptyKey);
    g.append(e);
  }
  // The section's header sits at its top left, over the grid.
  const sec = document.createElement("div");
  sec.className = "psec";
  const head = document.createElement("span");
  head.className = "phead";
  head.textContent = L(titleKey);
  sec.append(head, g);
  if (onMore && !loading) {
    const more = document.createElement("a");
    more.className = "pmore";
    more.href = "#";
    more.textContent = L(moreKey);
    more.addEventListener("mousedown", (e) => e.preventDefault());
    more.addEventListener("click", (e) => {
      e.preventDefault();
      if (!keepOpen) (closePanelMenu(), closeCmdMenu());
      Promise.resolve(onMore()).catch((err) => flash(err, true));
    });
    sec.append(more);
  }
  return sec;
}

let lastDraw = [[], {}]; // drawPanelMenu's last arguments, to draw it again

/** The Files section unfolded by its "more…": the folders and files in `folder` (null: the root), browsed in place. */
const browse = { open: false, loaded: false, folder: null, folders: [], files: [], seq: 0 };

const byName = (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" });

/** What the unfolded Files section shows: up a level (inside a folder), its folders, then its files. */
function browseItems() {
  const items = [];
  if (browse.folder !== null) {
    const parent = browse.folders.find((f) => f.id === browse.folder)?.parent_id ?? null;
    items.push(folderItem(folderIcon(true), L("menu.up"), "..", parent));
  }
  const dirs = browse.folders.filter((f) => (f.parent_id ?? null) === browse.folder).sort(byName);
  items.push(...dirs.map((f) => folderItem(folderIcon(), f.name, shortName(f.name), f.id)));
  items.push(...[...browse.files].sort(byName).map((f) => panelItem(fileIcon(f.name, f.kind), f.name, () => useFile(f), shortName(f.name))));
  return items;
}

/** A folder in the unfolded Files section: picking it goes into it and keeps the menu open. */
const folderItem = (icon, title, label, id) => panelItem(icon, title, () => {}, label, () => (browseTo(id), true));

async function browseTo(folder) {
  const mine = ++browse.seq;
  try {
    const r = await call("vfiles_browse", { folder, query: "" });
    if (mine !== browse.seq) return;
    Object.assign(browse, { folder, folders: r.folders, files: r.files, loaded: true });
    if (isOpen(panelMenu)) drawPanelMenu(...lastDraw);
  } catch (e) {
    if (mine === browse.seq) flash(e, true);
  }
}

/** The Files section's "more…": it grows to twice its height (scrolling when it needs to) and lists every file and folder. */
function unfoldFiles() {
  browse.open = true;
  const grid = panelMenu.querySelector(".pfiles");
  grid?.classList.add("open");
  grid?.parentElement.querySelector(".pmore")?.remove();
  // The command menu sits on top of the panel, so it rises with it.
  let growing = true;
  const follow = () => (placeCmdMenu(), growing && requestAnimationFrame(follow));
  grid?.addEventListener("transitionend", () => (growing = false), { once: true });
  setTimeout(() => (growing = false), 600); // no transition (reduced motion)
  follow();
  browseTo(null);
}

/** An app deleted since the list was read: dropped from it, and the panel drawn again without it. */
async function appGone(id) {
  await refreshSuggestData();
  if (sg.apps.some((a) => a.id === id)) return false;
  flash(L("err.app_gone"), true);
  if (isOpen(panelMenu)) drawPanelMenu(...lastDraw);
  return true;
}

/** `loading`: which sections are still waiting for their data (files, mine, gallery); they say so instead of showing items or their empty text. */
function drawPanelMenu(files, loading) {
  lastDraw = [files, loading];
  const split = document.createElement("div");
  split.className = "psplit";
  const mine = sg.apps.slice(0, 4).map((a) => panelItem(appTile(a.title, myThumbs[a.id]), a.title, () => openCached(a.id), shortName(a.title, 8), () => appGone(a.id)));
  const others = publicApps.slice(0, 4).map((a) =>
    panelItem(appTile(a.title, publicThumbs[`${a.owner}/${a.id}`]?.data), a.title, () => (front.busy ? flash(L("msg.still_working_short"), true) : openPublicApp(a)), shortName(a.title, 8))
  );
  const rule = document.createElement("div");
  rule.className = "pvrule";
  split.append(panelGrid("papps pgallery", mine, "menu.apps_empty", "menu.my_apps", loading.mine, cmdListApps, "menu.more_apps"), rule, panelGrid("papps pgallery", others, "menu.public_empty", "menu.gallery", loading.gallery, cmdDiscover, "menu.more_gallery"));
  const hr = document.createElement("div");
  hr.className = "prule";
  const top = filesSection(files, loading.files);
  // A kept section is not taken out and put back, which would stop its growth and lose its scroll.
  if (top.parentElement !== panelMenu) return panelMenu.replaceChildren(top, hr, split);
  panelMenu.querySelector(".prule").replaceWith(hr);
  panelMenu.querySelector(".psplit").replaceWith(split);
}

/** The unfolded section's "Open files…" shows only once its list is scrolled to the end (or has nothing to scroll). */
function showOpenFiles(grid) {
  const atEnd = grid.scrollTop + grid.clientHeight >= grid.scrollHeight - 4;
  grid.parentElement?.querySelector(".pmore")?.classList.toggle("shown", atEnd);
}

/** The Files section: the last files added, or, unfolded, the folder being browsed. */
function filesSection(files, loading) {
  if (!browse.open) {
    const recent = [...files].sort((a, b) => b.created_at - a.created_at).slice(0, 7);
    const items = recent.map((f) => panelItem(fileIcon(f.name, f.kind), f.name, () => useFile(f), shortName(f.name)));
    return panelGrid("pfiles", items, "menu.files_empty", "menu.files", loading, unfoldFiles, "menu.more", true);
  }
  // Unfolded, the section is kept (and only its contents redrawn), so its growth and scroll carry on.
  const kept = panelMenu.querySelector(".pfiles.open")?.parentElement;
  if (kept && !browse.loaded) return kept; // still showing the last files until the folder is read
  // Unfolded, its link opens the file manager (/files) in place of "more…".
  const fresh = panelGrid("pfiles open", browseItems(), browse.folder === null ? "menu.files_empty" : "files.folder_empty", "menu.files", false, cmdFiles, "menu.open_files");
  const sec = kept || fresh;
  const grid = sec.querySelector(".pfiles");
  if (sec !== fresh) {
    grid.replaceChildren(...fresh.querySelector(".pfiles").childNodes);
    if (!sec.querySelector(".pmore")) sec.append(fresh.querySelector(".pmore"));
  }
  if (grid.dataset.folder !== String(browse.folder)) grid.scrollTop = 0;
  grid.dataset.folder = String(browse.folder);
  if (!grid.dataset.watched) {
    grid.dataset.watched = "1";
    grid.addEventListener("scroll", () => showOpenFiles(grid), { passive: true });
    grid.addEventListener("transitionend", () => showOpenFiles(grid));
  }
  requestAnimationFrame(() => showOpenFiles(grid));
  const here = browse.folders.find((f) => f.id === browse.folder);
  sec.querySelector(".phead").textContent = here ? `${L("menu.files")} › ${here.name}` : L("menu.files");
  return sec;
}

let panelSeq = 0;

async function openPanelMenu() {
  const mine = ++panelSeq;
  let files = [];
  const loading = { files: true, mine: true, gallery: true };
  Object.assign(browse, { open: false, loaded: false, folder: null, seq: browse.seq + 1 });
  drawPanelMenu(files, loading);
  showMenu(panelMenu);
  menuBtn.setAttribute("aria-expanded", "true");
  const redraw = () => mine === panelSeq && isOpen(panelMenu) && drawPanelMenu(files, loading);
  call("vfiles_list", { query: "", limit: 7 }).then((r) => (files = r)).catch(() => {}).finally(() => ((loading.files = false), redraw()));
  myThumbs = thumbCache.load();
  // Only the pictures of the apps shown, merged into the copies kept on this computer.
  const ids = sg.apps.slice(0, 4).map((a) => a.id);
  call("app_thumbs", { ids })
    .then((t) => {
      const kept = thumbCache.load();
      for (const id of ids) {
        if (id in t) kept[id] = t[id];
        else delete kept[id];
      }
      thumbCache.save(kept);
      myThumbs = kept;
    })
    .catch(() => {})
    .finally(() => ((loading.mine = false), redraw()));
  call("list_public_apps", { query: { limit: 4, hide_mine: true } })
    .then(async ({ apps }) => {
      publicApps = apps;
      publicThumbs = publicThumbCache.load();
      loading.gallery = false;
      redraw();
      // Only the pictures this computer lacks (or has out of date) are fetched, for the apps shown.
      let fetched = false;
      for (const a of publicApps.slice(0, 4)) {
        const key = `${a.owner}/${a.id}`;
        if (!a.thumb_rev || publicThumbs[key]?.rev === a.thumb_rev || mine !== panelSeq) continue;
        try {
          const data = await call("public_app_thumb", { owner: a.owner, id: a.id });
          if (data) (publicThumbs[key] = { rev: a.thumb_rev, data }, (fetched = true), redraw());
        } catch {}
      }
      if (fetched) publicThumbCache.save(publicThumbs);
    })
    .catch(() => {
      loading.gallery = false;
      redraw();
    });
}

function closePanelMenu() {
  if (!isOpen(panelMenu)) return;
  panelSeq++;
  hideMenu(panelMenu);
  menuBtn.setAttribute("aria-expanded", String(isOpen(cmdMenu)));
}

/** The hamburger opens its panel and the command menu together, and closes whichever is open. */
menuBtn.addEventListener("click", () => {
  if (isOpen(panelMenu) || isOpen(cmdMenu)) {
    closePanelMenu();
    closeCmdMenu();
    return;
  }
  closeSuggestions();
  openPanelMenu();
  openCmdMenu();
});

// A click in either menu keeps both open; anywhere else closes them.
document.addEventListener("mousedown", (e) => {
  if ([cmdMenu, panelMenu, menuBtn].some((el) => el.contains(e.target))) return;
  closeCmdMenu();
  closePanelMenu();
});

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && isOpen(panelMenu)) closePanelMenu();
}, true);

/** Keyboard highlight: nothing until the first arrow press, which picks the first (or, going up, the last) command. */
function moveSel(step) {
  const items = [...cmdMenu.querySelectorAll("li[role=option]")];
  const i = items.findIndex((li) => li.classList.contains("sel"));
  const next = i < 0 ? (step > 0 ? 0 : items.length - 1) : (i + step + items.length) % items.length;
  items[i]?.classList.remove("sel");
  items[next]?.classList.add("sel");
  items[next]?.scrollIntoView({ block: "nearest" });
}

document.addEventListener("keydown", (e) => {
  if (isOpen(cmdMenu) && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
    e.preventDefault();
    e.stopPropagation();
    return moveSel(e.key === "ArrowDown" ? 1 : -1);
  }
  const sel = isOpen(cmdMenu) && cmdMenu.querySelector("li.sel");
  if (sel && (e.key === "Enter" || e.key === "Tab") && !e.shiftKey) {
    e.preventDefault();
    e.stopPropagation();
    sel.dispatchEvent(new MouseEvent("mousedown"));
    return;
  }
  if (e.key === "Escape" && isOpen(cmdMenu)) {
    e.preventDefault();
    e.stopPropagation();
    const typed = fromSlash;
    closeCmdMenu();
    if (typed) setInput("");
  }
}, true);
