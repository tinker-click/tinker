// MIDI for apps: calls go to the backend under a name for the frame (so its ports close when
// the frame goes away), and what the devices send is passed to that frame only.

import { call, listen } from "../core/api.js";

const frames = new Map(); // client name -> iframe
let n = 0;

let listening = false;

// Not at load: this module is part of an import cycle that has not set up the API yet.
function listenOnce() {
  if (listening) return;
  listening = true;
  listen("midi://event", (e) => {
    const { client, msg } = e.payload || {};
    frames.get(client)?.contentWindow?.postMessage({ __tenkts: "midi", ...msg }, "*");
  });
}

function clientOf(t, frame) {
  listenOnce();
  if (!frame.__midi) {
    frame.__midi = `t${t.id}:${++n}`;
    frames.set(frame.__midi, frame);
  }
  return frame.__midi;
}

export function midiCall(t, frame, method, args) {
  return call("midi_call", { task: t.id, client: clientOf(t, frame), method, args });
}

/** The frame is gone or reloaded: its ports close. */
export function releaseMidi(frame) {
  const client = frame.__midi;
  if (!client) return;
  frame.__midi = null;
  frames.delete(client);
  call("midi_release", { client }).catch(() => {});
}
