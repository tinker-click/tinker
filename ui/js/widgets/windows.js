// Opening and closing windows, and relaying messages between them.

import { L } from "../core/i18n.js";
import { makeFrame } from "./frames.js";
import { releaseMidi } from "./midi.js";
import { layoutSplit, makeBar, windowsOf } from "./split.js";

export function removeFrame(f) {
  releaseMidi(f);
  f.__bar?.remove();
  f.__busy?.remove();
  f.remove();
}

/** The busy ring over a window that is waiting for the model (like a parked task that is working). */
export function setAsking(t, f, delta) {
  f.__asking = Math.max(0, (f.__asking || 0) + delta);
  if (f.__asking && !f.__busy) {
    f.__busy = document.createElement("div");
    f.__busy.className = "win-busy";
    f.__busy.title = L("win.waiting");
    t.frameWrap.appendChild(f.__busy);
  }
  if (f.__busy) f.__busy.hidden = !f.__asking;
  layoutSplit(t);
}

/** Open window `index` (1, 2, …): replaces the one there, or adds it at the end. */
export function loadWindow(t, index, id, label) {
  const slot = Math.min(Math.max(index, 1), t.extras.length + 1) - 1;
  const old = t.extras[slot];
  const f = makeFrame(id, label);
  f.classList.add("extra");
  f.addEventListener(
    "load",
    () => {
      requestAnimationFrame(() => f.classList.add("ready"));
      if (old) removeFrame(old);
    },
    { once: true }
  );
  t.frameWrap.appendChild(f);
  f.__bar = makeBar(t, f, true);
  // The window keeps being the selected one; the window a /w request (or a dragged app) was for becomes it.
  if (t.followWindow === slot + 1) {
    t.selected = f;
    t.followWindow = null;
  } else if (old && t.selected === old) {
    t.selected = f;
  }
  t.extras[slot] = f;
  layoutSplit(t);
  pushPeerState(t);
}

/** Close window `index` (1, 2, …); the ones after it move up one place. */
export function closeWindow(t, index) {
  const [f] = t.extras.splice(index - 1, 1);
  if (f) removeFrame(f);
  if (!t.extras.length) t.tree = null;
  layoutSplit(t);
  pushPeerState(t);
}

export function closeSplit(t) {
  t.pending = null;
  if (!t.extras.length) return layoutSplit(t);
  t.extras.forEach(removeFrame);
  t.extras = [];
  t.tree = null;
  layoutSplit(t);
  pushPeerState(t);
}

/** Tell every window its number, how many there are, and its role (main = window 0). */
function pushPeerState(t) {
  const wins = windowsOf(t);
  wins.forEach((f, index) => {
    if (f?.__ready) {
      f.contentWindow?.postMessage(
        { __tenkts: "peer-state", index, count: wins.length, role: index === 0 ? "main" : "second", open: wins.length > 1 },
        "*"
      );
    }
  });
}

/** A frame's runtime started: it can now receive relayed messages. */
export function peerReady(t, f) {
  f.__ready = true;
  pushPeerState(t);
  for (const q of f.__queue?.splice(0) || []) f.contentWindow?.postMessage({ __tenkts: "peer", payload: q.payload, from: q.from }, "*");
}

/** Relay a payload to window `to`, or to every other window when `to` is not a number. */
export function relayPeer(t, from, payload, to) {
  const wins = windowsOf(t);
  const src = wins.indexOf(from);
  if (src < 0) return;
  const targets = Number.isInteger(to) ? [wins[to]] : wins.filter((f) => f && f !== from);
  for (const f of targets) {
    if (!f || f === from) continue;
    if (f.__ready) f.contentWindow?.postMessage({ __tenkts: "peer", payload, from: src }, "*");
    else (f.__queue ||= []).length < 200 && f.__queue.push({ payload, from: src });
  }
}
