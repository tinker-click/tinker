// tinker-gun: the super node as a service. Configured from the environment:
//
//   TINKER_GUN_DIR            data directory (radisk, pins, arbiter key)  /var/lib/tinker-gun
//   TINKER_GUN_PORT           relay port, behind nginx at wss://<site>/gun  8765
//   TINKER_GUN_CONTROL_PORT   control API on 127.0.0.1, for tenkts-server   8766
//   TINKER_GUN_HOST           address the relay listens on                  127.0.0.1
//   TINKER_GUN_CONTROL_HOST   address the control API listens on: 0.0.0.0 in a container,
//                             where tenkts-server is another one (never published)  127.0.0.1
//   TINKER_GUN_CONTROL_TOKEN  bearer token the control API wants (required)
//   TINKER_GUN_STRICT         "0" accepts spaces nobody pinned (development only)
//   TINKER_GUN_QUOTA_MB       records per owner, all their spaces together; 0: no limit  50
//
// `node src/compact.js` (with the node stopped) rebuilds radata/ with only what it keeps.

import { startSuperNode, arbiterPair } from "./node.js";

const dir = process.env.TINKER_GUN_DIR || "/var/lib/tinker-gun";
const token = process.env.TINKER_GUN_CONTROL_TOKEN || "";
if (!token) {
  console.error("TINKER_GUN_CONTROL_TOKEN is not set.");
  process.exit(1);
}
const node = await startSuperNode({
  dir,
  token,
  port: Number(process.env.TINKER_GUN_PORT || 8765),
  host: process.env.TINKER_GUN_HOST || "127.0.0.1",
  controlPort: Number(process.env.TINKER_GUN_CONTROL_PORT || 8766),
  controlHost: process.env.TINKER_GUN_CONTROL_HOST || "127.0.0.1",
  strict: process.env.TINKER_GUN_STRICT !== "0",
  quota: Math.round(Number(process.env.TINKER_GUN_QUOTA_MB ?? 50) * 1024 * 1024) || 0,
  arbiter: await arbiterPair(dir),
  log: process.env.TINKER_GUN_DEBUG ? (s) => console.log(s) : () => {},
});
console.log(`tinker-gun: relay ${node.url}, control ${node.controlUrl}, arbiter ${node.arbiter}`);
for (const sig of ["SIGINT", "SIGTERM"])
  process.on(sig, async () => {
    await node.close();
    process.exit(0);
  });
