// The mobile apps load the data host as one classic script (ui/vendor/gun/tinker-data-host.js,
// made by scripts/bundle-data-host.mjs). It must be what the modules are now.
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { bundle } from "../../scripts/bundle-data-host.mjs";

const out = path.join(import.meta.dirname, "../../ui/vendor/gun/tinker-data-host.js");

test("the mobile bundle is up to date (node scripts/bundle-data-host.mjs)", () => {
  assert.equal(fs.readFileSync(out, "utf8").replace(/\r\n/g, "\n"), bundle());
});

test("the mobile bundle defines the data host as a classic script", () => {
  const window = {};
  vm.runInNewContext(bundle(), { window, crypto: globalThis.crypto, TextEncoder });
  assert.equal(typeof window.TinkerDataHost.createDataHost, "function");
});
