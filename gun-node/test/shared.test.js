// End to end: a super node, an owner, visitors and a member, each with their own data
// host (ui/js/data/gun-host.js), talking over real websockets in one process.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import Gun from "gun";
import "gun/sea.js";
import { startSuperNode, arbiterPair } from "../src/node.js";
import { createDataHost } from "../../ui/js/data/gun-host.js";
import { souls, gunKey, encodeRecord } from "../../ui/js/data/shared-rules.js";

const SEA = Gun.SEA;
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "tinker-gun-"));
const uid = "app" + Date.now().toString(36);
let node, arbiter, ownerPair, owner;
const hosts = [];

const eventually = async (fn, ms = 6000) => {
  const end = Date.now() + ms;
  let last;
  while (Date.now() < end) {
    try {
      const v = await fn();
      if (v) return v;
    } catch (e) {
      last = e;
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  throw last || new Error("timed out");
};

const host = (pair) => {
  const h = createDataHost({ Gun, SEA, peers: [node.url], pair, arbiter: arbiter.pub, gunOptions: { radisk: false, localStorage: false } });
  hosts.push(h);
  return h;
};

const COLLECTIONS = {
  slots: { write: "owner", read: "public", perVisitor: 10, max: 500 },
  bookings: { write: "visitors", read: "private", perVisitor: 1, max: 500 },
  seats: { write: "visitors", read: "public", perVisitor: 2, max: 500 },
  notes: { write: "members", read: "members", perVisitor: 10, max: 500 },
};

before(async () => {
  arbiter = await arbiterPair(path.join(tmp, "node"));
  node = await startSuperNode({ dir: path.join(tmp, "node"), arbiter, port: 0, controlPort: 0, token: "t" });
  ownerPair = await SEA.pair();
  const res = await fetch(node.controlUrl + "/pin", {
    method: "POST",
    headers: { authorization: "Bearer t" },
    body: JSON.stringify({ owner: ownerPair.pub, uid }),
  });
  assert.equal(res.status, 200);
  owner = host(ownerPair).space(ownerPair.pub, uid);
  await owner.publish({ collections: COLLECTIONS, open: true });
});

after(async () => {
  for (const h of hosts) h.close();
  await node.close();
  // GUN keeps timers and sockets of its own alive; the runner has the results by now.
  setTimeout(() => process.exit(0), 300);
});

test("the control API wants its token", async () => {
  const res = await fetch(node.controlUrl + "/stats");
  assert.equal(res.status, 401);
});

test("visitors see what the owner offers, live", async () => {
  await owner.op({ op: "put", collection: "slots", key: "tue-14", value: { label: "Tuesday 14:00" } });
  const v = host(await SEA.pair()).space(ownerPair.pub, uid);
  const page = await eventually(async () => {
    const p = await v.list();
    return p.collections.slots.records.length ? p : null;
  });
  assert.equal(page.role, "visitor");
  assert.deepEqual(page.collections.slots.records[0].value, { label: "Tuesday 14:00" });
  await assert.rejects(v.op({ op: "put", collection: "slots", key: "x", value: 1 }), /owner/);
});

test("private records: only the owner and the sender read them", async () => {
  const aPair = await SEA.pair();
  const a = host(aPair).space(ownerPair.pub, uid);
  const b = host(await SEA.pair()).space(ownerPair.pub, uid);
  await eventually(() => a.list());
  const { key } = await a.op({ op: "add", collection: "bookings", value: { name: "Ana" } });
  await assert.rejects(a.op({ op: "add", collection: "bookings", value: { name: "again" } }), /up to 1/);

  const seen = await eventually(async () => (await owner.list()).collections.bookings.records.find((r) => r.key === key && r.value));
  assert.deepEqual(seen.value, { name: "Ana" });
  assert.equal(seen.author, aPair.pub);

  const mine = await eventually(async () => (await a.list()).collections.bookings.records.find((r) => r.key === key && r.value));
  assert.equal(mine.mine, true);

  const other = await eventually(async () => (await b.list()).collections.bookings.records.find((r) => r.key === key));
  assert.equal(other.value, undefined);
  assert.equal(other.mine, false);
});

test("the super node refuses writes that break the rules", async () => {
  const pair = await SEA.pair();
  const g = Gun({ peers: [node.url], radisk: false, localStorage: false, axe: false });
  await new Promise((r) => g.user().auth(pair, r));
  const before = node.stats.refused;
  // Raw GUN, past the data host's own checks: another collection the certificate does not
  // cover is stopped by SEA; a second booking past perVisitor by the super node.
  const cert = await eventually(async () => {
    const n = await new Promise((r) => g.get(souls.app(ownerPair.pub, uid)).once(r));
    return n?.cert;
  });
  const soul = souls.collection(ownerPair.pub, uid, "bookings");
  const rec = (n) => encodeRecord({ v: n, at: Date.now() + n, updated: Date.now(), epoch: 0 });
  g.get(soul).get(gunKey("k1", pair.pub, ownerPair.pub)).put(rec(1), null, { opt: { cert } });
  await new Promise((r) => setTimeout(r, 600));
  // The writer hears why at once, rather than waiting for an answer that never comes.
  const ack = await new Promise((r) => {
    setTimeout(() => r({ timedOut: true }), 3000);
    g.get(soul).get(gunKey("k2", pair.pub, ownerPair.pub)).put(rec(2), r, { opt: { cert } });
  });
  assert.match(String(ack.err), /up to 1/, JSON.stringify(ack));
  // And a write to the open graph.
  g.get("anything").put({ spam: true });
  await eventually(() => node.stats.refused >= before + 2);
  const page = await eventually(async () => {
    const p = await owner.list();
    return p.collections.bookings.records.some((r) => r.author === pair.pub) ? p : null;
  });
  assert.equal(page.collections.bookings.records.filter((r) => r.author === pair.pub).length, 1);
  g.off();
});

test("two visitors claim one seat: exactly one gets it", async () => {
  const a = host(await SEA.pair()).space(ownerPair.pub, uid);
  const b = host(await SEA.pair()).space(ownerPair.pub, uid);
  await Promise.all([eventually(() => a.list()), eventually(() => b.list())]);
  const [ra, rb] = await Promise.all([
    a.op({ op: "claim", collection: "seats", key: "A1", value: "a" }),
    b.op({ op: "claim", collection: "seats", key: "A1", value: "b" }),
  ]);
  assert.equal([ra, rb].filter((r) => r.ok).length, 1, JSON.stringify([ra, rb]));
  assert.ok([ra, rb].some((r) => r.taken));
  const winner = ra.ok ? "a" : "b";
  const seat = await eventually(async () => (await owner.list()).collections.seats.records.find((r) => r.key === "A1"));
  assert.equal(seat.value, winner);
  // A third visitor finds it taken at once.
  const c = host(await SEA.pair()).space(ownerPair.pub, uid);
  await eventually(async () => (await c.list()).collections.seats.records.length);
  assert.deepEqual(await c.op({ op: "claim", collection: "seats", key: "A1", value: "c" }), { ok: false, taken: true });
});

test("closing the page stops visitors, not the owner", async () => {
  await owner.setOpen(false);
  const v = host(await SEA.pair()).space(ownerPair.pub, uid);
  await eventually(async () => (await v.list()).open === false);
  await assert.rejects(v.op({ op: "add", collection: "seats", value: 1 }), /not taking answers/);
  await owner.setOpen(true);
});

test("members share data visitors cannot read", async () => {
  const memberPair = await SEA.pair();
  await owner.setMember({ pub: memberPair.pub, epub: memberPair.epub, role: "member", name: "Bo" });
  const m = host(memberPair).space(ownerPair.pub, uid);
  const page = await eventually(async () => {
    const p = await m.list();
    return p.role === "member" ? p : null;
  });
  assert.equal(page.role, "member");
  await m.op({ op: "add", collection: "notes", value: "from the member" });
  const seen = await eventually(async () => (await owner.list()).collections.notes.records.find((r) => r.value === "from the member"));
  assert.ok(seen);
  const v = host(await SEA.pair()).space(ownerPair.pub, uid);
  const vis = await eventually(async () => (await v.list()).collections.notes.records.find((r) => r.key === seen.key));
  assert.equal(vis.value, undefined);
  await assert.rejects(v.op({ op: "add", collection: "notes", value: "x" }), /owner|member/);
});

test("someone taken out cannot read what is written after, the others still read it all", async () => {
  const stayPair = await SEA.pair();
  const goPair = await SEA.pair();
  await owner.setMember({ pub: stayPair.pub, epub: stayPair.epub, role: "member", name: "Stay" });
  await owner.setMember({ pub: goPair.pub, epub: goPair.epub, role: "member", name: "Go" });
  const stay = host(stayPair).space(ownerPair.pub, uid);
  const go = host(goPair).space(ownerPair.pub, uid);
  const before = await owner.op({ op: "add", collection: "notes", value: "before" });
  for (const h of [stay, go])
    await eventually(async () => (await h.list()).collections.notes.records.find((r) => r.key === before.key)?.value === "before");

  await owner.removeMember(goPair.pub);
  assert.deepEqual((await owner.members()).map((m) => m.name).sort(), ["Bo", "Stay"]);
  const after = await owner.op({ op: "add", collection: "notes", value: "after" });
  // The one still in gets the new key and reads both; the one taken out sees the record, sealed.
  await eventually(async () => {
    const recs = (await stay.list()).collections.notes.records;
    return recs.find((r) => r.key === after.key)?.value === "after" && recs.find((r) => r.key === before.key)?.value === "before";
  });
  const sealed = await eventually(async () => (await go.list()).collections.notes.records.find((r) => r.key === after.key));
  await new Promise((r) => setTimeout(r, 300));
  assert.equal(sealed.value, undefined);
  assert.equal((await go.list()).collections.notes.records.find((r) => r.key === after.key).value, undefined);

  // A member made a viewer reads but no longer writes.
  const [st] = (await owner.members()).filter((m) => m.pub === stayPair.pub);
  await owner.setMember({ ...st, role: "viewer" });
  await eventually(async () => (await stay.list()).role === "viewer");
  await assert.rejects(stay.op({ op: "add", collection: "notes", value: "x" }), /only look/);
  assert.equal((await stay.list()).collections.notes.records.find((r) => r.key === after.key).value, "after");
});

test("an access code locks everything, and opens with the code", async () => {
  await owner.publish({ collections: COLLECTIONS, open: true, code: "sesame" });
  await owner.op({ op: "put", collection: "slots", key: "wed-9", value: "Wednesday 9:00" });
  const v = host(await SEA.pair()).space(ownerPair.pub, uid);
  const locked = await eventually(async () => {
    const p = await v.list();
    return p.locked && p.collections.slots.records.find((r) => r.key === "wed-9") ? p : null;
  });
  assert.equal(locked.collections.slots.records.find((r) => r.key === "wed-9").value, undefined);
  assert.equal(await v.enterCode("wrong"), false);
  assert.equal(await v.enterCode("sesame"), true);
  const open = await eventually(async () => (await v.list()).collections.slots.records.find((r) => r.key === "wed-9" && r.value));
  assert.equal(open.value, "Wednesday 9:00");
});

test("removing the code keeps what was sent under it readable", async () => {
  const v = host(await SEA.pair()).space(ownerPair.pub, uid);
  await owner.publish({ collections: COLLECTIONS, open: true, code: "" });
  const page = await eventually(async () => {
    const p = await v.list();
    return !p.locked && p.collections.slots.records.find((r) => r.key === "wed-9" && r.value) ? p : null;
  });
  assert.equal(page.collections.slots.records.find((r) => r.key === "wed-9").value, "Wednesday 9:00");
  await owner.publish({ collections: COLLECTIONS, open: true, code: "sesame" });
});

test("clear empties a collection for everyone", async () => {
  const v = host(await SEA.pair()).space(ownerPair.pub, uid);
  await eventually(() => v.list());
  await v.enterCode("sesame");
  await v.op({ op: "add", collection: "seats", value: "x" });
  await eventually(async () => (await owner.list()).collections.seats.records.length);
  await owner.op({ op: "clear", collection: "seats" });
  assert.equal((await owner.list()).collections.seats.records.length, 0);
  await eventually(async () => (await v.list()).collections.seats.records.length === 0);
});

test("answers moved from the old engine stay private, keep their author, and move once", async () => {
  const movedUid = "moved" + Date.now().toString(36);
  await fetch(node.controlUrl + "/pin", {
    method: "POST",
    headers: { authorization: "Bearer t" },
    body: JSON.stringify({ owner: ownerPair.pub, uid: movedUid }),
  });
  const o = host(ownerPair).space(ownerPair.pub, movedUid);
  await o.publish({ collections: COLLECTIONS, open: true });
  // What the old engine's owner listing looks like: times in seconds, authors by visitor id.
  const listing = {
    seq: 7,
    collections: {
      bookings: { records: [{ key: "tue-14", value: { name: "Ana" }, at: 1700000000, updated: 1700000000, author: "v1" }] },
      seats: { records: [{ key: "A9", value: "Bo", at: 1700000100, updated: 1700000100, author: "v2" }] },
    },
  };
  assert.equal(await o.importRecords(listing), 2);
  assert.equal(await o.importRecords(listing), 0, "a second run writes nothing new");
  const mine = await o.list();
  const booking = mine.collections.bookings.records.find((r) => r.key === "tue-14");
  assert.deepEqual(booking.value, { name: "Ana" });
  assert.equal(booking.author, "visitor:v1");
  assert.equal(booking.at, 1700000000 * 1000);
  const v = host(await SEA.pair()).space(ownerPair.pub, movedUid);
  const seen = await eventually(async () => {
    const p = await v.list();
    const b = p.collections.bookings.records.find((r) => r.key === "tue-14");
    const s = p.collections.seats.records.find((r) => r.key === "A9");
    return b && s ? { b, s } : null;
  });
  assert.equal(seen.b.value, undefined, "a private answer stays private after the move");
  assert.equal(seen.s.value, "Bo");
  // A moved seat is taken: a visitor cannot claim it.
  assert.deepEqual(await v.op({ op: "claim", collection: "seats", key: "A9", value: "me" }), { ok: false, taken: true });
});

test("an owner's storage has a limit; removing or clearing makes room", async () => {
  const pair = await SEA.pair();
  const ctl = (url, body) =>
    fetch(node.controlUrl + url, { method: body ? "POST" : "GET", headers: { authorization: "Bearer t" }, body: body && JSON.stringify(body) }).then((r) => r.json());
  // Two apps of one owner share the limit.
  const uids = ["qa" + Date.now().toString(36), "qb" + Date.now().toString(36)];
  for (const u of uids) await ctl("/pin", { owner: pair.pub, uid: u });
  const set = await ctl("/quota", { owner: pair.pub, bytes: 3000 });
  assert.equal(set.quota, 3000);
  const h = host(pair);
  const [a, b] = uids.map((u) => h.space(pair.pub, u));
  for (const sp of [a, b]) await sp.publish({ collections: { big: { write: "owner", read: "public", perVisitor: 1, max: 500 } }, open: false });
  const text = "x".repeat(600);
  let refused = null;
  let n = 0;
  for (; n < 12 && !refused; n++) {
    const sp = n % 2 ? b : a;
    await sp.op({ op: "put", collection: "big", key: "k" + n, value: text }).catch((e) => (refused = e));
  }
  assert.ok(refused, "a write past the limit is refused");
  assert.match(refused.message, /storage for shared data is full/);
  assert.ok(n > 2 && n < 8, `refused after ${n} writes`);
  const stats = await ctl("/stats");
  const mine = stats.owners.find((o) => o.owner === pair.pub);
  assert.equal(mine.quota, 3000);
  assert.ok(mine.bytes <= 3000 && mine.bytes > 2000, `uses ${mine.bytes}`);

  // Removing a record makes room for one more.
  await a.op({ op: "remove", collection: "big", key: "k0" });
  await eventually(async () => (await ctl("/stats")).owners.find((o) => o.owner === pair.pub).bytes < mine.bytes);
  await a.op({ op: "put", collection: "big", key: "again", value: text });
  // Clearing a collection frees what was in it.
  await a.op({ op: "clear", collection: "big" });
  await b.op({ op: "clear", collection: "big" });
  await eventually(async () => (await ctl("/stats")).owners.find((o) => o.owner === pair.pub).bytes === 0);
  await a.op({ op: "put", collection: "big", key: "after", value: text });
  // No limit for this owner any more.
  assert.equal((await ctl("/quota", { owner: pair.pub, bytes: 0 })).quota, 0);
});

test("the server's old pages move in through /import, as their owner", async () => {
  const ctl = (url, body) =>
    fetch(node.controlUrl + url, { method: "POST", headers: { authorization: "Bearer t" }, body: JSON.stringify(body) }).then(async (r) => ({ status: r.status, body: await r.json() }));
  // An account with no key yet: the super node makes one.
  const { body: pair } = await ctl("/pair", {});
  assert.ok(pair.pub && pair.priv && pair.epub && pair.epriv);
  const uid = "old" + Date.now().toString(36);
  const old = {
    pair,
    uid,
    collections: {
      slots: { write: "owner", read: "public", perVisitor: 10, max: 500 },
      bookings: { write: "visitors", read: "private", perVisitor: 1, max: 500 },
    },
    open: true,
    code: "sesame",
    listing: {
      collections: {
        slots: { records: [{ key: "mon", value: "Monday", author: "owner", at: 10, updated: 11 }] },
        bookings: { records: [{ key: "b1", value: { name: "Bo" }, author: "vabcdef01", at: 20, updated: 20 }] },
      },
    },
  };
  assert.equal((await ctl("/import", old)).status, 409, "only into a pinned space");
  await ctl("/pin", { owner: pair.pub, uid });
  // A limit far below what is moved does not stop the move.
  await ctl("/quota", { owner: pair.pub, bytes: 10 });
  const r = await ctl("/import", old);
  assert.equal(r.status, 200, JSON.stringify(r.body));
  assert.equal(r.body.written, 2);

  // The owner, on their own device with the same pair, has it all.
  const mine = host(pair).space(pair.pub, uid);
  const page = await eventually(async () => {
    const p = await mine.list();
    return p.collections.bookings.records.find((x) => x.key === "b1")?.value ? p : null;
  });
  assert.deepEqual(page.collections.bookings.records.find((x) => x.key === "b1").value, { name: "Bo" });
  assert.equal(page.collections.bookings.records.find((x) => x.key === "b1").author, "visitor:vabcdef01");
  assert.equal(page.collections.slots.records.find((x) => x.key === "mon").updated, 11000);
  // A visitor needs the code, then reads the slot but not the booking.
  const v = host(await SEA.pair()).space(pair.pub, uid);
  await eventually(async () => (await v.list()).locked);
  assert.ok(await v.enterCode("sesame"));
  const seen = await eventually(async () => (await v.list()).collections);
  assert.equal(seen.slots.records.find((x) => x.key === "mon").value, "Monday");
  assert.equal(seen.bookings.records.find((x) => x.key === "b1").value, undefined);
  // The limit holds again once the move is done.
  await assert.rejects(mine.op({ op: "put", collection: "slots", key: "tue", value: "x".repeat(200) }), /full/);
  await ctl("/quota", { owner: pair.pub, bytes: null });
});

test("a group's chat: the server lets members in and out through /group, as its owner", async () => {
  const ctl = (url, body) =>
    fetch(node.controlUrl + url, { method: "POST", headers: { authorization: "Bearer t" }, body: JSON.stringify(body) }).then(async (r) => ({ status: r.status, body: await r.json() }));
  const pair = await SEA.pair();
  const [ann, bob] = [await SEA.pair(), await SEA.pair()];
  const uid = "group-" + Date.now().toString(36);
  const sync = (members, keep = 0) => ctl("/group", { pair, uid, members, keep });
  assert.equal((await sync([])).status, 409, "only into a pinned space");
  await ctl("/pin", { owner: pair.pub, uid });
  // The owner alone: the chat exists, and what the owner writes is sealed from the start.
  const r0 = await sync([]);
  assert.equal(r0.status, 200, JSON.stringify(r0.body));
  const own = host(pair).space(pair.pub, uid);
  await eventually(async () => (await own.list()).collections.messages);
  await own.op({ op: "add", collection: "messages", value: { t: "first" } });
  const outsider = host(await SEA.pair()).space(pair.pub, uid);
  const seenOut = await eventually(async () => {
    const recs = (await outsider.list()).collections.messages.records;
    return recs.length ? recs : null;
  });
  assert.equal(seenOut[0].value, undefined, "nobody outside reads it");

  // Ann and Bob join: both read what was there and write.
  const r1 = await sync([{ pub: ann.pub, epub: ann.epub, name: "Ann" }, { pub: bob.pub, epub: bob.epub, name: "Bob" }]);
  assert.deepEqual([r1.body.added, r1.body.removed], [2, 0]);
  const a = host(ann).space(pair.pub, uid);
  const b = host(bob).space(pair.pub, uid);
  await eventually(async () => (await a.list()).collections.messages.records.some((x) => x.value?.t === "first"));
  for (let i = 0; i < 12; i++) await a.op({ op: "add", collection: "messages", value: { t: "ann " + i } }); // past a visitor's limit of 10
  await eventually(async () => (await b.list()).collections.messages.records.some((x) => x.value?.t === "ann 11"));
  const names = Object.fromEntries((await own.members()).map((m) => [m.pub, m.name]));
  assert.deepEqual([names[ann.pub], names[bob.pub]], ["Ann", "Bob"]);
  // The same list again changes nothing.
  assert.deepEqual([(await sync([{ pub: ann.pub, epub: ann.epub, name: "Ann" }, { pub: bob.pub, epub: bob.epub, name: "Bob" }])).body.added], [0]);

  // Bob leaves: he cannot write, nor read what comes after; Ann still reads it all.
  const r2 = await sync([{ pub: ann.pub, epub: ann.epub, name: "Ann" }], 5);
  assert.deepEqual([r2.status, r2.body.removed, r2.body.trimmed], [200, 1, 8], JSON.stringify(r2.body));
  await eventually(async () => (await b.list()).role === "visitor");
  await assert.rejects(b.op({ op: "add", collection: "messages", value: { t: "still here?" } }));
  await a.op({ op: "add", collection: "messages", value: { t: "after bob" } });
  await eventually(async () => (await own.list()).collections.messages.records.some((x) => x.value?.t === "after bob"));
  const bobSees = await eventually(async () => {
    const recs = (await b.list()).collections.messages.records;
    return recs.find((x) => x.author === ann.pub && x.at && !x.value && recs.length >= 5) ? recs : null;
  });
  assert.ok(!bobSees.some((x) => x.value?.t === "after bob"));
  assert.equal((await own.list()).collections.messages.records.length, 6);
});

test("a closed data host keeps no key and no connection", async () => {
  const pair = await SEA.pair();
  const h = createDataHost({ Gun, SEA, peers: [node.url], pair, arbiter: arbiter.pub, gunOptions: { radisk: false, localStorage: false } });
  await h.ready;
  assert.ok(h.gun.user().is, "signed in while open");
  // GUN connects on first use: write something, so the relay has this host as a peer.
  const before = node.peers();
  const uid = "close" + Date.now().toString(36);
  await fetch(node.controlUrl + "/pin", { method: "POST", headers: { authorization: "Bearer t" }, body: JSON.stringify({ owner: pair.pub, uid }) });
  await h.space(pair.pub, uid).publish({ collections: { n: { write: "owner", read: "public" } } });
  await eventually(() => node.peers() > before);
  h.close();
  assert.equal(h.gun.user().is, undefined, "the pair is gone");
  assert.equal(Object.keys(h.gun._.opt.peers).length, 0, "no peer to reconnect to");
  // The relay sees it go, and it does not come back.
  await eventually(() => node.peers() === before, 4000);
  await new Promise((r) => setTimeout(r, 2500));
  assert.equal(node.peers(), before, "it did not reconnect");
});

test("spaces nobody pinned are refused", async () => {
  const pair = await SEA.pair();
  const h = host(pair);
  const sp = h.space(pair.pub, "nobody");
  const before = node.stats.refused;
  await sp.publish({ collections: { a: { write: "owner" } } }).catch(() => {});
  await eventually(() => node.stats.refused > before);
});

test("the data stays on the super node", async () => {
  const res = await fetch(node.controlUrl + "/stats", { headers: { authorization: "Bearer t" } });
  const stats = await res.json();
  const sp = stats.spaces.find((s) => s.uid === uid);
  assert.ok(sp.records > 0, JSON.stringify(stats));
  // The owner and every visitor go away; a newcomer still gets the data from the node.
  for (const h of hosts.splice(0)) h.close();
  const late = host(await SEA.pair()).space(ownerPair.pub, uid);
  await late.enterCode("sesame");
  const slot = await eventually(async () => (await late.list()).collections.slots.records.find((r) => r.key === "wed-9" && r.value));
  assert.equal(slot.value, "Wednesday 9:00");
});
