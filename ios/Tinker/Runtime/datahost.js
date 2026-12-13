// The calls the iOS and Android apps make to their hidden data host (datahost.html):
// the same work ui/js/data/desktop.js does in the desktop's window, with the key pair and
// the server calls on the native side.
//
//   {op: "makePair"}                                  a new SEA pair (the native side keeps it on the server first)
//   {op: "start", account, pair, relay, arbiter}      run the data host for this account
//   {op: "shared", owner, uid, method, args}          shared_list / shared_op for an app on GUN
//   {op: "publish", uid, collections, open, code}     write a page's rules into its space, as its owner
//   {op: "members", owner, uid}                       who has the space's data: {mine, members}
//   {op: "share", uid, pub, epub, name, role, collections}  share this account's app's data with someone
//   {op: "setRole", uid, member, role}                change what a member may do
//   {op: "unshare", uid, pub}                         stop sharing with them
//   {op: "settings", uid}                             this account's app's {open, code}, for the Publish card
//   {op: "stop"}                                      signed out
//
// iOS awaits `tinkerData.call(json)` (callAsyncJavaScript); Android calls
// `tinkerData.android(id, json)` and gets `{ok, value | error}` back through
// TinkerDataNative.done(id, json).
(() => {
  "use strict";
  let host = null;
  let account = null;

  const need = () => {
    if (!host) throw new Error("Shared data is not started.");
    return host;
  };

  const ops = {
    makePair: () => window.Gun.SEA.pair(),
    async start(r) {
      if (!r.pair || !r.pair.pub || !r.relay) throw new Error("Shared data needs a key pair and a relay.");
      if (host && account === r.account && host.pub === r.pair.pub) return { pub: host.pub };
      if (host) host.close();
      // Android loads this page over https, iOS under its own scheme (tinker-data:), and both
      // keep the copy in IndexedDB. A page loaded from a file has no lasting IndexedDB in every
      // web view: there the copy lives in memory and comes from the super node at each start.
      const lasting = location.protocol === "https:" || location.protocol === "tinker-data:";
      host = window.TinkerDataHost.createDataHost({
        Gun: window.Gun,
        SEA: window.Gun.SEA,
        peers: [r.relay],
        pair: r.pair,
        arbiter: r.arbiter || undefined,
        gunOptions: lasting ? { localStorage: false, file: "tinker-gun-" + r.account } : { localStorage: false, radisk: false },
      });
      account = r.account;
      await host.ready;
      return { pub: host.pub };
    },
    shared(r) {
      const space = need().space(r.owner, r.uid);
      return r.method === "shared_list" ? space.list(r.args || {}) : space.op(r.args || {});
    },
    async publish(r) {
      const h = need();
      await h.space(h.pub, r.uid).publish({ collections: r.collections, open: r.open !== false, code: r.code ?? "" });
      return { ok: true };
    },
    /** Who has the data of space `owner`/`uid`: `{mine, members: [{pub, epub, role, name}]}`. */
    async members(r) {
      const h = need();
      return { mine: r.owner === h.pub, members: await h.space(r.owner, r.uid).members() };
    },
    /** Share this account's app `uid` with `{pub, epub, name}` (the server looked them up). */
    async share(r) {
      const h = need();
      await h.space(h.pub, r.uid).setMember({ pub: r.pub, epub: r.epub, name: r.name || "", role: r.role || "member", collections: r.collections || undefined });
      return { owner: h.pub };
    },
    async setRole(r) {
      const h = need();
      await h.space(h.pub, r.uid).setMember({ ...r.member, role: r.role });
      return { ok: true };
    },
    /** This account's app `uid`: `{open, code}` for the Publish card, or null. */
    settings(r) {
      const h = need();
      return h.space(h.pub, r.uid).settings();
    },
    async unshare(r) {
      const h = need();
      await h.space(h.pub, r.uid).removeMember(r.pub);
      return { ok: true };
    },
    stop() {
      if (host) host.close();
      host = null;
      account = null;
      return { ok: true };
    },
  };

  async function call(req) {
    const r = typeof req === "string" ? JSON.parse(req) : req;
    const run = Object.prototype.hasOwnProperty.call(ops, r && r.op) ? ops[r.op] : null;
    if (!run) throw new Error("Unknown call: " + (r && r.op));
    const value = await run(r);
    return value === undefined ? null : value;
  }

  window.tinkerData = {
    call,
    android(id, req) {
      call(req).then(
        (value) => window.TinkerDataNative.done(id, JSON.stringify({ ok: true, value })),
        (e) => window.TinkerDataNative.done(id, JSON.stringify({ ok: false, error: String((e && e.message) || e) })),
      );
    },
  };
})();
