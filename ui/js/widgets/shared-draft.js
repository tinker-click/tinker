// tinker.shared for an app that is not published yet (role "unpublished"): its records
// are kept in this window's storage, per app, so the owner can try the app before
// publishing. The owner may do everything here; the app's tinker-shared block still
// names the collections and their limits. Publishing starts from empty on the server.

const key = (app) => `tinker:shared-draft:${app}`;

function load(app) {
  try {
    const d = JSON.parse(localStorage.getItem(key(app)) || "null");
    if (d && typeof d.seq === "number" && d.records && typeof d.records === "object") return d;
  } catch {}
  return { seq: 1, records: {} };
}

function save(app, d) {
  try {
    localStorage.setItem(key(app), JSON.stringify(d));
  } catch {
    throw new Error("This window would not save the data.");
  }
}

const now = () => Math.floor(Date.now() / 1000);

/** Answer `shared_list` or `shared_op` from the draft. `info` is the backend's {unpublished, app, collections, error}. */
export function draftCall(info, method, args) {
  if (info.error) throw new Error(info.error);
  const d = load(info.app);
  const declared = info.collections || {};
  if (method === "shared_list") {
    if (args.since != null && args.since === d.seq) return { seq: d.seq, unchanged: true };
    const collections = {};
    for (const [name, c] of Object.entries(declared)) {
      const recs = d.records[name] || {};
      collections[name] = {
        ...c,
        records: Object.entries(recs)
          .map(([k, r]) => ({ key: k, value: r.value, mine: true, at: r.at, updated: r.updated, author: "owner" }))
          .sort((a, b) => a.at - b.at || (a.key < b.key ? -1 : 1)),
      };
    }
    return { seq: d.seq, open: true, role: "unpublished", collections };
  }
  const name = String(args.collection ?? "");
  const c = declared[name];
  if (!c) throw new Error(`This page has no shared collection “${name}”.`);
  const recs = (d.records[name] ||= {});
  const room = () => {
    if (Object.keys(recs).length >= c.max) throw new Error(`“${name}” is full.`);
  };
  const value = args.value === undefined ? null : args.value;
  let k = args.key == null ? null : String(args.key);
  switch (args.op) {
    case "claim":
    case "put":
      if (!k) throw new Error("A key is 1 to 100 characters, without line breaks.");
      if (recs[k]) recs[k] = { ...recs[k], value, updated: now() };
      else {
        room();
        recs[k] = { value, at: now(), updated: now() };
      }
      break;
    case "add":
      room();
      k = Math.random().toString(16).slice(2, 14);
      recs[k] = { value, at: now(), updated: now() };
      break;
    case "remove":
      if (!recs[k]) return { ok: true, key: k, removed: false };
      delete recs[k];
      break;
    case "clear":
      d.records[name] = {};
      k = null;
      break;
    default:
      throw new Error(`Unknown change: ${args.op}`);
  }
  d.seq += 1;
  save(info.app, d);
  return { ok: true, key: k, seq: d.seq };
}
