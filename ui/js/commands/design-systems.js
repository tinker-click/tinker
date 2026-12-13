// /design-systems: the design systems the model wrote (create_design_system), kept with the
// account (src-tauri/src/commands/design_systems.rs), and the built-in ones that ship with the app;
// review, edit or delete them, and select the one new apps use (also asked in composer/ds-ask.js).
// A built-in one is read-only and can be copied under a new name. On a server the account's own
// can be made public. The list shows the built-in ones, the account's own or other people's
// public ones: those are read-only too, and using one gives the account its own copy.

import { call, status } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { esc } from "../core/util.js";
import { flash } from "../stage/layout.js";
import { showOverlay } from "../overlays.js";

/** "Primary: #e61a27 — Buttons, links", one per line; fonts the same with their family. */
const SEP = " — ";
const line = (head, value, use) => `${head}: ${value}${use ? SEP + use : ""}`;
const colorsText = (ds) => ds.colors.map((c) => line(c.name, c.value, c.use)).join("\n");
const fontsText = (ds) => ds.fonts.map((f) => line(f.role, f.family, f.use)).join("\n");

/** The lines of a colors or fonts box as objects; throws the line that does not read. */
function parseLines(text, [head, value], color) {
  return text.split("\n").map((l) => l.trim()).filter(Boolean).map((l) => {
    // A font family may hold hyphens (-apple-system), so only a dash with spaces splits off the use.
    const m = l.match(color
      ? /^(.+?)\s*:\s*(#[0-9a-f]{3,8})\b\s*(?:[—–-]\s*(.*))?$/i
      : /^(.+?)\s*:\s*(.+?)(?:\s+[—–]\s+(.*))?$/);
    if (!m) throw new Error(L(color ? "ds.bad_color" : "ds.bad_font", { line: l }));
    return { [head]: m[1], [value]: m[2], use: m[3] || "" };
  });
}

/** Little chips of a design system's first colors. */
const chips = (colors, n = 8) =>
  colors.slice(0, n).map((c) => `<span class="ds-chip" style="background:${esc(c.value)}" title="${esc(c.name)} ${esc(c.value)}"></span>`).join("");

export async function cmdDesignSystems() {
  let list, choice;
  try {
    [list, choice] = await Promise.all([call("get_design_systems"), call("get_design_system_choice")]);
  } catch (e) {
    return flash(errText(e), true);
  }
  await showOverlay("design-systems", (card, close) => {
    card.classList.add("design-systems");
    card.innerHTML = `<div><h2>${esc(L("ds.heading"))}</h2><p class="sub">${esc(L("ds.sub"))}</p></div>
      <p class="ds-current" hidden></p>
      <div class="ds-cols">
        <div class="ds-side">
          <select class="text ds-view" aria-label="${esc(L("ds.view"))}">
            <option value="default">${esc(L("ds.view_default"))}</option>
            <option value="mine">${esc(L("ds.view_mine"))}</option>
            <option value="public">${esc(L("ds.view_public"))}</option>
          </select>
          <ul class="list ds-list" role="listbox" aria-label="${esc(L("ds.heading"))}"></ul>
          <p class="ds-empty" hidden></p>
        </div>
        <form class="ds-edit" hidden>
          <p class="note ds-builtin" hidden></p>
          <label>${esc(L("ds.name"))}<input class="text" name="name" maxlength="60" spellcheck="false" autocomplete="off"></label>
          <label>${esc(L("ds.about"))}<input class="text" name="about" maxlength="300" autocomplete="off"></label>
          <label>${esc(L("ds.source"))}<input class="text" name="source" maxlength="500" spellcheck="false" autocomplete="off"></label>
          <label>${esc(L("ds.colors"))}<span class="ds-chips"></span><textarea name="colors" rows="6" spellcheck="false"></textarea><span class="note">${esc(L("ds.colors_hint"))}</span></label>
          <label>${esc(L("ds.fonts"))}<textarea name="fonts" rows="3" spellcheck="false"></textarea><span class="note">${esc(L("ds.fonts_hint"))}</span></label>
          <label>${esc(L("ds.guide"))}<textarea name="guide" rows="12" spellcheck="false"></textarea></label>
          <div class="ds-foot">
            <p class="err" hidden></p>
            <div class="ds-copy-row" hidden>
              <label>${esc(L("ds.copy_name"))}<input class="text" name="copyname" maxlength="60" spellcheck="false" autocomplete="off"></label>
              <div class="actions">
                <button type="button" class="ds-copy-cancel">${esc(L("common.cancel"))}</button>
                <button type="button" class="primary ds-copy-make">${esc(L("ds.copy_make"))}</button>
              </div>
            </div>
            <div class="actions">
              <button type="button" class="ds-delete">${esc(L("common.delete"))}</button>
              <button type="button" class="ds-copy">${esc(L("ds.copy"))}</button>
              <button type="button" class="ds-publish"></button>
              <button type="button" class="ds-select"></button>
              <button type="submit" class="primary ds-save">${esc(L("common.save"))}</button>
            </div>
          </div>
        </form>
      </div>
      <div class="actions"><button type="button" class="cancel">${esc(L("common.close"))}</button></div>`;
    const $c = (s) => card.querySelector(s);
    const listEl = $c(".ds-list"), form = $c(".ds-edit"), err = $c(".err"), empty = $c(".ds-empty"), current = $c(".ds-current");
    const viewEl = $c(".ds-view"), publishBtn = $c(".ds-publish"), copyRow = $c(".ds-copy-row");
    const f = form.elements;
    const onServer = !!status?.auth?.required;
    let sel = null; // the id being edited
    let dirty = false;
    // What the list shows: "default", "mine" or "public". It opens where the selected one is.
    let view = list.find((d) => d.id === choice.selected && !d.builtin) ? "mine" : "default";
    let shared = null; // other people's public ones, fetched afresh each time; null while on the way
    let sharedFailed = false;
    const shown = () => (view === "public" ? shared || [] : list.filter((d) => !d.builtin === (view === "mine")));
    const first = () => shown().find((d) => d.id === choice.selected) ?? shown()[0];

    const fail = (msg) => ((err.textContent = msg), (err.hidden = !msg));
    const leave = async () => !dirty || (await confirm(L("ds.discard")));
    const showChips = () => {
      let colors = [];
      try { colors = parseLines(f.colors.value, ["name", "value"], true); } catch (_) { /* shown on save */ }
      form.querySelector(".ds-chips").innerHTML = chips(colors, 48);
    };
    const edit = (ds) => {
      sel = ds?.id ?? null;
      dirty = false;
      fail("");
      form.hidden = !ds;
      const theirs = view === "public";
      const note = $c(".ds-builtin");
      note.hidden = !ds?.builtin && !theirs;
      note.textContent = theirs ? L("ds.shared", { name: ds?.owner_name ?? "" }) : L("ds.builtin");
      $c(".ds-delete").hidden = !!ds?.builtin || theirs;
      const fixed = theirs || !!ds?.builtin; // nothing to change or save
      $c(".ds-save").hidden = fixed;
      for (const el of form.querySelectorAll("input:not([name=copyname]), textarea")) el.readOnly = fixed;
      publishBtn.hidden = !onServer || fixed;
      $c(".ds-copy").hidden = !ds?.builtin;
      copyRow.hidden = true;
      showSelect();
      showPublish();
      if (ds) {
        f.name.value = ds.name;
        f.about.value = ds.about || "";
        f.source.value = ds.source || "";
        f.colors.value = colorsText(ds);
        f.fonts.value = fontsText(ds);
        f.guide.value = ds.guide || "";
        showChips();
        // Other people's come without their guides: only the one being read is fetched.
        if (theirs && ds.guide === undefined) {
          call("public_design_system", { id: ds.id })
            .then((full) => {
              ds.guide = full?.guide || "";
              if (sel === ds.id && view === "public") f.guide.value = ds.guide;
            })
            .catch(() => {});
        }
      }
      render();
    };
    const showSelect = () => ($c(".ds-select").textContent = L(sel && sel === choice.selected ? "ds.unselect" : "ds.select"));
    const showPublish = () => {
      const on = list.find((d) => d.id === sel)?.public === true;
      publishBtn.textContent = L(on ? "theme.unpublish" : "theme.publish");
      publishBtn.title = L(on ? "ds.unpublish_hint" : "ds.publish_hint");
    };
    // The one new apps use, at the top so it shows however long the list is.
    const showCurrent = () => {
      const ds = list.find((d) => d.id === choice.selected);
      current.hidden = !list.length;
      current.classList.toggle("on", !!ds);
      current.innerHTML = ds
        ? `<span class="ds-selected">${esc(L("ds.selected"))}</span><span class="name">${esc(ds.name)}</span><span class="ds-chips">${chips(ds.colors)}</span>`
        : esc(L("ds.none_selected"));
    };
    const render = () => {
      showCurrent();
      const items = shown();
      empty.hidden = items.length > 0;
      empty.textContent = view !== "public" ? L("ds.empty")
        : !onServer ? L("ds.public_needs_server")
        : sharedFailed ? L("theme.public_offline")
        : !shared ? L("theme.public_loading")
        : L("ds.public_none");
      listEl.hidden = !items.length;
      listEl.replaceChildren(...items.map((ds) => {
        const li = document.createElement("li");
        li.className = ds.id === sel ? "sel" : "";
        li.setAttribute("role", "option");
        li.setAttribute("aria-selected", String(ds.id === sel));
        li.innerHTML = `<span class="label"><span class="name"></span><span class="detail"></span><span class="ds-chips">${chips(ds.colors)}</span></span>`;
        li.querySelector(".name").textContent = ds.name;
        if (ds.id === choice.selected) li.querySelector(".name").insertAdjacentHTML("beforeend", ` <span class="ds-selected">${esc(L("ds.selected"))}</span>`);
        if (ds.public === true) li.querySelector(".name").insertAdjacentHTML("beforeend", ` <span class="ds-public">${esc(L("ds.public"))}</span>`);
        // The owner first: the line is cut short when it does not fit.
        const about = ds.about || ds.source || "";
        li.querySelector(".detail").textContent = ds.owner_name ? [L("theme.by", { name: ds.owner_name }), about].filter(Boolean).join(" · ") : about;
        li.addEventListener("click", async () => ds.id !== sel && (await leave()) && edit(ds));
        return li;
      }));
      listEl.querySelector(".sel")?.scrollIntoView({ block: "nearest" });
    };

    form.addEventListener("input", (e) => {
      dirty = true;
      if (e.target === f.colors) showChips();
    });
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!copyRow.hidden) return makeCopy(); // Enter in the copy's name
      if (view === "public" || list.find((d) => d.id === sel)?.builtin) return; // read-only: Enter in a field does nothing
      let spec;
      try {
        spec = {
          name: f.name.value.trim(),
          about: f.about.value.trim(),
          source: f.source.value.trim(),
          colors: parseLines(f.colors.value, ["name", "value"], true),
          fonts: parseLines(f.fonts.value, ["role", "family"], false),
          guide: f.guide.value,
        };
        list = await call("save_design_system", { id: sel, spec });
        choice = await call("get_design_system_choice"); // a renamed selected one stays selected
      } catch (e) {
        return fail(errText(e));
      }
      flash(L("ds.saved", { name: spec.name }));
      edit(list.find((d) => d.name === spec.name) ?? list[list.length - 1]);
    });
    $c(".ds-delete").addEventListener("click", async () => {
      const ds = list.find((d) => d.id === sel);
      if (!ds || !(await confirm(L("ds.delete_confirm", { name: ds.name })))) return;
      try {
        list = await call("delete_design_system", { id: ds.id });
        choice = await call("get_design_system_choice");
      } catch (e) {
        return fail(errText(e));
      }
      flash(L("ds.deleted", { name: ds.name }));
      edit(shown()[0]);
    });
    // A built-in one: ask for the copy's name, which nothing in the list may have.
    const makeCopy = async () => {
      let copy;
      try {
        copy = await call("copy_design_system", { id: sel, name: f.copyname.value });
      } catch (e) {
        return fail(errText(e));
      }
      list = copy.list;
      const made = list.find((d) => d.id === copy.id);
      flash(L("ds.copied_named", { name: made?.name ?? "" }));
      view = viewEl.value = "mine";
      edit(made);
    };
    $c(".ds-copy").addEventListener("click", () => {
      const ds = list.find((d) => d.id === sel);
      fail("");
      f.copyname.value = L("ds.copy_default", { name: ds?.name ?? "" });
      copyRow.hidden = false;
      f.copyname.focus();
      f.copyname.select();
    });
    $c(".ds-copy-cancel").addEventListener("click", () => {
      fail("");
      copyRow.hidden = true;
    });
    $c(".ds-copy-make").addEventListener("click", makeCopy);
    // Shown to everyone on the server, or not any more. What goes out is what was saved.
    publishBtn.addEventListener("click", async () => {
      const ds = list.find((d) => d.id === sel);
      if (!ds) return;
      if (dirty) return fail(L("ds.save_first"));
      const on = ds.public !== true;
      try {
        list = await call("set_design_system_public", { id: ds.id, public: on });
      } catch (e) {
        return fail(errText(e));
      }
      fail("");
      flash(L(on ? "theme.published" : "theme.unpublished", { name: ds.name }));
      showPublish();
      render();
    });
    // What the list shows: the built-in ones, the account's own, or other people's public ones.
    viewEl.addEventListener("change", async () => {
      if (!(await leave())) {
        viewEl.value = view;
        return;
      }
      view = viewEl.value;
      if (view !== "public") return edit(first());
      shared = null;
      sharedFailed = false;
      edit(null);
      if (!onServer) return;
      let found = [];
      try {
        found = await call("public_design_systems");
      } catch (_) {
        sharedFailed = true;
      }
      if (view !== "public") return;
      shared = found;
      edit(shared[0]);
    });
    // The one new apps use: select this one, or stop using it. One of other people's is copied first.
    $c(".ds-select").addEventListener("click", async () => {
      if (view === "public") {
        const ds = shared?.find((d) => d.id === sel);
        if (!ds) return;
        let copy;
        try {
          copy = await call("use_public_design_system", { id: ds.id });
          list = copy.list;
          choice = await call("get_design_system_choice");
        } catch (e) {
          return fail(errText(e));
        }
        window.dispatchEvent(new Event("tk-ds-choice"));
        flash(L("ds.copied", { name: list.find((d) => d.id === copy.id)?.name ?? ds.name }));
        view = viewEl.value = "mine";
        return edit(list.find((d) => d.id === copy.id));
      }
      const ds = list.find((d) => d.id === sel);
      if (!ds) return;
      const on = ds.id !== choice.selected;
      try {
        choice = await call("set_design_system_choice", { selected: on ? ds.id : null });
      } catch (e) {
        return fail(errText(e));
      }
      window.dispatchEvent(new Event("tk-ds-choice"));
      flash(L(on ? "dsask.picked" : "ds.unselected", { name: ds.name }));
      showSelect();
      render();
    });
    const done = async () => (await leave()) && close(null);
    $c(".cancel").addEventListener("click", done);
    viewEl.value = view;
    edit(first());
    return { onEscape: done };
  });
}
