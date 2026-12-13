// tinker.shared on GUN in the desktop's host page: the owner's (or a member's) data host.
//
// The backend says which apps keep their shared data on GUN (`shared_call` answers
// `{gun: {owner, uid, relay, arbiter}}` for them) and keeps this account's key pair in the
// keychain; this module makes the pair the first time, runs one data host per account,
// and answers the bridge's calls from it. Gun and SEA come from ui/vendor/gun/, loaded
// by index.html as plain scripts.

import { call, onStatus } from "../core/api.js";
import { createDataHost } from "./gun-host.js";

let current = null; // {account, host, relay, arbiter}
let starting = null;
let generation = 0; // a new one each time the account changes: a host still starting for the old one is dropped

// Signed out, another account or another server: the data host holds the old account's key
// pair, and everything it wrote would be signed as that account. It goes, and the next call
// starts one with the new account's pair.
let who;
onStatus((st) => {
  const user = st?.auth?.signed_in ? st.auth.user : null;
  const now = user ? `${st.api_url || ""}|${user.id ?? user.email ?? ""}` : "";
  if (who !== undefined && now !== who) closeDataHost();
  who = now;
});

/** This account's identity and the super node: `{account, pub, epub, relay, arbiter}`, making the key pair if needed. */
export async function identity() {
  const id = await call("gun_identity");
  if (!id.relay) throw new Error("Your Tinker server does not keep shared data yet.");
  let pair = id.pair;
  if (!pair) {
    pair = await window.Gun.SEA.pair();
    await call("gun_identity_save", { pair });
  }
  return { account: id.account, pair, relay: id.relay, arbiter: id.arbiter };
}

async function dataHost() {
  if (current) return current;
  if (starting) return starting;
  const gen = generation;
  const run = (async () => {
    if (!window.Gun?.SEA) throw new Error("Shared data is not available in this copy of Tinker.");
    const id = await identity();
    const host = createDataHost({
      Gun: window.Gun,
      SEA: window.Gun.SEA,
      peers: [id.relay],
      pair: id.pair,
      arbiter: id.arbiter,
      // IndexedDB (ui/vendor/gun/rindexed.js): the data stays here between starts and offline.
      gunOptions: { localStorage: false, file: "tinker-gun-" + id.account },
    });
    if (gen !== generation) {
      // The account changed while this one was starting.
      host.close();
      throw new Error("Your Tinker account changed; try again.");
    }
    current = { account: id.account, host, relay: id.relay, arbiter: id.arbiter, pub: id.pair.pub };
    return current;
  })().finally(() => {
    if (starting === run) starting = null;
  });
  starting = run;
  return run;
}

/** Forget the data host (signed out, or another account). */
export function closeDataHost() {
  generation++;
  current?.host.close();
  current = null;
  starting = null;
}

/** Answer `shared_list` or `shared_op` for an app on GUN. `info.gun` is `{owner, uid}`. */
export async function gunCall(info, method, args) {
  const { host } = await dataHost();
  const space = host.space(info.gun.owner, info.gun.uid);
  if (method === "shared_list") return space.list(args);
  return space.op(args);
}

/** The owner's pub, making the identity on first use (the Publish dialog sends it). */
export async function ownerPub() {
  return (await dataHost()).pub;
}

/**
 * After the server has published the page (and the super node pinned its space): write
 * the manifest, the certificates and the access code into the space.
 */
export async function publishSpace({ uid, collections, open, code }) {
  const { host, pub } = await dataHost();
  await host.space(pub, uid).publish({ collections, open, code });
}

/**
 * Share app `uid`'s data with the person at `email` (`role`: member or viewer). `collections`
 * (the app's tinker-shared block) are the space's rules when the app was never published.
 */
export async function shareWith({ uid, email, role = "member", collections }) {
  const { host, pub } = await dataHost();
  const person = await call("gun_lookup", { email });
  if (!person) throw new Error("Nobody with that address uses Tinker sharing on this server yet.");
  await call("gun_keep", { uid });
  await host.space(pub, uid).setMember({ pub: person.pub, epub: person.epub, role, name: person.name, collections });
  return { ...person, owner: pub };
}

/** The owner's settings of a page's space (`{owner, uid}`), for the Publish dialog: `{open, code}`, or null. */
export async function pageSettings(space) {
  const { host, pub } = await dataHost();
  if (space.owner !== pub) return null;
  return host.space(pub, space.uid).settings();
}

/**
 * Who app data is shared with, for the People card. `app` is what `gun_current_app` answers:
 * your own app's space is `<your pub>/<uid>`; a copy someone shared with you names theirs
 * (`space`). Answers `{owner, uid, mine, members: [{pub, epub, role, name}]}`.
 */
export async function membersOf(app) {
  const { host, pub } = await dataHost();
  const [owner, uid] = app.space?.includes("/") ? app.space.split("/") : [pub, app.uid];
  return { owner, uid, mine: owner === pub, members: await host.space(owner, uid).members() };
}

/** Change a member's role (`member` writes, `viewer` only reads). */
export async function setRole(uid, member, role) {
  const { host, pub } = await dataHost();
  await host.space(pub, uid).setMember({ ...member, role });
}

export async function unshare(uid, memberPub) {
  const { host, pub } = await dataHost();
  await host.space(pub, uid).removeMember(memberPub);
}

/** A group's chat (`<owner pub>/<uid>`, from the group's card): `{space, me}`. */
export async function groupChat(link) {
  const { host, pub } = await dataHost();
  const [owner, uid] = String(link).split("/");
  return { space: host.space(owner, uid), me: pub };
}
