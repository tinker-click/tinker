# Shared data on GUN: design and plan

Status: phases 0–4 and the desktop half of 5 implemented (branch `gun-shared-data`, and
`gun-visitors` in the site repo);
section 12 says what is done, what differs from this design, and what is left. Replaces the
server-polled `tinker.shared` store
(`server/src/auth/shared.rs`, `shared_pages` / `shared_records`) with a [GUN](https://gun.eco/docs/)
graph, adds sharing between Tinker users, and adds a Tinker-run **super node** so the data stays
available when nobody who has it is online.

## 1. What we have today

- An app declares collections in `<script type="application/json" id="tinker-shared">`
  (`tinker_core::shared`): `write` owner|visitors, `read` public|private, `perVisitor`, `max`.
- The app calls `tinker.shared.*` (`src-tauri/src/widget_runtime.js`, and the iOS runtime). The
  call goes over the bridge to the host: on the desktop `shared_call` (`commands/publish.rs`) calls
  the server as the owner; on tinker.click `host.js` (site repo) calls `/<handle>/<name>/shared`
  with a random visitor token; unpublished apps use a localStorage draft (`widgets/shared-draft.js`).
- The server is the only store and the only judge: it enforces the manifest, makes `claim` atomic
  (primary-key insert), keeps private records private, rate-limits, and serves change feeds that
  clients **poll** every 4 s (15 s hidden).
- Only two roles: owner and anonymous visitor. There is no way for two Tinker users to share data.

What is rudimentary about it: polling, a single central store, no multi-user sharing, no offline
writes, and data that exists only as long as the server keeps it.

## 2. Goals

1. One data space per app that three kinds of participants read and write in real time:
   the **owner's Tinker app**, the **published web page** (visitors), and **other Tinker users**
   the owner shares with (members).
2. Works offline and syncs later (GUN's local-first model).
3. A **super node** run by Tinker that pins and stores every published/shared data space, so data
   stays available permanently, independent of who is online.
4. Keep the app-facing API (`tinker.shared.*`) source compatible so existing apps and the prompt
   block keep working; add to it rather than replace it.
5. Keep the security model: apps never get network access, never see keys, and the owner's rules
   still hold even against a visitor who talks to the network without the app.

Non-goals (for now): WebRTC browser-to-browser mesh, letting arbitrary third-party relays into the
network, rich queries (GUN is a graph, not SQL).

## 3. Key constraints that shape the design

| Constraint | Consequence |
|---|---|
| App iframes have `connect-src 'none'` (`src-tauri/src/widgets.rs`, `server/src/web/widgets.rs`) and must stay that way | GUN never runs inside the app. It runs in a **trusted host context** on each platform; the app keeps talking through the existing bridge (`call("shared_list" / "shared_op")`). |
| GUN is JavaScript; the core is Rust | Run the reference `gun` + `sea` JS (vendored, pinned version, in `vendor/`) in a host JS context everywhere instead of a Rust port. No mature Rust GUN exists. |
| GUN's public graph lets anyone overwrite anything | All data lives in **signed spaces** only: SEA user space `~<pub>` and content-addressed `#`. The super node rejects writes to unsigned souls. |
| GUN has no transactions (HAM = last write wins per field) | `claim` (one winner per slot) needs an **arbiter**: the super node, holding a key the owner delegated to it (section 6.4). |
| GUN replicates; it cannot hide data | `read: "private"` becomes **encryption** (SEA ECDH), not access control. Deletes are tombstones; real erasure depends on the super node purging (section 8). |
| Limits (`perVisitor`, `max`, 4 KB) can't be enforced in a P2P system by one party | Enforced twice: the super node refuses bad writes, and every client applies the same deterministic **validation at read time**, so a write that slipped past (e.g. via another peer) is invisible to everyone. |

## 4. Architecture

```
  Owner's Tinker (desktop/iOS/Android)      Member's Tinker              Visitor's browser (tinker.click)
  ┌──────────────┐                          ┌──────────────┐             ┌──────────────────────────┐
  │ app iframe   │ bridge                   │ app iframe   │             │ app iframe (sandboxed)   │
  │ tinker.shared├──────┐                   │ tinker.shared├──┐          │ tinker.shared            │
  └──────────────┘      ▼                   └──────────────┘  ▼          └────────────┬─────────────┘
               ┌─────────────────┐                  ┌─────────────────┐  postMessage  ▼
               │ Data host (JS)  │                  │ Data host (JS)  │       ┌──────────────────┐
               │ gun + sea       │                  │ gun + sea       │       │ host.js + gun/sea│
               │ local store     │                  │ local store     │       │ IndexedDB        │
               └────────┬────────┘                  └────────┬────────┘       └────────┬─────────┘
                        │ wss                                 │ wss                     │ wss
                        └──────────────┬──────────────────────┴─────────────────────────┘
                                       ▼
                       ┌────────────────────────────────┐
                       │ Super node  wss://tinker.click/gun │
                       │ gun relay + radisk (persistent) │
                       │ validator, arbiter, pin list    │
                       └───────────────┬────────────────┘
                                       │ localhost HTTP (pin/unpin, takedown, key directory)
                                       ▼
                               tenkts-server (Rust)
```

### 4.1 The data host, per platform

A single JS module, `ui/js/data/gun-host.js` (shared source, copied into each platform build like
the widget runtime), that owns the GUN instance and answers the bridge's `shared_list` / `shared_op`
(plus the new ops below).

- **Desktop (Tauri):** runs in the host page (`ui/`). The host page CSP gains
  `connect-src … wss://<relay>`; the app iframes' CSP is unchanged. Local store: IndexedDB of the
  host origin. The SEA key pair is kept in the OS keychain (like API keys) and handed to the host
  page at start through a Tauri command; never sent to an app.
- **tinker.click wrapper** (site repo, `service/runtime/host.js`): the same module. Visitor keys in
  the wrapper's IndexedDB (replaces today's random visitor token); the app never sees them.
- **iOS / Android:** a hidden, non-app WebView that loads only `gun-host.js` (no app code), with the
  key pair from Keychain / `SecureStore`. `SharedData.swift` / `SharedData.kt` forward bridge calls
  to it. This keeps one implementation instead of three.
- **Tinker for the web demo** (`server/src/web`): unpublished apps only; uses the local draft mode.

### 4.2 The super node

A new service `tinker-gun` on the server box: Node.js running `gun` with `radisk` storage on disk
(`/var/lib/tinker-gun`), behind nginx at `wss://tinker.click/gun` (rate limits, TLS), with a
systemd unit like the others (`SERVER-SETUP.md`). It adds three pieces of middleware on GUN's
`in` hook:

1. **Gatekeeper:** accept only writes to `~<pub>…` souls that verify (SEA does this) and, for
   certified writes, carry a valid certificate; refuse everything on the unsigned root graph except
   `#` content-addressed souls. Per-key and per-IP rate limits.
2. **Validator:** for any soul under `~<owner>/apps/<uid>/…`, load that app's signed manifest
   (section 5) and refuse writes that break it (size, `perVisitor`, `max`, collection name, who may
   write).
3. **Arbiter:** resolves claims (section 6.4).

And a small localhost-only control API used by tenkts-server:

- `POST /pin {owner, uid}` / `POST /unpin`: the pin list. The super node subscribes
  (`gun.get(soul).on()`) to every pinned space, so it pulls the data whenever the owner or a member
  comes online and keeps it on disk. **This is what makes data permanently available:** the super
  node is a peer that never goes away and always holds a full copy of every pinned space.
- `POST /takedown {soul}`: stop serving and purge (moderation, account deletion, GDPR).
- `GET /stats`: sizes per space for the admin TUI and quotas.

Persistence and durability: radisk on local disk, included in `tenkts-backup.sh`; a second mirror
node later (another region) that peers only with the first, for redundancy.

**Network (decided: closed, one per server).** Only Tinker clients connect; the super node peers
with no outside GUN relays, and its mirror is the only node it syncs with. Each self-hosted
tenkts-server install runs its own super node, a separate network: users on different servers do
not share data with each other. The relay URL comes from `/v1/health` (`gun_relay`), so clients
never hard-code tinker.click. Federation between servers can be added later as a deliberate
feature, not a side effect.

## 5. Data model

Identities are SEA key pairs (`pub`/`priv` for signing, `epub`/`epriv` for encryption).

| Who | Key | Where it lives |
|---|---|---|
| Tinker user (owner, member) | one long-lived pair per account | made on first use on a device and kept in its keychain; the **public** halves are registered with tenkts-server (`gun_keys`), and the whole pair is kept there too, sealed with the server's secret, so every device of the account takes the same one (decided in 13). |
| Visitor | one pair per browser per page | wrapper's IndexedDB. Anonymous, as today. |
| Super node arbiter | one pair per node | node's disk; its `pub` is published in `/v1/health`. |

Graph layout (everything in the owner's signed space; `<uid>` is the existing lasting app id,
`app-uid:<id>`):

```
~<owner>/apps/<uid>/
    manifest        signed copy of the tinker-shared block + version, members, open flag
    certs/visitors  SEA certificate: any visitor may write certain paths (6.2)
    certs/<member>  SEA certificate for one member
    c/<collection>/<key>
        value       JSON string (GUN has no arrays) or SEA-encrypted string when private
        author      writer's pub
        at, updated timestamps
    claims/<collection>/<key>   arbiter-signed winner (6.4)
```

Visitor and member writes go to paths that **include the writer's pub**, which a SEA certificate can
require (policy `"+": "*"`), so no one can overwrite another person's record:
`c/<collection>/<key>` for owner-written data, `c/<collection>/<key>/by/<writerPub>` for records
written by others. The client view flattens these back into today's
`{key, value, mine, at, updated, author}` records.

Draft mode (`role: "unpublished"`): the same graph, written locally with the owner's key, but not
pinned and not sent to the relay (`peers: []` for that space) until the app is published or shared.
This replaces `shared-draft.js` and means publishing no longer has to copy anything: it flips the
space to synced and pins it.

## 6. Flows

### 6.1 Publish

1. Publish dialog (`ui/js/publish.js`) reads the manifest as today (`tinker_core::shared::find`).
2. The data host writes `manifest` signed by the owner and issues the visitor certificate (6.2).
3. tenkts-server stores `owner pub + uid` with the page (`published` table) and calls the super
   node's `/pin`. The page HTML served to visitors carries `{owner, uid, relay}` so the wrapper
   knows which space to open.
4. Republishing the same app updates the manifest; publishing a *different* app under the name keeps
   today's keep/delete question (a new uid means a new space, nothing to delete on the GUN side;
   "delete" unpins and takes down the old one).

### 6.2 Visitors

- The visitor certificate is `SEA.certify("*", {"#": {"*": "apps/<uid>/c/"}, "+": "*"}, owner)` per
  visitor-writable collection, with an expiry renewed on republish. "Stop taking answers"
  (`open: false`) puts `open:false` in the manifest; the validator then refuses visitor writes, and
  revoking means issuing a new certificate set (SEA certificates support a block list).
- **Access code (decided: encrypt with the code).** A page with an access code encrypts *all* its
  collections, public ones included, with a page key. The page key is stored in the manifest wrapped
  with a key derived from the code (PBKDF2/`SEA.work`, salted per page), and wrapped separately for
  the owner and each member. The wrapper asks for the code, unwraps the page key and only then can
  read or write. Changing the code rewraps the page key (cheap); revoking everyone who knew the old
  code means a new page key and re-encrypting the records (the owner's app does it, with a
  progress note). Private collections are still encrypted for the owner on top (6.3). Pages
  without a code are readable by anyone who finds the space, and the Publish dialog says so.

### 6.3 Private records

The visitor encrypts `value` with `SEA.secret(owner.epub, visitorPair)`; the owner decrypts with
`SEA.secret(visitor.epub, ownerPair)`. The key and `author` stay plain, so everyone still sees
"slot taken" but only the owner and the sender see what is in it, exactly today's semantics. With
members (6.5), the owner's app re-encrypts for them through a group key.

### 6.4 `claim` (atomic slots)

GUN cannot make two concurrent writers agree. The arbiter does:

1. The owner's certificate also lets the super node's arbiter key write `apps/<uid>/claims/`.
2. A claim writes the visitor's record (as `add` would) and the client waits.
3. The arbiter sees the write; if `claims/<collection>/<key>` is empty it writes
   `{winner: <pub>, at}` signed by itself. First arrival at the super node wins.
4. Clients consider a key taken only when the arbiter record exists, and resolve the claim
   `{ok: true}` or `{ok: false, taken: true}` from it (timeout → "couldn't reach the server").

So `claim` needs to reach the super node; everything else works offline.

### 6.5 Sharing with other Tinker users (members)

- **Share > Share data with…** (new, beside Send to…): the owner types an address; tenkts-server
  returns that user's `pub`/`epub` (only for active users on the same server, only to signed-in
  callers, rate-limited). The owner's data host writes a member certificate (write: given
  collections, or all) and adds the member to `manifest.members` with a role (`member` reads all and
  writes per the certificate; `viewer` reads only).
- Delivery: an inbox item (existing `server/src/auth/inbox.rs`) carrying the app *and* the data link
  `{owner, uid}`. Accepting saves the app with that link, so the member's copy reads and writes the
  owner's space instead of starting a new one. Sending without data (today's Send to…) stays a plain
  copy.
- Private collections: the owner's app keeps a group key per app, encrypted for each member's `epub`
  (`apps/<uid>/keys/<memberPub>`); visitors encrypt for the owner and the owner's app re-encrypts for
  the group key when it is online (or visitors encrypt for each member key listed in the manifest,
  which works with the owner offline; choose in the spike).
- Removing a member: new certificate set without them and rotate the group key. Past data they
  already synced cannot be recalled; the dialog says so.
- `tinker.shared.role()` gains `"member"`; `tinker.shared.members()` lists `{name, role}`.

### 6.6 Unpublish, delete, takedown

- **Retention (decided: while the account is active).** A published or shared space stays pinned
  for as long as the owner's account exists, within the owner's storage quota. Unpublishing keeps
  it 30 days (today's rule) unless it is still shared with members, then unpins and purges.
  Deleting the account purges every space the owner has. A disabled account keeps its data until it
  is deleted. "Delete answers" writes tombstones (`null`) everywhere and purges at once.
- Account deletion / moderation: `/takedown` on the super node; clients obey a signed
  `manifest.deleted`. Copies already on other devices can't be reached; that is inherent to
  replication and goes in the privacy text.

## 7. App-facing API

Unchanged: `role`, `info`, `list`, `watch`, `claim`, `add`, `remove`, `put`, `clear`, the record
shape, rejections on limits and closed pages, and the `tinker-shared` block.

Changed behaviour: `watch` is push, not polling (no 4 s delay); writes made offline are queued and
synced later (a new `info().synced` flag tells the app whether everything reached the super node).

Added:
- `role()` can be `"member"`.
- `members()` and, in the block, per collection `"write": "members"` and `"read": "members"`.
- Optional block field `"engine": "gun"` during the migration window (section 9); default flips
  after.

The prompt blocks `shared-page-data*.md` and the one line in `tinker-bridge*.md` get the member role
and offline note; nothing else the model writes has to change.

## 8. Security, privacy and abuse

- Apps never see keys or the network; only the data host does. Keys sit in the keychain, and the
  server keeps each account's pair sealed with its own secret for the account's other devices
  (13): whoever runs a server, or gets both its database and its secret, could sign as its users.
- The relay is not an open GUN relay: unsigned writes are dropped, every space is tied to a
  registered owner key (the validator checks `owner pub` against the server's pin list), and quotas
  per owner (bytes, records) are enforced by the super node with the admin TUI showing usage.
- Visitors can still spam with fresh keys; mitigations: nginx/IP rate limits, `perVisitor` per key,
  `max` per collection, and the owner's "stop taking answers". Equivalent to today.
- Personal data: private collections encrypted by default; deletion is best-effort beyond the super
  node; the publish dialog and privacy policy must say data is replicated to everyone in the space.
- Pin the GUN version and vendor it; GUN's maintenance cadence is uneven, so we own the copy, review
  upgrades, and keep the data host behind our own interface so it can be swapped (e.g. for Yjs or
  Automerge over the same relay) without touching apps.

## 9. Migration from `shared_records` (superseded: the server moves pages itself, section 14)

The server cannot sign as owners, so the owner's app moves the data:

1. Ship the data host and super node with the new engine off.
2. Pages published after the switch use GUN. For existing pages, the owner's app on its next start
   reads the old records (`GET /v1/site/apps/<name>/shared`) and writes them into the owner's space
   (authors become placeholder pubs per old visitor token; claims copied as arbiter records via a
   one-shot server call), then republishes with `engine: gun`.
3. The wrapper reads GUN when the page says so, else the old endpoint. Old endpoints go read-only
   after N months, then are removed with `shared_pages` / `shared_records`.

## 10. Plan

Each phase ends in something shippable or a go/no-go.

| # | Phase | Work | Done when |
|---|---|---|---|
| 0 | Spike (go/no-go) | Vendor pinned `gun`+`sea`; a relay with radisk and the gatekeeper; a test page doing certified visitor writes, encrypted private records, an arbiter claim; measure memory, disk, sync time with 2000 records/page and 1000 pages; decide member encryption (6.5). | Numbers and a written decision; abort criteria: relay memory/disk out of budget, or certificates/validation can't be made reliable. |
| 1 | Super node | `tinker-gun` service, systemd unit, nginx `wss` route, backup, control API (pin/unpin/takedown/stats), validator and arbiter, `gun_relay` + arbiter pub in `/v1/health`, admin TUI usage view. | Deployed to staging; integration tests in `server/tests` drive it through the control API. |
| 2 | Identity | SEA key pair per account (keychain on desktop, Keychain/SecureStore on mobile, sealed sync between devices); `users.gun_pub/gun_epub`; directory lookup endpoint for sharing. | A user's devices share one pub; lookup works and is rate-limited. |
| 3 | Desktop data host | `gun-host.js` in the host page; bridge `shared_list`/`shared_op` routed to it when `engine: gun`; draft mode on the local graph (retire `shared-draft.js`); Publish dialog writes manifest + certificates and calls pin. | An app on the desktop works unpublished, then published, with push updates. |
| 4 | Web wrapper | Site repo `host.js` uses the data host with visitor keys; access code unwraps the page key and encrypts/decrypts every record of coded pages; `pages_service.py` no longer proxies shared data for GUN pages. | Owner on desktop and visitor on tinker.click see each other's writes live; claims race correctly (test with concurrent visitors). |
| 5 | Members | Share data with… dialog, member certificates, inbox item with data link, `member` role, group keys, removal and key rotation. | Two Tinker accounts edit the same app's data, offline edits merge. |
| 6 | iOS and Android | Hidden data-host WebView, `SharedData.swift` / `SharedData.kt` forward to it. | Same scenarios as 3–5 pass on both. |
| 7 | Migration and cleanup | Migration flow (section 9), prompt block updates, docs (`ARCHITECTURE.md` "Shared page data", `SERVER.md`, `SERVER-SETUP.md`), flip default engine, later remove old tables and endpoints. | No page uses the old engine; old code deleted. |

Phases 1 and 2 can run in parallel after 0; 4 and 6 can run in parallel after 3.

## 11. Decisions

| Question | Decision | Where |
|---|---|---|
| Who decides `claim` | The super node's arbiter; claims (only claims) need it online, the owner may be offline | 6.4 |
| How long data is kept | While the owner's account exists, within quota; 30 days after unpublishing; purged when the account is deleted | 6.6 |
| What an access code protects | Everything: access-coded pages encrypt all collections with a page key wrapped by the code | 6.2 |
| Who may connect; self-hosted servers | Closed network of Tinker clients; one super node per server, separate networks, no federation for now | 4.2 |
| How an account's devices share its key | The server keeps the pair, sealed with its secret, and gives it to any signed-in device of the account; chosen over approving from another device or a recovery code, for no steps at all | 13 |

Still to settle in the phase 0 spike: how private collections are encrypted for members while the
owner is offline (6.5), and the storage quota per account.

## 12. Implementation status

**Done** (branch `gun-shared-data`):

| Phase | What | Where | Tested by |
|---|---|---|---|
| 0 | Spike: certified writes to flat souls through a relay, a relay-side filter, radisk | (throwaway) | findings below |
| 1 | Super node: relay + radisk, gatekeeper (signed and pinned spaces only), validator (the shared rules), arbiter, control API, systemd/nginx files | `gun-node/` | `gun-node/test/` (19 tests: owner, visitors, member, claim race, forged writes, locked page, clear, restart) |
| 1 | The rules and the data host, shared by every client and the super node | `ui/js/data/shared-rules.js`, `ui/js/data/gun-host.js` | the same tests, and a browser smoke test (vendored GUN, WebCrypto, IndexedDB, websockets) |
| 2 | Identity: key pair per account made in the host page, kept in the keychain; public halves on the server; lookup by address | `src-tauri/src/commands/gun.rs`, `server/src/auth/gun.rs` | `server/src/auth/gun.rs` tests |
| 2 | Server: spaces pinned on publish (owner checked against the account's key), kept 30 days after unpublishing, taken down with the page or account; `gun_relay`/`gun_arbiter` in `/v1/health`; the page's space in `GET /v1/site/<handle>/<name>` | `server/src/auth/gun.rs`, `site.rs`, `lib.rs` | same |
| 3 | Desktop: bridge routes GUN apps to the data host; Publish sends the owner key, then writes manifest, certificates and access code into the space | `ui/js/data/desktop.js`, `widgets/bridge.js`, `publish.js`, `commands/publish.rs` | type-checked; not yet run in the desktop app against a deployed super node |
| 4 | tinker.click wrapper: the page's space, CSP, the visitor's data host and access code | site repo, `gun-visitors` | `service/test_pages.py`; a browser run against a dev super node |
| 2–3 | iOS and Android: the data host in a hidden web view, publish, accepting shared data | `DataHost.kt`, `DataHost.swift`, `ui/js/data/datahost.*` | the page driven in a browser against a dev super node (both bridges); Android compiled |
| 7 | Moving pages from the old engine, by the server (section 14), and the old engine removed: its endpoints, the wrapper's `/shared`, the clients' old paths, the answers-to-another-app choice | `server/src/auth/gun.rs` (`move_old_pages`), `shared.rs` (reading the old rows), `gun-node/src/node.js` (`/pair`, `/import`) | server tests (with a stand-in super node), super node test (`/import`), and the server against a real super node (`an_old_page_moves_into_a_real_super_node`, ignored by default) |
| 5 | Members (desktop): Send to… can share the data; the inbox item carries the space; the accepted copy uses it | `commands/inbox.js`, `commands/inbox.rs`, `server/src/auth/inbox.rs` | type-checked; not yet run end to end |
| 5 | Members screen (desktop): Share > Who has its data… (`/app-people`) lists them; the owner changes a role or stops sharing, and adds someone through Send to… with the data ticked; a member sees the list only. Taking someone out rotates the group key | `commands/inbox.js` (`cmdPeople`), `ui/js/data/desktop.js` (`membersOf`, `setRole`), `gun-host.js` (`removeMember`) | super node test (taken out cannot read what comes after, the others read old and new, a viewer cannot write); the card driven in a browser against a dev super node, with the Tauri commands stood in |

**Different from the design above:**

- Records are primitive JSON strings at flat souls (`~<owner>/apps/<uid>/c/<collection>`, key
  `<key>` for the owner or `<key>~<writer pub>` for anyone else), not nested nodes: GUN's
  chained `get().put()` also writes the links between nodes, which a certificate does not cover.
  Keys therefore cannot contain `~`.
- The arbiter writes claim decisions in its **own** space (`~<arbiter>/claims/<owner>/<uid>/<collection>`),
  so it needs no certificate from the owner (6.4 had the owner delegate to it).
- Removing an access code does not re-encrypt: the page key goes in the manifest in the open
  (`locked.open`), so what was sent under the code stays readable.
- Visitors' private records are sealed for the owner only; members do not read them (as today).
  `members` collections (new `write`/`read` value, also in `tinker_core::shared`) use a group key,
  kept as a ring: each removal adds a generation that only those still in get (with the older
  ones, to read what is there); a record says which generation sealed it (`g`). The first key,
  wrapped alone before rings, reads as generation 1.
- Sharing the data of an app never published writes its rules into the space first, closed to
  visitors (`setMember` with `collections`).
- `SEA.certify` is marked experimental upstream and has a bug for certificates naming several
  people (`indexOf('*' || certificant)`); we only issue `"*"` or single-person certificates.

**Left to do:**

1. **tinker.click wrapper**: done on the site repo's branch `gun-visitors`. `pages_service.py`
   puts the page's space in the wrapper (`#tinker-gun`, checked: owner, uid, an https/wss relay
   and the arbiter) and lets the wrapper's CSP connect to that relay only; `host.js` sends the
   app's `shared_*` calls to `gun-visitor.js`, which runs this data host with a key pair per page
   and browser, and asks for the access code in the existing dialog. `tools/sync-gun.sh` copies
   `ui/vendor/gun` and `ui/js/data` there. Checked in a browser against a dev super node: wrong
   and right code, values readable at once, a claim, the per-visitor limit refused at once.
   Not yet merged or deployed: set `TENKTS_GUN_*` on the server only once it is. The module's
   own imports (`gun/gun-host.js`) are not stamped, so after an update a visitor may get the
   old one for up to an hour (`/_tinker/` is cached that long).
2. **iOS and Android**: done for answering `tinker.shared` on GUN, publishing (the owner key sent,
   then the rules written) and accepting an app whose data was shared. Each app runs the data host
   in a web view it never shows (`DataHost.kt`, `DataHost.swift`), loading `ui/js/data/datahost.html`
   with GUN and the data host as one classic script (`ui/vendor/gun/tinker-data-host.js`, made by
   `scripts/bundle-data-host.mjs`; `gun-node/test/bundle.test.js` fails when it is stale). The pair
   comes from the server (13), so there is no key on the device to keep. Android loads the page over
   https (`WebViewAssetLoader`), iOS under its own scheme (`tinker-data://host/`, a
   `WKURLSchemeHandler` serving the bundle's files), and both keep their copy in IndexedDB. Left: the Android Kotlin was compiled, iOS was not
   (no Mac here); neither ran on a device. Both phones also share an app's data (Send to… with
   "Share its data too") and have Share > Who has its data… (`/app-people`), as the desktop: the
   data host page's `members`, `share`, `setRole` and `unshare`, the address looked up and the space
   kept through the server from the native side (`DataHost.kt`, `DataHost.swift`). The page's
   calls were checked in a browser against a dev super node; the screens were compiled on Android only.
3. **Migration**: done, by the server (section 14), and the old engine is gone.
4. **Super node**: per-owner quotas are enforced (`TINKER_GUN_QUOTA_MB`, 50 MB by default;
   an owner's own limit through `POST /quota`) and `src/compact.js` rebuilds `radata/` with only
   the pinned spaces, weekly by a systemd timer (`gun-node/README.md`). Left: tenkts-server does
   not set owners' limits yet (nothing in an account says how much it may keep), and the apps
   do not show how much room is left; a mirror node; deploy.
5. Members: done on the desktop and the phones (Share > Who has its data…). Left: an
   email beside each person (the manifest is readable by the space's readers, so it carries only
   the name), and push updates to apps instead of the runtime's poll of the local copy.
6. Run the desktop flows end to end against a staging super node.

## 13. The same key on every device

An account signs its spaces with one key pair, so its laptop, phone and tablet must all have that
pair. The server keeps it: `PUT /v1/gun/key` with `pair` stores it sealed with the server's
secret (`gun_keys.pair`, the same sealing as model logins' API keys), and `GET /v1/gun/pair` gives
it to any signed-in session of that account (`server/src/auth/gun.rs`). On the desktop,
`gun_identity` (`src-tauri/src/commands/gun.rs`) takes the server's pair when it has one
(replacing a different one in this device's keychain: the server's is the account's), hands
over a pair this device made before the server kept pairs, and otherwise leaves the host page to
make one, which `gun_identity_save` keeps on the server first.

The cost: the server can sign as its users, so the data is protected from other people and from
the network, not from whoever runs the server. Approving a new device from one that has the key,
or a recovery code, would avoid that and can be added later without changing the spaces.

## 14. Moving pages from the old engine

Servers that ran before GUN kept shared data in their own tables. The server moves it onto GUN
itself, so nobody has to open their app: it already keeps every owner's key pair (section 13),
and the super node can sign with it.

- `Auth::move_old_pages` (`server/src/auth/gun.rs`) runs in the background at startup and again
  every ten minutes until no page is left, and `move_old_page` runs before publishing over such a
  page. For each page: the owner's pair (an account with none gets one, made by the super node's
  `POST /pair` and kept as a device's would be; an account whose devices registered a key without
  handing over the pair waits until one of them is online and hands it over); the app's space is
  pinned; `POST /import` on the super node gets the pair, the rules, the access code, whether it
  takes answers and every record; then the space becomes the page's and the old rows go. The tables
  are dropped once empty.
- The super node (`gun-node/src/node.js`, `importOld`) runs the data host as the owner, through its
  own relay like any client, so every record is checked as any other: `publish` writes the rules,
  certificates and code; `importRecords` writes each record with its key, value and times, marked as
  moved from its old author, so apps show it as `author: "visitor:<old id>"`. Private records are
  sealed for the owner alone. The owner's quota is off during the move. Nothing of the pair is kept.
- A page published before apps had a lasting id takes the id of the app publishing over it, or a
  new one; the owner's app finds the space through the page (`GET /v1/site/me`), since its own meta
  does not have it.
- The access code is kept in the space sealed for the owner (`locked.ownerCode`), so the Publish
  dialog shows it when publishing again (`settings()` in `gun-host.js`).

What is lost: a visitor's own records are no longer `mine` (their browser had a token, not a key),
so they cannot remove them themselves; and visitors no longer see what they sent to a private
collection. Answers sent to another app under a page's name are no longer a choice: each app has its
own space, and publishing another app under the name leaves the earlier one's space with it (kept 30
days, as when a page goes).

## 15. Group chats

Groups (`docs/GROUPS-DESIGN.md`) use this machinery for their chat. A group's chat is an ordinary
space of its owner's, `~<owner>/apps/group-<group id>`, with one collection, `messages`
(`write: members, read: members`, up to 2000 records), so it is sealed with the members' group-key
ring like any members-only collection, and taking someone out rotates the key.

What differs is who changes the members: the server, not the owner's app. Who is in a group is the
server's to know, and the owner's app may be closed when someone joins or leaves, so the server
sends the owner's pair (section 13) and the members to the super node's `POST /group`, which runs
the data host as the owner, as `/import` does (section 14): it publishes the rules once, calls
`setMember` / `removeMember` for whoever differs, and drops the oldest messages past what the
server keeps. The same list again changes nothing, so the server can send it again whenever in
doubt (`chat_dirty` on `user_groups`).

For this the rules gained two things, which apply to every app:

- a collection that only members read and write may take up to `LIMITS.records.max` records from
  one member (visitors stay at `LIMITS.perVisitor.max`);
- the owner may remove anyone's record in their own space (a tombstone signed by the owner), which
  the owner's `remove` did before but the super node refused.

And publishing a space with a members-only collection makes the group key at once, held by the
owner alone until someone is let in, so nothing in such a collection is ever written in the clear.
