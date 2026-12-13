// The super node keeps the data on disk: stopped and started again, it still has it and
// still knows what it pinned, with nobody else online.

import { test, after } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn } from "node:child_process";
import Gun from "gun";
import "gun/sea.js";
import { createDataHost } from "../../ui/js/data/gun-host.js";

const SEA = Gun.SEA;
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "tinker-gun-restart-"));
const PORT = 18000 + Math.floor(Math.random() * 1000);
const CONTROL = PORT + 1;
const procs = [];

function start() {
  const p = spawn(process.execPath, [path.join(import.meta.dirname, "../src/main.js")], {
    env: { ...process.env, TINKER_GUN_DIR: dir, TINKER_GUN_PORT: String(PORT), TINKER_GUN_CONTROL_PORT: String(CONTROL), TINKER_GUN_CONTROL_TOKEN: "t" },
    stdio: ["ignore", "pipe", "inherit"],
  });
  procs.push(p);
  return new Promise((resolve) => p.stdout.on("data", (d) => String(d).includes("tinker-gun:") && resolve(p)));
}
const stop = (p) => new Promise((r) => (p.on("exit", r), p.kill()));
after(() => {
  for (const p of procs) p.kill();
  setTimeout(() => process.exit(0), 300);
});

const eventually = async (fn, ms = 8000) => {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    const v = await fn().catch(() => null);
    if (v) return v;
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error("timed out");
};

test("data and pins survive a restart", async () => {
  let p = await start();
  const health = await (await fetch(`http://127.0.0.1:${CONTROL}/health`, { headers: { authorization: "Bearer t" } })).json();
  const ownerPair = await SEA.pair();
  const uid = "r" + Date.now().toString(36);
  await fetch(`http://127.0.0.1:${CONTROL}/pin`, { method: "POST", headers: { authorization: "Bearer t" }, body: JSON.stringify({ owner: ownerPair.pub, uid }) });
  const peers = [`http://127.0.0.1:${PORT}/gun`];
  const opts = { radisk: false, localStorage: false };
  const o = createDataHost({ Gun, SEA, peers, pair: ownerPair, arbiter: health.arbiter, gunOptions: opts });
  const sp = o.space(ownerPair.pub, uid);
  await sp.publish({ collections: { notes: { write: "owner", read: "public" } } });
  await sp.op({ op: "put", collection: "notes", key: "hello", value: "kept" });
  await new Promise((r) => setTimeout(r, 1500)); // radisk writes in batches
  o.close();
  await stop(p);

  p = await start();
  const again = await (await fetch(`http://127.0.0.1:${CONTROL}/health`, { headers: { authorization: "Bearer t" } })).json();
  assert.equal(again.arbiter, health.arbiter);
  assert.equal(again.pins, 1);
  const v = createDataHost({ Gun, SEA, peers, pair: await SEA.pair(), arbiter: again.arbiter, gunOptions: opts });
  const rec = await eventually(async () => (await v.space(ownerPair.pub, uid).list()).collections.notes.records.find((r) => r.key === "hello"));
  assert.equal(rec.value, "kept");
  v.close();
  await stop(p);
});

test("compacting keeps what is pinned and drops what was taken down", async () => {
  const ctl = (url, body) =>
    fetch(`http://127.0.0.1:${CONTROL}${url}`, { method: body ? "POST" : "GET", headers: { authorization: "Bearer t" }, body: body && JSON.stringify(body) }).then((r) => r.json());
  let p = await start();
  const { arbiter } = await ctl("/health");
  const ownerPair = await SEA.pair();
  const keep = "keep" + Date.now().toString(36);
  const gone = "gone" + Date.now().toString(36);
  for (const uid of [keep, gone]) await ctl("/pin", { owner: ownerPair.pub, uid });
  const peers = [`http://127.0.0.1:${PORT}/gun`];
  const opts = { radisk: false, localStorage: false };
  const o = createDataHost({ Gun, SEA, peers, pair: ownerPair, arbiter, gunOptions: opts });
  const cols = { notes: { write: "owner", read: "public" }, seats: { write: "visitors", read: "public", perVisitor: 1 } };
  for (const uid of [keep, gone]) {
    const sp = o.space(ownerPair.pub, uid);
    await sp.publish({ collections: cols, open: true });
    await sp.op({ op: "put", collection: "notes", key: "hello", value: "secret-of-" + uid });
  }
  // A visitor's claim, decided by the arbiter in its own space: kept with the app's.
  const visitor = createDataHost({ Gun, SEA, peers, pair: await SEA.pair(), arbiter, gunOptions: opts });
  const vs = visitor.space(ownerPair.pub, keep);
  await eventually(() => vs.list());
  await vs.op({ op: "claim", collection: "seats", key: "a1", value: "me" });
  await eventually(async () => (await vs.list()).collections.seats.records.find((r) => r.key === "a1" && r.mine));
  await new Promise((r) => setTimeout(r, 1500)); // radisk writes in batches
  await ctl("/takedown", { owner: ownerPair.pub, uid: gone });
  o.close();
  visitor.close();
  await stop(p);

  const files = () => fs.readdirSync(path.join(dir, "radata")).map((f) => fs.readFileSync(path.join(dir, "radata", f), "utf8")).join("\n");
  assert.ok(files().includes("secret-of-" + gone));
  const out = await new Promise((resolve, reject) => {
    const c = spawn(process.execPath, [path.join(import.meta.dirname, "../src/compact.js")], { env: { ...process.env, TINKER_GUN_DIR: dir }, stdio: ["ignore", "pipe", "inherit"] });
    let s = "";
    c.stdout.on("data", (d) => (s += d));
    c.on("exit", (code) => (code ? reject(new Error("compact exited " + code)) : resolve(s)));
  });
  assert.match(out, /kept \d+ souls/);
  assert.ok(!files().includes("secret-of-" + gone), "the taken-down space is gone from disk");
  assert.ok(files().includes("secret-of-" + keep));
  assert.ok(fs.readdirSync(dir).some((f) => f.startsWith("radata.before-")));

  p = await start();
  // Read back by someone new: values, signatures and the claim all hold.
  const v = createDataHost({ Gun, SEA, peers, pair: await SEA.pair(), arbiter, gunOptions: opts });
  const page = await eventually(async () => {
    const l = await v.space(ownerPair.pub, keep).list();
    return l.collections.notes.records.find((r) => r.key === "hello") && l.collections.seats.records.find((r) => r.key === "a1") ? l : null;
  });
  assert.equal(page.collections.notes.records.find((r) => r.key === "hello").value, "secret-of-" + keep);
  // The owner writes on as before.
  const o2 = createDataHost({ Gun, SEA, peers, pair: ownerPair, arbiter, gunOptions: opts });
  const sp2 = o2.space(ownerPair.pub, keep);
  await eventually(() => sp2.list());
  assert.ok((await sp2.op({ op: "put", collection: "notes", key: "later", value: "after compacting" })).ok);
  await eventually(async () => (await v.space(ownerPair.pub, keep).list()).collections.notes.records.find((x) => x.key === "later")?.value === "after compacting");
  v.close();
  o2.close();
});
