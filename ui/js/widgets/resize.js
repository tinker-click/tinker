// Resizing split windows with the dividers between them.

import { call } from "../core/api.js";
import { L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { layoutSplit, rects, treeOf } from "./split.js";

// A gutter sits on every divider. Dragging, the arrow keys and a double-click
// all go through resizer(), which moves only the two neighbours and never
// below the least share, and saves the split once with resize_split.

export function placeGutters(t, gutters) {
  const want = new Map(gutters.map((g) => [`${g.path.join(".")}:${g.k}`, g]));
  t.gutters ??= new Map();
  for (const [key, el] of t.gutters) if (!want.has(key)) (el.remove(), t.gutters.delete(key));
  for (const [key, g] of want) {
    let el = t.gutters.get(key);
    if (!el) {
      el = makeGutter(t, g.path, g.k, g.axis);
      t.gutters.set(key, el);
      t.frameWrap.appendChild(el);
    }
    const b = g.box;
    Object.assign(
      el.style,
      g.axis === "x"
        ? { left: `calc(${b.x}% - 4px)`, top: `${b.y}%`, height: `${b.h}%`, width: "" }
        : { top: `calc(${b.y}% - 4px)`, left: `${b.x}%`, width: `${b.w}%`, height: "" }
    );
    el.setAttribute("aria-valuenow", String(Math.round(g.share)));
  }
}

function makeGutter(t, path, k, axis) {
  const el = document.createElement("div");
  el.className = `split-gutter ${axis}`;
  el.tabIndex = 0;
  el.setAttribute("role", "separator");
  el.setAttribute("aria-orientation", axis === "x" ? "vertical" : "horizontal");
  el.setAttribute("aria-valuemin", "0");
  el.setAttribute("aria-valuemax", "100");
  el.setAttribute("aria-label", L(axis === "x" ? "win.resize_x" : "win.resize_y"));
  el.title = L("win.resize_hint");
  el.addEventListener("pointerdown", (e) => dragGutter(t, el, path, k, axis, e));
  el.addEventListener("dblclick", () => {
    const r = resizer(t, path, k, axis);
    r.apply(r.pair / 2);
    r.commit();
  });
  let nudged = null;
  el.addEventListener("keydown", (e) => {
    const back = axis === "x" ? "ArrowLeft" : "ArrowUp";
    const fwd = axis === "x" ? "ArrowRight" : "ArrowDown";
    if (e.key !== back && e.key !== fwd) return;
    e.preventDefault();
    const r = resizer(t, path, k, axis);
    r.apply(r.from + (e.key === fwd ? 1 : -1) * (e.shiftKey ? 5 : 1));
    clearTimeout(nudged);
    nudged = setTimeout(r.commit, 400); // save once the keys rest
  });
  return el;
}

/**
 * The two neighbours of divider `k` in the split at `path`, as shares of the
 * split: `from` (the first one now), `apply(share)` to move the divider live,
 * `commit()` to save, `cancel()` to put back what was there before.
 */
function resizer(t, path, k, axis) {
  const before = treeOf(t);
  const tree = structuredClone(before);
  const node = path.reduce((n, i) => n.children[i], tree);
  const sizes = node.sizes;
  const pair = sizes[k - 1] + sizes[k];
  const least = Math.min(5, 100 / sizes.length);
  const box = rects(before).splits[path.join(".")];
  const show = (tr) => ((t.tree = tr), layoutSplit(t));
  return {
    pair,
    from: sizes[k - 1],
    span: ((axis === "x" ? t.frameWrap.clientWidth * box.w : t.frameWrap.clientHeight * box.h) / 100) || 1,
    apply(share) {
      sizes[k - 1] = Math.min(pair - least, Math.max(least, share));
      sizes[k] = pair - sizes[k - 1];
      show(tree);
    },
    cancel: () => show(before),
    async commit() {
      try {
        await call("resize_split", { task: t.id, path, sizes });
      } catch (e) {
        show(before);
        flash(e, true, t);
      }
    },
  };
}

function dragGutter(t, el, path, k, axis, e) {
  if (e.button !== 0) return;
  e.preventDefault();
  const r = resizer(t, path, k, axis);
  const at = (ev) => (axis === "x" ? ev.clientX : ev.clientY);
  const origin = at(e);
  el.setPointerCapture(e.pointerId);
  el.classList.add("active");
  t.frameWrap.classList.add("resizing"); // the iframes must not take the pointer
  let moved = false;
  const move = (ev) => {
    moved = true;
    r.apply(r.from + ((at(ev) - origin) / r.span) * 100);
  };
  const esc = (ev) => {
    if (ev.key !== "Escape") return;
    ev.preventDefault();
    ev.stopPropagation();
    end(false);
  };
  const end = (keep) => {
    el.removeEventListener("pointermove", move);
    el.removeEventListener("pointerup", up);
    el.removeEventListener("pointercancel", cancel);
    document.removeEventListener("keydown", esc, true);
    el.classList.remove("active");
    t.frameWrap.classList.remove("resizing");
    if (el.hasPointerCapture(e.pointerId)) el.releasePointerCapture(e.pointerId);
    if (!moved) return; // a click (or the first of a double-click): nothing to save
    keep ? r.commit() : r.cancel();
  };
  const up = () => end(true);
  const cancel = () => end(false);
  el.addEventListener("pointermove", move);
  el.addEventListener("pointerup", up);
  el.addEventListener("pointercancel", cancel);
  document.addEventListener("keydown", esc, true);
}
