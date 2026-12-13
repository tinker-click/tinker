// Smoke test of Publish's preview as a visitor (ui/js/publish-preview.js): it answers as the
// tinker.click site's host does and counts what a published page would refuse.
// node scripts/test-visitor-preview.mjs
import assert from "node:assert";
import { visitorBridge, missingKind } from "../ui/js/publish-preview.js";

const png = Buffer.from([0x89, 0x50, 0x4e, 0x47]).toString("base64");
const files = [{ id: 7, name: "cat.png", mime: "image/png", size: 4, created_at: 1, data: png }];

const told = [];
const v = visitorBridge(files, false, (kind, method) => told.push([kind, method]));
// A new visitor's saved data: empty, then what the app saves.
assert.strictEqual(await v.bridge("storage_get", { key: "todos" }), null);
await v.bridge("storage_set", { key: "todos", value: [1, 2] });
assert.deepStrictEqual(await v.bridge("storage_get", { key: "todos" }), [1, 2]);
await v.bridge("storage_set", { key: "todos", value: null });
assert.strictEqual(await v.bridge("storage_get", { key: "todos" }), null);
// The page's pictures, as the site lists and reads them.
const list = await v.bridge("vfile_list", { mime: "image/" });
assert.deepStrictEqual(list.files.map((f) => [f.id, f.name, f.kind]), [[7, "cat.png", "image"]]);
assert.strictEqual((await v.bridge("vfile_list", { query: "dog" })).count, 0);
assert.strictEqual((await v.bridge("vfile_read", { id: 7, encoding: "base64" })).content, png);
assert.strictEqual((await v.bridge("vfile_info", { id: "7" })).file.size, 4);
// Asking for a picture's address is the runtime's first try, not a miss.
await assert.rejects(v.bridge("vfile_url", { id: 7 }), /not available in published apps/);
await assert.rejects(v.bridge("voices_status", {}), /not available in published apps/); // the runtime asks on every page
await assert.rejects(v.bridge("folder_url", { folder: "p", path: "a.jpg" }), /not available/);
assert.deepStrictEqual(v.missed(), {});
// What the page cannot give: refused with the site's words, and counted.
await assert.rejects(v.bridge("vfile_read", { id: 8 }), /No such file/);
await assert.rejects(v.bridge("folder_read", { folder: "pictures", path: "a.jpg" }), /No such shared folder/);
await assert.rejects(v.bridge("folder_list", { folder: "pictures", path: "" }), /No such shared folder/);
await assert.rejects(v.bridge("http_request", { url: "https://example.com" }), /not available/);
await assert.rejects(v.bridge("ask", { prompt: "hi" }), /language model is not available/);
await assert.rejects(v.bridge("shared_list", {}), /not taking answers/);
await assert.rejects(v.bridge("vfile_save", { name: "x" }), /not available/);
assert.deepStrictEqual(v.missed(), { files: 2, folders: 2, fetch: 1, ask: 1, shared: 1 });
assert.strictEqual(told.length, 7);
assert.deepStrictEqual(told[0], ["files", "vfile_read"]);

// Pictures from shared folders and the web, as the site answers them (host.js).
const sea = Buffer.from("sea").toString("base64");
const sun = Buffer.from("sun").toString("base64");
const w = visitorBridge({
  files,
  folders: [
    { folder: "pictures", path: "2024/sea.jpg", mime: "image/jpeg", size: 3, modified: 2, sha256: "b", data: sea },
    { folder: "pictures", path: "top.png", mime: "image/png", size: 3, modified: 2, sha256: "c", data: sun },
  ],
  fetched: [{ url: "https://example.com/sun.webp", mime: "image/webp", size: 3, sha256: "c", data: sun }],
}, false);
assert.deepStrictEqual(await w.bridge("list_folders", {}), { folders: [{ name: "pictures", path: "" }] });
const top = await w.bridge("folder_list", { folder: "pictures", path: "" });
assert.deepStrictEqual(top.entries.map((e) => [e.name, e.is_dir]), [["2024", true], ["top.png", false]]);
const found = await w.bridge("folder_search", { folder: "pictures", query: "sea", extensions: [".jpg"] });
assert.deepStrictEqual(found.results.map((e) => e.path), ["2024/sea.jpg"]);
const read = await w.bridge("folder_read", { folder: "pictures", path: "/2024/sea.jpg", encoding: "base64" });
assert.deepStrictEqual([read.mime, read.content], ["image/jpeg", sea]);
await assert.rejects(w.bridge("folder_read", { folder: "pictures", path: "2024/other.jpg" }), /No such file/);
const web = await w.bridge("http_request", { url: "https://example.com/sun.webp", encoding: "base64" });
assert.deepStrictEqual(web, { status: 200, headers: { "content-type": "image/webp" }, body: sun });
await assert.rejects(w.bridge("http_request", { url: "https://example.com/sun.webp", method: "POST" }), /not available/);
assert.strictEqual((await w.bridge("vfile_read", { id: 7, encoding: "base64" })).content, png);
assert.deepStrictEqual(w.missed(), { folders: 1, fetch: 1 });

// A page that takes answers: shared data is not shown, and not a miss.
const s = visitorBridge([], true);
await assert.rejects(s.bridge("shared_list", {}), /not shown in the preview/);
assert.deepStrictEqual(s.missed(), {});

assert.strictEqual(missingKind("run_command"), "computer");
assert.strictEqual(missingKind("midi_access"), "devices");
assert.strictEqual(missingKind("connector"), "connectors");
assert.strictEqual(missingKind("something_new"), "other");
console.log("visitor preview ok");
