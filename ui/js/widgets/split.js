// Split screen: where windows go, their bars, the room kept for the next one, dragging them.

import { call } from "../core/api.js";
import { L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { closeTask, front, multitask, setAsideWindow } from "../stage/tasks.js";
import { handleShortcut } from "../composer/shortcuts.js";
import { esc } from "../core/util.js";
import { placeGutters } from "./resize.js";

// The windows of a screen are tiled as a tree (store/src/screen.rs): a pane is
// one window (0 is the app, t.widget; 1, 2, … are t.extras), and a split lays
// its children side by side ("right") or one above the other ("down"), each
// with a share in percent. Every window carries a small bar: a grip to drag
// it onto another window's edge (it moves there, taking half of that window)
// or its middle (the two swap places), a set-aside
// button (with multitasking on: its app goes to the rail as a task of its
// own and the window is left empty), two split buttons (an empty window to
// the right of it or below it), and ✕ on the extra ones (it closes the app
// and leaves the window empty, or closes an empty window), on the only one
// (it closes the app, as Ctrl+W does), and on the first of several (it starts
// a new app, as Ctrl+R does).
// One window is always the selected one (the app's until another is pressed):
// its bar stays fully shown, the others are faint until pointed at.
// The dividers between windows are dragged to resize. The windows talk
// through the host: a "peer" message from one frame is relayed to the others.

export const windowsOf = (t) => [t.widget, ...t.extras];

const panesOf = (node) => (typeof node === "number" ? [node] : node.children.flatMap(panesOf));

const SIDES = ["right", "left", "below", "above"];

/** The tree to draw: the backend's, or one row of equal shares until it arrives. */
export function treeOf(t) {
  const n = windowsOf(t).length;
  if (t.tree != null && panesOf(t.tree).length === n) return t.tree;
  if (n === 1) return 0;
  return { split: "right", sizes: Array(n).fill(100 / n), children: [...Array(n).keys()] };
}

/**
 * One walk of the tree: every pane's box, every split's box (by path), and
 * every divider (between children k-1 and k of the split at `path`), all in
 * percent of the stage.
 */
export function rects(node, box = { x: 0, y: 0, w: 100, h: 100 }, path = [], out = { panes: [], splits: {}, gutters: [] }) {
  if (typeof node === "number") {
    out.panes[node] = box;
    return out;
  }
  out.splits[path.join(".")] = box;
  const across = node.split === "right";
  let at = 0;
  node.children.forEach((child, k) => {
    const part = node.sizes[k] / 100;
    const b = across
      ? { x: box.x + at * box.w, y: box.y, w: part * box.w, h: box.h }
      : { x: box.x, y: box.y + at * box.h, w: box.w, h: part * box.h };
    if (k > 0) {
      const share = (100 * node.sizes[k - 1]) / (node.sizes[k - 1] + node.sizes[k]);
      out.gutters.push({ path, k, axis: across ? "x" : "y", box: b, share });
    }
    rects(child, b, [...path, k], out);
    at += part;
  });
  return out;
}

/** Place every window, its bar and busy ring, the dividers, and the room kept for the next window. */
export function layoutSplit(t) {
  const { panes, gutters } = rects(treeOf(t));
  const line = "1px solid var(--border)";
  windowsOf(t).forEach((f, i) => {
    const r = panes[i];
    if (!f || !r) return;
    // Laid out smaller and scaled up by --zoom (zoom.js).
    Object.assign(f.style, { left: `${r.x}%`, top: `${r.y}%`, width: `calc(${r.w}% / var(--zoom, 1))`, height: `calc(${r.h}% / var(--zoom, 1))` });
    f.style.borderLeft = r.x > 0.01 ? line : "0";
    f.style.borderTop = r.y > 0.01 ? line : "0";
    f.classList.toggle("extra", i > 0);
    if (f.__busy) Object.assign(f.__busy.style, { top: `calc(${r.y}% + 8px)`, left: `calc(${r.x}% + 8px)` });
    if (f.__bar) Object.assign(f.__bar.style, { top: `calc(${r.y}% + 6px)`, left: `calc(${r.x + r.w}% - ${f.__scrollbar ? 25 : 18}px)` }); // clear of a scrollbar
    if (f.__aside) f.__aside.hidden = !multitask(); // no rail to set it aside in
  });
  markSelected(t);
  placeGutters(t, gutters);
  placeRoom(t, panes);
  t.frameWrap.classList.toggle("split", windowsOf(t).length > 1);
}

/** Select window f: pressed in, or by its bar. */
export function selectWindow(t, f) {
  t.selected = f;
  markSelected(t);
}

/** Show which window is selected; the app's when the one selected is gone. */
function markSelected(t) {
  const wins = windowsOf(t);
  if (!t.selected || !wins.includes(t.selected)) t.selected = t.widget;
  for (const f of wins) f?.__bar?.classList.toggle("selected", f === t.selected);
}

/** Where a window would land next to box `r` on `side`: half of it. */
function halfOf(r, side) {
  if (side === "right") return { ...r, x: r.x + r.w / 2, w: r.w / 2 };
  if (side === "left") return { ...r, w: r.w / 2 };
  if (side === "below") return { ...r, y: r.y + r.h / 2, h: r.h / 2 };
  return { ...r, h: r.h / 2 };
}

const placeBox = (el, r) => Object.assign(el.style, { left: `${r.x}%`, top: `${r.y}%`, width: `${r.w}%`, height: `${r.h}%` });

/** The bar on a window: grip (drag it elsewhere), set aside, split right, split down, and ✕ on extra windows or the only one. */
export function makeBar(t, f, closable) {
  const bar = document.createElement("div");
  bar.className = "win-bar";
  bar.addEventListener("pointerdown", () => selectWindow(t, f));
  const button = (text, label, onClick, cls = "") => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = cls;
    b.textContent = text;
    b.title = label;
    b.setAttribute("aria-label", label);
    if (onClick) b.addEventListener("click", onClick);
    bar.appendChild(b);
    return b;
  };
  const grip = button("⠿", L("win.move"), null, "win-grip");
  grip.addEventListener("pointerdown", (e) => dragWindow(t, f, grip, e));
  f.__aside = button("⇦", L("win.set_aside"), () => setAsideWindow(t, f), "win-aside");
  button("⇥", L("win.split_right"), () => addWindow(t, f, "right"));
  button("⤓", L("win.split_down"), () => addWindow(t, f, "below"));
  if (closable) {
    button("✕", L("win.close"), () => {
      const index = t.extras.indexOf(f) + 1;
      if (index > 0) call("close_in_window", { task: t.id, index }).catch((e) => flash(e, true, t));
    }, "win-close");
  } else {
    // With other windows open it starts a new app, as Ctrl+R does.
    f.__closeApp = button("✕", L("closeapp.title"), () => (windowsOf(t).length > 1 && t === front ? handleShortcut("clear") : closeTask(t)), "win-close");
  }
  t.frameWrap.appendChild(bar);
  return bar;
}

/** A split button: an empty window on that side of window f, taking half of it (as a + does in the Layouts card); it becomes the selected one. */
function addWindow(t, f, side) {
  const wins = windowsOf(t);
  const beside = wins.indexOf(f);
  if (beside < 0) return;
  t.followWindow = wins.length;
  call("add_window", { task: t.id, place: { beside, side } }).catch((e) => ((t.followWindow = null), flash(e, true, t)));
}

export function cancelRoom(t) {
  call("cancel_split", { task: t.id }).catch((e) => flash(e, true, t));
}

/** The room kept for the next window: a dashed box exactly where it will land. */
function placeRoom(t, panes) {
  const r = t.pending && panes[t.pending.beside];
  if (!r) {
    t.room?.remove();
    t.room = null;
    return;
  }
  if (!t.room) {
    t.room = document.createElement("div");
    t.room.className = "win-room";
    t.room.innerHTML = `<span></span><button type="button" aria-label="${esc(L("win.room_cancel"))}" title="${esc(L("win.room_cancel"))}">✕</button>`;
    t.room.querySelector("button").addEventListener("click", () => cancelRoom(t));
    t.frameWrap.appendChild(t.room);
  }
  t.room.querySelector("span").textContent = L("win.room");
  placeBox(t.room, halfOf(r, t.pending.side));
}

/** Drag window f by its grip onto an edge of another window (or its middle, to swap the two). Every app stays on screen. */
function dragWindow(t, f, grip, e) {
  const from = windowsOf(t).indexOf(f);
  if (e.button !== 0 || from < 0 || windowsOf(t).length < 2) return;
  e.preventDefault();
  grip.setPointerCapture(e.pointerId);
  t.frameWrap.classList.add("resizing", "moving"); // the iframes must not take the pointer
  const zone = document.createElement("div");
  zone.className = "win-drop";
  zone.hidden = true;
  t.frameWrap.appendChild(zone);
  let target = null;
  const move = (ev) => {
    const box = t.frameWrap.getBoundingClientRect();
    const px = ((ev.clientX - box.left) / box.width) * 100;
    const py = ((ev.clientY - box.top) / box.height) * 100;
    const { panes } = rects(treeOf(t));
    const i = panes.findIndex((r) => r && px >= r.x && px < r.x + r.w && py >= r.y && py < r.y + r.h);
    target = null;
    zone.hidden = i < 0 || i === from;
    if (zone.hidden) return;
    const r = panes[i];
    const [rx, ry] = [(px - r.x) / r.w, (py - r.y) / r.h];
    const middle = rx > 0.3 && rx < 0.7 && ry > 0.3 && ry < 0.7;
    const near = { left: rx, right: 1 - rx, above: ry, below: 1 - ry };
    const side = middle ? "swap" : SIDES.reduce((a, b) => (near[b] < near[a] ? b : a));
    target = { i, side };
    zone.classList.toggle("swap", middle);
    placeBox(zone, middle ? r : halfOf(r, side));
  };
  const esc = (ev) => {
    if (ev.key !== "Escape") return;
    ev.preventDefault();
    ev.stopPropagation();
    target = null;
    end();
  };
  const end = () => {
    grip.removeEventListener("pointermove", move);
    grip.removeEventListener("pointerup", end);
    grip.removeEventListener("pointercancel", cancel);
    document.removeEventListener("keydown", esc, true);
    if (grip.hasPointerCapture(e.pointerId)) grip.releasePointerCapture(e.pointerId);
    t.frameWrap.classList.remove("resizing", "moving");
    zone.remove();
    if (!target) return;
    const done =
      target.side === "swap"
        ? call("swap_windows", { task: t.id, a: from, b: target.i })
        : call("move_window", { task: t.id, window: from, place: { beside: target.i, side: target.side } });
    done.catch((err) => flash(err, true, t));
  };
  const cancel = () => ((target = null), end());
  grip.addEventListener("pointermove", move);
  grip.addEventListener("pointerup", end);
  grip.addEventListener("pointercancel", cancel);
  document.addEventListener("keydown", esc, true);
}

/**
 * Drag something from outside the screen (a set-aside app from the rail) onto one of task t's windows: a label
 * follows the pointer and the window under it lights up. `handle` holds the pointer from the press `e`;
 * `drop(index)` gets the window it was let go on. Esc cancels.
 */
export function dragOnto(t, handle, e, label, drop) {
  handle.setPointerCapture(e.pointerId);
  t.frameWrap.classList.add("resizing", "moving"); // the iframes must not take the pointer
  const zone = document.createElement("div");
  zone.className = "win-drop";
  zone.hidden = true;
  t.frameWrap.appendChild(zone);
  const ghost = document.createElement("div");
  ghost.className = "drag-ghost";
  ghost.textContent = label;
  document.body.appendChild(ghost);
  let target = null;
  const move = (ev) => {
    Object.assign(ghost.style, { left: `${ev.clientX}px`, top: `${ev.clientY}px` });
    const box = t.frameWrap.getBoundingClientRect();
    const px = ((ev.clientX - box.left) / box.width) * 100;
    const py = ((ev.clientY - box.top) / box.height) * 100;
    const { panes } = rects(treeOf(t));
    const i = panes.findIndex((r) => r && px >= r.x && px < r.x + r.w && py >= r.y && py < r.y + r.h);
    target = i < 0 ? null : i;
    zone.hidden = target == null;
    if (target != null) placeBox(zone, panes[target]);
  };
  const keys = (ev) => {
    if (ev.key !== "Escape") return;
    ev.preventDefault();
    ev.stopPropagation();
    target = null;
    end();
  };
  const end = () => {
    handle.removeEventListener("pointermove", move);
    handle.removeEventListener("pointerup", end);
    handle.removeEventListener("pointercancel", cancel);
    document.removeEventListener("keydown", keys, true);
    if (handle.hasPointerCapture(e.pointerId)) handle.releasePointerCapture(e.pointerId);
    t.frameWrap.classList.remove("resizing", "moving");
    zone.remove();
    ghost.remove();
    if (target != null) drop(target);
  };
  const cancel = () => ((target = null), end());
  handle.addEventListener("pointermove", move);
  handle.addEventListener("pointerup", end);
  handle.addEventListener("pointercancel", cancel);
  document.addEventListener("keydown", keys, true);
  move(e);
}
