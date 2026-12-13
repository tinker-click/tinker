// Compaction: rebuild `radata/` with only what the super node still keeps.
//
// GUN never deletes from disk: a space taken down, unpinned (30 days after its page went),
// or emptied by `clear` keeps its bytes in `radata/`. With the node stopped, this reads
// every pinned space from the old store (its settings, collections and claims, and the
// owners' and the arbiter's roots) as stored, signatures and times included, writes that
// into a new store, and swaps the two. The old one stays beside it as
// `radata.before-<time>` until someone deletes it.
//
//   systemctl stop tinker-gun
//   sudo -u tinkergun TINKER_GUN_DIR=/var/lib/tinker-gun node src/compact.js
//   systemctl start tinker-gun

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import Gun from "gun";
import "gun/sea.js";
import { souls, normalizeManifest } from "../../ui/js/data/shared-rules.js";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Read `soul` from `gun`'s store: the node as stored (`{_: {"#", ">"}, key: value…}`), or null. */
async function stored(gun, soul) {
  await new Promise((resolve) => {
    let done = false;
    const end = () => (done ? null : ((done = true), resolve()));
    gun.get(soul).once(end, { wait: 1500 });
    setTimeout(end, 4000);
  });
  const n = gun._.root.graph[soul];
  return n ? structuredClone(n) : null;
}

/**
 * Compact `dir` (the node's TINKER_GUN_DIR). Answers `{spaces, souls, before, after, backup}`:
 * sizes in bytes of `radata/` before and after.
 */
export async function compact(dir) {
  // A node that never had a pin has no state.json yet (node.js `loadState` reads it the same way).
  let state = { pins: [] };
  try {
    state = JSON.parse(fs.readFileSync(path.join(dir, "state.json"), "utf8"));
  } catch (e) {
    if (e.code !== "ENOENT") throw e;
  }
  const arbiter = JSON.parse(fs.readFileSync(path.join(dir, "arbiter.json"), "utf8")).pub;
  const from = path.join(dir, "radata");
  const to = path.join(dir, "radata.new");
  fs.rmSync(to, { recursive: true, force: true });
  const opts = { axe: false, multicast: false, localStorage: false, stats: false, peers: [] };
  const old = Gun({ ...opts, file: from });
  const fresh = Gun({ ...opts, file: to });

  const keep = [];
  const add = async (soul) => {
    const n = await stored(old, soul);
    if (n) keep.push([soul, n]);
    return n;
  };
  await add("~" + arbiter);
  const owners = new Set();
  for (const id of state.pins || []) {
    const [owner, uid] = id.split("/");
    if (!owners.has(owner)) {
      owners.add(owner);
      await add("~" + owner);
    }
    const app = await add(souls.app(owner, uid));
    // The collections the manifest names. It is stored signed: `{":": data, "~": signature}`.
    let m = null;
    try {
      let raw = app?.manifest;
      if (typeof raw === "string" && raw.startsWith("SEA{")) raw = raw.slice(3);
      const signed = JSON.parse(raw);
      m = normalizeManifest(JSON.parse(signed && typeof signed === "object" && ":" in signed ? signed[":"] : raw)).manifest;
    } catch {}
    for (const name of Object.keys(m?.collections || {})) {
      await add(souls.collection(owner, uid, name));
      await add(souls.claims(arbiter, owner, uid, name));
    }
  }

  // Into the new store as if they came from a peer: times and signatures as they were.
  for (const [soul, n] of keep) fresh._.root.on("in", { "#": Math.random().toString(36).slice(2), put: { [soul]: n } });
  await sleep(2500); // radisk writes in batches

  const size = (d) => (fs.existsSync(d) ? fs.readdirSync(d).reduce((t, f) => t + fs.statSync(path.join(d, f)).size, 0) : 0);
  const before = size(from);
  const after = size(to);
  const backup = path.join(dir, "radata.before-" + new Date().toISOString().replace(/[:.]/g, "-"));
  if (fs.existsSync(from)) fs.renameSync(from, backup);
  fs.mkdirSync(to, { recursive: true }); // nothing kept: radisk never made it
  fs.renameSync(to, from);
  return { spaces: (state.pins || []).length, souls: keep.length, before, after, backup };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const dir = process.env.TINKER_GUN_DIR || "/var/lib/tinker-gun";
  const r = await compact(dir);
  console.log(`tinker-gun: kept ${r.souls} souls of ${r.spaces} spaces; radata ${r.before} → ${r.after} bytes; the old store is ${r.backup}`);
  process.exit(0);
}
