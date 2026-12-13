// Smoke test of tinker.files.url and tinker.folder.url in widget_runtime.js against fake hosts:
// node scripts/test-picture-urls.js
const fs = require("fs");
const assert = require("assert");
const src = fs.readFileSync(__dirname + "/../src-tauri/src/widget_runtime.js", "utf8");
const a = src.indexOf("  // Pictures as URLs for <img src>");
const b = src.indexOf("  const tinker = {");
assert(a > 0 && b > a, "picture URL block not found");
const make = new Function("call", "URL", "Blob", "atob", src.slice(a, b) + "\nreturn pictureUrl;");
// The runtime's own wrappers, as the tinker object writes them.
const filesUrl = src.match(/      url: \(id\) =>\n[\s\S]*?\),\n/)[0];
const folderUrl = src.match(/      url: \(folder, path\) =>\n[\s\S]*?\),\n/)[0];

const setUp = (host) => {
  const calls = [];
  const blobs = [];
  const call = (method, args) => {
    calls.push([method, args]);
    return Promise.resolve().then(() => host(method, args));
  };
  const FakeURL = { createObjectURL: (blob) => (blobs.push(blob), `blob:${blobs.length}`) };
  class FakeBlob {
    constructor(parts, opts) {
      this.bytes = parts[0];
      this.type = opts.type;
    }
  }
  const pictureUrl = make(call, FakeURL, FakeBlob, (s) => Buffer.from(s, "base64").toString("binary"));
  const toBlobUrl = new Function("call", "URL", "Blob", "atob", src.slice(a, b) + "\nreturn toBlobUrl;")(call, FakeURL, FakeBlob, (s) => Buffer.from(s, "base64").toString("binary"));
  const api = new Function("call", "pictureUrl", "toBlobUrl", `return {${filesUrl}${folderUrl.replace("url:", "folderUrl:")}};`)(call, pictureUrl, toBlobUrl);
  return { calls, blobs, api };
};

const png = Buffer.from([0x89, 0x50, 0x4e, 0x47]).toString("base64");

(async () => {
  // The desktop: no vfile_url, so the picture is read (once) and made a blob: URL.
  let reading = 0;
  let most = 0;
  const desktop = setUp(async (method, args) => {
    if (method === "vfile_url" || method === "folder_url") throw new Error(`Unknown method: ${method}`);
    reading++;
    most = Math.max(most, reading);
    await new Promise((r) => setTimeout(r, 5));
    reading--;
    if (method === "vfile_read") {
      if (args.id === 99) throw new Error("There is no stored file #99.");
      return { file: { id: args.id, mime: "image/png" }, content: png };
    }
    if (method === "folder_read") return { folder: args.folder, path: args.path, mime: "image/jpeg", content: png };
    throw new Error(`Unknown method: ${method}`);
  });
  const [one, again] = await Promise.all([desktop.api.url(7), desktop.api.url("7")]);
  assert.strictEqual(one, again, "the same URL for the same picture");
  assert.match(one, /^blob:/);
  assert.strictEqual(desktop.calls.filter(([m]) => m === "vfile_read").length, 1, "read once");
  assert.deepStrictEqual(desktop.calls.find(([m]) => m === "vfile_read")[1], { id: 7, encoding: "base64" });
  assert.strictEqual(desktop.blobs[0].type, "image/png");
  assert.deepStrictEqual(Array.from(desktop.blobs[0].bytes), [0x89, 0x50, 0x4e, 0x47]);
  // After the first refusal the host is not asked for a URL again.
  await desktop.api.url(8);
  assert.strictEqual(desktop.calls.filter(([m]) => m === "vfile_url").length, 1);
  // A gallery asking for many at once: four reads at a time.
  await Promise.all(Array.from({ length: 12 }, (_, i) => desktop.api.url(100 + i)));
  assert.strictEqual(most, 4, `at most four reads at once (saw ${most})`);
  // Folder pictures: by folder and path, with the mime the read gave.
  const f = await desktop.api.folderUrl("pictures", "2024/a.jpg");
  assert.match(f, /^blob:/);
  assert.strictEqual(desktop.blobs.at(-1).type, "image/jpeg");
  assert.notStrictEqual(await desktop.api.folderUrl("pictures", "2024/b.jpg"), f);
  // A failed read rejects, and can be asked for again.
  await assert.rejects(desktop.api.url(99), /no stored file/);
  await assert.rejects(desktop.api.url(99), /no stored file/);
  assert.strictEqual(desktop.calls.filter(([m, x]) => m === "vfile_read" && x.id === 99).length, 2);

  // A published page whose host serves the pictures: its address, nothing read.
  const site = setUp(async (method, args) => {
    if (method === "vfile_url") return `https://tinker.click/ann/pics/~f/${args.id}`;
    if (method === "folder_url") return `https://tinker.click/ann/pics/~f/${args.folder}/${args.path}`;
    throw new Error("should not read");
  });
  assert.strictEqual(await site.api.url(7), "https://tinker.click/ann/pics/~f/7");
  assert.strictEqual(await site.api.folderUrl("pictures", "a.jpg"), "https://tinker.click/ann/pics/~f/pictures/a.jpg");
  assert(!site.calls.some(([m]) => m.endsWith("_read")));

  // A host that refuses for another reason (the user said no): that is the answer.
  const denied = setUp(async () => {
    throw new Error("The user denied this action.");
  });
  await assert.rejects(denied.api.url(7), /denied/);
  assert(!denied.calls.some(([m]) => m === "vfile_read"));

  console.log("picture urls ok");
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
