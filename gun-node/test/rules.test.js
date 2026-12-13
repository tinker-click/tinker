import { test } from "node:test";
import assert from "node:assert/strict";
import {
  normalizeManifest,
  splitKey,
  gunKey,
  checkWrite,
  encodeRecord,
  decodeRecord,
  view,
  parseSoul,
  souls,
} from "../../ui/js/data/shared-rules.js";

const pub = (c) => c.repeat(43) + "." + c.repeat(43);
const OWNER = pub("o");
const A = pub("a");
const B = pub("b");
const m = normalizeManifest({ collections: { bookings: { perVisitor: 1, max: 2 }, offered: { write: "owner" } } }).manifest;

test("defaults follow who writes, like tinker_core::shared", () => {
  assert.equal(m.collections.bookings.write, "visitors");
  assert.equal(m.collections.bookings.read, "private");
  assert.equal(m.collections.offered.read, "public");
  assert.ok(normalizeManifest({ collections: {} }).error);
  assert.ok(normalizeManifest({ collections: { "a b": {} } }).error);
  assert.ok(normalizeManifest({ collections: { a: { write: "visitors", read: "members" } } }).error);
});

test("keys name their writer, and nobody else's", () => {
  assert.deepEqual(splitKey(gunKey("slot", A, OWNER), OWNER), { key: "slot", writer: A });
  assert.deepEqual(splitKey("slot", OWNER), { key: "slot", writer: OWNER });
  // A key that names someone else after a "~" is not a key at all.
  assert.equal(splitKey(`x~${A}~${B}`, OWNER), null);
  assert.equal(splitKey(`x~${OWNER}`, OWNER), null);
  assert.equal(splitKey("x~not-a-pub", OWNER), null);
});

test("the super node's checks", () => {
  const rec = (at) => encodeRecord({ v: 1, at, updated: at, epoch: 0 });
  const existing = new Map();
  const ok = (signer, stored, value = rec(1)) => checkWrite({ manifest: m, owner: OWNER, name: "bookings", stored, value, signer, existing });
  assert.equal(ok(A, gunKey("k", A, OWNER)), null);
  assert.match(ok(B, gunKey("k", A, OWNER)), /written by the person/);
  assert.match(ok(A, gunKey("k", A, OWNER), encodeRecord({ v: 1, at: 1, updated: 1, epoch: 3 })), /cleared/);
  assert.match(checkWrite({ manifest: m, owner: OWNER, name: "offered", stored: gunKey("k", A, OWNER), value: rec(1), signer: A, existing }), /owner/);
  existing.set(gunKey("k", A, OWNER), decodeRecord(rec(1)));
  assert.match(ok(A, gunKey("k2", A, OWNER)), /up to 1/);
  assert.equal(ok(A, gunKey("k", A, OWNER), rec(2)), null); // updating your own
  existing.set(gunKey("k", B, OWNER), decodeRecord(rec(2)));
  assert.match(ok(pub("c"), gunKey("k3", pub("c"), OWNER)), /full/);
  assert.equal(ok(A, gunKey("k", A, OWNER), null), null); // removing is always allowed
});

test("everyone drops the same records past the limits", () => {
  const raw = new Map([
    [gunKey("k1", A, OWNER), encodeRecord({ v: "a1", at: 1, updated: 1, epoch: 0 })],
    [gunKey("k2", A, OWNER), encodeRecord({ v: "a2", at: 2, updated: 2, epoch: 0 })],
    [gunKey("k3", B, OWNER), encodeRecord({ v: "b", at: 3, updated: 3, epoch: 0 })],
    [gunKey("k4", pub("c"), OWNER), encodeRecord({ v: "c", at: 4, updated: 4, epoch: 0 })],
  ]);
  const keys = view({ manifest: m, owner: OWNER, name: "bookings", raw, claims: new Map(), me: OWNER, reveal: (r) => r.v }).map((r) => r.key);
  assert.deepEqual(keys, ["k1", "k3"]);
});

test("a claimed key shows only the arbiter's winner", () => {
  const raw = new Map([
    [gunKey("s", A, OWNER), encodeRecord({ v: "a", at: 1, updated: 1, epoch: 0, claim: true })],
    [gunKey("s", B, OWNER), encodeRecord({ v: "b", at: 2, updated: 2, epoch: 0, claim: true })],
  ]);
  const mm = normalizeManifest({ collections: { seats: { read: "public" } } }).manifest;
  const v = (claims) => view({ manifest: mm, owner: OWNER, name: "seats", raw, claims, me: A, reveal: (r) => r.v });
  assert.deepEqual(v(new Map()), []);
  assert.deepEqual(v(new Map([["s", { w: B }]])).map((r) => r.value), ["b"]);
});

test("souls", () => {
  assert.deepEqual(parseSoul(souls.collection(OWNER, "u1", "bookings")), { kind: "collection", owner: OWNER, uid: "u1", name: "bookings" });
  assert.deepEqual(parseSoul(souls.app(OWNER, "u1")), { kind: "app", owner: OWNER, uid: "u1" });
  assert.equal(parseSoul(souls.claims(A, OWNER, "u1", "s")).kind, "claims");
  assert.equal(parseSoul("public"), null);
});
