// The chatter box: clicking the busy spinner above the message box opens a small
// live view of what the model is streaming (thinking, text, tool calls), like /debug.
// Clicking the spinner again, or anywhere outside the box, closes it.

import { call, listen } from "../core/api.js";
import { $, caption, dock } from "../core/dom.js";
import { L } from "../core/i18n.js";
import { extract } from "../core/wire.js";

const box = $("chatter");
const spinner = caption.querySelector(".spinner");
// Only the rows in view are kept: the box has room for five lines, so a handful of rows,
// each with just the tail of its text.
const ROWS = 6;
const TAIL = 1000; // characters per row, more than its last five lines
let blocks = new Map(); // request id + block key -> { row, label, text, str }, oldest first
let dirty = new Set();
let open = false;

/** Sit just above the caption (or the message box once the caption has gone). */
function place() {
  const anchor = caption.hidden ? dock.querySelector(".composer-wrap") : caption;
  box.style.bottom = `${dock.clientHeight - anchor.offsetTop + 6}px`;
}

function clear() {
  blocks = new Map();
  dirty = new Set();
  box.replaceChildren();
}

function drop(key) {
  blocks.get(key).row.remove();
  dirty.delete(blocks.get(key));
  blocks.delete(key);
}

// Write-only, so a long backlog never forces a layout per event; render() puts it on screen.
function add(ev) {
  const d = ev.data;
  if (ev.kind === "user") return clear();
  if (ev.kind !== "sse") return;
  for (const x of extract(d.data)) {
    const key = `${d.id}:${x.kind}${x.key}`;
    let b = blocks.get(key);
    if (!b) {
      const row = document.createElement("div");
      row.className = "blk " + x.kind;
      const label = document.createElement("span");
      label.className = "label";
      label.textContent = x.kind === "tool" ? "tool call" : x.kind;
      const text = document.createElement("span");
      row.append(label, text);
      box.append(row);
      b = { key, row, label, text, str: "" };
      blocks.set(key, b);
      if (blocks.size > ROWS) drop(blocks.keys().next().value);
    }
    if (x.name) b.label.textContent = "tool call · " + x.name;
    if (x.text) {
      b.str += x.text;
      if (b.str.length > 2 * TAIL) b.str = b.str.slice(-TAIL);
      dirty.add(b);
    }
  }
}

/** Show the rows' new text, then let go of the rows that have slid out of view at the top. */
function render() {
  for (const b of dirty) b.text.textContent = b.str.slice(-TAIL);
  dirty.clear();
  const top = parseFloat(getComputedStyle(box).paddingTop);
  for (const b of [...blocks.values()].slice(0, -1)) {
    if (b.row.offsetTop + b.row.offsetHeight > top) break;
    drop(b.key);
  }
}

// Live events arrive a token at a time: take them in once per frame.
let pending = [];
let seen = -1; // the last event already shown, so the backlog and the live feed don't overlap
function flush() {
  const evs = pending.filter((ev) => ev.seq > seen);
  pending = [];
  if (!open || !evs.length) return;
  seen = evs[evs.length - 1].seq;
  for (const ev of evs) add(ev);
  render();
}

function queue(ev) {
  if (!pending.length) requestAnimationFrame(flush);
  pending.push(ev);
}

async function show(on) {
  open = on;
  spinner.setAttribute("aria-expanded", String(on));
  box.hidden = !on;
  box.dataset.empty = L("win.waiting"); // shown until the model sends something
  const backlog = await call("debug_peek", { on }).catch(() => []);
  if (!on) return open || clear(); // let go of the rows, unless it was opened again meanwhile
  if (!open) return;
  clear();
  for (const ev of backlog) add(ev);
  seen = backlog.length ? backlog[backlog.length - 1].seq : -1;
  place();
  render();
}

export function wireChatter() {
  listen("debug://peek", (e) => open && queue(e.payload));
  spinner.addEventListener("click", () => show(!open));
  document.addEventListener(
    "pointerdown",
    (e) => open && !box.contains(e.target) && !spinner.contains(e.target) && show(false),
    true,
  );
  const watch = new ResizeObserver(() => open && place()); // the caption folds away, the message box grows
  watch.observe(caption);
  watch.observe(dock);
  // The turn ended (or another, idle task came to the front): the spinner is gone, and so is the box.
  new MutationObserver(() => open && !document.body.classList.contains("busy") && show(false)).observe(document.body, {
    attributes: true,
    attributeFilter: ["class"],
  });
}
