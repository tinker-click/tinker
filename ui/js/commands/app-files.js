// Saving, exporting, importing and opening apps (/save-app, /app-export-to-html, /import-app, …).

import { call, status } from "../core/api.js";
import { L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { ago } from "../core/util.js";
import { front } from "../stage/tasks.js";
import { closeBrowser } from "../stage/browser.js";
import { formCard, picker } from "../overlays.js";
import { cmdClear } from "./conversation.js";
import { unlockIfNeeded } from "./security.js";
import { confirmEmail, startTurn } from "../agent.js";
import { refreshStatus } from "../status.js";
import { windowsOf } from "../widgets/split.js";

/** Save whatever is on screen (normally an app) to an HTML file. */
/** What is on screen, in the shape the save commands expect (or null). */
export function currentScreen() {
  const t = front;
  if (t.browserUrl) return { kind: "url", url: t.browserUrl };
  if (t.widget && t.widgetId) return { kind: "widget", id: t.widgetId, title: t.widgetTitle };
  if (!t.answer.hidden && t.answerText && !t.choiceId) return { kind: "text", text: t.answerText };
  return null;
}

export async function cmdSaveApp() {
  const screen = currentScreen();
  if (!screen) return flash(L("msg.nothing_to_save"), true);
  const path = await call("save_app", { task: front.id, screen });
  if (path) flash(L("file.saved", { path }));
}

/** /export-all: save a copy of the complete database. */
export async function cmdExportAll() {
  const path = await call("export_all");
  if (path) flash(L("file.db_exported", { path }));
}

/** /app-export-to-html: tick library apps and save them, requests included: one to an HTML file, several to a zip of them. */
export async function cmdExportApp() {
  const apps = await call("list_app_briefs");
  if (!apps.length) return flash(L("msg.library_empty"), true);
  const ids = await picker({
    heading: L("file.export_apps"),
    sub: L("count.apps", { n: apps.length }),
    filter: true,
    multi: true,
    submitLabel: L("file.export_selected"),
    items: apps.map((a) => ({
      value: a.id,
      label: a.title,
      detail: `${a.prompt.split(" → ")[0]} · ${ago(a.last_used_at)}`,
    })),
  });
  if (!ids?.length) return;
  const path = ids.length === 1 ? await call("export_app", { id: ids[0] }) : await call("export_apps_zip", { ids });
  if (path) flash(L(ids.length === 1 ? "file.exported" : "file.exported_apps", { path, n: ids.length }));
}

/** App > Export gallery… (administrators): save every public app in the gallery to one zip, as Export apps writes them. */
export async function cmdExportGallery() {
  flash(L("file.exporting_gallery"));
  const r = await call("export_gallery_zip");
  if (r) flash(L("file.exported_gallery", { path: r.path, n: r.n }));
}

/** /import-apps: add every app in a zip (as Export apps writes one) to the library. */
export async function cmdImportApps() {
  const r = await call("import_apps_zip");
  if (!r) return;
  let msg = L("file.imported_apps", { n: r.added });
  if (r.present) msg += ` ${L("file.apps_present", { n: r.present })}`;
  if (r.skipped) msg += ` ${L("file.apps_skipped", { n: r.skipped })}`;
  flash(msg, !r.added && !r.present);
}

/** /import-app: pick an HTML file, give it a keyword, and add it to the library. */
export async function cmdImportApp() {
  const picked = await call("import_app_pick");
  if (!picked) return;
  let keyword = picked.prompt;
  if (!keyword) {
    // No request embedded in the file (not exported by TenKts): ask for one.
    const form = await formCard({
      heading: L("file.import_app"),
      sub: picked.title,
      note: L("file.import_note"),
      fields: [{ name: "keyword", label: L("file.keyword"), placeholder: L("file.keyword.placeholder") }],
      submitLabel: L("file.import"),
    });
    if (!form) return;
    keyword = form.keyword;
    if (!keyword) return flash(L("file.enter_keyword"), true);
  }
  const title = await call("import_app_save", { path: picked.path, keyword });
  flash(L("file.imported", { title }));
}

/** /import-local-db: add everything from another TenKts SQLite file to the library. */
export async function cmdImportLocalDb() {
  if (front.busy) return flash(L("msg.still_working_short"), true);
  const r = await call("import_local_db");
  if (!r) return;
  await unlockIfNeeded();
  const parts = [
    L("count.apps", { n: r.apps }),
    L("count.versions", { n: r.versions }),
    L("count.prompts", { n: r.prompts }),
    L("count.turns", { n: r.turns }),
    L("count.files", { n: r.files }),
  ];
  let msg = L("file.import_remote", { parts: parts.join(", ") });
  if (r.connectors) msg += ` ${L("file.connectors_copied", { count: L("count.connectors", { n: r.connectors }) })}`;
  else if (r.connectors_skipped) msg += ` ${L("file.connectors_skipped")}`;
  flash(msg);
}

/** /import-all: replace the complete database with one saved by /export-all. */
export async function cmdImportAll() {
  if (front.busy) return flash(L("msg.still_working_short"), true);
  if (!(await confirm(L("file.import_all_confirm")))) return;
  const path = await call("import_all");
  if (path) {
    await unlockIfNeeded();
    flash(L("file.db_imported", { path }));
  }
}

/** /export-answer: save whatever is on screen as a standalone HTML page. */
export async function cmdExportAnswer() {
  const screen = currentScreen();
  if (!screen) return flash(L("msg.nothing_to_export"), true);
  const path = await call("export_answer", { task: front.id, screen });
  if (path) flash(L("file.exported", { path }));
}

/** Open an app file: it joins the library and appears as a fresh conversation. */
export async function cmdOpenApp() {
  const t = front;
  if (t.busy) return flash(L("msg.still_working_short"), true);
  const opened = await call("open_app", { task: t.id });
  if (!opened) return;
  closeBrowser(t);
  t.firstPrompt = opened.prompt;
  t.fresh = false;
}

/** Put what is on screen into the library, no file involved. */
export async function cmdSaveToCache() {
  const screen = currentScreen();
  if (!screen) return flash(L("msg.nothing_to_save"), true);
  const r = await call("save_to_cache", { task: front.id, screen });
  flash(L(r.added ? "file.cache_saved" : "file.cache_present", { title: r.title }));
}

/** Show a saved app as a fresh conversation. */
export async function openCached(id) {
  const into = keptWindow(front);
  if (into == null) return openFresh("open_from_cache", { id });
  await openInWindow("open_from_cache", { id, window: into });
}

/** On a screen with several windows, the selected one's number: an app picked goes there and the other windows stay. Otherwise null. */
export function keptWindow(t) {
  const wins = windowsOf(t);
  return wins.length > 1 ? Math.max(0, wins.indexOf(t.selected)) : null;
}

/** Show something saved (`command` puts it on screen) in window `args.window`, leaving the other windows as they are. */
async function openInWindow(command, args) {
  const t = front;
  if (t.busy) return flash(L("msg.still_working_short"), true);
  const opened = await call(command, { task: t.id, ...args });
  closeBrowser(t);
  if (args.window === 0) t.firstPrompt = opened.prompt || opened.title; // a fresh conversation about the new app
  t.fresh = false;
}

/** Show something saved (`command` puts it on screen) as a fresh conversation on the front task. */
export async function openFresh(command, args) {
  const t = front;
  if (t.busy) return flash(L("msg.still_working_short"), true);
  if (!t.fresh) await cmdClear(); // end the open conversation first
  const opened = await call(command, { task: t.id, ...args });
  closeBrowser(t);
  t.firstPrompt = opened.prompt || opened.title;
  t.fresh = false;
}

/** Waiting for a widget's snapshot, by request id (answered in widgets/bridge.js). */
export const snapshotWaiters = new Map();

let snapshotSeq = 0;

/** The app on screen as it looks now, as a page without scripts; null when the app cannot take it. */
export async function snapshotWidget(t) {
  const frame = t.widget;
  if (!frame?.contentWindow) return null;
  // An app rendered a moment ago may still be loading: its runtime answers once it has.
  if (!frame.classList.contains("ready")) {
    await new Promise((resolve) => {
      frame.addEventListener("load", resolve, { once: true });
      setTimeout(resolve, 10000);
    });
  }
  return new Promise((resolve) => {
    const id = ++snapshotSeq;
    const done = (html) => (clearTimeout(timer), snapshotWaiters.delete(id), resolve(html));
    const timer = setTimeout(() => done(null), 5000);
    snapshotWaiters.set(id, done);
    frame.contentWindow.postMessage({ __tenkts: "snapshot", id }, "*");
  });
}

/** /export-to-pdf: print what is on screen, as it looks now, to a PDF file. */
export async function cmdExportToPdf() {
  const t = front;
  const screen = currentScreen();
  if (!screen) return flash(L("msg.nothing_to_export"), true);
  const html = screen.kind === "widget" ? await snapshotWidget(t) : null;
  const path = await call("export_pdf", { task: t.id, screen, html });
  if (path) flash(L("file.exported", { path }));
}

/** /export-as-widget and App > Export to desktop widget: the app on screen, in a small window of its own on the desktop. */
export async function cmdExportToWidget() {
  if (!(front.widget && front.widgetId)) return flash(L("msg.open_app_first"), true);
  await call("desktop_widget_add", { task: front.id });
  flash(L("deskwidget.added"));
}

/** /export-to-powerpoint: the model turns the open app into a PowerPoint deck and offers it for saving. */
export async function cmdExportToPowerpoint() {
  const t = front;
  const screen = currentScreen();
  if (!screen) return flash(L("msg.nothing_to_export"), true);
  if (t.busy) return flash(L("msg.still_working_short"), true);
  await refreshStatus();
  if (status.unconfirmed) return confirmEmail();
  if (!status.ready) return flash(L("msg.connect_first"), true);
  await startTurn(
    t,
    "Export the app that is on screen to a PowerPoint presentation. Call create_presentation once: " +
      "a title slide with the app's name, a slide on what it does and who it is for, one slide per main " +
      "feature or screen, and a closing slide with how to use it. Use the app's own colors and real " +
      "content or sample data, not placeholders. Then call vfile_export so I can save the .pptx. " +
      "Do not change the app on screen."
  );
}
