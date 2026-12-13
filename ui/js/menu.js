// The window's menu bar: File > My apps, Gallery, Ask a question, Settings, Exit; Edit > Undo, Redo (app versions); App > Rename, Versions, Lock, Edit (the one in force checked), Close, Close window, Import, Export app, Export to PDF and PowerPoint, Export to desktop widget (not on Windows, where Add to Start menu takes its place), Export apps, Export gallery (administrators), New gallery screenshot, Delete, Edit source (View source for a guest); Share > Make public, Publish to the web, Unpublish, My published apps, Send to, View Inbox, Send by email; View > Toggle full screen, Show the app full screen, Themes, Background art, Layouts, Databases, Privacy log, Allowed domains, My account (last); Model > Change, Login, prompts, tools, Logout; Tools > the slash commands that open their own dialog (design systems, files, security, import and export all, ..., task mode last); Help > Show help, Show onboarding, Send feedback, Status. Built here so its labels follow the app's language.
// On macOS it is the application menu bar: it gets the system app menu in front (with Settings, out of File) and Cut, Copy and Paste in Edit.

import { call, listen, canCreateApps, canPickEffort, canPickModel, canUseModel, isAdmin, role, status } from "./core/api.js";
import { L } from "./core/i18n.js";
import { $ } from "./core/dom.js";
import { flash, presenting, setPresenting } from "./stage/layout.js";
import { current, showOverlay, dismissOverlay } from "./overlays.js";
import { cmdSettings } from "./commands/settings.js";
import { cmdAppUndo, cmdAppRedo } from "./commands/versions.js";
import { closeTask, front } from "./stage/tasks.js";
import { currentScreen, openCached, cmdOpenApp, cmdExportApp, cmdExportGallery, cmdExportToPdf, cmdExportToPowerpoint, cmdExportAnswer } from "./commands/app-files.js";
import { cmdDiscover } from "./commands/discover.js";
import { cmdRenameDialog } from "./commands/rename.js";
import { cmdDuplicateDialog } from "./commands/duplicate.js";
import { cmdViewSource } from "./commands/view-source.js";
import { takeGalleryShot, canMakePublic } from "./share.js";
import { cmdDeleteApp, cmdListApps } from "./commands/my-apps.js";
import { cmdHelp, COMMANDS, isAvailable } from "./commands/registry.js";
import { cmdWelcome } from "./onboarding.js";
import { cmdStatus } from "./commands/account.js";
import { cmdLayouts } from "./commands/layouts-card.js";
import { cmdFeedback } from "./feedback.js";
import { handleShortcut } from "./composer/shortcuts.js";
import { myGroups, onGroupsChanged, openGroup } from "./commands/groups.js";

const { Menu, Submenu, MenuItem, CheckMenuItem, PredefinedMenuItem } = window.__TAURI__.menu;
const isMac = navigator.userAgent.includes("Mac");

// Each top menu's Alt letter (the one after "&" in its label), in the current language.
let mnemonics = [];

// The web view swallows Alt+letter before Windows can open the menu, so ask the host to.
document.addEventListener("keydown", (e) => {
  if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || !e.key) return;
  const k = e.key.toLowerCase();
  if (!mnemonics.includes(k)) return;
  e.preventDefault();
  call("open_menu", { key: k }).catch(() => {});
});

// The items that need an app (or other content) on screen, with the test for each. They are kept in step by a timer:
// a native menu has no "about to open" event, and the stage changes from many places.
let gated = [];
// The check items that show a state of the app on screen (App > Lock and Edit), kept in step by the same timer.
let checks = [];
const hasApp = () => !!(front.widget && front.widgetId);
// A locked app (App > Lock) cannot be changed: no Undo, Redo or other version.
const canChange = () => hasApp() && !front.completed;
const canPublish = () => hasApp() && !front.stats;
const hasScreen = () => !!currentScreen();

function syncEnabled() {
  if (built && shapeKey() !== builtShape) return rebuild();
  for (const g of gated) {
    const on = g.test();
    if (on !== g.on) (g.on = on, g.item.setEnabled(on).catch(() => {}));
  }
  for (const c of checks) {
    const on = c.test();
    if (on !== c.on) (c.on = on, c.item.setChecked(on).catch(() => {}));
  }
  const shown = presenting();
  if (presentItem && shown !== presentShown) {
    presentShown = shown;
    presentItem.setText(L(shown ? "filemenu.exitappfullscreen" : "filemenu.appfullscreen")).catch(() => {});
  }
}

// View > Show the app full screen: its label says which way it goes, kept in step by the same timer.
let presentItem = null;
let presentShown = false;
setInterval(syncEnabled, 300);

// File > Recent: the apps opened last. A native menu has no "about to open" event, so the list is refreshed when the app on screen changes.
const RECENT = 10;
let recentMenu = null;
let recentKey = "";
let recentBusy = false;
const menuText = (t) => (t.length > 60 ? t.slice(0, 59) + "…" : t).replaceAll("&", "&&");
// "&1".."&9", then "1&0": the number in front of each recent app is its mnemonic while the submenu is open.
const recentMnemonic = (n) => (n < 10 ? `&${n}` : `${Math.floor(n / 10)}&${n % 10}`);

async function refreshRecent(force) {
  while (recentBusy && force) await new Promise((r) => setTimeout(r, 100));
  if (!recentMenu || recentBusy) return;
  recentBusy = true;
  const menu = recentMenu;
  try {
    let apps = [];
    try { apps = await call("list_app_briefs", { limit: RECENT }); } catch { /* signed out or offline: show none */ }
    const top = apps.filter((a) => a.last_used_at).sort((a, b) => b.last_used_at - a.last_used_at).slice(0, RECENT);
    const key = top.map((a) => a.id + a.title).join("|");
    if (!force && key === recentKey) return;
    recentKey = key;
    const items = top.length
      ? await Promise.all(top.map((a, i) => MenuItem.new({ id: `recent-${a.id}`, text: `${recentMnemonic(i + 1)} ${menuText(a.title || "?")}`, action: async () => { if (["lock", "signin"].includes(current?.kind)) return; await dismissOverlay(); openCached(a.id).catch((e) => flash(e, true)); } })))
      : [await MenuItem.new({ id: "recent-none", text: L("filemenu.recent_none"), enabled: false })];
    for (const old of await menu.items()) await menu.remove(old);
    if (menu === recentMenu) for (const it of items) await menu.append(it);
  } finally {
    recentBusy = false;
  }
}

let recentWidget = null;
setInterval(() => {
  const id = front.widgetId || null;
  if (id === recentWidget) return;
  recentWidget = id;
  setTimeout(() => refreshRecent(false), 1000);
}, 500);
// Also picks the list up after signing in, and renames or deletions made elsewhere.
setInterval(() => refreshRecent(false), 60000);

// Groups > Open a group: one item per group you are in, refreshed when they change here and every few minutes.
const GROUPS_SHOWN = 20;
let groupsMenu = null;
let groupsKey = null;
let groupsBusy = false;

async function refreshGroups(force) {
  if (!groupsMenu || groupsBusy) return;
  groupsBusy = true;
  const menu = groupsMenu;
  try {
    const groups = (await myGroups()).slice(0, GROUPS_SHOWN);
    const key = groups.map((g) => g.id + g.name).join("|");
    if (!force && key === groupsKey) return;
    groupsKey = key;
    const items = groups.length
      ? await Promise.all(groups.map((g) => MenuItem.new({ id: `group-${g.id}`, text: menuText(g.name), action: async () => { if (["lock", "signin"].includes(current?.kind)) return; await dismissOverlay(); openGroup(g.id).catch((e) => flash(e, true)); } })))
      : [await MenuItem.new({ id: "group-none", text: L("groups.menu.none"), enabled: false })];
    for (const old of await menu.items()) await menu.remove(old);
    if (menu === groupsMenu) for (const it of items) await menu.append(it);
  } finally {
    groupsBusy = false;
  }
}
onGroupsChanged(() => refreshGroups(false));
setInterval(() => refreshGroups(false), 5 * 60000);

// File > Current theme: one checked item per built-in theme and per theme of the user's own, kept in step with the theme
// in force (custom themes come and go). Other people's public themes are left out, unless one of them is in force.
let themesMenu = null;
let themesBusy = false;
let themesAgain = false;

async function refreshThemes() {
  if (!themesMenu) return;
  if (themesBusy) return void (themesAgain = true);
  themesBusy = true;
  const menu = themesMenu;
  try {
    do {
      themesAgain = false;
      const now = window.tkThemes.current();
      const items = await Promise.all(window.tkThemes.list().filter((t) => !t.shared || t.id === now).map((t) =>
        CheckMenuItem.new({
          id: `theme-${t.id}`,
          text: menuText(t.name),
          checked: t.id === now,
          action: () => !["lock", "signin"].includes(current?.kind) && (dismissOverlay(), window.tkThemes.set(t.id)),
        })));
      for (const old of await menu.items()) await menu.remove(old);
      if (menu === themesMenu) for (const it of items) await menu.append(it);
    } while (themesAgain);
  } finally {
    themesBusy = false;
  }
}
window.tkThemes.onChange(() => refreshThemes());

// What decides which items the bar has: the role and where the library is. When it
// changes (signing in or out), the bar is built again.
const shapeKey = () => [role(), status?.storage, status?.offline, status?.model_from_server, canPickModel(), canPickEffort()].join("|");
let builtShape = "";

// A widget's "Open in Tinker" (desktop-widget.html): its app, on screen here.
listen("deskwidget://open", async (e) => {
  if (["lock", "signin"].includes(current?.kind)) return;
  await dismissOverlay();
  openCached(e.payload).catch((err) => flash(err, true));
});

const SEP = {};

/** A menu's items without the ones left out (`null`, `false`) and without separators (`SEP`) at the ends or next to each other. */
async function tidy(items) {
  const kept = items.filter(Boolean);
  const out = [];
  for (const it of kept) {
    const sep = it === SEP;
    if (sep && (!out.length || out.at(-1) === SEP)) continue;
    out.push(it);
  }
  while (out.at(-1) === SEP) out.pop();
  return Promise.all(out.map((it) => (it === SEP ? PredefinedMenuItem.new({ item: "Separator" }) : it)));
}

async function build() {
  gated = [];
  checks = [];
  presentItem = null;
  builtShape = shapeKey();
  const gate = (item, test) => (gated.push({ item, test, on: true }), item);
  const behindCards = () => ["lock", "signin"].includes(current?.kind);
  // A top menu, left out when none of its items is.
  const submenu = async (text, items) => {
    const kept = await tidy(items);
    return kept.length ? Submenu.new({ text: L(text), items: kept }) : null;
  };
  // Someone who may not change apps (a guest) has no Undo and Redo, App or Share menu.
  const edits = canCreateApps();
  const edit = await submenu("filemenu.edit", [
    edits && gate(await MenuItem.new({ id: "undo", text: L("filemenu.undo"), accelerator: "CmdOrCtrl+U", action: () => !behindCards() && cmdAppUndo() }), canChange),
    SEP,
    edits && gate(await MenuItem.new({ id: "redo", text: L("filemenu.redo"), accelerator: "CmdOrCtrl+Y", action: () => !behindCards() && cmdAppRedo() }), canChange),
    // The macOS web view only copies and pastes through these menu items.
    ...(isMac ? [
      SEP,
      await PredefinedMenuItem.new({ item: "Cut" }),
      await PredefinedMenuItem.new({ item: "Copy" }),
      await PredefinedMenuItem.new({ item: "Paste" }),
      await PredefinedMenuItem.new({ item: "SelectAll" }),
    ] : []),
  ]);
  // A menu choice replaces the card that is open, instead of queuing behind it.
  const run = (fn) => async () => {
    if (behindCards()) return;
    await dismissOverlay();
    try { await fn(); } catch (e) { flash(e, true); }
  };
  const confirmDelete = async () => {
    const ok = await showOverlay("confirm", (card, close) => {
      card.innerHTML = `<div><h2></h2><p class="sub"></p></div>
        <div class="actions"><button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
        <button type="button" class="primary yes">${L("common.delete")}<kbd>${L("help.k.enter")}</kbd></button></div>`;
      card.querySelector("h2").textContent = L("apps.confirm_delete", { title: front.widgetTitle || "" });
      card.querySelector(".sub").textContent = L("apps.confirm_delete_note");
      card.querySelector(".cancel").addEventListener("click", () => close(false));
      const yes = card.querySelector(".yes");
      yes.addEventListener("click", () => close(true));
      yes.focus();
      return { onEnter: () => close(true), onEscape: () => close(false) };
    });
    if (ok) await cmdDeleteApp();
  };
  const item = async (id, text, fn, accelerator) => MenuItem.new({ id, text: L(text), accelerator, action: run(fn) });
  // A menu item that runs a slash command: left out when the command is not available (the role, where the library is);
  // optionally enabled only while a test of ours passes.
  const command = async (name, text, test = () => true) => {
    if (!isAvailable(name)) return null;
    const c = COMMANDS.find((x) => x.name === name);
    return gate(await item(`cmd${name.replace("/", "-")}`, text, () => c.run("")), () => isAvailable(name) && test());
  };
  // `command` as a check item, checked while `checked` passes. A click flips the native check, so the timer sets it again.
  const checkCommand = async (name, text, test, checked) => {
    if (!isAvailable(name)) return null;
    const c = COMMANDS.find((x) => x.name === name);
    const entry = { item: null, test: checked, on: checked() };
    const act = run(() => c.run(""));
    entry.item = await CheckMenuItem.new({ id: `cmd${name.replace("/", "-")}`, text: L(text), checked: entry.on, action: () => ((entry.on = null), act()) });
    checks.push(entry);
    return gate(entry.item, () => isAvailable(name) && test());
  };
  const themes = await Submenu.new({ text: L("filemenu.themes"), items: [] });
  themesMenu = themes;
  refreshThemes();
  const recent = await Submenu.new({ text: L("filemenu.recent"), items: [] });
  recentMenu = recent;
  refreshRecent(true);
  // On macOS Settings is in the app menu, as the system puts it; elsewhere it ends File.
  const settings = await MenuItem.new({ id: "settings", text: L("filemenu.settings"), accelerator: "CmdOrCtrl+,", action: run(cmdSettings) });
  const file = await submenu("filemenu.file", [
    await MenuItem.new({ id: "myapps", text: L("filemenu.myapps"), accelerator: "CmdOrCtrl+O", action: run(cmdListApps) }),
    await MenuItem.new({ id: "gallery", text: L("filemenu.gallery"), accelerator: "CmdOrCtrl+G", action: run(cmdDiscover) }),
    SEP,
    await command("/ask-question", "filemenu.ask"),
    SEP,
    recent,
    SEP,
    await command("/tinker-login", "filemenu.login"),
    await command("/tinker-logout", "filemenu.logout"),
    SEP,
    themes,
    ...(isMac ? [] : [
      settings,
      SEP,
      await MenuItem.new({ id: "exit", text: L("filemenu.exit"), accelerator: "CmdOrCtrl+Q", action: () => call("quit").catch(() => {}) }),
    ]),
  ]);
  const app = edits && await submenu("filemenu.app", [
    await command("/new", "filemenu.new"),
    gate(await item("app-duplicate", "filemenu.duplicate", cmdDuplicateDialog), hasApp),
    await command("/clear", "filemenu.clear"),
    SEP,
    gate(await item("app-rename", "filemenu.rename", cmdRenameDialog), hasApp),
    await command("/app-versions", "filemenu.versions", hasApp),
    SEP,
    // Checked: the one that names the app's state (Edit while it can be changed, Lock while it is locked).
    await checkCommand("/app-lock", "filemenu.markcompleted", canChange, () => hasApp() && !!front.completed),
    await checkCommand("/app-edit", "filemenu.markeditable", () => hasApp() && !!front.completed, canChange),
    SEP,
    gate(await item("app-close", "filemenu.close", () => closeTask(front), "CmdOrCtrl+W"), hasApp),
    await command("/close-window", "filemenu.closewindow", hasApp),
    SEP,
    await item("app-import", "filemenu.import", cmdOpenApp, "CmdOrCtrl+I"),
    gate(await item("app-answer", "filemenu.exportanswer", cmdExportAnswer, "CmdOrCtrl+E"), hasScreen),
    await command("/import-apps", "filemenu.importapps"),
    // Library apps, picked in its card: nothing needs to be on screen.
    await item("app-export", "filemenu.exportapp", cmdExportApp),
    // Every public app in the gallery, for an administrator (the role is in shapeKey, so the bar is rebuilt when it changes).
    isAdmin() ? await item("app-export-gallery", "filemenu.exportgallery", cmdExportGallery) : null,
    SEP,
    gate(await item("app-pdf", "filemenu.exportpdf", cmdExportToPdf, "CmdOrCtrl+Shift+P"), hasScreen),
    gate(await item("app-pptx", "filemenu.exportpptx", cmdExportToPowerpoint, "CmdOrCtrl+Shift+E"), hasScreen),
    await command("/export-as-widget", "filemenu.deskwidget", hasApp),
    await command("/export-as-app", "filemenu.exportasapp", hasApp),
    SEP,
    gate(await item("app-shot", "filemenu.shot", takeGalleryShot), hasApp),
    SEP,
    gate(await item("app-delete", "filemenu.delete", confirmDelete), canChange),
    SEP,
    gate(await item("app-source", canCreateApps() ? "filemenu.editsource" : "filemenu.viewsource", cmdViewSource), hasApp),
  ]);
  const share = edits && await submenu("filemenu.share", [
    await command("/app-make-public", "filemenu.makepublic", canMakePublic),
    await command("/app-publish-to-web", "filemenu.publish", canPublish),
    await command("/app-make-interactive", "filemenu.interactive", canPublish),
    SEP,
    await command("/app-unpublish", "filemenu.unpublish", canPublish),
    SEP,
    await command("/published", "view.published"),
    SEP,
    await command("/send-app", "filemenu.sendto", hasApp),
    await command("/app-people", "filemenu.people", hasApp),
    await command("/inbox", "filemenu.inbox"),
    SEP,
    await command("/send-email", "filemenu.sendemail", hasApp),
  ]);
  // Groups: only with a library on a server, for people who may share apps (each command says).
  let groupsOpen = null;
  if (edits && isAvailable("/groups")) {
    groupsOpen = await Submenu.new({ text: L("groups.menu.open"), items: [] });
    groupsMenu = groupsOpen;
    groupsKey = null;
    refreshGroups(true);
  } else {
    groupsMenu = null;
  }
  const groups = edits && await submenu("filemenu.groups", [
    await command("/groups", "groups.menu.mine"),
    groupsOpen,
    SEP,
    await command("/new-group", "groups.menu.new"),
    await command("/join-group", "groups.menu.join"),
    SEP,
    await command("/share-to-group", "groups.menu.share", hasApp),
    SEP,
    await command("/group-invitations", "groups.menu.invitations"),
    await command("/blocked", "groups.menu.blocked"),
  ]);
  const view = await submenu("filemenu.view", [
    await MenuItem.new({ id: "fullscreen", text: L("filemenu.togglefullscreen"), accelerator: "F11", action: () => handleShortcut("F11") }),
    isAvailable("/present") && gate(presentItem = await MenuItem.new({
      id: "present",
      text: L(presentShown ? "filemenu.exitappfullscreen" : "filemenu.appfullscreen"),
      accelerator: "F10",
      action: () => !behindCards() && setPresenting(!presenting()),
    }), () => isAvailable("/present") && (hasApp() || presenting())),
    SEP,
    await command("/theme", "view.themes"),
    await command("/art", "view.art"),
    SEP,
    await item("layouts", "view.layouts", cmdLayouts),
    SEP,
    await command("/prompts-show", "view.prompts"),
    await command("/databases", "view.databases"),
    await command("/privacy-log", "view.privacy_log"),
    await command("/allowed-domains", "view.allowed_domains"),
    SEP,
    await command("/debug", "view.debug"),
    SEP,
    await command("/my-account", "view.my_account"),
  ]);
  // Tools: the slash commands that open a dialog or a screen of their own, named as in the menu; each follows the command's availability.
  const tool = command;
  const tools = await submenu("filemenu.tools", [
    await tool("/design-systems", "tools.designsystems"),
    await tool("/soundfonts", "tools.soundfonts"),
    await tool("/speech", "tools.speech"),
    SEP,
    await tool("/files", "tools.files"),
    await tool("/folders", "tools.folders"),
    await tool("/connectors", "tools.connectors"),
    await tool("/synonyms", "tools.synonyms"),
    SEP,
    await tool("/stats", "tools.stats"),
    await tool("/security", "tools.security"),
    SEP,
    await tool("/export-all", "tools.exportall"),
    await tool("/import-all", "tools.importall"),
    await tool("/import-local-db", "tools.importdb"),
    await tool("/purge-deleted-apps", "tools.purge"),
    SEP,
    await tool("/mode", "tools.mode"),
  ]);
  const model = await submenu("filemenu.model", [
    await command("/model", "model.change"),
    await command("/effort", "model.effort"),
    SEP,
    await command("/prompt-select-system", "model.prompt"),
    await command("/model-tools", "model.tools"),
    SEP,
    await command("/prompt-test", "model.test"),
    SEP,
    await command("/model-login", "model.login"),
    await command("/model-logout", "model.logout"),
    SEP,
    await command("/classification-login", "model.classification_login"),
    await command("/classification-logout", "model.classification_logout", () => !!status?.own_clarifier),
  ]);
  const help = await submenu("filemenu.help", [
    await item("help", "filemenu.showhelp", cmdHelp, "F1"),
    await item("onboarding", "filemenu.onboarding", cmdWelcome),
    await item("feedback", "filemenu.feedback", cmdFeedback),
    SEP,
    await item("status", "filemenu.status", cmdStatus),
    SEP,
    await tool("/check-update", "tools.update"),
  ]);
  const system = isMac ? [await Submenu.new({
    text: "Tinker.click",
    items: [
      await PredefinedMenuItem.new({ item: { About: null } }),
      await PredefinedMenuItem.new({ item: "Separator" }),
      settings,
      await PredefinedMenuItem.new({ item: "Separator" }),
      await PredefinedMenuItem.new({ item: "Hide" }),
      await PredefinedMenuItem.new({ item: "HideOthers" }),
      await PredefinedMenuItem.new({ item: "ShowAll" }),
      await PredefinedMenuItem.new({ item: "Separator" }),
      await PredefinedMenuItem.new({ item: "Quit" }),
    ],
  })] : [];
  const tops = [
    [file, "filemenu.file"], [edit, "filemenu.edit"], [app, "filemenu.app"], [share, "filemenu.share"], [groups, "filemenu.groups"],
    [view, "filemenu.view"], [tools, "filemenu.tools"], [model, "filemenu.model"], [help, "filemenu.help"],
  ].filter(([m]) => m);
  const menu = await Menu.new({ items: [...system, ...tops.map(([m]) => m)] });
  syncEnabled();
  if (!isMac) mnemonics = tops.map(([, k]) => L(k).split("&")[1]?.[0]?.toLowerCase());
  await (isMac ? menu.setAsAppMenu() : menu.setAsWindowMenu());
}

let built = false;
let ready = Promise.resolve();
const rebuild = () => {
  built = true;
  ready = build().catch(console.error);
};

/** Build the menu bar once the language is known: building it earlier and again on the language change swaps the native bar, which resizes the page for a moment. */
export function ensureMenu() {
  if (!built) rebuild();
  return ready;
}

window.i18n.onChange(rebuild);

