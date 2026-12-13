// View > Layouts (and /layout): the saved layouts on the left (✕ deletes one, with Undo; Import, Export, Save current layout),
// and on the right a square to draw a new one in,
// tiling window manager style: each + adds a window on that side, of the whole square or of one window.

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { esc } from "../core/util.js";
import { showOverlay } from "../overlays.js";
import { currentLayout, offerUndo, openDesign, openLayout } from "./layouts.js";
import { UNDO_MS } from "./my-apps.js";

// A tree is as the layout files keep it: a window number, or { split: "right" | "down", sizes, children }.
const SIDES = ["left", "right", "above", "below"];
const axisOf = (side) => (side === "left" || side === "right" ? "right" : "down");
const before = (side) => side === "left" || side === "above";

/** Whole percents adding up to 100, in proportion to `weights` (the rounding goes to the largest remainders). */
function percents(weights) {
  const total = weights.reduce((a, b) => a + b, 0) || 1;
  const exact = weights.map((w) => (w * 100) / total);
  const out = exact.map(Math.floor);
  const order = exact.map((x, i) => [x - out[i], i]).sort((a, b) => b[0] - a[0]);
  for (let k = 0, left = 100 - out.reduce((a, b) => a + b, 0); k < left; k++) out[order[k % order.length][1]]++;
  return out;
}

/** Number the windows 0, 1, … in reading order. */
function renumber(tree) {
  let n = 0;
  const walk = (node) => (typeof node === "number" ? n++ : { ...node, children: node.children.map(walk) });
  return walk(tree);
}

const count = (tree) => (typeof tree === "number" ? 1 : tree.children.reduce((a, c) => a + count(c), 0));

/** The node at `path` (child indexes from the root). */
const at = (tree, path) => path.reduce((node, i) => node.children[i], tree);

/** `tree` with the node at `path` replaced by `fn(node)`. */
function replace(tree, path, fn) {
  if (!path.length) return fn(tree);
  const [i, ...rest] = path;
  const children = [...tree.children];
  children[i] = replace(children[i], rest, fn);
  return { ...tree, children };
}

/** Add a window on `side` of the node at `path`: into its parent when that runs the same way, else as a new split. */
function addWindow(tree, path, side) {
  const axis = axisOf(side);
  const fresh = -1; // numbered by renumber()
  const parentPath = path.slice(0, -1);
  const parent = path.length ? at(tree, parentPath) : null;
  if (parent && parent.split === axis) {
    // Halve the window's share between it and the new one.
    const i = path.at(-1);
    return renumber(replace(tree, parentPath, (p) => {
      const weights = [...p.sizes];
      const half = weights[i] / 2;
      weights.splice(i, 1, half, half);
      const children = [...p.children];
      children.splice(before(side) ? i : i + 1, 0, fresh);
      return { ...p, sizes: percents(weights), children };
    }));
  }
  const node = at(tree, path);
  if (typeof node !== "number" && node.split === axis) {
    // The whole square's + on a split that already runs this way: one more equal share at that end.
    const weights = [...node.sizes];
    const share = 100 / weights.length;
    const children = before(side) ? [fresh, ...node.children] : [...node.children, fresh];
    if (before(side)) weights.unshift(share);
    else weights.push(share);
    return renumber(replace(tree, path, () => ({ ...node, sizes: percents(weights), children })));
  }
  return renumber(replace(tree, path, (n) => ({ split: axis, sizes: [50, 50], children: before(side) ? [fresh, n] : [n, fresh] })));
}

/** Take the window at `path` out; its share goes to the others, and a split left with one child gives way to it. */
function removeWindow(tree, path) {
  if (!path.length) return tree;
  const parentPath = path.slice(0, -1);
  const i = path.at(-1);
  const parent = at(tree, parentPath);
  const children = parent.children.filter((_, k) => k !== i);
  const weights = parent.sizes.filter((_, k) => k !== i);
  let rest;
  if (children.length > 1) {
    rest = { ...parent, sizes: percents(weights), children };
  } else {
    rest = children[0];
  }
  let out = replace(tree, parentPath, () => rest);
  // A split that took the place of its parent split's child may now run the same way as the grandparent: lift its children up.
  if (children.length === 1 && typeof rest !== "number" && parentPath.length) {
    const gpPath = parentPath.slice(0, -1);
    const gp = at(out, gpPath);
    if (gp.split === rest.split) {
      const j = parentPath.at(-1);
      out = replace(out, gpPath, (g) => {
        const w = [...g.sizes];
        const kids = [...g.children];
        w.splice(j, 1, ...rest.sizes.map((s) => (s * g.sizes[j]) / 100));
        kids.splice(j, 1, ...rest.children);
        return { ...g, sizes: percents(w), children: kids };
      });
    }
  }
  return renumber(out);
}

/** Draw `tree` into `box`. With `edit`, every window has its own + on each side and an ✕. */
function draw(box, tree, edit) {
  const node = (n, path) => {
    const el = document.createElement("div");
    if (typeof n === "number") {
      el.className = "lay-pane";
      el.innerHTML = `<span class="lay-num">${n}</span>`;
      if (edit) {
        for (const side of SIDES) {
          const b = document.createElement("button");
          b.type = "button";
          b.className = `lay-add ${side}`;
          b.textContent = "+";
          b.title = L(`layouts.add.${side}`);
          b.setAttribute("aria-label", L(`layouts.add.${side}`));
          b.addEventListener("click", () => edit.add(path, side));
          el.append(b);
        }
        const x = document.createElement("button");
        x.type = "button";
        x.className = "lay-close";
        x.textContent = "✕";
        x.title = L("layouts.remove", { n });
        x.setAttribute("aria-label", x.title);
        x.addEventListener("click", () => edit.remove(path));
        el.append(x);
      }
    } else {
      el.className = `lay-split ${n.split}`;
      n.children.forEach((c, i) => {
        const child = node(c, [...path, i]);
        child.style.flex = `${n.sizes[i]} 1 0`;
        el.append(child);
      });
    }
    return el;
  };
  box.replaceChildren(node(tree, []));
}

export async function cmdLayouts() {
  let list = [];
  try {
    list = await call("layout_list");
  } catch (e) {
    return flash(errText(e), true);
  }
  const use = await showOverlay("layouts", (card, close, signal) => {
    card.classList.add("wide", "layouts-card");
    card.innerHTML = `<div><h2>${esc(L("layouts.heading"))}</h2><p class="sub"></p></div>
      <div class="lay-cols">
        <div class="lay-left">
          <ul class="lib-list lay-list" role="listbox" aria-label="${esc(L("layouts.heading"))}"></ul>
          <p class="note lay-empty" hidden>${esc(L("layout.none"))}</p>
          <div class="actions lay-files">
            <button type="button" class="import">${esc(L("layouts.import"))}</button>
            <button type="button" class="export">${esc(L("layouts.export"))}</button>
            <button type="button" class="save-current">${esc(L("layouts.save_current"))}</button>
          </div>
        </div>
        <div class="lay-right">
          <div class="lay-stage">
            <div class="lay-square"></div>
            ${SIDES.map((s) => `<button type="button" class="lay-outer ${s}" title="${esc(L(`layouts.add_outer.${s}`))}" aria-label="${esc(L(`layouts.add_outer.${s}`))}">+</button>`).join("")}
          </div>
          <div class="actions lay-edit">
            <button type="button" class="reset">${esc(L("layouts.reset"))}</button>
            <button type="button" class="primary save">${esc(L("common.save"))}</button>
          </div>
        </div>
      </div>
      <div class="actions"><button type="button" class="use">${esc(L("layouts.use"))}</button><button type="button" class="done">${esc(L("common.done"))}</button></div>`;
    const sub = card.querySelector(".sub");
    const ul = card.querySelector(".lay-list");
    const empty = card.querySelector(".lay-empty");
    const square = card.querySelector(".lay-square");
    const exportBtn = card.querySelector(".export");
    const saveBtn = card.querySelector(".save");
    let selected = null; // the name of the layout chosen in the list
    let tree = 0;
    let undo = null; // the layout just deleted: { name, text, timer }, while it can be put back

    const renderTree = () => {
      const n = count(tree);
      card.querySelector(".lay-stage").classList.toggle("single", n === 1);
      draw(square, tree, {
        add: (path, side) => ((tree = addWindow(tree, path, side)), renderTree()),
        remove: (path) => ((tree = removeWindow(tree, path)), renderTree()),
      });
      saveBtn.disabled = n < 2;
      saveBtn.title = n < 2 ? L("layouts.need_two") : "";
    };

    const renderList = () => {
      if (undo) {
        sub.innerHTML = `${esc(L("layout.deleted", { name: undo.name }))} <button type="button" class="undo-layout">${esc(L("common.undo"))}</button>`;
        sub.querySelector(".undo-layout").addEventListener("click", busy(sub.querySelector(".undo-layout"), restore));
      } else {
        sub.textContent = list.length ? L("layout.count", { n: list.length }) : L("layouts.sub_none");
      }
      empty.hidden = list.length > 0;
      exportBtn.disabled = !list.some((l) => l.name === selected);
      card.querySelector(".save-current").disabled = !currentLayout();
      ul.replaceChildren(
        ...list.map((l) => {
          const li = document.createElement("li");
          li.tabIndex = 0;
          li.setAttribute("role", "option");
          li.setAttribute("aria-selected", String(l.name === selected));
          li.classList.toggle("sel", l.name === selected);
          li.innerHTML = `<div class="lay-thumb" aria-hidden="true"></div><span class="body"><span class="t"></span><span class="p"></span></span>
            <button type="button" class="del" title="${esc(L("layouts.delete", { name: l.name }))}" aria-label="${esc(L("layouts.delete", { name: l.name }))}">✕</button>`;
          li.querySelector(".t").textContent = l.name;
          li.querySelector(".p").textContent = L("layout.detail", { n: l.windows, saved: l.saved });
          li.title = l.name;
          draw(li.querySelector(".lay-thumb"), l.tree ?? 0, null);
          const choose = () => {
            selected = l.name;
            if (l.tree != null) tree = renumber(l.tree);
            renderList();
            renderTree();
            ul.querySelector("li.sel")?.focus();
          };
          li.addEventListener("click", choose);
          const del = li.querySelector(".del");
          del.addEventListener("click", (e) => (e.stopPropagation(), busy(del, () => remove(l.name))()));
          del.addEventListener("keydown", (e) => e.stopPropagation());
          li.addEventListener("keydown", (e) => {
            if (e.key === "Delete") return void (e.preventDefault(), busy(del, () => remove(l.name))());
            if (e.key === "Enter" || e.key === " ") (e.preventDefault(), e.stopPropagation(), choose());
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              e.preventDefault();
              (e.key === "ArrowDown" ? li.nextElementSibling : li.previousElementSibling)?.focus();
            }
          });
          return li;
        })
      );
    };

    const reload = async (select) => {
      list = await call("layout_list");
      if (select !== undefined) selected = select;
      renderList();
      ul.querySelector("li.sel")?.scrollIntoView({ block: "nearest" });
    };

    // ✕ on a row: the file goes, and Undo in the line under the heading puts it back for a while.
    const forget = () => {
      clearTimeout(undo?.timer);
      undo = null;
    };
    const remove = async (name) => {
      const text = await call("layout_delete", { name });
      forget();
      undo = { name, text, timer: setTimeout(() => (forget(), renderList()), UNDO_MS) };
      await reload(selected === name ? null : selected);
    };
    const restore = async () => {
      const text = undo?.text;
      forget();
      if (!text) return;
      const added = await call("layout_restore", { text });
      await reload(added.name);
      flash(L("layout.restored", { name: added.name }));
    };

    // A question drawn over this card (a second overlay would queue behind it). Resolves with the chosen value, or null.
    let answer = null;
    const ask = (heading, build) =>
      new Promise((resolve) => {
        const veil = document.createElement("div");
        veil.className = "dconfirm";
        veil.innerHTML = `<div class="box" role="dialog" aria-modal="true"><h3></h3><div class="body"></div>
          <div class="actions"><button type="button" class="cancel">${esc(L("common.cancel"))}<kbd>${L("help.k.esc")}</kbd></button></div></div>`;
        veil.querySelector("h3").textContent = heading;
        const done = (value) => {
          answer = null;
          veil.remove();
          resolve(value);
        };
        answer = () => done(null);
        veil.querySelector(".cancel").addEventListener("click", () => done(null));
        veil.addEventListener("mousedown", (e) => e.target === veil && done(null));
        card.append(veil);
        build(veil.querySelector(".box"), done);
      });

    const askName = (value, windows) =>
      ask(L("layout.save_heading"), (box, done) => {
        box.querySelector(".body").innerHTML = `<label>${esc(L("layout.name"))}<input class="text" spellcheck="false" autocomplete="off"></label>`;
        const input = box.querySelector("input");
        input.value = value;
        input.placeholder = L("layout.count_windows", { n: windows });
        const ok = document.createElement("button");
        ok.type = "button";
        ok.className = "primary";
        ok.innerHTML = `${esc(L("common.save"))}<kbd>${L("help.k.enter")}</kbd>`;
        const submit = () => input.value.trim() && done(input.value.trim());
        ok.addEventListener("click", submit);
        input.addEventListener("keydown", (e) => e.key === "Enter" && (e.preventDefault(), e.stopPropagation(), submit()));
        box.querySelector(".actions").append(ok);
        input.focus();
        input.select();
      });

    const askConflict = (name) =>
      ask(L("layout.exists", { name }), (box, done) => {
        box.querySelector(".body").innerHTML = `<p class="sub">${esc(L("layout.replace.detail"))}</p>`;
        for (const [value, label, cls] of [["keep_both", "layout.keep_both", ""], ["replace", "layout.replace", "primary"]]) {
          const b = document.createElement("button");
          b.type = "button";
          b.className = cls;
          b.textContent = L(label);
          b.addEventListener("click", () => done(value));
          box.querySelector(".actions").append(b);
        }
        box.querySelector(".actions .primary").focus();
      });

    const busy = (btn, fn) => async () => {
      btn.disabled = true;
      try {
        await fn();
      } catch (e) {
        flash(errText(e), true);
      } finally {
        btn.disabled = false;
        renderList();
        renderTree();
      }
    };

    // Ask for a name, then save with `save(name, onConflict)`; a name that is taken asks Replace or Keep both. Returns the name used.
    const saveAs = async (value, windows, save) => {
      const name = await askName(value, windows);
      if (!name) return null;
      let saved = await save(name, "ask");
      if (saved == null) {
        const how = await askConflict(name);
        if (!how) return null;
        saved = await save(name, how);
      }
      await reload(saved);
      flash(L("layout.saved", { name: saved }));
      return saved;
    };

    saveBtn.addEventListener("click", busy(saveBtn, () =>
      saveAs(selected || "", count(tree), (name, onConflict) => call("layout_save_design", { name, tree, onConflict }))));

    // Save current layout: every window on screen and their sizes (as /layout save), shown on the right once saved.
    const now = currentLayout();
    const saveCurrent = card.querySelector(".save-current");
    saveCurrent.title = now ? L("layout.save_current.detail") : L("layout.need_two");
    saveCurrent.addEventListener("click", busy(saveCurrent, async () => {
      const saved = await saveAs(now.name, now.windows, (name, onConflict) =>
        call("layout_save", { task: now.task, screen: now.screen, name, onConflict }));
      const l = list.find((x) => x.name === saved);
      if (l?.tree != null) tree = renumber(l.tree);
    }));

    card.querySelector(".reset").addEventListener("click", () => {
      tree = 0;
      renderTree();
    });

    const importBtn = card.querySelector(".import");
    importBtn.addEventListener("click", busy(importBtn, async () => {
      const added = await call("layout_import");
      if (!added) return;
      await reload(added.name);
      const l = list.find((x) => x.name === added.name);
      if (l?.tree != null) tree = renumber(l.tree);
      flash(L(added.renamed ? "layout.imported_as" : "layout.imported", { name: added.name }));
    }));

    exportBtn.addEventListener("click", busy(exportBtn, async () => {
      if (!selected) return;
      const path = await call("layout_export", { name: selected });
      if (path) flash(L("file.saved", { path }));
    }));

    for (const b of card.querySelectorAll(".lay-outer")) {
      const side = SIDES.find((s) => b.classList.contains(s));
      b.addEventListener("click", () => ((tree = addWindow(tree, [], side)), renderTree()));
    }
    // Use: the layout chosen in the list as saved, with what its windows show; a drawn or changed one with empty windows.
    // The card closes first, so the questions on the way (save the screen first?) can come up.
    card.querySelector(".use").addEventListener("click", () => {
      const l = list.find((x) => x.name === selected);
      const same = l && JSON.stringify(renumber(l.tree ?? 0)) === JSON.stringify(tree);
      close(same ? { name: l.name } : { tree });
    });
    card.querySelector(".done").addEventListener("click", () => close(null));
    // Closed (any way) while a delete can still be undone: the Undo moves to the caption.
    signal.addEventListener("abort", () => {
      if (undo) offerUndo(undo.name, undo.text);
      forget();
    });

    renderList();
    renderTree();
    (ul.querySelector("li") || card.querySelector(".lay-outer.right")).focus();
    // Esc answers the question over the card first, then closes it.
    return { onEscape: () => (answer ? answer() : close(null)) };
  });
  if (!use) return;
  try {
    await (use.name != null ? openLayout(use.name) : openDesign(use.tree));
  } catch (e) {
    flash(errText(e), true);
  }
}
