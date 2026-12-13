// View > Allowed domains: the hosts whose web requests and pages open without asking.

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { esc } from "../core/util.js";
import { showOverlay } from "../overlays.js";

export async function cmdAllowedDomains() {
  let hosts = (await call("get_settings")).allowed_hosts;
  await showOverlay("allowed-domains", (card, close) => {
    card.classList.add("settings", "allowed-domains");
    const render = () => {
      card.innerHTML = `<div><h2>${L("settings.hosts")}</h2></div>
        <p class="desc">${L("settings.hosts.desc")}</p>
        <ul class="host-list">${hosts.length
          ? hosts.map((h) => `<li><span>${esc(h)}</span>
              <button type="button" class="ghost" data-host="${esc(h)}" aria-label="${esc(L("settings.hosts.remove", { host: h }))}">${L("common.delete")}</button></li>`).join("")
          : `<li class="empty">${L("common.none")}</li>`}</ul>
        <div class="actions"><button type="button" class="primary done">${L("common.done")}</button></div>`;
      card.querySelectorAll("[data-host]").forEach((b) =>
        b.addEventListener("click", async () => {
          try {
            hosts = (await call("revoke_host", { host: b.dataset.host })).allowed_hosts;
          } catch (e) {
            flash(errText(e), true);
          }
          render();
        }));
      card.querySelector(".done").addEventListener("click", () => close(null));
      card.querySelector(".done").focus();
    };
    render();
    return { onEnter: () => close(null) };
  });
}
