// The super node: a GUN relay that keeps every pinned app's shared data on disk, refuses
// writes that break its rules, and decides claims.
//
// - Gatekeeper and validator: an `in` hook on the relay's root. Only signed spaces are
//   written (SEA checks the signatures and certificates); in strict mode only the spaces
//   tenkts-server pinned; and every record is checked against the page's manifest
//   (`checkWrite` in ui/js/data/shared-rules.js, the same rules the clients apply).
// - Pins: the relay subscribes to each pinned space, so it holds a full copy and asks for
//   it again whenever a peer connects. That is what keeps the data available.
// - Arbiter: claims are decided by this node's own key, in its own space
//   (`~<arbiter>/claims/<owner>/<uid>/<collection>`), first come first served.
// - Quotas: the records of all an owner's pinned spaces together may take up to `quota`
//   bytes (or the owner's own limit, set through the control API); a write that would
//   take more is refused, one that frees room never is. Records a `clear` left behind
//   (an older epoch) do not count.
// - Control API: a separate HTTP server on localhost for tenkts-server (pin, unpin,
//   takedown, quota, stats), guarded by a shared token. It also moves what the server kept
//   before GUN (`/import`): with the owner's pair, which tenkts-server keeps for the owner's
//   devices anyway, it writes the page's rules and records into the space as the owner would,
//   through this relay like any client, and keeps nothing of the pair afterwards.
// - Groups (`/group`, docs/GROUPS-DESIGN.md): a group's chat is a space of its owner's whose
//   members are the group's. tenkts-server knows who is in it, and the owner's app may be
//   closed when someone joins or leaves, so the server sends the owner's pair and the members
//   here; this node writes the rules (once), lets in and takes out whoever differs, and drops
//   the oldest messages past `keep`. As with `/import`, nothing of the pair is kept.

import http from "node:http";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import Gun from "gun";
import "gun/sea.js";
import {
  souls,
  parseSoul,
  normalizeManifest,
  checkWrite,
  decodeRecord,
  splitKey,
  encodeClaim,
  decodeClaim,
  isPub,
} from "../../ui/js/data/shared-rules.js";
import { createDataHost } from "../../ui/js/data/gun-host.js";

const SEA = Gun.SEA;

// One hook for the process, dispatched to the node that owns each root (tests run
// several nodes and clients in one process; clients must not be filtered).
const nodes = new WeakMap();
Gun.on("opt", function (root) {
  this.to.next(root);
  if (root.__tinkerHooked) return;
  root.__tinkerHooked = true;
  root.on("in", function (msg) {
    const node = nodes.get(root.opt.web);
    if (!node) return this.to.next(msg);
    const verdict = node.filter(msg);
    if (verdict === true) return this.to.next(msg);
    // Refused: tell the writer why at once, rather than leaving it to time out.
    const peer = msg._ && msg._.via;
    if (msg.put && msg["#"] && peer && root.opt.mesh) {
      try {
        root.opt.mesh.say({ "@": msg["#"], err: verdict.refused || "Refused.", ok: 0 }, peer);
      } catch {}
    }
  });
});

/** The signer and data of a value as it travels: `{signer, data}` (signer null = the space's owner). */
function unwrap(value) {
  if (value === null) return { signer: null, data: null };
  if (typeof value !== "string") return null;
  let v = value;
  if (v.startsWith("SEA{")) v = v.slice(3);
  try {
    const o = JSON.parse(v);
    if (!o || typeof o !== "object" || !("~" in o)) return null;
    return { signer: typeof o["*"] === "string" ? o["*"] : null, data: o[":"] ?? null };
  } catch {
    return null;
  }
}

/** What a writer is told when the owner's quota would be passed. */
export const FULL = "The owner's storage for shared data is full.";

/**
 * Start a super node. `port` for the relay (wss/http `/gun`) on `host`, `controlPort` on
 * `controlHost` (both 127.0.0.1 unless a container needs another),
 * `dir` for radisk and the pin list, `arbiter` its SEA pair, `token` for the control API.
 * `strict` (default true) refuses every space tenkts-server did not pin. `quota`: bytes of
 * records per owner, 0 for no limit.
 */

export async function startSuperNode({ port = 8765, host = "127.0.0.1", controlPort = 8766, controlHost = "127.0.0.1", dir, arbiter, token = "", strict = true, quota = 0, log = () => {} }) {
  fs.mkdirSync(dir, { recursive: true });
  const state = loadState(dir);
  const web = http.createServer((req, res) => {
    if (req.url === "/" || req.url === "/health") {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ ok: true, arbiter: arbiter.pub }));
    }
  });
  await new Promise((r) => web.listen(port, host, r));

  const stats = { refused: 0, accepted: 0, claims: 0, reasons: {} };
  const spaces = new Map(); // "owner/uid" → {manifest, raw: Map(name → Map), claims: Map(name → Map)}
  const refuse = (why) => {
    stats.refused++;
    stats.reasons[why] = (stats.reasons[why] || 0) + 1;
    log("refused: " + why);
    return { refused: why };
  };

  const node = {
    filter(msg) {
      if (msg.get) {
        const soul = msg.get["#"];
        if (soul && denied(soul)) return { refused: "taken down" };
        return true;
      }
      if (!msg.put) return true;
      const growth = new Map(); // owner → bytes this message adds
      for (const [soul, n] of Object.entries(msg.put)) {
        if (!n || typeof n !== "object") return refuse("not a node");
        if (soul[0] !== "~") return refuse("unsigned space");
        if (denied(soul)) return refuse("taken down");
        const p = parseSoul(soul);
        if (!p) {
          // A user's own root (`~<pub>`), written when a key first signs in: harmless.
          if (isPub(soul.slice(1))) continue;
          if (strict) return refuse("unknown space");
          continue;
        }
        if (p.kind === "claims") {
          if (p.arbiter !== arbiter.pub) return refuse("another arbiter");
          continue;
        }
        const sp = spaces.get(p.owner + "/" + p.uid);
        if (!sp) {
          if (strict) return refuse("not pinned");
          continue;
        }
        if (p.kind === "app") {
          for (const [k, v] of Object.entries(n)) {
            if (k === "_") continue;
            const u = unwrap(v);
            if (!u || u.signer) return refuse("app settings are the owner's");
          }
          continue;
        }
        if (p.kind !== "collection") return refuse("unknown place");
        if (!sp.manifest) return refuse("no manifest yet");
        const raw = sp.raw.get(p.name) || new Map();
        const epoch = sp.manifest.epochs[p.name] || 0;
        const existing = new Map([...raw].map(([k, v]) => [k, typeof v === "string" ? decodeRecord(v) : null]));
        for (const [k, v] of Object.entries(n)) {
          if (k === "_") continue;
          const u = unwrap(v);
          if (!u) return refuse("not signed");
          // Unchanged: a peer sending back what we have (answers to a get).
          if (raw.get(k) === u.data) continue;
          const why = checkWrite({ manifest: sp.manifest, owner: p.owner, name: p.name, stored: k, value: u.data, signer: u.signer || p.owner, existing });
          if (why) return refuse(why);
          growth.set(p.owner, (growth.get(p.owner) || 0) + sizeOf(u.data, epoch) - sizeOf(raw.get(k), epoch));
          existing.set(k, typeof u.data === "string" ? decodeRecord(u.data) : null);
        }
      }
      for (const [owner, more] of growth) if (more > 0 && limitOf(owner) && usage(owner) + more > limitOf(owner)) return refuse(FULL);
      stats.accepted++;
      return true;
    },
  };

  // What a stored record takes: its length, while it is in the collection's current epoch.
  function sizeOf(v, epoch) {
    if (typeof v !== "string") return 0;
    const r = decodeRecord(v);
    return r && r.epoch === epoch ? v.length : 0;
  }
  function bytesOf(sp) {
    if (sp.bytes == null) {
      sp.bytes = 0;
      for (const [name, raw] of sp.raw) {
        const epoch = sp.manifest?.epochs[name] || 0;
        for (const v of raw.values()) sp.bytes += sizeOf(v, epoch);
      }
    }
    return sp.bytes;
  }
  function usage(owner) {
    let n = 0;
    for (const sp of spaces.values()) if (sp.owner === owner) n += bytesOf(sp);
    return n;
  }
  // An owner whose old data is being moved in (`/import`) has no limit meanwhile: what the
  // server kept before must all arrive.
  const importing = new Set();
  const limitOf = (owner) => (importing.has(owner) ? 0 : state.quotas[owner] ?? quota);

  /** Write a page from the old engine into space `pair.pub`/`uid` as its owner; answers how many records. */
  async function importOld({ pair, uid, collections, open, code, listing }) {
    const owner = pair.pub;
    importing.add(owner);
    const h = createDataHost({
      Gun,
      SEA,
      peers: [`http://127.0.0.1:${web.address().port}/gun`],
      pair,
      arbiter: arbiter.pub,
      gunOptions: { radisk: false, localStorage: false, stats: false },
    });
    try {
      await h.ready;
      const sp = h.space(owner, uid);
      await sp.publish({ collections, open: open !== false, code: code || "" });
      const written = await sp.importRecords(listing);
      // Every write acknowledged by this relay, i.e. checked and stored.
      const end = Date.now() + 60_000;
      while (h.pending() > 0 && Date.now() < end) await new Promise((r) => setTimeout(r, 100));
      if (h.pending() > 0) throw new Error("the relay did not take every record");
      return written;
    } finally {
      h.close();
      importing.delete(owner);
    }
  }
  /** The rules of a group's chat: members only, read and write, each message up to the visitor limit. */
  const CHAT = { messages: { write: "members", read: "members", perVisitor: 2000, max: 2000 } };

  async function syncGroup({ pair, uid, members, keep }) {
    const owner = pair.pub;
    const h = createDataHost({
      Gun,
      SEA,
      peers: [`http://127.0.0.1:${web.address().port}/gun`],
      pair,
      arbiter: arbiter.pub,
      gunOptions: { radisk: false, localStorage: false, stats: false },
    });
    try {
      await h.ready;
      const sp = h.space(owner, uid);
      if (!(await sp.settings())) await sp.publish({ collections: CHAT, open: false });
      const want = new Map(members.filter((m) => isPub(m.pub) && m.pub !== owner && typeof m.epub === "string").map((m) => [m.pub, m]));
      const have = new Map((await sp.members()).map((m) => [m.pub, m]));
      let added = 0;
      let removed = 0;
      for (const [pub, m] of want) {
        const now = have.get(pub);
        const name = String(m.name || "").slice(0, 80);
        if (now && now.role === "member" && now.epub === m.epub && now.name === name) continue;
        await sp.setMember({ pub, epub: m.epub, role: "member", name });
        added++;
      }
      for (const pub of have.keys()) {
        if (want.has(pub)) continue;
        await sp.removeMember(pub);
        removed++;
      }
      // The oldest messages go once there are more than `keep`.
      let trimmed = 0;
      const recs = (await sp.list()).collections.messages?.records || [];
      if (keep > 0 && recs.length > keep) {
        const old = [...recs].sort((a, b) => a.at - b.at).slice(0, recs.length - keep);
        for (const r of old) {
          await sp.op({ op: "remove", collection: "messages", key: r.key });
          trimmed++;
        }
      }
      const end = Date.now() + 60_000;
      while (h.pending() > 0 && Date.now() < end) await new Promise((r) => setTimeout(r, 100));
      if (h.pending() > 0) throw new Error("the relay did not take every change");
      return { added, removed, trimmed, members: want.size };
    } finally {
      h.close();
    }
  }
  nodes.set(web, node);

  const gun = Gun({ web, file: path.join(dir, "radata"), axe: false, multicast: false, localStorage: false, stats: false });
  const me = gun.user();
  await new Promise((resolve, reject) => me.auth(arbiter, (ack) => (ack.err ? reject(new Error(ack.err)) : resolve())));

  const connected = () => Object.values(gun._.opt.peers || {}).filter((p) => p.wire).length;

  function denied(soul) {
    for (const t of state.takedowns) if (soul.startsWith("~" + t) || soul.includes("/" + t + "/") || soul.endsWith("/" + t)) return true;
    return false;
  }

  function pin(owner, uid) {
    const id = owner + "/" + uid;
    if (spaces.has(id)) return;
    const sp = { owner, uid, manifest: null, raw: new Map(), claims: new Map(), offs: [], bytes: null };
    spaces.set(id, sp);
    const appSoul = souls.app(owner, uid);
    gun.get(appSoul).on((n) => {
      if (!n || typeof n.manifest !== "string") return;
      try {
        const m = normalizeManifest(JSON.parse(n.manifest)).manifest;
        if (!m) return;
        sp.manifest = m;
        sp.bytes = null; // epochs may have moved: counted again when next needed
        for (const name of Object.keys(m.collections)) watch(sp, name);
      } catch {}
    });
    sp.offs.push(() => gun.get(appSoul).off());
  }

  function watch(sp, name) {
    if (sp.raw.has(name)) return;
    const raw = new Map();
    const decided = new Map();
    sp.raw.set(name, raw);
    sp.claims.set(name, decided);
    const cSoul = souls.collection(sp.owner, sp.uid, name);
    const aSoul = souls.claims(arbiter.pub, sp.owner, sp.uid, name);
    gun.get(cSoul).on((n) => {
      if (!n) return;
      const epoch = sp.manifest?.epochs[name] || 0;
      for (const [k, v] of Object.entries(n)) {
        if (k === "_") continue;
        if (sp.bytes != null) sp.bytes += sizeOf(v ?? null, epoch) - sizeOf(raw.get(k), epoch);
        raw.set(k, v ?? null);
      }
      arbitrate(sp, name);
    });
    gun.get(aSoul).on((n) => {
      if (!n) return;
      for (const [k, v] of Object.entries(n)) {
        if (k === "_") continue;
        const d = decodeClaim(v);
        if (d) decided.set(k, d);
        else decided.delete(k);
      }
    });
    sp.offs.push(() => gun.get(cSoul).off(), () => gun.get(aSoul).off());
  }

  // First come, first served: the earliest claim (by its time, then key) of each key
  // still standing wins; when the winner's record goes, the key is free again.
  function arbitrate(sp, name) {
    const raw = sp.raw.get(name);
    const decided = sp.claims.get(name);
    const epoch = sp.manifest?.epochs[name] || 0;
    const byKey = new Map();
    for (const [sk, v] of raw) {
      const k = splitKey(sk, sp.owner);
      const r = typeof v === "string" ? decodeRecord(v) : null;
      if (!k || k.writer === sp.owner) continue;
      if (!byKey.has(k.key)) byKey.set(k.key, []);
      if (r && r.claim && r.epoch === epoch) byKey.get(k.key).push({ writer: k.writer, at: r.at, sk });
    }
    const aSoul = souls.claims(arbiter.pub, sp.owner, sp.uid, name);
    for (const [key, list] of byKey) {
      const d = decided.get(key);
      if (d && list.some((x) => x.writer === d.w)) continue; // still held
      if (!list.length) {
        if (d) {
          decided.delete(key);
          gun.get(aSoul).get(key).put(null);
        }
        continue;
      }
      list.sort((a, b) => a.at - b.at || (a.sk < b.sk ? -1 : 1));
      const w = list[0].writer;
      decided.set(key, { w, at: Date.now() });
      stats.claims++;
      gun.get(aSoul).get(key).put(encodeClaim(w, Date.now()));
    }
    for (const [key, d] of decided)
      if (!byKey.has(key) && d) {
        decided.delete(key);
        gun.get(aSoul).get(key).put(null);
      }
  }

  function unpin(owner, uid) {
    const sp = spaces.get(owner + "/" + uid);
    if (!sp) return;
    for (const off of sp.offs) off();
    spaces.delete(owner + "/" + uid);
  }

  for (const id of state.pins) {
    const [owner, uid] = id.split("/");
    pin(owner, uid);
  }

  // The control API, for tenkts-server only.
  const control = http.createServer(async (req, res) => {
    const reply = (code, body) => {
      res.writeHead(code, { "content-type": "application/json" });
      res.end(JSON.stringify(body));
    };
    if (token && !sameSecret(req.headers.authorization || "", "Bearer " + token)) return reply(401, { error: "unauthorized" });
    let body = {};
    if (req.method === "POST") {
      const chunks = [];
      for await (const c of req) chunks.push(c);
      try {
        body = JSON.parse(Buffer.concat(chunks).toString() || "{}");
      } catch {
        return reply(400, { error: "not JSON" });
      }
    }
    if (req.method === "POST" && req.url === "/pair") {
      // A key pair for an account that has none yet: tenkts-server keeps it, sealed, as its devices' own.
      return reply(200, await SEA.pair());
    }
    if (req.method === "POST" && req.url === "/import") {
      const pair = body.pair || {};
      const uid = String(body.uid || "");
      if (!isPub(pair.pub) || !pair.priv || !pair.epub || !pair.epriv || !/^[A-Za-z0-9_-]{1,64}$/.test(uid) || typeof body.collections !== "object")
        return reply(400, { error: "pair, uid, collections and listing" });
      if (!spaces.has(pair.pub + "/" + uid)) return reply(409, { error: "pin the space first" });
      try {
        return reply(200, { ok: true, written: await importOld({ ...body, pair, uid }) });
      } catch (e) {
        console.error("import " + pair.pub + "/" + uid + ": " + (e.stack || e.message));
        return reply(500, { error: String(e.message || e) });
      }
    }
    if (req.method === "POST" && req.url === "/group") {
      const pair = body.pair || {};
      const uid = String(body.uid || "");
      if (!isPub(pair.pub) || !pair.priv || !pair.epub || !pair.epriv || !/^[A-Za-z0-9_-]{1,64}$/.test(uid) || !Array.isArray(body.members))
        return reply(400, { error: "pair, uid and members" });
      if (!spaces.has(pair.pub + "/" + uid)) return reply(409, { error: "pin the space first" });
      try {
        return reply(200, { ok: true, ...(await syncGroup({ pair, uid, members: body.members, keep: Number(body.keep) || 0 })) });
      } catch (e) {
        console.error("group " + pair.pub + "/" + uid + ": " + (e.stack || e.message));
        return reply(500, { error: String(e.message || e) });
      }
    }
    if (req.method === "POST" && req.url === "/quota") {
      // An owner's own limit in bytes (0: none); `bytes: null` goes back to the default.
      if (!isPub(body.owner) || !(body.bytes === null || (Number.isInteger(body.bytes) && body.bytes >= 0)))
        return reply(400, { error: "owner and bytes" });
      if (body.bytes === null) delete state.quotas[body.owner];
      else state.quotas[body.owner] = body.bytes;
      saveState(dir, state);
      return reply(200, { ok: true, owner: body.owner, bytes: usage(body.owner), quota: limitOf(body.owner) });
    }
    const ok = isPub(body.owner) && /^[A-Za-z0-9_-]{1,64}$/.test(String(body.uid || ""));
    const id = ok ? body.owner + "/" + body.uid : null;
    switch (`${req.method} ${req.url}`) {
      case "GET /health":
        return reply(200, { ok: true, arbiter: arbiter.pub, pins: spaces.size });
      case "GET /stats": {
        const owners = new Map();
        for (const sp of spaces.values()) owners.set(sp.owner, (owners.get(sp.owner) || 0) + bytesOf(sp));
        return reply(200, {
          ...stats,
          quota,
          peers: connected(),
          spaces: [...spaces.values()].map((sp) => ({
            owner: sp.owner,
            uid: sp.uid,
            records: [...sp.raw.values()].reduce((n, m) => n + [...m.values()].filter((v) => v != null).length, 0),
            bytes: bytesOf(sp),
          })),
          owners: [...owners].map(([owner, bytes]) => ({ owner, bytes, quota: limitOf(owner) })),
        });
      }
      case "POST /pin":
        if (!ok) return reply(400, { error: "owner and uid" });
        state.pins.add(id);
        state.takedowns.delete(body.uid);
        saveState(dir, state);
        pin(body.owner, body.uid);
        return reply(200, { ok: true });
      case "POST /unpin":
        if (!ok) return reply(400, { error: "owner and uid" });
        state.pins.delete(id);
        saveState(dir, state);
        unpin(body.owner, body.uid);
        return reply(200, { ok: true });
      case "POST /takedown":
        if (!ok) return reply(400, { error: "owner and uid" });
        state.pins.delete(id);
        state.takedowns.add(body.uid);
        saveState(dir, state);
        unpin(body.owner, body.uid);
        return reply(200, { ok: true });
      default:
        return reply(404, { error: "not found" });
    }
  });
  await new Promise((r) => control.listen(controlPort, controlHost, r));

  return {
    url: `http://${host}:${web.address().port}/gun`,
    controlUrl: `http://${controlHost}:${control.address().port}`,
    arbiter: arbiter.pub,
    stats,
    /** Peers connected to the relay now (apps, pages, other data hosts). */
    peers: () => connected(),
    pin,
    unpin,
    async close() {
      for (const sp of [...spaces.values()]) unpin(sp.owner, sp.uid);
      nodes.delete(web);
      control.closeAllConnections?.();
      control.close();
      web.closeAllConnections?.();
      web.close(); // GUN's websockets keep it open a while; nobody needs to wait for that
    },
  };
}

/** `a === b` for secrets, in a time that does not tell how much of a guess was right. */
function sameSecret(a, b) {
  const x = crypto.createHash("sha256").update(a).digest();
  const y = crypto.createHash("sha256").update(b).digest();
  return crypto.timingSafeEqual(x, y);
}

function loadState(dir) {
  try {
    const s = JSON.parse(fs.readFileSync(path.join(dir, "state.json"), "utf8"));
    return { pins: new Set(s.pins || []), takedowns: new Set(s.takedowns || []), quotas: s.quotas && typeof s.quotas === "object" ? s.quotas : {} };
  } catch {
    return { pins: new Set(), takedowns: new Set(), quotas: {} };
  }
}

function saveState(dir, state) {
  const file = path.join(dir, "state.json");
  fs.writeFileSync(file + ".tmp", JSON.stringify({ pins: [...state.pins], takedowns: [...state.takedowns], quotas: state.quotas }, null, 1));
  fs.renameSync(file + ".tmp", file);
}

/** The arbiter's key pair, made on first start and kept in `dir`. */
export async function arbiterPair(dir) {
  const file = path.join(dir, "arbiter.json");
  try {
    return JSON.parse(fs.readFileSync(file, "utf8"));
  } catch {}
  fs.mkdirSync(dir, { recursive: true });
  const pair = await SEA.pair();
  fs.writeFileSync(file, JSON.stringify(pair), { mode: 0o600 });
  return pair;
}
