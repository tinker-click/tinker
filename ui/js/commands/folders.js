// /folders.

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { esc } from "../core/util.js";
import { formCard, showOverlay } from "../overlays.js";

/** /folders: the folders the model and its apps may read from and add to (deleting always asks). */
export async function cmdFolders() {
  let folders = await call("get_folders");
  for (;;) {
    const action = await showOverlay("settings", (card, close) => {
      card.classList.add("settings", "folders");
      const render = () => {
        card.innerHTML = `<div><h2>${L("folders.heading")}</h2></div>
          <p class="desc">${L("folders.desc")}</p>
          <ul class="host-list">${folders.length
            ? folders.map((f) => `<li><span class="fo-item"><strong>${esc(f.name)}</strong><span class="desc">${esc(f.path)}</span></span>
                <button type="button" class="ghost" data-name="${esc(f.name)}" aria-label="${esc(L("folders.stop", { name: f.name }))}">${L("common.remove")}</button></li>`).join("")
            : `<li class="empty">${L("folders.none")}</li>`}</ul>
          <div class="actions"><button type="button" id="fo-add">${L("folders.add")}</button>
          <button type="button" class="primary" id="fo-close">${L("common.done")}</button></div>`;
        card.querySelectorAll("[data-name]").forEach((b) =>
          b.addEventListener("click", async () => {
            try {
              folders = await call("remove_folder", { name: b.dataset.name });
            } catch (e) {
              flash(errText(e), true);
            }
            render();
          }));
        card.querySelector("#fo-add").addEventListener("click", () => close("add"));
        card.querySelector("#fo-close").addEventListener("click", () => close(null));
        card.querySelector("#fo-close").focus();
      };
      render();
      return { onEnter: () => close(null) };
    });
    if (action !== "add") return;
    const path = await call("pick_folder");
    if (!path) continue;
    const base = path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || "folder";
    const values = await formCard({
      heading: L("folders.share"),
      sub: path,
      note: L("folders.share.note"),
      fields: [{ name: "name", label: L("common.name"), value: base.toLowerCase().replace(/[^a-z0-9_-]+/g, "-").replace(/^-+|-+$/g, "") }],
      submitLabel: L("folders.share.button"),
    });
    if (!values) continue;
    try {
      folders = await call("add_folder", { name: values.name, path });
    } catch (e) {
      flash(errText(e), true);
    }
  }
}
