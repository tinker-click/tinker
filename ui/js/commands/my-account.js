// View > My account… and /my-account: who is signed in, their credit and the button to add more, what they used
// of the model this month, and their data: a copy of all of it, what was sent to the model, the privacy notice, sending
// error reports, and deleting their apps, their files or the whole account (the GDPR's rights of access, portability and erasure).
// The usage, the copy and deleting the account are the server's (`server/src/account.rs`); with the library on this
// computer there is no account, and the copy is the library itself.

import { call, setStatus, status } from "../core/api.js";
import { L, errText } from "../core/i18n.js";
import { esc } from "../core/util.js";
import { flash } from "../stage/layout.js";
import { showOverlay } from "../overlays.js";
import { refreshStatus } from "../status.js";
import { PRIVACY_NOTICE_URL } from "./settings.js";
import { currentPicture, pictureFromFile, saveAvatar } from "../core/avatar.js";
import { billingState, offBilling, onBilling, openPage, refreshBilling } from "./billing.js";
import { creditRows, group, row, usageRows } from "./account-rows.js";
import { endSession } from "./signin.js";
import { COMMANDS, isAvailable } from "./registry.js";

export async function cmdMyAccount() {
  await refreshStatus();
  const api = status.storage === "api";
  const user = status.auth?.user;
  // Asked while the card shows: the server may be slow, or (Tinker for the web) not answer some of these at all.
  let settings = null;
  let files = null;
  let usage = undefined;
  refreshBilling();
  await showOverlay("settings", (card, close, signal) => {
    card.className = "settings my-account";
    let warning = false;
    // The card element is shared by every overlay: once this one closes, nothing more is drawn in it.
    let open = true;

    const render = () => {
      if (warning || !open) return;
      const b = billingState();
      const apps = settings ? L("count.apps", { n: settings.saved_apps }) : L("account.loading");
      const fileLine = files ? L("settings.files.line", { files: L("count.files", { n: files.files }), folders: L("count.folders", { n: files.folders }) }) : L("account.loading");
      const privacyLog = isAvailable("/privacy-log");
      card.innerHTML = `<div><h2>${esc(L("account.heading"))}</h2></div>
        <div class="set-cols"><div class="set-col">
        ${group("acc-who", L("account.group.account"), [
          row("acc-user", api && user ? [user.name, user.email].filter((v, i, a) => v && a.indexOf(v) === i).join(" · ") : L("account.local"),
            api ? `${L("role." + status.role)} · ${status.storage_location}` : L("account.local.desc", { path: status.storage_location || "" })),
          status.me && row("acc-picture", L("account.picture"), L("account.picture.desc"), L(currentPicture() ? "avatar.change" : "avatar.add")),
          status.me && currentPicture() && row("acc-picture-off", L("avatar.remove"), "", L("common.delete")),
        ].filter(Boolean))}
        <input type="file" id="acc-picture-file" hidden accept="image/png,image/jpeg,image/webp,image/gif,image/heic">
        ${b.payments ? group("acc-billing", L("account.group.credit"), creditRows(b)) : ""}
        ${group("acc-usage", L("account.group.usage"), usageRows(usage), usage ? L("account.usage.note") : "")}
        </div><div class="set-col">
        ${group("acc-data", L("account.group.data"), [
          row("acc-download", L("account.download"), L(api ? "account.download.desc" : "account.download.desc_local"), L("account.download.button")),
          privacyLog && row("acc-log", L("account.privacy_log"), L("cmd./privacy-log"), L("common.open")),
          row("acc-notice", L("register.privacy"), L("settings.privacy.desc"), L("common.open")),
          `<label class="toggle" id="acc-reports"><input type="checkbox"${api ? "" : " disabled"}>
            <span><strong>${esc(L("settings.error_reports"))}</strong>
            <span class="desc">${esc(L(api ? "settings.error_reports.desc" : "settings.error_reports.desc_local"))}</span></span></label>`,
        ].filter(Boolean), L("account.data.note"), true)}
        ${group("acc-delete", L("account.group.delete"), [
          row("acc-apps", L("settings.library.clear"), apps, L("common.delete")),
          row("acc-files", L("settings.files.clear"), fileLine, L("common.delete")),
          api && row("acc-account", L("account.delete"), L("account.delete.desc"), L("account.delete.button")),
        ].filter(Boolean))}
        </div></div>
        <p class="note" aria-live="polite"></p>
        <div class="actions"><button type="button" class="primary" id="acc-close">${esc(L("common.done"))}</button></div>`;
      const note = card.querySelector(".note");
      const say = (text, error = false) => ((note.textContent = text), (note.className = error ? "err" : "note"));
      const on = (id, fn) => card.querySelector(`#${id} button`)?.addEventListener("click", fn);
      on("acc-credit", () => openPage(note));
      on("acc-download", async (e) => {
        const btn = e.currentTarget;
        btn.disabled = true;
        say(L("account.download.working"));
        try {
          const path = await call("export_my_data");
          say(path ? L("account.download.done", { path }) : "");
        } catch (err) {
          say(errText(err), true);
        } finally {
          btn.disabled = false;
        }
      });
      // The picture in the corner: picked here, made small, and sent to the server at once.
      const pictureFile = card.querySelector("#acc-picture-file");
      on("acc-picture", () => pictureFile.click());
      pictureFile.addEventListener("change", async () => {
        const file = pictureFile.files?.[0];
        pictureFile.value = "";
        if (!file) return;
        try {
          await saveAvatar(await pictureFromFile(file));
          render();
        } catch (err) {
          say(errText(err), true);
        }
      });
      on("acc-picture-off", async () => {
        try {
          await saveAvatar(null);
          render();
        } catch (err) {
          say(errText(err), true);
        }
      });
      on("acc-log", async () => {
        close(null);
        await COMMANDS.find((c) => c.name === "/privacy-log").run("");
      });
      on("acc-notice", () => call("open_link", { url: PRIVACY_NOTICE_URL }).catch((err) => say(errText(err), true)));
      // A local library never reports: the box shows off and cannot be changed.
      const reports = card.querySelector("#acc-reports input");
      reports.checked = api && status.error_reports !== false;
      reports.addEventListener("change", async () => {
        try {
          setStatus(await call("set_error_reports", { enabled: reports.checked }));
        } catch (err) {
          say(errText(err), true);
          reports.checked = status.error_reports !== false;
        }
      });
      const appsBtn = card.querySelector("#acc-apps button");
      if (appsBtn) appsBtn.disabled = !settings?.saved_apps;
      on("acc-apps", () => warn({
        title: L("settings.library.warn.title"),
        body: L("settings.library.warn.body", { n: settings.saved_apps }),
        run: async () => (settings = await call("clear_library")),
      }));
      const filesBtn = card.querySelector("#acc-files button");
      if (filesBtn) filesBtn.disabled = !files || (!files.files && !files.folders);
      on("acc-files", () => warn({
        title: L("settings.files.warn.title"),
        body: L("settings.files.warn.body", { files: L("count.files", { n: files.files }), folders: L("count.folders", { n: files.folders }) }),
        ack: L("settings.files.warn.ack"),
        run: async () => (files = await call("clear_files")),
      }));
      on("acc-account", () => warn({
        title: L("account.delete.warn.title"),
        body: L("account.delete.warn.body", { email: user?.email || "" }),
        type: user?.email || "",
        yes: L("account.delete.button"),
        run: async (email) => {
          close(null);
          await endSession(() => call("delete_account", { email }), L("account.deleted"));
        },
      }));
      card.querySelector("#acc-close").addEventListener("click", () => close(null));
      card.querySelector("#acc-close").focus();
    };

    /** A full-card warning in place of the account; Cancel (the default) goes back, and Enter never confirms it.
     * With `ack`, the delete button stays off until that box is ticked; with `type`, until that text is typed. */
    const warn = ({ title, body, ack, type, yes: yesLabel, run }) => {
      warning = true;
      card.innerHTML = `<div class="clear-warning" role="alertdialog" aria-labelledby="warn-title">
          <div class="warn-icon" aria-hidden="true">⚠</div>
          <h2 id="warn-title"></h2><p class="sub"></p>
          ${ack ? `<label class="toggle warn-ack"><input type="checkbox" id="warn-ack"><span><strong></strong></span></label>` : ""}
          ${type ? `<label class="warn-type"><span></span><input type="email" id="warn-type" autocomplete="off" spellcheck="false"></label>` : ""}
          <p class="err" aria-live="polite"></p></div>
        <div class="actions"><button type="button" class="primary" id="warn-cancel">${esc(L("common.cancel"))}<kbd>${esc(L("help.k.esc"))}</kbd></button>
        <button type="button" class="danger" id="warn-yes"></button></div>`;
      card.querySelector("#warn-title").textContent = title;
      card.querySelector(".sub").textContent = body;
      const yes = card.querySelector("#warn-yes");
      yes.textContent = yesLabel || L("settings.library.warn.yes");
      const err = card.querySelector(".clear-warning .err");
      const box = card.querySelector("#warn-ack");
      const typed = card.querySelector("#warn-type");
      const ready = () => (yes.disabled = (box && !box.checked) || (typed && typed.value.trim().toLowerCase() !== type.toLowerCase()));
      if (box) box.closest("label").querySelector("strong").textContent = ack;
      if (typed) {
        typed.closest("label").querySelector("span").textContent = L("account.delete.type");
        typed.addEventListener("input", ready);
      }
      box?.addEventListener("change", ready);
      ready();
      const back = () => ((warning = false), render());
      card.querySelector("#warn-cancel").addEventListener("click", back);
      yes.addEventListener("click", async () => {
        yes.disabled = true;
        try {
          await run(typed?.value.trim());
          if (open) back();
        } catch (e) {
          // Deleting the account can be refused (the only administrator, a plan that still renews): say why, here.
          err.textContent = errText(e);
          ready();
        }
      });
      (typed || card.querySelector("#warn-cancel")).focus();
    };

    render();
    onBilling(render);
    signal.addEventListener("abort", () => ((open = false), offBilling(render)));
    call("get_settings").then((s) => ((settings = s), render())).catch(() => {});
    call("count_files").then((n) => ((files = n), render())).catch(() => {});
    call("account_usage").then((u) => ((usage = u), render())).catch(() => ((usage = null), render()));
    return {
      onEnter: () => (warning ? card.querySelector("#warn-cancel").click() : close(null)),
      onEscape: () => (warning ? card.querySelector("#warn-cancel").click() : close(null)),
    };
  });
}
