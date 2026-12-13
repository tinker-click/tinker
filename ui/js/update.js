// Asking people to update when the server announces a newer version (`check_update`).
// "Later" waits a week, "Skip this version" waits for the next one; an update the
// server requires (older than its minimum) is asked about on every start.

import { call, listen } from "./core/api.js";
import { errText, L } from "./core/i18n.js";
import { flash } from "./stage/layout.js";
import { showOverlay } from "./overlays.js";

const KEY = "update.later"; // { version, until }: until 0 = skipped for good
const LATER_DAYS = 7;

function snoozed(version) {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) || "null");
    return v?.version === version && (v.until === 0 || Date.now() < v.until);
  } catch {
    return false;
  }
}

function snooze(version, days) {
  try {
    localStorage.setItem(KEY, JSON.stringify({ version, until: days ? Date.now() + days * 86400000 : 0 }));
  } catch {}
}

async function updateCard(n) {
  // A copy that cannot replace itself (a package manager's, a store's) sends people to the download page.
  let canInstall = await call("can_install_update").catch(() => false);
  return showOverlay("update", (card, close, signal) => {
    card.innerHTML = `<div><h2></h2><p class="sub"></p></div><p class="notes"></p>
      <div class="actions">${n.required ? "" : `<button type="button" class="skip"></button>`}
      <button type="button" class="later"><kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="primary get"></button></div>`;
    card.querySelector("h2").textContent = L(n.required ? "update.heading_required" : "update.heading");
    const sub = card.querySelector(".sub");
    const getBtn = card.querySelector(".get");
    const describe = () => {
      const key = n.required ? "update.body_required" : "update.body";
      sub.textContent = L(canInstall ? `${key}_install` : key, { current: n.current, latest: n.latest });
      getBtn.textContent = L(canInstall ? "update.install" : "update.download");
    };
    describe();
    const notes = card.querySelector(".notes");
    notes.textContent = n.notes;
    notes.hidden = !n.notes;
    card.querySelector(".later").prepend(L(n.required ? "update.not_now" : "update.later"));
    let installing = false;
    const later = () => {
      if (installing) return;
      if (!n.required) snooze(n.latest, LATER_DAYS);
      close(null);
    };
    const openPage = () => {
      call("open_link", { url: n.url }).catch((e) => flash(errText(e), true));
      close(null);
    };
    const setBusy = (busy) => {
      installing = busy;
      card.querySelectorAll("button").forEach((b) => (b.disabled = busy));
    };
    const install = async () => {
      setBusy(true);
      sub.textContent = L("update.installing");
      const unlisten = await listen("update://progress", (e) => {
        const { done, total } = e.payload || {};
        sub.textContent = total ? `${L("update.installing")} ${Math.floor((done / total) * 100)}%` : L("update.installing");
      });
      signal.addEventListener("abort", unlisten);
      try {
        // On success the app restarts here, into the new version.
        if (!(await call("install_update"))) openPage();
      } catch (e) {
        // A failed install leaves this copy as it was; the download page still works.
        flash(errText(e), true);
        canInstall = false;
        describe();
        setBusy(false);
      }
    };
    const get = () => {
      if (installing) return;
      if (canInstall) install();
      else openPage();
    };
    card.querySelector(".skip")?.addEventListener("click", () => {
      snooze(n.latest, 0);
      close(null);
    });
    card.querySelector(".skip")?.append(L("update.skip"));
    card.querySelector(".later").addEventListener("click", later);
    card.querySelector(".get").addEventListener("click", get);
    card.querySelector(".get").focus();
    return { onEscape: later, onEnter: get };
  });
}

/** At start: ask about a newer version, unless this one was put off. Never fails. */
export async function nudgeUpdate() {
  const n = await call("check_update").catch(() => null);
  if (n && (n.required || !snoozed(n.latest))) await updateCard(n);
}

/** `/check-update`: ask now, even about a version that was put off. */
export async function cmdCheckUpdate() {
  const n = await call("check_update");
  if (n) await updateCard(n);
  else flash(L("update.up_to_date"));
}
