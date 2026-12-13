// The slash commands: the list, its sections and /help.

import { call, canChangeModel, canChat, canPickEffort, canPickModel, canUseModel, canUseTools, status } from "../core/api.js";
import { L } from "../core/i18n.js";
import { flash, setPresenting } from "../stage/layout.js";
import { esc } from "../core/util.js";
import { closeTask, front, newTask } from "../stage/tasks.js";
import { infoCard } from "../overlays.js";
import { cmdClarifierLogin, cmdClarifierLogout, cmdLogin, cmdLogout, cmdModel, cmdStatus } from "./account.js";
import { cmdArt, cmdTheme } from "./appearance.js";
import { cmdDesignSystems } from "./design-systems.js";
import { cmdSoundfonts } from "./soundfonts.js";
import { cmdSpeech } from "./speech.js";
import {
  cmdAutoFix,
  cmdCoach,
  cmdDebug,
  cmdEffort,
  cmdGoOffline,
  cmdGoOnline,
  cmdMode,
  cmdPromptSelect,
  cmdSettings,
} from "./settings.js";
import { cmdClear, cmdClearAll, cmdRebuild, cmdStats } from "./conversation.js";
import { cmdDeleteApp, cmdListApps, cmdPurgeDeleted } from "./my-apps.js";
import { cmdAppVersions, cmdAppUndo, cmdAppRedo } from "./versions.js";
import { cmdRename } from "./rename.js";
import { cmdDuplicate } from "./duplicate.js";
import { cmdLock, cmdEdit } from "./completed.js";
import { cmdCitations } from "./citations.js";
import { cmdPromptsShow } from "./prompts-show.js";
import { cmdModelTools } from "./model-tools.js";
import { cmdPromptTest } from "./prompt-test.js";
import { cmdExportAsApp, canExportAsApp } from "./app-shortcut.js";
import {
  cmdExportAll,
  cmdExportAnswer,
  cmdExportApp,
  cmdExportToPdf,
  cmdExportToPowerpoint,
  cmdExportToWidget,
  cmdImportAll,
  cmdImportApp,
  cmdImportApps,
  cmdImportLocalDb,
  cmdOpenApp,
  cmdSaveApp,
  cmdSaveToCache,
} from "./app-files.js";
import { cmdDiscover } from "./discover.js";
import { cmdCloseWindow, cmdLayout } from "./layouts.js";
import { cmdFolders } from "./folders.js";
import { cmdFiles } from "./files.js";
import { cmdDatabases } from "./databases.js";
import { cmdPublished } from "./published.js";
import { cmdInbox, cmdPeople, cmdSendApp, cmdSendEmail } from "./inbox.js";
import { cmdBlocked, cmdGroupInvitations, cmdGroups, cmdJoinGroup, cmdNewGroup, cmdShareToGroup } from "./groups.js";
import { cmdConnectors } from "./connectors.js";
import { cmdPrivacyLog } from "./privacy-log.js";
import { cmdSecurity } from "./security.js";
import { cmdSignIn, cmdSignOut } from "./signin.js";
import { cmdWelcome } from "../onboarding.js";
import { cmdChat } from "./chat.js";
import { cmdAllowedDomains } from "./allowed-domains.js";
import { cmdMakePublic } from "../share.js";
import { cmdMakeInteractive, cmdPublish, cmdUnpublish } from "../publish.js";
import { cmdSynonyms } from "./synonyms.js";
import { shownName } from "./aliases.js";
import { cmdCheckUpdate } from "../update.js";
import { cmdMyAccount } from "./my-account.js";

/** The commands grouped under titled sections (help card and the menu button). */
export function commandSections() {
  const SECTIONS = [
    [L("help.section.setup"), ["/model-login", "/model-logout", "/classification-login", "/classification-logout", "/tinker-login", "/tinker-logout", "/my-account", "/theme", "/status", "/settings", "/security", "/allowed-domains", "/connectors", "/privacy-log", "/folders", "/soundfonts", "/speech", "/go-offline"]],
    [L("help.section.working"), ["/ask-question", "/new", "/close", "/prompts-show", "/present", "/rebuild", "/close-window", "/layout"]],
    [L("help.section.library"), ["/my-apps", "/discover", "/app-make-public", "/app-publish-to-web", "/app-make-interactive", "/app-unpublish", "/published", "/send-app", "/app-people", "/send-email", "/inbox", "/design-systems", "/app-save", "/app-versions", "/rename", "/app-duplicate", "/app-lock", "/app-edit", "/app-undo", "/app-redo", "/citations", "/app-delete", "/purge-deleted-apps"]],
    [L("help.section.groups"), GROUP_COMMANDS],
    [L("help.section.files"), ["/files", "/databases", "/save-app", "/open-app", "/export-answer", "/export-to-powerpoint", "/export-to-pdf", "/export-as-widget", "/export-as-app", "/app-export-to-html", "/import-app", "/import-apps", "/export-all", "/import-all", "/import-local-db"]],
    [L("help.section.diagnostics"), ["/debug"]],
    [L("help.section.general"), ["/go-online", "/help", "/model-tools", "/synonyms", "/welcome", "/check-update", "/quit"]],
  ];
  const ADVANCED = ["/w", "/model", "/effort", "/art", "/stats", "/prompt-select-system", "/prompt-test", "/scholar", "/open-ui", "/like-app", "/r", "/mode", "/ws", "/cw", "/clear", "/clear-all", "/auto-fix", "/coach"];
  const used = new Set([...SECTIONS.flatMap(([, names]) => names), ...ADVANCED]);
  const other = COMMANDS.filter((c) => !used.has(c.name)).map((c) => c.name);
  if (other.length) SECTIONS.push([L("help.section.other"), other]);
  SECTIONS.push([L("help.section.advanced"), ADVANCED]);
  return SECTIONS.map(([title, names]) => [title, names.filter(isAvailable)]);
}

/** The Groups menu's commands (docs/GROUPS-DESIGN.md): only with the library on a server, and not for guests. */
const GROUP_COMMANDS = ["/groups", "/new-group", "/join-group", "/share-to-group", "/group-invitations", "/blocked"];

/** Signing in and out of the Tinker node means nothing offline (`--host-local`), where the server is never contacted. */
const NODE_COMMANDS = ["/tinker-login", "/tinker-logout"];

/** Only with the library on this computer (offline, by choice or by default): back to the Tinker node, to sign in there. */
const ONLINE_COMMANDS = ["/go-online"];

/** Only with the library on a server: move it to this computer; share apps with the other people there, send them apps and read the inbox. */
const OFFLINE_COMMANDS = ["/go-offline", "/app-make-public", "/send-app", "/app-people", "/inbox", ...GROUP_COMMANDS];

/** The Model menu but a provider of one's own (/model-login, /model-logout, /model, /effort): only an administrator. */
const MODEL_MENU_COMMANDS = ["/prompt-select-system", "/model-tools", "/prompt-test", "/classification-login", "/classification-logout"];

/** The Tools menu and the debug window: an administrator and a power user (a user keeps /theme, /art, /design-systems and /stats, which shows their own requests). */
const TOOLS_COMMANDS = ["/mode", "/soundfonts", "/speech", "/files", "/folders", "/connectors", "/privacy-log", "/synonyms", "/security", "/export-all", "/import-all", "/import-local-db", "/purge-deleted-apps", "/debug"];

/** All a guest may do: the gallery, their copies (run, rename, delete), and the app around them. */
const GUEST_COMMANDS = ["/my-apps", "/discover", "/rename", "/app-delete", "/new", "/close", "/present", "/layout", "/close-window", "/cw", "/status", "/my-account", "/settings", "/allowed-domains", "/tinker-login", "/tinker-logout", "/go-online", "/go-offline", "/help", "/welcome", "/check-update", "/quit"];

/** False for the commands that don't apply to this run, or that the person's role does not allow. */
export const isAvailable = (c) => {
  const name = c.name ?? c;
  if (name === "/export-as-app" && !canExportAsApp()) return false;
  // On Windows "Add to Start menu" (/export-as-app) takes the desktop widget's place.
  if (name === "/export-as-widget" && canExportAsApp()) return false;
  if (status?.offline && NODE_COMMANDS.includes(name)) return false;
  if (status?.storage === "api" && ONLINE_COMMANDS.includes(name)) return false;
  if (status?.storage !== "api" && OFFLINE_COMMANDS.includes(name)) return false;
  if (!canUseModel()) return GUEST_COMMANDS.includes(name);
  if (!canChangeModel() && MODEL_MENU_COMMANDS.includes(name)) return false;
  if (name === "/model" && !canPickModel()) return false;
  if (name === "/effort" && !canPickEffort()) return false;
  if (name === "/ask-question" && !canChat()) return false;
  return canUseTools() || !TOOLS_COMMANDS.includes(name);
};

export async function cmdHelp() {
  const row = (c) => `<dt><code>${esc(shownName(c))}</code></dt><dd>${esc(L("cmd." + c.name))}</dd>`;
  const SECTIONS = commandSections();
  const cols = SECTIONS.map(([title, names]) => {
    const cs = names.map((n) => COMMANDS.find((c) => c.name === n)).filter(Boolean);
    return `<section><h3>${title}</h3><dl>${cs.map(row).join("")}</dl></section>`;
  }).join("");
  const keys = [
    [L("help.k.enter"), L("help.key.enter")],
    [L("help.k.shift_enter"), L("help.key.shift_enter")],
    [L("help.k.esc"), L("help.key.esc")],
    [L("help.k.ctrl_r"), L("help.key.ctrl_r")],
    [L("help.k.ctrl_n"), L("help.key.ctrl_n")],
    [L("help.k.ctrl_tab"), L("help.key.ctrl_tab")],
    ["F11", L("help.key.f11")],
    ["F10", L("help.key.f10")],
    [L("help.k.ctrl_l"), L("help.key.ctrl_l")],
    [L("help.k.zoom"), L("help.key.zoom")],
    [L("help.k.zoom_reset"), L("help.key.zoom_reset")],
    [L("help.k.ctrl_q"), L("help.key.ctrl_q")],
  ]
    .map(([k, v]) => `<dt><kbd>${k}</kbd></dt><dd>${v}</dd>`)
    .join("");
  await infoCard(L("help.heading"), `<div class="help">${cols}<section class="keys-sec"><h3>${L("help.keys")}</h3><dl class="keys">${keys}</dl></section></div>`, "wide");
}

export const COMMANDS = [
  { name: "/model-login", run: cmdLogin },
  { name: "/model", run: cmdModel },
  { name: "/theme", run: cmdTheme },
  { name: "/art", run: cmdArt },
  { name: "/design-systems", run: cmdDesignSystems },
  { name: "/soundfonts", run: cmdSoundfonts },
  { name: "/speech", run: cmdSpeech },
  { name: "/debug", run: cmdDebug },
  { name: "/effort", run: cmdEffort },
  { name: "/auto-fix", run: cmdAutoFix },
  { name: "/coach", run: cmdCoach },
  { name: "/mode", run: cmdMode },
  { name: "/go-offline", run: cmdGoOffline },
  { name: "/ask-question", run: cmdChat },
  { name: "/new", run: newTask },
  { name: "/close", run: () => closeTask(front) },
  { name: "/clear", run: cmdClear },
  { name: "/clear-all", run: cmdClearAll },
  { name: "/present", run: () => setPresenting(true) },
  { name: "/rebuild", run: cmdRebuild },
  { name: "/r", run: cmdRebuild },
  { name: "/w", run: () => flash(L("cmd.w_hint")) },
  { name: "/ws", run: () => flash(L("cmd.ws_hint")) },
  { name: "/scholar", run: () => flash(L("cmd.scholar_hint")) },
  { name: "/open-ui", run: () => flash(L("cmd.open_ui_hint")) },
  { name: "/like-app", takesApp: true, run: () => flash(L("cmd.like_app_hint")) },
  { name: "/citations", run: cmdCitations },
  { name: "/prompts-show", run: cmdPromptsShow },
  { name: "/prompt-test", run: cmdPromptTest },
  { name: "/layout", run: cmdLayout },
  { name: "/close-window", run: cmdCloseWindow },
  { name: "/cw", run: cmdCloseWindow },
  { name: "/stats", run: cmdStats },
  { name: "/folders", run: cmdFolders },
  { name: "/files", run: cmdFiles },
  { name: "/databases", run: cmdDatabases },
  { name: "/app-make-public", run: cmdMakePublic },
  { name: "/app-publish-to-web", run: cmdPublish },
  { name: "/app-make-interactive", run: cmdMakeInteractive },
  { name: "/app-unpublish", run: cmdUnpublish },
  { name: "/published", run: cmdPublished },
  { name: "/send-app", run: cmdSendApp },
  { name: "/app-people", run: cmdPeople },
  { name: "/send-email", run: cmdSendEmail },
  { name: "/inbox", run: cmdInbox },
  { name: "/groups", run: cmdGroups },
  { name: "/new-group", run: cmdNewGroup },
  { name: "/join-group", run: cmdJoinGroup },
  { name: "/share-to-group", run: cmdShareToGroup },
  { name: "/group-invitations", run: cmdGroupInvitations },
  { name: "/blocked", run: cmdBlocked },
  { name: "/connectors", run: cmdConnectors },
  { name: "/privacy-log", run: cmdPrivacyLog },
  { name: "/security", run: cmdSecurity },
  { name: "/allowed-domains", run: cmdAllowedDomains },
  { name: "/settings", run: cmdSettings },
  { name: "/prompt-select-system", run: cmdPromptSelect },
  { name: "/my-apps", run: cmdListApps },
  { name: "/rename", run: cmdRename },
  { name: "/app-duplicate", run: cmdDuplicate },
  { name: "/app-lock", run: cmdLock },
  { name: "/app-edit", run: cmdEdit },
  { name: "/app-delete", run: cmdDeleteApp },
  { name: "/purge-deleted-apps", run: cmdPurgeDeleted },
  { name: "/app-versions", run: cmdAppVersions },
  { name: "/app-undo", run: cmdAppUndo },
  { name: "/app-redo", run: cmdAppRedo },
  { name: "/save-app", run: cmdSaveApp },
  { name: "/open-app", run: cmdOpenApp },
  { name: "/app-save", run: cmdSaveToCache },
  { name: "/discover", run: cmdDiscover },
  { name: "/export-answer", run: cmdExportAnswer },
  { name: "/export-to-powerpoint", run: cmdExportToPowerpoint },
  { name: "/export-to-pdf", run: cmdExportToPdf },
  { name: "/export-as-widget", run: cmdExportToWidget },
  { name: "/export-as-app", run: cmdExportAsApp },
  { name: "/app-export-to-html", run: cmdExportApp },
  { name: "/import-app", run: cmdImportApp },
  { name: "/import-apps", run: cmdImportApps },
  { name: "/export-all", run: cmdExportAll },
  { name: "/import-all", run: cmdImportAll },
  { name: "/import-local-db", run: cmdImportLocalDb },
  { name: "/status", run: cmdStatus },
  { name: "/my-account", run: cmdMyAccount },
  { name: "/model-logout", run: cmdLogout },
  { name: "/classification-login", run: cmdClarifierLogin },
  { name: "/classification-logout", run: cmdClarifierLogout },
  { name: "/tinker-login", run: cmdSignIn },
  { name: "/tinker-logout", run: cmdSignOut },
  { name: "/go-online", run: cmdGoOnline },
  { name: "/help", run: cmdHelp },
  { name: "/model-tools", run: cmdModelTools },
  { name: "/synonyms", run: cmdSynonyms },
  { name: "/welcome", run: cmdWelcome },
  { name: "/check-update", run: cmdCheckUpdate },
  { name: "/quit", run: () => call("quit") },
];
