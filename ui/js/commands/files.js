// /files.

import { call, callBytes } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { esc, setInput } from "../core/util.js";
import { input } from "../core/dom.js";
import { formCard, infoCard, showOverlay } from "../overlays.js";
import { front } from "../stage/tasks.js";
import { submit } from "../agent.js";
import { cmdClear } from "./conversation.js";
import { useFile } from "../composer/attachments.js";
import { buildExplorer, size } from "./file-explorer.js";

/** What became of files the person added (`vfiles_add`, a drop): "2 added, 1 failed: …". */
export function addedText(r) {
  const parts = [];
  if (r.added) parts.push(L("files.added", { n: r.added }));
  if (r.duplicates) parts.push(L("files.duplicates", { n: r.duplicates }));
  if (r.failed.length) parts.push(L("files.failed", { n: r.failed.length, list: r.failed.join("; ") }));
  return parts.join(", ");
}

/** A zip file is unpacked into a folder rather than stored as it is. */
export const isZip = (file) => /\.zip$/i.test(file.name);

/** Larger zips are not read. */
const MAX_ZIP = 1024 * 1048576;

/** Unpack a dropped zip into a folder named after it in `folder` (null: the root); says what `vfiles_import_folder` says. */
export async function storeZip(file, folder = null) {
  if (file.size > MAX_ZIP) throw L("files.too_large", { mb: MAX_ZIP / 1048576 });
  return callBytes("vfile_drop_zip", new Uint8Array(await file.arrayBuffer()), {
    "x-name": encodeURIComponent(file.name),
    ...(folder === null ? {} : { "x-folder": String(folder) }),
  });
}

/** CSV and Excel files can become a SQLite database ("Create database"). */
export const tabular = (name) => /\.(csv|xlsx?|xlsm)$/i.test(name);

/**
 * Put a stored CSV or Excel file's data in `<name>.sqlite`, added to the SQLite connector.
 * `{ exists, name, suggestion }` when that database is already there and `replace` is not set;
 * otherwise the heading and text that say how it went.
 */
export async function createDatabase(file, name, replace = false) {
  try {
    const r = await call("vfile_create_database", { id: file.id, name, replace });
    if (r.exists) return r;
    const tables = r.tables.map((t) => L("files.create_db.table", { table: t.name, rows: t.rows })).join(", ");
    return {
      database: r.name,
      heading: L("files.create_db.done"),
      html: `<p>${esc(L("files.create_db.created", { name: r.name, file: file.name }))} ${esc(L("files.create_db.tables", { tables }))}</p>
        <p>${esc(L("files.create_db.hint", { name: r.name }))}</p>`,
    };
  } catch (e) {
    return {
      heading: L("files.create_db.failed_heading"),
      html: `<p>${esc(L("files.create_db.failed", { file: file.name, error: errText(e) }))}</p>`,
    };
  }
}

/** Say how "Create database" went. A created database's card offers to build a dashboard for it; true when that was picked. */
async function showResult(result) {
  if (!result.database) return (await infoCard(result.heading, result.html), false);
  const choice = await showOverlay("info", (card, close) => {
    card.innerHTML = `<h2>${esc(result.heading)}</h2>${result.html}
      <div class="actions"><a href="#" class="action-link">${esc(L("files.create_db.dashboard"))}</a>
      <button type="button" class="primary">${L("common.close")}</button></div>`;
    card.querySelector(".action-link").addEventListener("click", (e) => {
      e.preventDefault();
      close("dashboard");
    });
    const btn = card.querySelector("button");
    btn.addEventListener("click", () => close(null));
    btn.focus();
    return { onEnter: () => close(null) };
  });
  if (choice !== "dashboard") return false;
  // Close the open app and ask for a new one that shows the database.
  if (front.busy) return (flash(L("msg.still_working_short"), true), false);
  if (!front.fresh) await cmdClear();
  setInput(L("files.create_db.dashboard_prompt", { name: result.database }));
  await submit();
  return true;
}

/** The database `taken.name` already exists: replace it, pick another name (asked again while that one is taken too) or cancel. The outcome, or null. */
async function resolveTaken(file, taken) {
  for (;;) {
    const choice = await showOverlay("info", (card, close) => {
      card.innerHTML = `<h2>${esc(L("files.create_db.exists_heading"))}</h2>
        <p>${esc(L("files.create_db.exists", { name: taken.name }))}</p>
        <div class="actions"><button type="button" data-c="cancel">${L("common.cancel")}</button>
        <button type="button" data-c="rename">${L("files.create_db.rename")}</button>
        <button type="button" class="primary" data-c="replace">${L("files.create_db.replace")}</button></div>`;
      card.querySelector(".actions").addEventListener("click", (e) => {
        const c = e.target.closest("button")?.dataset.c;
        if (c) close(c === "cancel" ? null : c);
      });
      card.querySelector('[data-c="rename"]').focus();
    });
    if (choice === "replace") return createDatabase(file, taken.name, true);
    if (choice !== "rename") return null;
    const values = await formCard({
      heading: L("files.create_db.rename_heading"),
      sub: file.name,
      note: L("files.create_db.rename_note"),
      fields: [{ name: "name", label: L("common.name"), value: taken.suggestion }],
      submitLabel: L("files.create_db"),
    });
    if (!values) return null;
    const r = await createDatabase(file, values.name || taken.suggestion);
    if (!r.exists) return r;
    taken = r;
  }
}

/** Any other file was dropped (and stored): show its name to change, keep it as it is, or cancel the drop (`added`: this drop stored it). */
export async function askName(file) {
  const choice = await showOverlay("info", (card, close) => {
    card.innerHTML = `<h2>${esc(L("files.dropped_heading"))}</h2>
      <p>${esc(L(file.added ? "files.dropped" : "files.dropped_duplicate", { name: file.name }))}</p>
      <p>${esc(L("files.dropped_use"))}</p>
      <label>${esc(L("common.name"))}<input class="text" type="text" spellcheck="false" autocomplete="off"></label>
      <div class="actions"><button type="button" data-c="cancel">${L("common.cancel")}</button>
      <button type="button" class="primary" data-c="save">${L("common.save")}</button></div>`;
    const name = card.querySelector("input");
    name.value = file.name;
    const pick = (c) => close(c === "save" ? { name: name.value.trim() } : { cancel: true });
    card.querySelector(".actions").addEventListener("click", (e) => {
      const c = e.target.closest("button")?.dataset.c;
      if (c) pick(c);
    });
    name.focus();
    name.select();
    return { onEnter: () => pick("save") };
  });
  try {
    if (choice?.cancel) {
      if (!file.added) return; // stored before this drop: leave it
      await call("vfile_remove", { id: file.id });
      flash(L("files.not_kept", { name: file.name }));
    } else if (choice?.name && choice.name !== file.name) {
      await call("vfile_update", { id: file.id, name: choice.name, description: file.description, tags: file.tags.join(", ") });
    } else {
      return;
    }
    window.dispatchEvent(new Event("tk-files-dropped"));
  } catch (e) {
    flash(errText(e), true);
  }
}

/** /files: the files kept in the database, in folders, as in the system's file explorer (file-explorer.js); the cards some of its actions need come between visits. */
export async function cmdFiles() {
  for (;;) {
    const action = await showOverlay("settings", buildExplorer);
    if (action?.use) {
      // The file goes on the message box as a chip, as when picked from the hamburger menu.
      await useFile(action.use).catch((e) => flash(errText(e), true));
      input.focus();
      return;
    }
    if (action?.result) {
      const result = action.result.exists ? await resolveTaken(action.file, action.result) : action.result;
      if (result && (await showResult(result))) return;
      continue;
    }
    if (!action?.edit) return;
    const f = action.edit;
    const values = await formCard({
      heading: L("files.edit"),
      sub: `${f.mime} · ${size(f.size)}`,
      note: L("files.edit.note"),
      fields: [
        { name: "name", label: L("common.name"), value: f.name },
        { name: "description", label: L("files.description"), value: f.description },
        { name: "tags", label: L("files.tags"), value: f.tags.join(", ") },
      ],
      submitLabel: L("common.save"),
    });
    if (!values) continue;
    try {
      await call("vfile_update", { id: f.id, ...values });
    } catch (e) {
      flash(errText(e), true);
    }
  }
}
