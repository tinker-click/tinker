// Smoke test of the SpeechRecognition polyfill in widget_runtime.js against a fake host: node scripts/test-speech-polyfill.js
const fs = require("fs");
const assert = require("assert");
const src = fs.readFileSync(__dirname + "/../src-tauri/src/widget_runtime.js", "utf8");
const a = src.indexOf("  // Speech recognition: the standard API");
const b = src.indexOf("  // Second windows:");
assert(a > 0 && b > a, "polyfill block not found");
const calls = [];
const win = {};
const hasHost = src.match(/^  const hasHost = .*$/m)[0];
const run = new Function("call", "parent", "window", "navigator", "setTimeout", hasHost + src.slice(a, b) + "\nreturn SpeechRecognition;");
let ready = true;
let reply = "hello world";
let replies = null; // one text per transcription, in order
let held = null; // transcriptions wait for this, as on a device where they take seconds
let offer = null; // what speech_offer ends with: null when the host has no such method
let micAsked = 0;
const mic = async () => {
  micAsked++;
  throw Object.assign(new Error("no device"), { name: "NotFoundError" });
};
const call = async (method, args) => {
  calls.push([method, args]);
  if (method === "speech_status") return { ready, model: "base", models: [] };
  if (method === "speech_offer") {
    if (offer === null) throw new Error("Unknown method: speech_offer");
    return { ready: offer, model: "tiny", models: [] };
  }
  if (method === "speech_transcribe") {
    const text = replies ? replies.shift() : reply;
    await held;
    return { text, lang: "en" };
  }
  throw new Error("unexpected " + method);
};
const SR = run(call, {}, win, { mediaDevices: { getUserMedia: mic } }, setTimeout);
const block = (v, n = 2048) => Float32Array.from({ length: n }, (_, i) => v * Math.sin(i / 5));
const tick = () => new Promise((r) => setTimeout(r, 5));

(async () => {
  // Speech, then silence: an interim result, then a final one, then the end (not continuous).
  let rec = new SR();
  rec.interimResults = true;
  const events = [];
  const texts = [];
  for (const t of ["start", "speechstart", "speechend", "end", "error"]) rec.addEventListener(t, () => events.push(t));
  rec.onresult = (e) => texts.push([e.results[e.resultIndex][0].transcript, e.results[e.resultIndex].isFinal]);
  rec._on = true; rec._results = Object.assign([], { item: (i) => 0 }); rec._noise = null; rec._hits = 0; rec._pre = []; rec._preLen = 0;
  rec._reset(); rec._idle = 0; rec._queue = Promise.resolve(); rec._uid = 0; rec._ctx = {}; rec._ctx.close = async () => {};
  for (let i = 0; i < 3; i++) rec._feed(block(0.001)); // room noise
  for (let i = 0; i < 12; i++) rec._feed(block(0.3)); // about 1.5 s of speech
  await tick();
  assert(events.includes("speechstart"), "speech starts");
  assert(texts.some(([t, f]) => t === "hello world" && !f), "interim text");
  for (let i = 0; i < 8; i++) rec._feed(block(0.001)); // a second of silence ends the utterance
  await tick(); await tick();
  assert(texts.some(([t, f]) => t === "hello world" && f), "final text");
  assert(events.includes("speechend") && events.includes("end"), "ends: " + events);
  const sent = calls.filter(([m]) => m === "speech_transcribe").pop()[1];
  assert.strictEqual(sent.lang, "auto");
  assert(sent.pcm.length > 1000);

  // Tags for non-speech are dropped.
  reply = "[BLANK_AUDIO]";
  rec = new SR();
  const got = [];
  rec.onresult = () => got.push(1);
  rec._on = true; rec._results = Object.assign([], { item: () => 0 }); rec._noise = null; rec._hits = 0; rec._pre = []; rec._preLen = 0;
  rec._reset(); rec._idle = 0; rec._queue = Promise.resolve(); rec._uid = 0;
  for (let i = 0; i < 3; i++) rec._feed(block(0.001));
  for (let i = 0; i < 12; i++) rec._feed(block(0.3));
  for (let i = 0; i < 8; i++) rec._feed(block(0.001));
  await tick(); await tick();
  assert.strictEqual(got.length, 0, "blank audio gives no result");

  // Continuous: a sentence that starts while the one before is still being transcribed loses neither.
  const prepare = (r) => {
    r._on = true; r._results = Object.assign([], { item: () => 0 }); r._noise = null; r._hits = 0; r._pre = []; r._preLen = 0;
    r._reset(); r._idle = 0; r._queue = Promise.resolve(); r._uid = 0;
  };
  const sentence = (r) => {
    for (let i = 0; i < 3; i++) r._feed(block(0.001));
    for (let i = 0; i < 12; i++) r._feed(block(0.3));
    for (let i = 0; i < 8; i++) r._feed(block(0.001));
  };
  let release;
  held = new Promise((r) => (release = r));
  replies = ["first sentence", "second sentence"];
  rec = new SR();
  rec.continuous = true;
  prepare(rec);
  const finals = [];
  rec.onresult = (e) => finals.push(e.results[e.resultIndex][0].transcript);
  sentence(rec);
  await tick();
  sentence(rec);
  release();
  await tick(); await tick();
  assert.deepStrictEqual(finals, ["first sentence", "second sentence"], "both sentences");

  // What was still being transcribed when the recognizer aborted is dropped, also if it starts again.
  held = new Promise((r) => (release = r));
  replies = ["from before"];
  rec = new SR();
  rec.continuous = true;
  prepare(rec);
  const after = [];
  rec.onresult = (e) => after.push(e.results[e.resultIndex][0].transcript);
  sentence(rec);
  await tick();
  rec.abort();
  rec.start();
  release();
  await tick(); await tick();
  assert.deepStrictEqual(after, [], "aborted text stays out");
  rec.abort();
  replies = null;
  held = null;

  // No model installed: a host with no offer, a declined offer, and an accepted one (which goes
  // on to the microphone, here with no device).
  ready = false;
  for (const [answer, expected, asked] of [[null, "service-not-allowed", 0], [false, "service-not-allowed", 0], [true, "audio-capture", 1]]) {
    offer = answer;
    micAsked = 0;
    rec = new SR();
    const errs = [];
    rec.onerror = (e) => errs.push(e.error);
    rec.start();
    await tick(); await tick();
    assert.deepStrictEqual(errs, [expected], "offer " + answer);
    assert.strictEqual(micAsked, asked, "microphone after offer " + answer);
  }
  console.log("speech polyfill ok");
})().catch((e) => { console.error(e); process.exit(1); });
