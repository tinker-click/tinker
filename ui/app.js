// TenKts host page: composer, slash commands, overlays, tasks, and the bridge
// that connects sandboxed widgets to the Rust backend.
//
// This file boots the page. The code lives in js/, by feature; every module is
// loaded here, in the order the page was written in.

import "./js/errors.js";
import "./js/core/apple-symbols.js";
import { invoke, setToken, status } from "./js/core/api.js";
import { app, input } from "./js/core/dom.js";
import { errText, L } from "./js/core/i18n.js";
import { flash, setCaption } from "./js/stage/layout.js";
import { autosize } from "./js/core/util.js";
import { front, layoutTasks, renderRail, restoreParked } from "./js/stage/tasks.js";
import "./js/share.js";
import "./js/widgets/frames.js";
import "./js/widgets/split.js";
import "./js/widgets/resize.js";
import "./js/widgets/windows.js";
import "./js/stage/browser.js";
import "./js/stage/choices.js";
import "./js/widgets/bridge.js";
import "./js/widgets/autofix.js";
import { wireAgentEvents } from "./js/agent.js";
import { maybeStartTour, wireTour } from "./js/onboarding.js";
import { pushDesktop } from "./js/theme-sync.js";
import "./js/overlays.js";
import { refreshSuggestData } from "./js/composer/suggest.js";
import "./js/composer/drop.js";
import { cmdLogin } from "./js/commands/account.js";
import { cmdMyAccount } from "./js/commands/my-account.js";
import { initAvatar } from "./js/core/avatar.js";
import { refreshStatus } from "./js/status.js";
import { nudgeUpdate } from "./js/update.js";
import { watchInbox } from "./js/inbox-watch.js";
import "./js/commands/appearance.js";
import "./js/commands/settings.js";
import "./js/commands/conversation.js";
import "./js/commands/my-apps.js";
import "./js/commands/versions.js";
import "./js/commands/app-files.js";
import "./js/commands/discover.js";
import "./js/commands/layouts.js";
import "./js/commands/folders.js";
import "./js/commands/files.js";
import "./js/commands/connectors.js";
import { unlockIfNeeded } from "./js/commands/security.js";
import { showStartCard, hasDraft, signInIfNeeded } from "./js/commands/signin.js";
import "./js/commands/registry.js";
import { ensureMenu } from "./js/menu.js";
import "./js/composer/input.js";
import "./js/composer/menu.js";
import "./js/composer/shortcuts.js";
import { syncDsAsk } from "./js/composer/ds-ask.js";

// The idle screen is hidden until the start-up status has decided what it holds (chips, status line), so nothing shifts after it first shows.
const settle = () => app.classList.remove("booting");
setTimeout(settle, 2500);

(async function boot() {
  try {
    setToken(await invoke("get_session_token"));
  } catch {
    document.body.innerHTML = `<p style='padding:2rem'>${L("msg.restart")}</p>`;
    return;
  }
  // The saved language, so even the unlock dialog is in it (the status may be unavailable while locked).
  await refreshStatus().catch(() => {});
  initAvatar(() => cmdMyAccount().catch((e) => flash(errText(e), true)));
  await ensureMenu();
  pushDesktop();
  // Until someone has signed in, the app opens on the onboarding instead of the sign-in card; signing in is asked for when it is needed (or with /tinker-login).
  // A draft left by a server switch means someone was mid sign-in: the card comes straight back for them.
  if (status?.auth?.required && !status.auth.signed_in && !hasDraft()) {
    wireAgentEvents();
    wireTour();
    autosize();
    renderRail();
    layoutTasks();
    maybeStartTour();
    settle();
    input.focus();
    nudgeUpdate();
    watchInbox(); // starts telling once someone signs in
    return;
  }
  await signInIfNeeded();
  await unlockIfNeeded();
  wireAgentEvents();
  wireTour();
  await refreshStatus();
  refreshSuggestData();
  autosize();
  renderRail();
  layoutTasks();
  await restoreParked();
  if (!status.ready) {
    setCaption(front, { html: L(status.provider ? "msg.boot_model" : "msg.boot_login") });
  }
  maybeStartTour();
  settle();
  // Offline (`--host-local`): no account to sign up with, so a missing model goes straight to the login card.
  if (status.offline && !status.ready) await cmdLogin().catch((e) => flash(errText(e), true));
  input.focus();
  // Signed in just now or with a saved session: a user starts from their apps or the gallery.
  showStartCard();
  syncDsAsk();
  nudgeUpdate();
  watchInbox();
})();
