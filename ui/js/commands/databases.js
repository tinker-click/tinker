// /databases (View > Databases): the databases made from CSV and Excel files; build one again from its file or delete it.

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { esc, ago } from "../core/util.js";
import { showOverlay } from "../overlays.js";
import { tabular } from "./files.js";

const sizeText = (n) => (n >= 1048576 ? `${(n / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1024))} KB`);

export async function cmdDatabases() {
  let items = await call("databases_list");
  await showOverlay("databases", (card, close) => {
    card.classList.add("wide");
    card.style.position = "relative";
    card.innerHTML = `<div><h2>${L("databases.heading")}</h2><p class="sub"></p></div>
      <ul class="lib-list" role="list"></ul>
      <p class="note empty" hidden></p>
      <div class="actions"><button type="button" class="primary done">${L("common.done")}</button></div>`;
    const sub = card.querySelector(".sub");
    const list = card.querySelector(".lib-list");
    const empty = card.querySelector(".empty");

    // A picker of the stored CSV and Excel files, drawn over this card (a second overlay would queue behind it).
    let answer = null;
    const pickFile = async () => {
      // Asked by extension, so that among many files the older spreadsheets are not left out (".xls" finds all of Excel's).
      const found = (await Promise.all([".csv", ".xls"].map((query) => call("vfiles_list", { query })))).flat();
      const files = [...new Map(found.filter((f) => tabular(f.name)).map((f) => [f.id, f])).values()].sort((a, b) => b.created_at - a.created_at);
      return new Promise((resolve) => {
        const veil = document.createElement("div");
        veil.className = "dconfirm";
        veil.innerHTML = `<div class="box" role="dialog" aria-modal="true"><h3>${esc(L("databases.relink.heading"))}</h3><p class="sub"></p>
          <ul class="lib-list" role="list"></ul>
          <div class="actions"><button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button></div></div>`;
        const done = (file) => {
          answer = null;
          veil.remove();
          resolve(file);
        };
        answer = () => done(null);
        veil.querySelector(".sub").textContent = L(files.length ? "databases.relink.sub" : "databases.relink.none");
        veil.querySelector(".lib-list").append(
          ...files.map((f) => {
            const li = document.createElement("li");
            li.tabIndex = 0;
            li.innerHTML = `<span class="body"><span class="t"></span></span>`;
            li.querySelector(".t").textContent = f.name;
            li.addEventListener("click", () => done(f));
            li.addEventListener("keydown", (e) => e.key === "Enter" && (e.preventDefault(), e.stopPropagation(), done(f)));
            return li;
          })
        );
        veil.querySelector(".cancel").addEventListener("click", () => done(null));
        veil.addEventListener("mousedown", (e) => e.target === veil && done(null));
        card.append(veil);
        (veil.querySelector("li") || veil.querySelector(".cancel")).focus();
      });
    };

    // First click arms a button, the second does it.
    const confirmable = (btn, label, action) => {
      let timer = 0;
      btn.addEventListener("click", async () => {
        if (!btn.classList.contains("armed")) {
          btn.classList.add("armed");
          btn.textContent = L("common.confirm");
          timer = setTimeout(() => {
            btn.classList.remove("armed");
            btn.textContent = label;
          }, 3000);
          return;
        }
        clearTimeout(timer);
        btn.disabled = true;
        try {
          await action();
        } catch (e) {
          btn.disabled = false;
          flash(errText(e), true);
        }
      });
    };

    const render = () => {
      sub.textContent = items.length ? L("count.databases", { n: items.length }) : L("databases.sub_none");
      empty.hidden = items.length > 0;
      empty.textContent = L("databases.empty");
      list.replaceChildren(
        ...items.map((d) => {
          const li = document.createElement("li");
          li.innerHTML = `<span class="body"><span class="t"></span><span class="p"></span></span>
            <button type="button" class="open" title="${esc(L("databases.recreate.title"))}">${L("databases.recreate")}</button>
            <button type="button" class="del" title="${esc(L("databases.delete.title"))}">${L("common.delete")}</button>`;
          li.querySelector(".t").textContent = d.name.replace(/\.sqlite$/i, "");
          const tables = d.tables.map((t) => L("files.create_db.table", { table: t.name, rows: t.rows })).join(", ");
          const missing = d.source && !d.source.available;
          const from = !d.source ? L("databases.from_unknown") : L(missing ? "databases.from_missing" : "databases.from", { file: d.source.file_name });
          const p = li.querySelector(".p");
          const origin = document.createElement("span");
          origin.textContent = from;
          origin.classList.toggle("missing", !!missing);
          p.append(origin, ` · ${sizeText(d.size)} · ${ago(d.modified)}${tables ? ` · ${tables}` : ""}`);
          p.title = p.textContent;
          const where = document.createElement("span");
          where.className = "p path";
          where.textContent = d.path;
          where.title = d.path;
          li.querySelector(".body").append(where);
          const again = li.querySelector(".open");
          const relink = !d.source || missing;
          if (relink) {
            again.textContent = L("databases.relink");
            again.title = L("databases.relink.title");
          }
          again.addEventListener("click", async () => {
            again.disabled = true;
            try {
              if (relink) {
                const file = await pickFile();
                if (!file) return (again.disabled = false);
                await call("database_relink", { name: d.name, id: file.id });
              } else {
                await call("database_recreate", { name: d.name });
                flash(L("databases.recreated", { name: d.name }));
              }
              items = await call("databases_list");
              render();
            } catch (err) {
              again.disabled = false;
              flash(errText(err), true);
            }
          });
          confirmable(li.querySelector(".del"), L("common.delete"), async () => {
            await call("database_delete", { name: d.name });
            items = items.filter((x) => x.name !== d.name);
            li.classList.add("gone");
            setTimeout(render, 180);
          });
          return li;
        })
      );
    };

    card.querySelector(".done").addEventListener("click", () => close(null));
    render();
    list.querySelector("button:not([disabled])")?.focus();
    // Esc closes the picker first, then the card.
    return { onEscape: () => (answer ? answer() : close(null)) };
  });
}
