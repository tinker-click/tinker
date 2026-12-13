// Smoke test of the MIDI polyfill in widget_runtime.js against a fake host: node scripts/test-midi-polyfill.js
const fs = require("fs");
const assert = require("assert");
const src = fs.readFileSync(__dirname + "/../src-tauri/src/widget_runtime.js", "utf8");
const a = src.indexOf("  // MIDI: the standard Web MIDI API");
const b = src.indexOf("  // Second windows:");
assert(a > 0 && b > a, "polyfill block not found");
const calls = [];
const win = {};
const nav = {};
const hasHost = src.match(/^  const hasHost = .*$/m)[0];
const run = new Function("call", "parent", "window", "navigator", "performance", "setTimeout", hasHost + src.slice(a, b) + "\nreturn { midiEvent };");
const call = async (method, args) => {
  calls.push([method, args]);
  if (method === "midi_access")
    return { inputs: [{ id: "in:1", name: "Keys", manufacturer: "Acme", state: "connected" }], outputs: [{ id: "out:1", name: "Synth", manufacturer: "Acme", state: "connected" }] };
  return null;
};
const parentObj = {};
const { midiEvent } = run(call, parentObj, Object.assign(win, { }), nav, { now: () => 1000 }, setTimeout);
// On Android and iOS the page is top level and the host is a native handler; with no host at all, nothing is installed.
const installed = (w) => {
  const n = {};
  run(call, w, w, n, { now: () => 1000 }, setTimeout);
  return !!n.requestMIDIAccess;
};
assert(installed({ tenktsHost: {} }), "installs on Android");
assert(installed({ webkit: { messageHandlers: { tenkts: {} } } }), "installs on iOS");
assert(!installed({}), "not installed without a host");
(async () => {
  const access = await nav.requestMIDIAccess({ sysex: false });
  assert.deepStrictEqual([...access.inputs.keys()], ["in:1"]);
  assert.deepStrictEqual([...access.outputs.keys()], ["out:1"]);
  const input = access.inputs.get("in:1");
  const got = [];
  input.onmidimessage = (e) => got.push(Array.from(e.data));
  await new Promise((r) => setTimeout(r, 5));
  assert(calls.some(([m]) => m === "midi_open"), "opens on onmidimessage");
  midiEvent({ ev: "message", id: "in:1", data: [0x90, 60, 100] });
  assert.deepStrictEqual(got, [[0x90, 60, 100]]);
  const out = access.outputs.get("out:1");
  out.send([0x90, 60, 100], 1500);
  assert.throws(() => out.send([0xf0, 1, 0xf7]), /System exclusive/);
  assert.throws(() => out.send([60, 100]), TypeError);
  assert.throws(() => out.send([0x90, 300]), TypeError);
  await new Promise((r) => setTimeout(r, 5));
  const sent = calls.find(([m]) => m === "midi_send");
  assert.strictEqual(sent[1].delay, 500);
  let changes = 0;
  access.onstatechange = () => changes++;
  midiEvent({ ev: "ports", inputs: [], outputs: [{ id: "out:1", name: "Synth", state: "connected" }] });
  assert.strictEqual(changes, 1);
  assert.strictEqual(access.inputs.size, 0);
  console.log("midi polyfill ok");
})().catch((e) => { console.error(e); process.exit(1); });
