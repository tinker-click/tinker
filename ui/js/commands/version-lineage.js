// Which changes a version holds, and so what making it current would leave out
// or bring back. A version builds on the one before it; a restored version holds
// what the version it copies holds. (An /app-undo before a change is not
// recorded, so that change is taken to build on the version before it.)

/** The version numbers of the changes `number` holds, itself included. */
export function changesIn(versions, number) {
  const byNumber = new Map(versions.map((v) => [v.version, v]));
  const below = versions.map((v) => v.version).sort((a, b) => a - b);
  const before = (n) => {
    // The newest version under `n`: deleted versions are not in the list.
    let lo = 0, hi = below.length - 1, found = null;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      if (below[mid] < n) { found = below[mid]; lo = mid + 1; } else hi = mid - 1;
    }
    return found;
  };
  const held = new Set();
  const seen = new Set();
  let n = number;
  while (n != null && !seen.has(n)) {
    seen.add(n);
    const v = byNumber.get(n);
    if (!v) { n = before(n); continue; }
    if (v.kind === "restored" && v.restored_from != null) { n = v.restored_from; continue; }
    held.add(n);
    n = before(n);
  }
  return held;
}

/**
 * What making `target` current, in place of `current`, changes: the requests
 * the app would lose and those it would get back, newest first. Retries of one
 * request come together, with how many versions they made.
 */
export function restorePlan(versions, current, target) {
  const now = changesIn(versions, current);
  const then = changesIn(versions, target);
  const group = (numbers) => {
    const rows = versions
      .filter((v) => numbers.has(v.version))
      .sort((a, b) => b.version - a.version);
    const out = [];
    const byRequest = new Map();
    for (const v of rows) {
      const key = (v.request || "").trim().toLowerCase();
      const g = byRequest.get(key);
      if (g) g.count += 1;
      else {
        const entry = { request: v.request, version: v.version, created_at: v.created_at, count: 1 };
        byRequest.set(key, entry);
        out.push(entry);
      }
    }
    return out;
  };
  return {
    loses: group(new Set([...now].filter((n) => !then.has(n)))),
    regains: group(new Set([...then].filter((n) => !now.has(n)))),
  };
}
