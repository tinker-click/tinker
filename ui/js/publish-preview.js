// Publish's preview as a visitor: the app runs in a frame whose calls are answered the
// way a published page answers them (`public/_tinker/host.js` in the tinker.click site):
// its saved data is a new visitor's (empty, kept only while the preview is open), the
// pictures are the ones the page would carry (stored ones, and ones from shared folders and
// the web), and everything else is refused with the site's words. What the app asked for
// and was refused is counted, for the dialog to show. Keep it in step with host.js.

const REFUSED = "This feature is not available in published apps.";
const REFUSALS = { ask: "Asking a language model is not available in published apps." };
const NOT_SHARED = "This page is not taking answers.";

/** What a refused call was for, by method: the key of its line in the preview (`publish.miss.*`). */
export function missingKind(method) {
  if (method === "list_folders" || method.startsWith("folder_")) return "folders";
  if (method === "http_request") return "fetch";
  if (method === "ask") return "ask";
  if (method.startsWith("vfile_")) return "files";
  if (["read_file", "write_file", "list_dir", "run_command", "browse"].includes(method)) return "computer";
  if (method === "connector" || method === "list_connectors") return "connectors";
  if (method.startsWith("midi_") || method.startsWith("speech_") || method.startsWith("voices_") || method === "media_access") return "devices";
  if (method === "shared_list" || method === "shared_op") return "shared";
  return "other";
}

/**
 * A bridge answering as a published page would. `pictures` are the page's pictures as
 * `publish_preview` gives them, each with its bytes in `data` (base64): `{files, folders,
 * fetched}` (an array is stored pictures only); `shares` says the page takes answers from
 * its visitors; `onMissing(kind, method)` is told of each call the page would refuse.
 * `missed()` gives the counts so far.
 */
export function visitorBridge(pictures, shares, onMissing = () => {}) {
  const list = (k) => (Array.isArray(pictures) ? (k === "files" ? pictures : []) : Array.isArray(pictures?.[k]) ? pictures[k] : []);
  const files = list("files");
  const folders = list("folders");
  const fetched = list("fetched");
  const saved = new Map(); // a new visitor's saved data
  const counts = {};
  const miss = (kind, method) => {
    counts[kind] = (counts[kind] || 0) + 1;
    onMissing(kind, method);
  };
  const meta = (f) => ({
    id: f.id, name: f.name, mime: f.mime, kind: "image", size: f.size, sha256: "",
    description: "", tags: [], source: "", source_path: null, original_modified_at: null,
    created_at: f.created_at, updated_at: f.created_at, last_opened_at: null, open_count: 0,
  });
  const find = (method, id) => {
    const f = files.find((x) => x.id === Number(id));
    if (!f) {
      miss("files", method);
      throw new Error("No such file.");
    }
    return f;
  };
  const decode = (b64) => new TextDecoder().decode(Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)));
  const content = (f, a) => (a.encoding === "base64" ? f.data : decode(f.data));

  // Shared folders, as far as the page's pictures go (host.js answers the same way).
  const extOf = (path) => {
    const i = path.lastIndexOf(".");
    return i < 0 ? "" : path.slice(i + 1).toLowerCase();
  };
  const wanted = (f, a) => {
    const want = Array.isArray(a.extensions) ? a.extensions.map((e) => String(e).replace(/^\./, "").toLowerCase()) : [];
    return !want.length || want.includes(extOf(f.path));
  };
  const inFolder = (method, name) => {
    const found = folders.filter((f) => f.folder === String(name));
    if (!found.length) {
      miss("folders", method);
      throw new Error("No such shared folder.");
    }
    return found;
  };
  const trim = (p) => String(p || "").replace(/^\/+|\/+$/g, "");
  const nameOf = (path) => path.slice(path.lastIndexOf("/") + 1);
  const fileEntry = (f) => ({ path: f.path, name: nameOf(f.path), is_dir: false, size: f.size, modified: f.modified || null });
  const dirEntry = (path) => ({ path, name: nameOf(path), is_dir: true, size: 0, modified: null });
  const findPicture = (method, a) => {
    const path = trim(a.path);
    const f = inFolder(method, a.folder).find((x) => x.path === path);
    if (!f) {
      miss("folders", method);
      throw new Error("No such file.");
    }
    return f;
  };
  const methods = {
    storage_get: (a) => (saved.has(String(a.key)) ? JSON.parse(saved.get(String(a.key))) : null),
    storage_set: (a) => {
      if (a.value == null) saved.delete(String(a.key));
      else saved.set(String(a.key), JSON.stringify(a.value));
      return null;
    },
    vfile_list: (a) => {
      const q = String(a.query || "").toLowerCase();
      const mime = String(a.mime || "");
      const limit = Number(a.limit) > 0 ? Number(a.limit) : 50;
      const found = files
        .filter((f) => (!q || f.name.toLowerCase().includes(q)) && (!mime || f.mime.startsWith(mime)))
        .slice(0, limit)
        .map(meta);
      return { count: found.length, files: found };
    },
    vfile_info: (a) => ({ file: meta(find("vfile_info", a.id)) }),
    vfile_read: (a) => {
      const f = find("vfile_read", a.id);
      return { file: meta(f), content: content(f, a) };
    },
    list_folders: () => ({ folders: [...new Set(folders.map((f) => f.folder))].map((name) => ({ name, path: "" })) }),
    folder_list: (a) => {
      const at = trim(a.path);
      const under = at ? at + "/" : "";
      const dirs = new Set();
      const found = [];
      for (const f of inFolder("folder_list", a.folder)) {
        if (!f.path.startsWith(under)) continue;
        const rest = f.path.slice(under.length);
        const slash = rest.indexOf("/");
        if (slash >= 0) dirs.add(under + rest.slice(0, slash));
        else if (wanted(f, a)) found.push(fileEntry(f));
      }
      if (at && !found.length && !dirs.size) {
        miss("folders", "folder_list");
        throw new Error("No such folder.");
      }
      const byName = (x, y) => x.name.toLowerCase().localeCompare(y.name.toLowerCase());
      const entries = [...[...dirs].map(dirEntry).sort(byName), ...found.sort(byName)];
      const limit = Number(a.limit) > 0 ? Number(a.limit) : 500;
      return { folder: String(a.folder), path: at, entries: entries.slice(0, limit), total: entries.length, truncated: entries.length > limit };
    },
    folder_search: (a) => {
      const words = String(a.query || "").toLowerCase().split(/\s+/).filter(Boolean);
      const at = trim(a.path);
      const limit = Number(a.limit) > 0 ? Number(a.limit) : 200;
      const results = inFolder("folder_search", a.folder)
        .filter((f) => (!at || f.path.startsWith(at + "/")) && wanted(f, a))
        .filter((f) => words.every((w) => f.path.toLowerCase().includes(w)))
        .map(fileEntry)
        .sort((x, y) => (x.path < y.path ? -1 : x.path > y.path ? 1 : 0));
      return { folder: String(a.folder), results: results.slice(0, limit), truncated: results.length > limit };
    },
    folder_read: (a) => {
      const f = findPicture("folder_read", a);
      return { folder: f.folder, path: f.path, size: f.size, mime: f.mime, content: content(f, a) };
    },
    http_request: (a) => {
      const f = fetched.find((x) => x.url === String(a.url));
      if (!f || String(a.method || "GET").toUpperCase() !== "GET") {
        miss("fetch", "http_request");
        throw new Error(REFUSED);
      }
      return { status: 200, headers: { "content-type": f.mime }, body: content(f, a) };
    },
  };
  const bridge = async (method, args) => {
    if (Object.prototype.hasOwnProperty.call(methods, method)) return methods[method](args || {});
    // The runtime asks for a picture's address first and reads it when there is none, and
    // for the device's voices on every page it starts: not something the app misses.
    if (method === "vfile_url" || method === "folder_url" || method === "voices_status") throw new Error(REFUSED);
    if (method === "shared_list" || method === "shared_op") {
      // A page that takes answers keeps them on the web, which a preview does not reach.
      if (shares) throw new Error("Shared data is not shown in the preview.");
      miss("shared", method);
      throw new Error(NOT_SHARED);
    }
    miss(missingKind(method), method);
    throw new Error(REFUSALS[method] || REFUSED);
  };
  return { bridge, missed: () => ({ ...counts }) };
}
