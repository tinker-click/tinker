// /soundfonts: the instruments music apps play through tk.synth (src-tauri/src/soundfonts.rs).
// Download a font from the list, use it in every app, delete it, or add one from a link or a file.
// Fonts stay on this computer.

import { call, listen } from "../core/api.js";
import { errText, L, rawErr } from "../core/i18n.js";
import { esc } from "../core/util.js";
import { flash } from "../stage/layout.js";
import { front } from "../stage/tasks.js";
import { openBrowser } from "../stage/browser.js";
import { showOverlay } from "../overlays.js";

/** Downloads over this size ask first. */
const LARGE = 100 * 1048576;

const size = (n) =>
  n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(0)} KB` : n < 1073741824 ? `${(n / 1048576).toFixed(0)} MB` : `${(n / 1073741824).toFixed(1)} GB`;

/** The backend's messages (soundfonts.rs) that have words of their own here. */
const ERRORS = new Map([
  ["This file is not a SoundFont (SF2, SF3 or DLS).", "sf.err_not_font"],
  ["There is no SoundFont in this zip file.", "sf.err_no_font_in_zip"],
  ["This SoundFont is larger than 2 GB.", "sf.err_too_large"],
  ["The downloaded file is not the one expected; it may have changed at its source.", "sf.err_changed"],
  ["This SoundFont is already downloading.", "sf.err_busy"],
  ["Download this SoundFont first.", "sf.err_not_downloaded"],
]);
const CANCELLED = "Download cancelled.";
const sfErr = (e) => {
  const text = rawErr(e);
  if (ERRORS.has(text)) return L(ERRORS.get(text));
  const m = /^Could not download the SoundFont: (.*)$/s.exec(text);
  return m ? L("sf.err_download", { a: m[1] }) : errText(e);
};

/** Tell every open app the font changed: tk.synth swaps it in (widget_kit.js). */
const announce = () => {
  for (const f of document.querySelectorAll("iframe.widget")) f.contentWindow?.postMessage({ __tenkts: "soundfont" }, "*");
};

export async function cmdSoundfonts() {
  let view;
  try {
    view = await call("soundfonts_list");
  } catch (e) {
    return flash(errText(e), true);
  }
  /** Progress of the downloads under way, by id: {done, total}. */
  const progress = new Map(view.downloading.map((id) => [id, { done: 0, total: null }]));
  let rerender = () => {};
  const unlisten = await listen("soundfont://progress", (e) => {
    const { id, done, total } = e.payload || {};
    progress.set(id, { done, total });
    rerender(id);
  });

  await showOverlay("soundfonts", (card, close) => {
    card.classList.add("soundfonts");
    card.innerHTML = `<div><h2>${esc(L("sf.heading"))}</h2><p class="sub">${esc(L("sf.sub"))}</p></div>
      <ul class="list sf-list" aria-label="${esc(L("sf.heading"))}"></ul>
      <form class="sf-add">
        <input class="text" name="url" type="url" placeholder="${esc(L("sf.url_placeholder"))}" spellcheck="false" autocomplete="off" aria-label="${esc(L("sf.url_placeholder"))}">
        <button type="submit">${esc(L("sf.add_url"))}</button>
        <button type="button" class="sf-file">${esc(L("sf.add_file"))}</button>
      </form>
      <p class="err" hidden></p>
      <p class="note">${esc(L("sf.note"))}</p>
      <div class="actions"><button type="button" class="cancel">${esc(L("common.close"))}</button></div>`;
    const $c = (s) => card.querySelector(s);
    const listEl = $c(".sf-list"), err = $c(".err"), addForm = $c(".sf-add");
    const fail = (msg) => ((err.textContent = msg), (err.hidden = !msg));

    /** The built-in and listed fonts are described in the interface's language. */
    const about = (f) => {
      const key = `sf.about.${f.id}`;
      const text = f.kind === "added" ? key : L(key);
      return text === key ? f.about || "" : text;
    };
    const meta = (f) => [f.author, f.size ? size(f.size) : "", f.license].filter(Boolean).join(" · ");
    const bar = (id) => {
      const p = progress.get(id);
      const pct = p?.total ? Math.min(100, Math.round((p.done / p.total) * 100)) : null;
      return `<span class="sf-progress" role="progressbar" aria-valuemin="0" aria-valuemax="100"${pct == null ? "" : ` aria-valuenow="${pct}"`}>
        <span class="sf-bar"><span style="width:${pct ?? 0}%"></span></span>
        <span class="sf-pct">${pct == null ? esc(size(p?.done || 0)) : `${pct}%`}</span></span>
        <button type="button" data-do="cancel">${esc(L("common.cancel"))}</button>`;
    };
    const buttons = (f) => {
      if (progress.has(f.id)) return bar(f.id);
      const out = [];
      if (f.current) out.push(`<span class="sf-badge">${esc(L("sf.in_use"))}</span>`);
      else if (f.downloaded) out.push(`<button type="button" class="primary" data-do="use">${esc(L("sf.use"))}</button>`);
      if (!f.downloaded && f.url) out.push(`<button type="button" data-do="download">${esc(f.size ? L("sf.download_size", { size: size(f.size) }) : L("sf.download"))}</button>`);
      if (f.kind === "added") out.push(`<button type="button" class="sf-danger" data-do="delete">${esc(L("sf.remove"))}</button>`);
      else if (f.kind === "curated" && f.downloaded) out.push(`<button type="button" class="sf-danger" data-do="delete">${esc(L("common.delete"))}</button>`);
      return out.join("");
    };
    const row = (f) => {
      const li = document.createElement("li");
      li.dataset.id = f.id;
      li.className = f.current ? "current" : "";
      li.innerHTML = `<span class="label"><span class="name"></span><span class="detail about"></span><span class="detail meta"></span></span>
        <span class="row-actions">${buttons(f)}</span>`;
      li.querySelector(".name").textContent = f.name;
      li.querySelector(".about").textContent = about(f);
      li.querySelector(".meta").textContent = meta(f);
      if (f.homepage || f.license_url) {
        const links = li.querySelector(".meta");
        for (const [key, url] of [["sf.website", f.homepage], ["sf.license", f.license_url]]) {
          if (!url) continue;
          const a = document.createElement("button");
          a.type = "button";
          a.className = "sf-link";
          a.textContent = L(key);
          a.title = url;
          a.addEventListener("click", () => (close(null), openBrowser(front, url)));
          links.append(" · ", a);
        }
      }
      return li;
    };
    const render = () => listEl.replaceChildren(...view.fonts.map(row));
    rerender = (id) => {
      const li = listEl.querySelector(`li[data-id="${CSS.escape(id)}"]`);
      const f = view.fonts.find((x) => x.id === id);
      if (li && f) li.querySelector(".row-actions").innerHTML = buttons(f);
    };

    const download = async (f) => {
      if (f.size > LARGE && !(await confirm(L("sf.large_confirm", { name: f.name, size: size(f.size) })))) return;
      fail("");
      progress.set(f.id, { done: 0, total: f.size || null });
      rerender(f.id);
      try {
        view = await call("soundfont_download", { id: f.id });
        flash(L("sf.downloaded", { name: f.name }));
      } catch (e) {
        if (rawErr(e) !== CANCELLED) {
          fail(sfErr(e));
          flash(L("sf.download_failed", { name: f.name }), true);
        }
      } finally {
        progress.delete(f.id);
      }
      if (card.isConnected) render();
    };
    const act = async (f, what) => {
      fail("");
      try {
        if (what === "download") return download(f);
        if (what === "cancel") return call("soundfont_cancel", { id: f.id });
        if (what === "use") {
          view = await call("soundfont_use", { id: f.id });
          announce();
          flash(L("sf.now_using", { name: f.name }));
        }
        if (what === "delete") {
          if (!(await confirm(L(f.kind === "added" ? "sf.remove_confirm" : "sf.delete_confirm", { name: f.name })))) return;
          const was = f.current;
          view = await call("soundfont_delete", { id: f.id });
          if (was) announce();
        }
      } catch (e) {
        return fail(sfErr(e));
      }
      render();
    };
    listEl.addEventListener("click", (e) => {
      const btn = e.target.closest("button[data-do]");
      const f = btn && view.fonts.find((x) => x.id === btn.closest("li").dataset.id);
      if (f) act(f, btn.dataset.do);
    });

    addForm.addEventListener("submit", async (e) => {
      e.preventDefault();
      const url = addForm.elements.url.value.trim();
      if (!url) return addForm.elements.url.focus();
      fail("");
      let id;
      try {
        [view, id] = await call("soundfont_add_url", { url });
      } catch (e) {
        return fail(sfErr(e));
      }
      addForm.elements.url.value = "";
      render();
      const f = view.fonts.find((x) => x.id === id);
      if (f && !f.downloaded) download(f);
    });
    $c(".sf-file").addEventListener("click", async () => {
      fail("");
      try {
        const next = await call("soundfont_add_file");
        if (!next) return;
        view = next;
      } catch (e) {
        return fail(sfErr(e));
      }
      render();
      flash(L("sf.added", { name: view.fonts[view.fonts.length - 1].name }));
    });

    const done = () => close(null);
    $c(".cancel").addEventListener("click", done);
    render();
    return { onEscape: done };
  });
  unlisten();
}
