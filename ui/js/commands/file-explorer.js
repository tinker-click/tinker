// The /files explorer: stored files in folders, with a folder tree, a path bar and three
// views as in the system's file explorer (Icons, List, Details). Files and folders are
// moved by dragging them onto a folder or with "Move to"; files and whole folders dragged
// in from the computer are stored in the folder they are dropped on.

import { call, callBytes } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { esc } from "../core/util.js";
import { fileIcon, folderIcon } from "../composer/fileicon.js";
import { addedText, createDatabase, isZip, storeZip, tabular } from "./files.js";
import { isPicture, RAW_EXT, uploadCap } from "../composer/attachments.js";

const VIEWS = ["icons", "list", "details"];
const PAGE = 200; // how many files to ask the server for at a time
const DRAG_TYPE = "application/x-tk-vfiles";

/** What a person may add themselves (`files::UPLOAD_EXTENSIONS` in the store); other files in a dropped folder are skipped. */
const UPLOADABLE = /\.(png|jpe?g|gif|webp|bmp|svg|tiff?|ico|heic|heif|avif|txt|md|csv|xlsx?|xlsm)$/i;

const remembered = (key, fallback) => {
  try {
    return localStorage.getItem(key) || fallback;
  } catch {
    return fallback;
  }
};
const remember = (key, value) => {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Only a convenience.
  }
};

/** Where the explorer is, kept while /files is open (and its view between visits). */
export const nav = {
  folder: null, // the open folder's id; null is the root
  query: "",
  view: VIEWS.includes(remembered("tk-files-view", "")) ? remembered("tk-files-view", "") : "details",
  sort: { key: "name", dir: 1 },
  expanded: new Set(),
};

/** Pictures shown in the Icons view, by file id and content. */
const thumbs = new Map();

export const size = (n) => (n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1048576).toFixed(1)} MB`);
const when = (s) => new Date(s * 1000).toLocaleString(window.i18n.lang(), { dateStyle: "short", timeStyle: "short" });
const ext = (name) => (/\.([^./]+)$/.exec(name)?.[1] || "").toUpperCase();
const typeOf = (it) => (it.dir ? L("files.type_folder") : ext(it.name) ? L("files.type_file", { ext: ext(it.name) }) : L("files.type_plain"));
const modified = (it) => (it.dir ? it.updated_at : it.original_modified_at || it.updated_at);
const keyOf = (it) => (it.dir ? `d${it.id}` : `f${it.id}`);

const ICONS = {
  back: `<path d="M15 18l-6-6 6-6" />`,
  up: `<path d="M12 19V5M5 12l7-7 7 7" />`,
  newFolder: `<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" /><path d="M12 10v6M9 13h6" />`,
  add: `<path d="M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z" /><path d="M14 3v6h6M12 12v6M9 15h6" />`,
  importFolder: `<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" /><path d="M12 16v-6M9 13l3 3 3-3" />`,
  icons: `<rect x="4" y="4" width="7" height="7" rx="1.5" /><rect x="13" y="4" width="7" height="7" rx="1.5" /><rect x="4" y="13" width="7" height="7" rx="1.5" /><rect x="13" y="13" width="7" height="7" rx="1.5" />`,
  list: `<path d="M4 6h3M4 12h3M4 18h3M10 6h10M10 12h10M10 18h10" />`,
  details: `<path d="M4 5h16M4 10h16M4 15h16M4 20h16M9 5v15" />`,
};
/** The SF Symbol each icon shows on macOS (js/core/apple-symbols.js), as in Finder. */
const SYMBOLS = {
  back: "chevron.backward",
  up: "arrow.up",
  newFolder: "folder.badge.plus",
  add: "doc.badge.plus",
  importFolder: "square.and.arrow.down",
  icons: "square.grid.2x2",
  list: "list.bullet",
  details: "tablecells",
};
const icon = (name) => `<svg data-sf="${SYMBOLS[name]}" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${ICONS[name]}</svg>`;

/**
 * Fill `card` with the explorer. Actions that need a card of their own end it with `close`:
 * `{ use: file }`, `{ edit: file }`, `{ result, file }` (Create database). `signal` ends with
 * the card (its listeners must not outlive it). Returns the overlay's handlers.
 */
export function buildExplorer(card, close, signal) {
  let folders = [];
  let byId = new Map();
  let items = []; // what the open folder (or the search) shows so far, in order
  let dirs = []; // its folders, first in `items`
  let files = []; // its files, as far as they have been asked for
  let nextFiles = null; // the offset of the next page of them; null: there are no more
  let totalFiles = 0;
  let loadingMore = false;
  let selected = new Set(); // keys: `d<id>` for folders, `f<id>` for files
  let anchor = null; // where a Shift+click range starts
  let cursor = null; // the item the arrow keys move from
  let renaming = null; // { input, item, done }
  let menu = null; // the open context menu or "Move to" list
  let seq = 0;
  const history = [];

  card.className = "wide explorer";
  card.innerHTML = `<div class="ex-head"><h2>${L("files.heading")}</h2>
      <p class="desc">${L("files.desc")} ${L("files.explorer_hint")}</p></div>
    <div class="ex-bar">
      <button type="button" class="ex-icon" data-cmd="back" title="${esc(L("files.back"))}" aria-label="${esc(L("files.back"))}">${icon("back")}</button>
      <button type="button" class="ex-icon" data-cmd="up" title="${esc(L("files.up"))}" aria-label="${esc(L("files.up"))}">${icon("up")}</button>
      <nav class="ex-crumbs" aria-label="${esc(L("files.location"))}"></nav>
      <input class="filter" type="search" placeholder="${esc(L("files.search"))}" spellcheck="false" autocomplete="off">
    </div>
    <div class="ex-commands" role="toolbar">
      <button type="button" data-cmd="new-folder">${icon("newFolder")}${L("files.new_folder")}</button>
      <button type="button" data-cmd="add">${icon("add")}${L("files.add")}</button>
      <button type="button" data-cmd="import">${icon("importFolder")}${L("files.import_folder")}</button>
      <span class="ex-sep"></span>
      <span class="ex-selection"></span>
      <span class="ex-views" role="radiogroup" aria-label="${esc(L("files.view"))}">
        ${VIEWS.map((v) => `<button type="button" class="ex-icon" role="radio" data-view="${v}" title="${esc(L(`files.view_${v}`))}" aria-label="${esc(L(`files.view_${v}`))}">${icon(v)}</button>`).join("")}
      </span>
    </div>
    <div class="ex-body">
      <ul class="ex-tree" role="tree" aria-label="${esc(L("files.folders"))}"></ul>
      <div class="ex-content" tabindex="0"></div>
      <div class="ex-fire" aria-hidden="true"><canvas></canvas></div>
    </div>
    <div class="ex-status actions"><span class="ex-count"></span><span class="ex-note" role="status" aria-live="polite"></span>
      <button type="button" class="primary" data-cmd="close">${L("common.done")}</button></div>`;
  const root = card;
  const tree = card.querySelector(".ex-tree");
  const content = card.querySelector(".ex-content");
  const crumbs = card.querySelector(".ex-crumbs");
  const filter = card.querySelector(".filter");
  const selBar = card.querySelector(".ex-selection");
  const count = card.querySelector(".ex-count");
  const note = card.querySelector(".ex-note");
  const fire = card.querySelector(".ex-fire");
  window.tkFire?.(fire, fire.firstElementChild);
  filter.value = nav.query;

  /** Say something in the card's status bar (the task caption is hidden behind the card); after the card has closed, in the caption. */
  let noteTimer;
  const notify = (message, error = false) => {
    if (!note.isConnected) return flash(message, error);
    clearTimeout(noteTimer);
    note.textContent = errText(message);
    note.classList.toggle("error", error);
    note.title = note.textContent;
    if (!error) noteTimer = setTimeout(() => (note.textContent = note.title = ""), 5000);
  };
  const fail = (e) => notify(errText(e), true);

  // ---- folders
  const children = (parent) => folders.filter((f) => (f.parent_id ?? null) === parent);
  const chain = (id) => {
    const out = [];
    for (let f = byId.get(id); f; f = byId.get(f.parent_id)) out.unshift(f);
    return out;
  };
  const pathOf = (id) => [L("files.root"), ...chain(id).map((f) => f.name)].join(" › ");
  /** The folder and every folder below it. */
  const below = (id) => {
    const out = new Set([id]);
    for (let grew = true; grew; ) {
      grew = false;
      for (const f of folders) if (out.has(f.parent_id) && !out.has(f.id)) (out.add(f.id), (grew = true));
    }
    return out;
  };

  const go = (folder, { push = true } = {}) => {
    if (push && folder !== nav.folder) history.push(nav.folder);
    nav.folder = folder;
    for (const f of chain(folder)) nav.expanded.add(f.id);
    if (nav.query) ((nav.query = ""), (filter.value = ""));
    selected.clear();
    anchor = cursor = null;
    files = [];
    content.scrollTop = 0;
    load();
  };

  /** The server sorts the files and answers them a page at a time. */
  const ask = (offset, limit) =>
    call("vfiles_browse", { folder: nav.folder, query: nav.query, sort: nav.sort.key, desc: nav.sort.dir < 0, limit, offset });

  const load = async () => {
    const mine = ++seq;
    try {
      // As many as were showing, so that changing one file does not cut the list short.
      const r = await ask(0, Math.min(1000, Math.max(PAGE, files.length)));
      if (mine !== seq) return;
      folders = r.folders;
      byId = new Map(folders.map((f) => [f.id, f]));
      if (nav.folder !== null && !byId.has(nav.folder)) return go(null, { push: false }); // it was deleted
      dirs = (nav.query
        ? folders.filter((f) => nav.query.toLowerCase().split(/\s+/).every((w) => f.name.toLowerCase().includes(w)))
        : children(nav.folder)
      ).map((f) => ({ ...f, dir: true }));
      files = r.files;
      nextFiles = r.next ?? null;
      totalFiles = r.total ?? r.files.length;
      sortItems();
      const keys = new Set(items.map(keyOf));
      selected = new Set([...selected].filter((k) => keys.has(k)));
      draw();
      moreIfNear();
    } catch (e) {
      fail(e);
    }
  };

  const more = async () => {
    if (nextFiles === null || loadingMore || renaming) return;
    loadingMore = true;
    const mine = seq;
    try {
      const r = await ask(nextFiles, PAGE);
      if (mine !== seq) return;
      const had = new Set(files.map((f) => f.id)); // files move while you scroll: never one twice
      files = [...files, ...r.files.filter((f) => !had.has(f.id))];
      nextFiles = r.next ?? null;
      totalFiles = r.total ?? totalFiles;
      sortItems();
      drawItems();
      drawSelection();
    } catch {
      nextFiles = null; // offline: the list stays as it is until it is read again
    } finally {
      loadingMore = false;
    }
    if (mine === seq) moreIfNear();
  };
  const moreIfNear = () => {
    if (content.scrollTop + content.clientHeight > content.scrollHeight - 400) more();
  };

  /** Folders first, as in the system's explorer, in the order asked for; the files come sorted. */
  const sortItems = () => {
    const { key, dir } = nav.sort;
    const val = {
      name: (it) => it.name.toLowerCase(),
      modified,
      type: () => "",
      size: () => -1,
      folder: (it) => pathOf(it.parent_id ?? null).toLowerCase(),
    }[key];
    dirs.sort((a, b) => {
      const x = val(a), y = val(b);
      return (x < y ? -1 : x > y ? 1 : a.name.localeCompare(b.name)) * dir;
    });
    items = [...dirs, ...files];
  };

  // ---- drawing
  const draw = () => {
    drawTree();
    drawCrumbs();
    drawItems();
    drawSelection();
    for (const b of card.querySelectorAll("[data-view]")) b.setAttribute("aria-checked", String(b.dataset.view === nav.view));
    card.querySelector('[data-cmd="back"]').disabled = !history.length;
    card.querySelector('[data-cmd="up"]').disabled = nav.folder === null;
  };

  const drawTree = () => {
    const node = (f, depth) => {
      const kids = children(f ? f.id : null);
      const id = f ? f.id : "";
      const open = !f || nav.expanded.has(f.id);
      const here = (f ? f.id : null) === nav.folder && !nav.query;
      return `<li role="treeitem" aria-expanded="${kids.length ? open : ""}" aria-selected="${here}">
        <div class="ex-node${here ? " here" : ""}" data-folder="${id}" style="--depth:${depth}">
          <span class="ex-twisty" data-twisty="${id}">${kids.length ? (open ? "▾" : "▸") : ""}</span>
          <span class="ex-ico" data-folder-icon="${f ? "folder" : "root"}"></span><span class="ex-label">${esc(f ? f.name : L("files.root"))}</span>
        </div>
        ${kids.length && open ? `<ul role="group">${kids.map((k) => node(k, depth + 1)).join("")}</ul>` : ""}</li>`;
    };
    tree.innerHTML = node(null, 0);
    for (const s of tree.querySelectorAll("[data-folder-icon]")) s.append(folderIcon(s.parentElement.classList.contains("here")));
  };

  const drawCrumbs = () => {
    const parts = [{ id: "", name: L("files.root") }, ...chain(nav.folder).map((f) => ({ id: f.id, name: f.name }))];
    crumbs.innerHTML = nav.query
      ? `<span class="ex-crumb-search">${esc(L("files.search_results", { query: nav.query }))}</span>`
      : parts.map((p, i) => `${i ? `<span class="ex-crumb-sep">›</span>` : ""}<button type="button" class="ex-crumb" data-folder="${p.id}">${esc(p.name)}</button>`).join("");
  };

  const nameCell = (it) => `<span class="ex-ico" data-icon="${keyOf(it)}"></span><span class="ex-name" title="${esc(it.name)}">${esc(it.name)}</span>`;

  // A picture's own image is read only when its icon comes near the view.
  const pics = new IntersectionObserver(
    (entries) => {
      for (const e of entries) {
        if (!e.isIntersecting) continue;
        pics.unobserve(e.target);
        thumb(e.target, e.target.file);
      }
    },
    { root: content, rootMargin: "300px" }
  );

  const drawItems = () => {
    pics.disconnect();
    if (!items.length) {
      content.innerHTML = `<p class="ex-empty">${L(nav.query ? "files.none_match" : nav.folder === null ? "files.none" : "files.folder_empty")}</p>`;
      return;
    }
    const attrs = (it) => `data-key="${keyOf(it)}" draggable="true" class="ex-item${selected.has(keyOf(it)) ? " sel" : ""}" aria-selected="${selected.has(keyOf(it))}"`;
    if (nav.view === "details") {
      const cols = [
        ["name", L("common.name")],
        ["modified", L("files.col_modified")],
        ["type", L("files.col_type")],
        ["size", L("files.col_size")],
        ...(nav.query ? [["folder", L("files.col_folder")]] : []),
      ];
      const arrow = (k) => (nav.sort.key === k ? (nav.sort.dir > 0 ? " ▴" : " ▾") : "");
      content.innerHTML = `<table class="ex-details" role="grid"><thead><tr>${cols.map(([k, t]) => `<th data-sort="${k}" class="c-${k}" aria-sort="${nav.sort.key === k ? (nav.sort.dir > 0 ? "ascending" : "descending") : "none"}">${esc(t)}${arrow(k)}</th>`).join("")}</tr></thead>
        <tbody>${items.map((it) => `<tr ${attrs(it)}>
          <td class="c-name">${nameCell(it)}${!it.dir && it.tags.length ? `<span class="ex-tags">#${it.tags.map(esc).join(" #")}</span>` : ""}</td>
          <td class="c-modified">${when(modified(it))}</td>
          <td class="c-type">${esc(typeOf(it))}</td>
          <td class="c-size">${it.dir ? "" : size(it.size)}</td>
          ${nav.query ? `<td class="c-folder">${esc(pathOf(it.dir ? it.parent_id ?? null : it.folder_id ?? null))}</td>` : ""}
        </tr>`).join("")}</tbody></table>`;
    } else {
      content.innerHTML = `<ul class="ex-${nav.view}" role="listbox" aria-multiselectable="true">${items.map((it) => `<li ${attrs(it)} title="${esc(it.dir ? it.name : `${it.name}\n${typeOf(it)} · ${size(it.size)}${it.description ? `\n${it.description}` : ""}`)}">${nameCell(it)}</li>`).join("")}</ul>`;
    }
    for (const s of content.querySelectorAll("[data-icon]")) {
      const it = items.find((i) => keyOf(i) === s.dataset.icon);
      s.append(it.dir ? folderIcon() : fileIcon(it.name, it.kind));
      if (nav.view === "icons" && !it.dir && it.kind === "image" && !/\.(heic|heif|tiff?)$/i.test(it.name)) {
        s.file = it;
        pics.observe(s);
      }
    }
  };

  /** Show a picture's own image in place of its icon (Icons view). */
  const thumb = async (slot, file) => {
    const id = `${file.id}:${file.sha256}`;
    try {
      if (!thumbs.has(id)) thumbs.set(id, call("vfile_picture", { id: file.id }).then((p) => `data:${p.mime};base64,${p.data}`));
      const src = await thumbs.get(id);
      if (!slot.isConnected) return;
      const img = new Image();
      img.alt = "";
      img.src = src;
      slot.replaceChildren(img);
      slot.classList.add("thumb");
    } catch {
      thumbs.delete(id); // keep the icon
    }
  };

  // ---- selection and its commands
  const chosen = () => items.filter((it) => selected.has(keyOf(it)));
  const commandsFor = (sel) => {
    const one = sel.length === 1 ? sel[0] : null;
    const file = one && !one.dir ? one : null;
    return [
      one && ["open", L("common.open")],
      file && ["use", L("files.use"), L("files.use_title")],
      file && tabular(file.name) && ["database", L("files.create_db")],
      file && /\.heic$/i.test(file.name) && ["jpg", L("files.convert_jpg")],
      file && ["save", L("files.save_as")],
      one && ["rename", L("files.rename")],
      file && ["edit", L("files.edit_details")],
      sel.length && ["move", L("files.move_to")],
      sel.length && ["delete", L("common.delete")],
    ].filter(Boolean);
  };
  const drawSelection = () => {
    const sel = chosen();
    selBar.innerHTML = commandsFor(sel).map(([c, label, title]) => `<button type="button" data-cmd="${c}"${title ? ` title="${esc(title)}"` : ""}>${esc(label)}</button>`).join("");
    const parts = [L("files.items", { n: dirs.length + totalFiles })];
    if (sel.length) parts.push(L("files.selected", { n: sel.length }));
    const bytes = sel.filter((it) => !it.dir).reduce((n, f) => n + f.size, 0);
    if (bytes) parts.push(size(bytes));
    count.textContent = parts.join("   ");
    for (const el of content.querySelectorAll("[data-key]")) {
      const on = selected.has(el.dataset.key);
      el.classList.toggle("sel", on);
      el.setAttribute("aria-selected", String(on));
    }
  };
  const select = (key, e = {}) => {
    const keys = items.map(keyOf);
    cursor = key;
    if (e.shiftKey && anchor !== null && keys.includes(anchor)) {
      const [a, b] = [keys.indexOf(anchor), keys.indexOf(key)].sort((x, y) => x - y);
      if (!(e.ctrlKey || e.metaKey)) selected.clear();
      for (const k of keys.slice(a, b + 1)) selected.add(k);
    } else if (e.ctrlKey || e.metaKey) {
      selected.has(key) ? selected.delete(key) : selected.add(key);
      anchor = key;
    } else {
      selected = new Set([key]);
      anchor = key;
    }
    drawSelection();
  };

  const run = async (cmd, sel = chosen(), button = null) => {
    const one = sel.length === 1 ? sel[0] : null;
    try {
      switch (cmd) {
        case "close":
          return close(null);
        case "back":
          if (history.length) go(history.pop(), { push: false });
          return;
        case "up":
          if (nav.folder !== null) go(byId.get(nav.folder)?.parent_id ?? null);
          return;
        case "new-folder":
          return newFolder();
        case "add": {
          const r = await call("vfiles_add", { folder: nav.folder });
          const text = addedText(r);
          if (text) notify(text, r.failed.length > 0);
          return load();
        }
        case "import": {
          notify(L("files.importing"));
          const r = await call("vfiles_import_folder", { folder: nav.folder });
          if (r) report(r);
          return load();
        }
        case "open":
          if (one?.dir) return go(one.id);
          if (one) {
            await call("vfile_open_ui", { id: one.id });
            return load();
          }
          return;
        case "use":
          return close({ use: one });
        case "edit":
          return close({ edit: one });
        case "save": {
          const p = await call("vfile_export_ui", { id: one.id });
          if (p) notify(L("file.saved", { path: p }));
          return;
        }
        case "database":
          // The explorer stays open while the file is converted; the result has a card of its own.
          if (button) ((button.disabled = true), (button.textContent = L("files.create_db.working")));
          else notify(L("files.create_db.working"));
          return close({ result: await createDatabase(one), file: one });
        case "jpg": {
          if (button) ((button.disabled = true), (button.textContent = L("files.convert_jpg.working")));
          const r = await call("vfile_convert_heic", { id: one.id });
          notify(L("files.convert_jpg.done", { name: r.name }));
          return load();
        }
        case "rename":
          return rename(one);
        case "move":
          return moveMenu(sel, button);
        case "delete":
          return remove(sel);
      }
    } catch (e) {
      fail(e);
      if (button?.isConnected) drawSelection();
    }
  };

  const report = (r) => {
    const parts = [addedText(r)];
    if (r.skipped) parts.push(L("files.skipped", { n: r.skipped }));
    notify(parts.filter(Boolean).join(", ") || L("files.nothing_added"), r.failed.length > 0);
  };

  const remove = async (sel) => {
    const dirs = sel.filter((it) => it.dir);
    const text = sel.length === 1
      ? L(dirs.length ? "files.delete_folder_confirm" : "files.delete_confirm", { name: sel[0].name })
      : L(dirs.length ? "files.delete_many_folders_confirm" : "files.delete_many_confirm", { n: sel.length });
    if (!(await confirm(text))) return;
    for (const it of sel) await call(it.dir ? "vfolder_remove" : "vfile_remove", { id: it.id });
    selected.clear();
    load();
  };

  /** Move `files` and `folders` (ids) into `target` (null: the root). */
  const moveInto = async (target, { files = [], folders: dirs = [] }) => {
    if (target !== null) dirs = dirs.filter((d) => !below(d).has(target)); // never into itself
    files = files.filter((id) => items.find((it) => !it.dir && it.id === id)?.folder_id !== target || nav.query);
    if (!files.length && !dirs.length) return;
    const r = await call("vfiles_move", { files, folders: dirs, folder: target });
    if (r.failed.length) notify(L("files.move_failed", { list: r.failed.join("; ") }), true);
    else notify(L("files.moved", { n: files.length + dirs.length, folder: target === null ? L("files.root") : byId.get(target)?.name || "" }));
    selected.clear();
    load();
  };
  const idsOf = (sel) => ({ files: sel.filter((it) => !it.dir).map((it) => it.id), folders: sel.filter((it) => it.dir).map((it) => it.id) });

  // ---- new folder and renaming, in place
  const newFolder = async () => {
    const taken = new Set(children(nav.folder).map((f) => f.name.toLowerCase()));
    let name = L("files.new_folder_name");
    for (let n = 2; taken.has(name.toLowerCase()); n++) name = `${L("files.new_folder_name")} (${n})`;
    const f = await call("vfolder_create", { parent: nav.folder, name });
    if (nav.query) ((nav.query = ""), (filter.value = ""));
    selected = new Set([`d${f.id}`]);
    await load();
    rename(items.find((it) => it.dir && it.id === f.id));
  };

  const rename = (it) => {
    const el = it && content.querySelector(`[data-key="${keyOf(it)}"] .ex-name`);
    if (!el) return;
    finishRename(false);
    const input = document.createElement("input");
    input.className = "ex-rename";
    input.value = it.name;
    input.spellcheck = false;
    el.replaceWith(input);
    input.focus();
    // Select the name without its extension, as the system's explorer does.
    const dot = it.dir ? -1 : it.name.lastIndexOf(".");
    input.setSelectionRange(0, dot > 0 ? dot : it.name.length);
    input.addEventListener("blur", () => finishRename(true));
    for (const ev of ["mousedown", "click", "dblclick"]) input.addEventListener(ev, (e) => e.stopPropagation());
    renaming = { input, item: it };
  };
  const finishRename = async (save) => {
    if (!renaming) return;
    const { input, item } = renaming;
    renaming = null;
    const name = input.value.trim();
    if (save && name && name !== item.name) {
      try {
        if (item.dir) await call("vfolder_rename", { id: item.id, name });
        else await call("vfile_update", { id: item.id, name, description: item.description, tags: item.tags.join(", ") });
      } catch (e) {
        fail(e);
      }
    }
    await load();
    content.focus();
  };

  // ---- menus: right-click and "Move to"
  const closeMenu = () => {
    menu?.remove();
    menu = null;
  };
  const openMenu = (html, x, y, onPick) => {
    closeMenu();
    menu = document.createElement("div");
    menu.className = "ex-menu";
    menu.setAttribute("role", "menu");
    menu.innerHTML = html;
    root.append(menu);
    const box = root.getBoundingClientRect();
    const w = menu.offsetWidth, h = menu.offsetHeight;
    menu.style.left = `${Math.max(4, Math.min(x - box.left, box.width - w - 4))}px`;
    menu.style.top = `${Math.max(4, Math.min(y - box.top + root.scrollTop, root.scrollTop + box.height - h - 4))}px`;
    menu.addEventListener("click", (e) => {
      e.stopPropagation(); // the card's own handler must not run the command again
      const b = e.target.closest("button:not(:disabled)");
      if (!b) return;
      closeMenu();
      onPick(b);
    });
    menu.querySelector("button:not(:disabled)")?.focus();
  };
  const contextMenu = (e) => {
    const sel = chosen();
    const where = [
      ["new-folder", L("files.new_folder")],
      ["add", L("files.add")],
      ["import", L("files.import_folder")],
    ];
    const cmds = sel.length ? commandsFor(sel) : where;
    const views = sel.length ? "" : `<hr>${VIEWS.map((v) => `<button type="button" role="menuitemradio" aria-checked="${nav.view === v}" data-view="${v}">${icon(v)}${esc(L(`files.view_${v}`))}</button>`).join("")}`;
    openMenu(cmds.map(([c, label]) => `<button type="button" role="menuitem" data-cmd="${c}"${c === "delete" ? ' class="danger"' : ""}>${esc(label)}</button>`).join("") + views, e.clientX, e.clientY, (b) => {
      if (b.dataset.view) return setView(b.dataset.view);
      // "Move to" opens where the menu was.
      run(b.dataset.cmd, sel, b.dataset.cmd === "move" ? { getBoundingClientRect: () => ({ left: e.clientX, bottom: e.clientY }) } : null);
    });
  };
  const moveMenu = (sel, button) => {
    const { folders: dirs } = idsOf(sel);
    const banned = new Set(dirs.flatMap((d) => [...below(d)]));
    const rows = [];
    const walk = (parent, depth) => {
      for (const f of children(parent)) {
        if (banned.has(f.id)) continue;
        rows.push(`<button type="button" role="menuitem" data-to="${f.id}" style="--depth:${depth}"><span class="ex-ico" data-folder-icon></span>${esc(f.name)}</button>`);
        walk(f.id, depth + 1);
      }
    };
    walk(null, 1);
    const r = (button?.getBoundingClientRect?.() || content.getBoundingClientRect());
    openMenu(`<p class="ex-menu-title">${esc(L("files.move_to_title", { n: sel.length }))}</p>
      <button type="button" role="menuitem" data-to="" style="--depth:0"><span class="ex-ico" data-folder-icon></span>${esc(L("files.root"))}</button>${rows.join("")}`,
      r.left, r.bottom + 4, (b) => moveInto(b.dataset.to === "" ? null : Number(b.dataset.to), idsOf(sel)).catch(fail));
    menu.classList.add("ex-move");
    for (const s of menu.querySelectorAll("[data-folder-icon]")) s.append(folderIcon());
  };

  const setView = (v) => {
    nav.view = v;
    remember("tk-files-view", v);
    draw();
  };

  // ---- events
  card.addEventListener("click", (e) => {
    if (menu && !menu.contains(e.target)) closeMenu();
    const b = e.target.closest("button[data-cmd]");
    if (b) return run(b.dataset.cmd, chosen(), b);
    const v = e.target.closest("[data-view]");
    if (v) return setView(v.dataset.view);
    const crumb = e.target.closest(".ex-crumb");
    if (crumb) return go(crumb.dataset.folder ? Number(crumb.dataset.folder) : null);
    const twisty = e.target.closest("[data-twisty]");
    if (twisty && twisty.dataset.twisty) {
      const id = Number(twisty.dataset.twisty);
      nav.expanded.has(id) ? nav.expanded.delete(id) : nav.expanded.add(id);
      return drawTree();
    }
    const node = e.target.closest(".ex-node");
    if (node) return go(node.dataset.folder ? Number(node.dataset.folder) : null);
    const th = e.target.closest("th[data-sort]");
    if (th) {
      const k = th.dataset.sort;
      nav.sort = { key: k, dir: nav.sort.key === k ? -nav.sort.dir : 1 };
      files = []; // from the top again, in the new order
      content.scrollTop = 0;
      return load();
    }
  }, { signal });
  content.addEventListener("scroll", moreIfNear, { signal, passive: true });
  content.addEventListener("mousedown", (e) => {
    if (e.button === 1) return;
    const el = e.target.closest("[data-key]");
    if (!el) {
      if (e.button === 0 && !(e.ctrlKey || e.metaKey)) ((selected = new Set()), drawSelection());
      return;
    }
    // Right-click or a drag on a selected item keeps the selection.
    if (selected.has(el.dataset.key) && (e.button === 2 || !(e.ctrlKey || e.metaKey || e.shiftKey))) return;
    select(el.dataset.key, e);
  });
  content.addEventListener("click", (e) => {
    // A plain click on one of several selected items selects only it.
    const el = e.target.closest("[data-key]");
    if (el && selected.size > 1 && !(e.ctrlKey || e.metaKey || e.shiftKey)) select(el.dataset.key);
  });
  content.addEventListener("dblclick", (e) => {
    const el = e.target.closest("[data-key]");
    if (!el) return;
    const it = items.find((i) => keyOf(i) === el.dataset.key);
    run("open", [it]);
  });
  content.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    contextMenu(e);
  });
  content.addEventListener("keydown", (e) => {
    if (e.target !== content) return;
    const keys = items.map(keyOf);
    const at = keys.indexOf(cursor);
    const mod = e.ctrlKey || e.metaKey;
    if (e.key === "Delete" && selected.size) run("delete");
    else if (e.key === "F2" && selected.size === 1) run("rename");
    else if (e.key === "Backspace" || (e.altKey && e.key === "ArrowUp")) run("up");
    else if (e.altKey && e.key === "ArrowLeft") run("back");
    else if (mod && e.key.toLowerCase() === "a") ((selected = new Set(keys)), drawSelection());
    else if (["ArrowDown", "ArrowRight", "ArrowUp", "ArrowLeft", "Home", "End"].includes(e.key) && keys.length) {
      const step = e.key === "ArrowDown" || e.key === "ArrowRight" ? 1 : -1;
      const next = e.key === "Home" ? 0 : e.key === "End" ? keys.length - 1 : at < 0 ? 0 : Math.max(0, Math.min(keys.length - 1, at + step));
      select(keys[next], { shiftKey: e.shiftKey });
      content.querySelector(`[data-key="${keys[next]}"]`)?.scrollIntoView({ block: "nearest" });
    } else if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
      const r = (content.querySelector(".sel") || content).getBoundingClientRect();
      contextMenu({ clientX: r.left + 24, clientY: r.top + r.height / 2 });
    } else return;
    e.preventDefault();
  });

  let timer;
  filter.addEventListener("input", () => {
    nav.query = filter.value.trim();
    clearTimeout(timer);
    timer = setTimeout(() => ((selected = new Set()), (files = []), (content.scrollTop = 0), load()), 150);
  });

  // ---- dragging: items onto folders to move them; files and folders from the computer to store them
  content.addEventListener("dragstart", (e) => {
    const el = e.target.closest("[data-key]");
    if (!el) return;
    if (!selected.has(el.dataset.key)) select(el.dataset.key);
    const sel = chosen();
    e.dataTransfer.setData(DRAG_TYPE, JSON.stringify(idsOf(sel)));
    e.dataTransfer.effectAllowed = "move";
  });
  /** The folder under the pointer: a folder item, a tree node, a crumb, or the open folder itself. undefined when none takes drops. */
  const dropTarget = (e) => {
    const el = e.target.closest?.("[data-key^='d'], .ex-node, .ex-crumb");
    if (el?.dataset.key) return { el, id: Number(el.dataset.key.slice(1)) };
    if (el) return { el, id: el.dataset.folder ? Number(el.dataset.folder) : null };
    if (content.contains(e.target) && !nav.query) return { el: content, id: nav.folder };
    return undefined;
  };
  const types = (e) => [...(e.dataTransfer?.types || [])];
  let lit = null;
  const light = (el) => {
    if (lit === el) return;
    lit?.classList.remove("drop-on");
    lit = el;
    lit?.classList.add("drop-on");
  };
  card.addEventListener("dragover", (e) => {
    const t = types(e);
    if (!t.includes(DRAG_TYPE) && !t.includes("Files")) return;
    e.stopPropagation(); // the page refuses files dropped outside the message box
    const target = dropTarget(e);
    if (!target) {
      e.dataTransfer.dropEffect = "none";
      e.preventDefault();
      return light(null);
    }
    e.preventDefault();
    e.dataTransfer.dropEffect = t.includes(DRAG_TYPE) ? "move" : "copy";
    light(target.el);
  }, { signal });
  card.addEventListener("dragleave", (e) => {
    if (!card.contains(e.relatedTarget)) light(null);
  }, { signal });
  card.addEventListener("dragend", () => light(null), { signal });
  card.addEventListener("drop", (e) => {
    const t = types(e);
    if (!t.includes(DRAG_TYPE) && !t.includes("Files")) return;
    e.preventDefault();
    e.stopPropagation();
    light(null);
    const target = dropTarget(e);
    if (!target) return;
    if (t.includes(DRAG_TYPE)) {
      try {
        moveInto(target.id, JSON.parse(e.dataTransfer.getData(DRAG_TYPE))).catch(fail);
      } catch (err) {
        fail(err);
      }
      return;
    }
    // The entries must be taken while the drop event lasts.
    const entries = [...e.dataTransfer.items].map((i) => i.webkitGetAsEntry?.()).filter(Boolean);
    storeDropped(entries, target.id).catch(fail);
  }, { signal });

  /** Store files and folders dragged in from the computer in `folder`, folders as folders. */
  const storeDropped = async (entries, folder) => {
    let limit = Infinity;
    try {
      limit = (await call("get_settings")).max_upload_mb * 1048576;
    } catch {
      // The backend checks the size anyway.
    }
    const r = { added: 0, duplicates: 0, skipped: 0, failed: [] };
    const fileOf = (entry) => new Promise((ok, fail) => entry.file(ok, fail));
    const entriesOf = async (dir) => {
      const reader = dir.createReader();
      const all = [];
      for (;;) {
        const batch = await new Promise((ok, fail) => reader.readEntries(ok, fail));
        if (!batch.length) return all;
        all.push(...batch);
      }
    };
    const put = async (entry, into) => {
      if (entry.name.startsWith(".")) return;
      try {
        if (entry.isDirectory) {
          const { id } = await call("vfolder_create", { parent: into, name: entry.name }).catch(async (err) => {
            // Already there: store into the folder of that name.
            await load();
            const same = children(into).find((f) => f.name.toLowerCase() === entry.name.toLowerCase());
            if (!same) throw err;
            return same;
          });
          for (const child of await entriesOf(entry)) await put(child, id);
          return;
        }
        if (isZip(entry)) {
          const z = await storeZip(await fileOf(entry), into);
          r.added += z.added;
          r.duplicates += z.duplicates;
          r.skipped += z.skipped;
          r.failed.push(...z.failed.map((f) => `${entry.name}/${f}`));
          return;
        }
        if (!UPLOADABLE.test(entry.name) && !RAW_EXT.test(entry.name)) return void r.skipped++;
        const file = await fileOf(entry);
        const cap = uploadCap(file, limit); // a picture over the limit is made smaller
        if (file.size > cap) throw L("files.too_large", { mb: Math.round((cap / 1048576) * 10) / 10 });
        const bytes = new Uint8Array(await file.arrayBuffer());
        const { added } = await callBytes("vfile_drop", bytes, {
          "x-name": encodeURIComponent(file.name),
          "x-modified": String(file.lastModified || ""),
          ...(into === null ? {} : { "x-folder": String(into) }),
        });
        added ? r.added++ : r.duplicates++;
      } catch (err) {
        r.failed.push(`${entry.name}: ${errText(err)}`);
      }
    };
    const pictures = entries.filter((e) => e.isFile && isPicture({ name: e.name })).length;
    notify(L(pictures > 1 ? "files.processing_images" : pictures ? "files.processing_image" : "files.importing"));
    clearTimeout(noteTimer); // it stays until the report below replaces it
    // The fire shows over the files while they are stored (a large photo takes a while to make smaller).
    fire.classList.add("on");
    try {
      for (const entry of entries) await put(entry, folder);
    } finally {
      fire.classList.remove("on");
    }
    report(r);
    if (root.isConnected) load();
  };

  // Files dropped on the message box while the explorer is open show up in it.
  window.addEventListener("tk-files-dropped", () => load(), { signal });

  for (const f of chain(nav.folder)) nav.expanded.add(f.id);
  load();
  content.focus();
  return {
    onEnter: () => {
      if (renaming) return void finishRename(true);
      if (document.activeElement === filter) return;
      if (menu) return void menu.querySelector("button:focus")?.click();
      if (selected.size === 1) run("open");
    },
    onEscape: () => {
      if (renaming) return void finishRename(false);
      if (menu) return closeMenu();
      if (nav.query && document.activeElement === filter) {
        nav.query = filter.value = "";
        return load();
      }
      close(null);
    },
  };
}
