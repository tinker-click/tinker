# tinker-gun: the super node

A [GUN](https://gun.eco/docs/) relay that keeps the shared data of published and shared
apps on disk, so it stays available when nobody who has it is online. Design:
`docs/GUN-SHARED-DATA-DESIGN.md`.

- `src/node.js`: the relay, its gatekeeper and validator (an `in` hook on GUN's root:
  only signed spaces, only pinned ones, and every record checked with `checkWrite` from
  `ui/js/data/shared-rules.js`), the arbiter that decides claims, and the control API.
- `src/main.js`: the service, configured from the environment (`deploy/tinker-gun.env.example`).
- `src/compact.js`: rebuilds `radata/` with only what the node keeps (below).
- `../ui/js/data/`: the rules and the data host the clients use. The super node imports
  the rules from there, so deploy the whole checkout, not this folder alone.

## Control API (127.0.0.1 only, `Authorization: Bearer $TINKER_GUN_CONTROL_TOKEN`)

The relay and the control API listen on 127.0.0.1 unless `TINKER_GUN_HOST` and
`TINKER_GUN_CONTROL_HOST` say otherwise. The container image (`deploy/containers/gun-node.Dockerfile`)
sets both to `0.0.0.0`, where tenkts-server is another container; the control port is never
published there.

| Call | Does |
|---|---|
| `GET /health` | `{ok, arbiter, pins}`: the arbiter's pub goes in tenkts-server's `/v1/health` as `gun_arbiter` |
| `GET /stats` | refusals by reason, claims decided, peers connected now, records and bytes per pinned space, bytes and limit per owner |
| `POST /pin {owner, uid}` | keep this app's space (tenkts-server calls it on publish and share) |
| `POST /unpin {owner, uid}` | stop keeping it |
| `POST /takedown {owner, uid}` | stop keeping and serving it; writes and reads are refused from then on |
| `POST /pair` | a new key pair, for an account that has none: tenkts-server keeps it, sealed, as the account's devices do |
| `POST /import {pair, uid, collections, open, code, listing}` | write a page the server kept before GUN into the pinned space `pair.pub`/`uid`, as its owner (the quota is off meanwhile); answers `{written}`. The pair is not kept |
| `POST /group {pair, uid, members, keep}` | a group's chat (docs/GROUPS-DESIGN.md): in the pinned space `pair.pub`/`uid`, as its owner, write the chat's rules the first time, let in and take out whoever differs from `members` (`[{pub, epub, name}]`), and drop the oldest messages past `keep`; answers `{added, removed, trimmed, members}`. The same list again changes nothing. The pair is not kept |
| `POST /quota {owner, bytes}` | this owner's own limit in bytes (0: none; `null`: back to `TINKER_GUN_QUOTA_MB`); answers `{bytes, quota}` |

## Quotas

The records of all an owner's pinned spaces together may take `TINKER_GUN_QUOTA_MB` (50 MB
unless set; 0 for no limit), or the owner's own limit. A write that would take more is
refused at once with "The owner's storage for shared data is full.", which the app shows; a
write that frees room (a removal, a smaller value) never is, and records left behind by
`clear` (an older epoch) do not count. It counts the records as stored (the app's value, its
times and flags), not GUN's signatures and metadata, so the disk holds somewhat more.

## Compacting

GUN never deletes from disk: what was taken down, unpinned, cleared or removed keeps its
bytes in `radata/` (only no longer served or counted). `src/compact.js`, run with the node
stopped, reads every pinned space from the store as stored (signatures and times included,
with the arbiter's claims for it), writes that into a new store and swaps the two; the old
one stays as `radata.before-<time>`. `deploy/tinker-gun-compact.timer` does it weekly (the
node is down for the seconds it takes) and keeps the last old store only.

`/import` and `/group` receive an owner's private key pair, so tenkts-server sends it only to a control API on
the same machine or behind https (`TENKTS_GUN_CONTROL`); the data host that writes it signs out and
disconnects when done, so the pair does not stay in memory.

Pins, takedowns and owners' limits are in `$TINKER_GUN_DIR/state.json`, the arbiter's key pair in
`arbiter.json` (keep it: clients trust claims signed by it), the data in `radata/`.
Back up the whole directory.

## Run and test

```bash
npm ci
npm test
```

```bash
TINKER_GUN_DIR=./data TINKER_GUN_CONTROL_TOKEN=dev TINKER_GUN_STRICT=0 npm start
```

## Install

1. `useradd --system tinkergun`, `mkdir /var/lib/tinker-gun`, owned by it.
2. Check out the repository at `/opt/tinker-gun`, `cd gun-node && npm ci --omit=dev`.
3. `/etc/tinker-gun.env` from `deploy/tinker-gun.env.example`; `deploy/tinker-gun.service`
   into `/etc/systemd/system/`; `systemctl enable --now tinker-gun`. For compacting, also
   `deploy/tinker-gun-compact.service` and `.timer`; `systemctl enable --now tinker-gun-compact.timer`.
4. `deploy/nginx-gun.conf`: its `limit_req_zone` line at the http level (e.g. a file in
   `/etc/nginx/conf.d/`), its `location` into the tinker.click server block;
   `nginx -t && systemctl reload nginx`.
5. The site (tinker.click repository): deploy the release that serves pages from GUN
   (`public/_tinker/gun-visitor.js`, `/_tinker/gun/`) before the next step.
6. Back up tenkts-server's database before it first starts with the next settings
   (`docs/SERVER.md`, "Backups"): on that start it moves every page it kept shared data for onto
   the super node and deletes each page's old rows as it goes, then drops the old tables. There is
   no going back without the copy. Doing it once on staging first, with a copy of production's
   database, shows how long it takes and which owners' pages wait for their devices.
7. tenkts-server: `TENKTS_GUN_RELAY=wss://tinker.click/gun`, `TENKTS_GUN_CONTROL=http://127.0.0.1:8766`
   and `TENKTS_GUN_CONTROL_TOKEN`, then restart it. Its log says what moved (`moved the shared data
   of N pages onto GUN`) and what waits (`moving the shared data of page …`).

## Update

`server/deploy/update.sh` (tenkts-server's update) also pulls `/opt/tinker-gun` as whoever owns
it, runs `npm ci --omit=dev` when the packages changed, and restarts `tinker-gun` before the
server, so the two stay on the same commit (the server calls control endpoints that only a
newer super node has, such as `POST /group`). Another place: `TINKER_GUN_HOME`.

## Known limits

- Takedown stops the node storing and serving a space; the bytes already in `radata/`
  stay until the next compaction. Copies on people's devices cannot be reached.
- An unpinned space (30 days after its page went) is still answered to someone asking
  for it until the next compaction removes it; it takes no writes.
- Compaction keeps a removed record's empty entry, and records of older epochs while the
  space is pinned: it drops whole spaces, not entries within them.
- Usage is counted from what the node has loaded: just after a start it may count less
  until every pinned space has come in from disk.
- GUN's `SEA.certify` is marked experimental upstream; the tests in `test/` pin the
  behaviour we rely on, so run them before moving to another GUN version.
