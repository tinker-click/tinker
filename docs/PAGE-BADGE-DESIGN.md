# The badge on published pages

Built: the server's `badge` capability and the `badge` field of a page (this
repo), and the wrapper that follows it (`tinker.click.site`). How to use it:
`docs/SERVER.md`, "Capabilities". The terms on tinker.click are unchanged, since
the badge stays on there.

Every page published at `tinker.click/<handle>/<name>` shows the Tinker tile in
its top left corner: a 40 px link to `/`, titled *Created with tinker.click*. A
server administrator should be able to turn it off for every page on the server,
for example on a server run for a school or a company whose pages should carry
only their own look.

## Where the badge comes from today

The Rust server does not draw it. `tinker-pages` (`service/pages_service.py` in
the `tinker.click.site` repo) fetches each page from the server,
`GET /v1/site/<handle>/<slug>` (`site_page`, `server/src/lib.rs`, which returns
`Auth::published_page` from `server/src/auth/site.rs`), and wraps the app in a
small page of its own (`wrapper_document`). That wrapper writes the badge:

```html
<a id="corner" href="/" title="Created with tinker.click"><picture>…tinker-icon-dark.png / tinker-icon-white.png…</picture></a>
```

Its look is `#corner` in `public/_tinker/wrapper.css`. The app runs in the iframe
under it; nothing else (host.js, the access-code dialog, the report link) uses the
badge. `test_pages.py` checks that it comes first and links home, and the terms
(`public/tos/index.html`) say pages "carry a Created with Tinker.click badge".

## The setting

A fourth **capability**, beside `ratings`, `chat` and `verification`
(`CAPABILITIES` in `server/src/auth.rs`):

| key | label | about |
|-----|-------|-------|
| `badge` | Tinker badge on pages | the Tinker tile in the corner of every published page; off, pages show only the app |

Being a capability gives it everything those have, with no new code paths:

- **On unless turned off**: `capability_on("badge")` reads
  `server_settings.capability.badge` on every call, so it needs no restart.
- **Turned off and on** with `tinker-cli capabilities off badge` /
  `on badge`, and on the Settings tab of `tinker-tui`, which lists
  `CAPABILITIES` as they come (`tui/src/app.rs`, `capabilities list`). Each
  change is backed up and audited like the others.
- It is **for the whole server**. A badge per account or per page (a paid plan
  without it, say) is not part of this; it could later be a second check in
  the same place (`published_page`), with the capability still the server's say.

No environment variable: the others that have one (`TENKTS_SERVER_RATINGS`) exist
for servers set up before the database setting. This one starts in the database.

## How the setting reaches the page

The server tells `tinker-pages` in the page it already sends. `PublishedPage`
gets one field, written only when the badge is off:

```rust
/// `false` when the server's `badge` capability is off: the site leaves out its
/// Tinker tile. Absent means show it, so older sites and servers keep working.
#[serde(skip_serializing_if = "Option::is_none")]
pub badge: Option<bool>,
```

`published_page` sets `badge: (!self.capability_on("badge")).then_some(false)`
after the lock is released, as it does for `gun`.

Why in the page and not a site setting of its own (an env var in
`/etc/tinker-pages.env`): the administrator already decides everything else about
the server in one place, `tinker-tui`, and the site may be on another machine
(`DEPLOYMENT-SCALING.md`, 5.4). Why not `/v1/health`: `tinker-pages` would need a
second request and a second cache for it.

Both ends stay compatible: an old `tinker-pages` ignores the field and keeps the
badge; a new one with an old server sees no field and keeps the badge.

## The site (`tinker.click.site`)

- `wrapper_document(…, badge=True)`: write the `<a id="corner">` only when
  `badge` is true. The call in `do_GET` passes `page.get("badge") is not False`.
- `_fetch` needs no change: the field rides along in `page`, and the cache keeps
  it with the page.
- `wrapper.css` keeps `#corner`; with no element it does nothing. The not-found
  and try-again pages have no badge today, so they are unchanged.
- The terms: "Pages published at tinker.click carry…" becomes "may carry", or the
  sentence stays as it is for tinker.click itself, where the badge stays on. A
  server run by someone else has its own site and terms. Decide when building.
- Bump nothing in `stamp_assets.py`: no static file changes.

**When it shows.** A change reaches visitors once the cached copy expires: the
service's cache (`PAGE_CACHE_SECONDS`, 30 s), the `Cache-Control: public,
max-age=30` it sends, and Cloudflare's cache of pages if one is set. So within a
minute or so, not at once. That is the same as republishing a page and is fine.

## The apps

Nothing changes in the desktop, iOS or Android apps: they do not draw the badge,
and the visitor preview shows the app alone. The Publish dialog says nothing about
the badge today, so there is nothing to word differently.

## Tests

- `server/src/auth/site.rs`: a published page has no `badge` by default, and
  `badge: Some(false)` after `set_capability("badge", false)`; on again, gone.
  The JSON of the default page has no `"badge"` key (old sites see no change).
- `server/src/auth.rs`: `capabilities_are_on_until_turned_off_…` covers the new
  key with the others, or add it to that test.
- `tinker_cli.rs`: `capabilities` lists four; `off badge` works.
- `tui/src/app.rs`: nothing new; the Settings tab test uses a sample capability.
- `service/test_pages.py`: the existing check stays for a page without the
  field; a new one for `"badge": false` finds no `id="corner"` and still finds the
  iframe and the report link.

## Docs

- `docs/SERVER.md`, "Capabilities": four instead of three, the `badge` line in
  the command list, and a sentence that it is the site that leaves it out, within
  a minute.
- `docs/ARCHITECTURE.md`: the publish paragraph mentions that the wrapper's badge
  follows the server's `badge` capability.
- The site repo's `README.md` / the `pages_service.py` docstring: the `badge`
  field of the page.

## Order of work

1. Server: the capability, the field, the tests. Safe to ship alone: the field
   is only written when the badge is off, and no site reads it yet.
2. Site: `wrapper_document` and its test, then the terms if they change.
3. Docs in both repos.
