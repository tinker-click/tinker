// Windows and saved layouts: /layout, /close-window and showing a library app in a window.

import { call } from "../core/api.js";
import { caption } from "../core/dom.js";
import { L } from "../core/i18n.js";
import { flash, setCaption } from "../stage/layout.js";
import { esc } from "../core/util.js";
import { createTask, front, multitask, switchTo } from "../stage/tasks.js";
import { formCard, picker } from "../overlays.js";
import { UNDO_MS } from "./my-apps.js";
import { currentScreen, openCached, openFresh } from "./app-files.js";
import { cmdLayouts } from "./layouts-card.js";

// A layout is a snapshot of the whole screen (every window, the ones opened
// with /w too, and the sizes) kept as a file, to reopen or to share.

/** /layout [save|open|export|import|delete] [name]; with no verb, or no name, the Layouts card. */
export async function cmdLayout(arg) {
  const [, verb = "", rest = ""] = /^(\S*)\s*(.*)$/.exec((arg || "").trim());
  const name = rest.trim();
  switch (verb.toLowerCase()) {
    case "save":
      return void (await saveLayout(name));
    case "open":
      return name ? openLayout(name) : cmdLayouts();
    case "export":
      return name ? exportLayout(name) : cmdLayouts();
    case "import":
      return importLayout();
    case "delete":
    case "remove":
      return name ? deleteLayout(name) : cmdLayouts();
    case "":
      return cmdLayouts();
    default:
      return openLayout(arg.trim()); // "/layout Work" opens Work
  }
}

/**
 * The screen on show when it can be saved as a layout (an app with windows beside it): its task, the screen,
 * how many windows and a name to suggest. Null otherwise.
 */
export function currentLayout() {
  const t = front;
  const screen = currentScreen();
  if (!t.extras.length || screen?.kind !== "widget") return null;
  const titles = [t.widgetTitle, ...t.extras.map((f) => f.title)].filter(Boolean);
  return { task: t.id, screen, windows: t.extras.length + 1, name: titles.join(" + ").slice(0, 60) };
}

/** Save what is on screen as a layout. Returns true when it was saved. */
async function saveLayout(name) {
  const now = currentLayout();
  if (!now) return (flash(L("layout.need_two"), true), false);
  if (!name) {
    const form = await formCard({
      heading: L("layout.save_heading"),
      sub: L("layout.count_windows", { n: now.windows }),
      fields: [{ name: "name", label: L("layout.name"), value: now.name }],
    });
    name = form?.name;
    if (!name) return false;
  }
  const save = (onConflict) => call("layout_save", { task: now.task, screen: now.screen, name, onConflict });
  let saved = await save("ask");
  if (saved == null) {
    // Never overwrite silently: the name is taken.
    const how = await picker({
      heading: L("layout.exists", { name }),
      items: [
        { value: "replace", label: L("layout.replace"), detail: L("layout.replace.detail") },
        { value: "keep_both", label: L("layout.keep_both"), detail: L("layout.keep_both.detail") },
      ],
    });
    if (!how) return false;
    saved = await save(how);
  }
  flash(L("layout.saved", { name: saved }));
  return true;
}

/** Make way for a layout: a hand-built screen is never lost on the way. False when the user backed out. */
async function makeWay() {
  if (multitask() && !front.fresh) {
    switchTo(createTask()); // the screen on show stays as it is, set aside
  } else if (!front.busy && (await call("layout_unsaved_tiles", { task: front.id }))) {
    const choice = await picker({
      heading: L("layout.unsaved"),
      sub: L("layout.unsaved.detail"),
      items: [
        { value: "save", label: L("layout.save_first") },
        { value: "open", label: L("layout.open_anyway") },
      ],
    });
    if (!choice || (choice === "save" && !(await saveLayout("")))) return false;
  }
  return true;
}

/** Open a saved layout. */
export async function openLayout(name) {
  if (await makeWay()) await openFresh("layout_open", { name });
}

/** Open a layout drawn in the Layouts card: its windows, empty. */
export async function openDesign(tree) {
  if (await makeWay()) await openFresh("layout_open_design", { tree });
}

async function exportLayout(name) {
  const path = await call("layout_export", { name });
  if (path) flash(L("file.saved", { path }));
}

async function importLayout() {
  const added = await call("layout_import");
  if (!added) return;
  flash(L(added.renamed ? "layout.imported_as" : "layout.imported", { name: added.name }));
}

/** Delete a layout; Undo in the caption puts it back for a while. */
async function deleteLayout(name) {
  offerUndo(name, await call("layout_delete", { name }));
}

/** "Deleted name" in the caption, with an Undo that puts the layout (its file `text`) back for a while. */
export function offerUndo(name, text) {
  const t = front;
  clearTimeout(t.flashTimer);
  setCaption(t, { html: `${esc(L("layout.deleted", { name }))} <button type="button" class="undo-layout">${L("common.undo")}</button>` });
  t.undoLayout = text;
  t.flashTimer = setTimeout(() => {
    t.undoLayout = null;
    if (!t.busy) setCaption(t);
  }, UNDO_MS);
}

caption.addEventListener("click", async (e) => {
  if (!e.target.closest(".undo-layout")) return;
  const t = front;
  const text = t.undoLayout;
  t.undoLayout = null;
  clearTimeout(t.flashTimer);
  setCaption(t);
  if (!text) return;
  try {
    const added = await call("layout_restore", { text });
    flash(L("layout.restored", { name: added.name }));
  } catch (err) {
    flash(err, true);
  }
});

/**
 * An app asked (apps_open) to show a library app. With multitasking on it gets
 * a task of its own beside the caller; otherwise it takes the caller's place.
 */
export async function showLibraryApp(from, id) {
  if (from.busy) throw new Error("Still working on the previous request.");
  if (multitask()) {
    switchTo(createTask());
  } else if (from !== front) {
    switchTo(from);
  }
  await openCached(id);
}

/** /close-window [n]: close extra window n of the screen, the last one when no number is given. */
export async function cmdCloseWindow(arg) {
  const t = front;
  const n = arg ? Number(arg) : t.extras.length;
  if (!t.extras.length) return flash(L("win.none_to_close"), true);
  if (!Number.isInteger(n) || n < 1 || n > t.extras.length) {
    return flash(L("win.which", { n: t.extras.length }), true);
  }
  await call("close_window", { task: t.id, index: n });
}
