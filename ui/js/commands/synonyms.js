// /synonyms: give a slash command another name.

import { L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { showOverlay } from "../overlays.js";
import { COMMANDS } from "./registry.js";
import { loadAliases, saveAliases } from "./aliases.js";

export async function cmdSynonyms() {
  await showOverlay("synonyms", (card, close) => {
    card.classList.add("synonyms");
    const cmds = COMMANDS.filter((c) => c.name !== "/synonyms");
    card.innerHTML = `<div><h2>${L("syn.heading")}</h2><p class="sub">${L("syn.sub")}</p></div>
      <input class="filter" placeholder="${L("picker.filter")}" spellcheck="false" autocomplete="off">
      <ul class="list syn-cmds" role="listbox"></ul>
      <form class="syn-edit" hidden>
        <div class="syn-arrow"><code class="syn-new"></code><span>→</span><code class="syn-orig"></code></div>
        <input type="text" class="text syn-name" placeholder="${L("syn.placeholder")}" spellcheck="false" autocomplete="off">
        <div class="actions">
          <button type="button" class="syn-clear">${L("syn.remove")}</button>
          <button type="submit" class="primary">${L("common.save")}</button>
        </div>
      </form>
      <p class="err" hidden></p>
      <div class="actions"><button type="button" class="cancel">${L("common.close")}</button></div>`;
    const $c = (s) => card.querySelector(s);
    const list = $c(".syn-cmds"), box = $c(".filter"), form = $c(".syn-edit"), name = $c(".syn-name"), err = $c(".err");
    let aliases = loadAliases();
    let sel = null; // the command being edited

    const fail = (msg) => ((err.textContent = msg), (err.hidden = !msg));
    const edit = (c) => {
      sel = c;
      fail("");
      form.hidden = false;
      name.value = aliases[c.name] || "";
      $c(".syn-orig").textContent = c.name;
      $c(".syn-new").textContent = aliases[c.name] || "/…";
      $c(".syn-clear").hidden = !aliases[c.name];
      render();
      name.focus();
      name.select();
    };
    const render = () => {
      const q = box.value.trim().toLowerCase();
      const shown = cmds.filter((c) => !q || `${c.name} ${aliases[c.name] || ""} ${L("cmd." + c.name)}`.toLowerCase().includes(q));
      list.replaceChildren(
        ...shown.map((c) => {
          const li = document.createElement("li");
          li.className = c === sel ? "sel" : "";
          li.setAttribute("role", "option");
          li.innerHTML = `<span class="label"></span><span class="detail"></span><span class="syn-chip"></span>`;
          li.querySelector(".label").textContent = c.name;
          li.querySelector(".detail").textContent = L("cmd." + c.name);
          const chip = li.querySelector(".syn-chip");
          chip.textContent = aliases[c.name] || "";
          chip.hidden = !aliases[c.name];
          li.addEventListener("click", () => edit(c));
          return li;
        })
      );
      list.querySelector(".sel")?.scrollIntoView({ block: "nearest" });
    };
    const store = (value) => {
      if (value) aliases[sel.name] = value;
      else delete aliases[sel.name];
      saveAliases(aliases);
      flash(L(value ? "syn.saved" : "syn.removed", { name: sel.name, synonym: value }));
      edit(sel);
    };

    name.addEventListener("input", () => ($c(".syn-new").textContent = name.value.trim() || "/…"));
    box.addEventListener("input", render);
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      let v = name.value.trim().toLowerCase();
      if (v && !v.startsWith("/")) v = "/" + v;
      if (v && !/^\/[^\s/]+$/.test(v)) return fail(L("syn.invalid"));
      const taken = v && (COMMANDS.some((c) => c.name === v && c !== sel)
        || Object.entries(aliases).some(([o, a]) => o !== sel.name && a.toLowerCase() === v));
      if (taken) return fail(L("syn.taken", { name: v }));
      store(v);
    });
    $c(".syn-clear").addEventListener("click", () => store(""));
    $c(".cancel").addEventListener("click", () => close(null));
    render();
    box.focus();
    return { onEscape: () => close(null) };
  });
}
