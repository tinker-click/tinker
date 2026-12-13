// /security and the startup password.

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { esc } from "../core/util.js";
import { passwordField, wireEyes } from "../core/dom.js";
import { formCard, showOverlay } from "../overlays.js";

/** /security: how the secrets in the database (connector passwords) are protected. */
export async function cmdSecurity() {
  for (;;) {
    const v = await call("vault_status");
    const action = await showOverlay("settings", (card, close) => {
      const pw = v.mode === "password";
      card.innerHTML = `<div><h2>${L("sec.heading")}</h2></div>
        <p class="desc">${L("sec.desc")}</p>
        <div class="setting-row"><span><strong>${L(pw ? "sec.password" : "sec.keychain")}</strong>
          <span class="desc">${L(pw ? "sec.password.desc" : "sec.keychain.desc")}</span></span></div>
        ${v.error ? `<p class="err">${esc(v.error)}</p>` : ""}
        <div class="actions">
          ${pw ? `<button type="button" id="sc-remove" style="margin-right:auto">${L("sec.remove")}</button>` : ""}
          <button type="button" id="sc-set">${L(pw ? "sec.change" : "sec.set")}</button>
          <button type="button" class="primary" id="sc-close">${L("common.done")}</button>
        </div>`;
      card.querySelector("#sc-set").addEventListener("click", () => close("set"));
      card.querySelector("#sc-remove")?.addEventListener("click", () => close("remove"));
      card.querySelector("#sc-close").addEventListener("click", () => close(null));
      card.querySelector("#sc-close").focus();
      return { onEnter: () => close(null) };
    });
    if (!action) return;
    const pw = v.mode === "password";
    try {
      if (action === "remove") {
        const f = await formCard({
          heading: L("sec.remove.heading"),
          note: L("sec.remove.note"),
          fields: [{ name: "current", label: L("sec.current"), type: "password", raw: true }],
          submitLabel: L("common.remove"),
        });
        if (f) {
          await call("vault_remove_password", { current: f.current });
          flash(L("sec.removed"));
        }
      } else {
        const f = await formCard({
          heading: L(pw ? "sec.change.heading" : "sec.set.heading"),
          note: L("sec.set.note"),
          fields: [
            ...(pw ? [{ name: "current", label: L("sec.current"), type: "password", raw: true }] : []),
            { name: "password", label: L("sec.new"), type: "password", raw: true },
            { name: "again", label: L("sec.again"), type: "password", raw: true },
          ],
          submitLabel: L("common.save"),
        });
        if (f) {
          if (f.password !== f.again) throw new Error(L("sec.mismatch"));
          await call("vault_set_password", { current: f.current ?? "", password: f.password });
          flash(L(pw ? "sec.changed" : "sec.was_set"));
        }
      }
    } catch (e) {
      flash(errText(e), true);
    }
  }
}

/** With a startup password set, nothing works until it is entered. */
export async function unlockIfNeeded() {
  for (;;) {
    const v = await call("vault_status");
    if (!v.locked) return;
    let error = "";
    for (;;) {
      const res = await showOverlay("lock", (card, close) => {
        card.innerHTML = `<div><h2>${L("lock.heading")}</h2><p class="sub">${L("lock.sub")}</p></div>
          ${passwordField(`<input class="text" id="lk-pw" type="password" autocomplete="current-password" spellcheck="false" aria-label="${esc(L("lock.password"))}">`)}
          <p class="err" id="lk-err"></p>
          <div class="actions"><button type="button" class="ghost" id="lk-forgot" style="margin-right:auto">${L("lock.forgot")}</button>
          <button type="button" id="lk-quit">${L("lock.quit")}</button><button type="button" class="primary" id="lk-go">${L("lock.unlock")}</button></div>`;
        wireEyes(card);
        card.querySelector("#lk-err").textContent = error;
        const pw = card.querySelector("#lk-pw");
        const go = () => close({ password: pw.value });
        card.querySelector("#lk-go").addEventListener("click", go);
        card.querySelector("#lk-quit").addEventListener("click", () => call("quit"));
        card.querySelector("#lk-forgot").addEventListener("click", () => close({ forgot: true }));
        pw.focus();
        return { onEnter: go, onEscape: () => {} };
      });
      if (!res) continue;
      if (res.forgot) {
        if (await confirm(L("lock.erase_confirm"))) {
          await call("vault_reset");
          return;
        }
        continue;
      }
      try {
        await call("vault_unlock", { password: res.password });
        return;
      } catch (e) {
        error = errText(e);
      }
    }
  }
}
