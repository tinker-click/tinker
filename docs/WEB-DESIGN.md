# Design: Tinker.click in a browser

A design, not implemented, and not a decision. Date: 2026-11-10. It assesses what a web
version of Tinker would cost, what it would have to give up, and what it would have to
change about the security model before a line of it is written.

The short of it: **viable, but not as a port.** A web version works as a second client of the
server that already exists, running at about the capability set the iOS and Android apps
already run at. It does not work as a browser-hosted copy of the desktop app. The half that
does not survive the move (the shell, the file system, the database and mail connectors) can
only come back through an agent on the person's own computer, which is the desktop app
already being shipped.

## There is a demo now

`./run-web.sh` (`server/src/web/`, `ui/js/web/tauri-shim.js`) runs the smallest version of
this that shows the product: the unchanged host page in a browser, one app on screen, and
saved apps opening instantly from the library.

**Signing in** is the desktop's own card (`ui/js/commands/signin.js`), with an email and a
password; the provider buttons stay hidden because no provider flow is offered. Each
browser signs in for itself and gets a library, conversations and events of its own, held
against an HttpOnly cookie, so the page never holds the session token. **Creating an
account needs an invite code** — the one deliberate difference from the desktop, where an
empty box is allowed. Codes come from `tinker-cli invites new`, and one makes a power user
with model credit and a confirmed address.

**The model** is always a Tinker node's (`https://app.tinker.click` unless
`TENKTS_WEB_NODE` says otherwise), taken through the same `/v1/model-login` the desktop app
uses, so the node meters and charges every call; there is no provider key and no way to
pick another model.

It is still for internal use, and it takes little of the advice below about security: the
generated apps share the server's registrable domain, there are no approvals, and a page
kept in that shared map is readable by anyone who knows its id. Never put it on a public
address.

Without an account on a node there is no model, and saved apps still open but nothing new
can be built. `tools/web_stub_node.py` stands in for a node so the demo can be tried and
tested anyway: it answers the model login and streams back a canned `render_ui` call.

What the demo does **not** do is the point of the rest of this document.

## Putting it on a server

Written for `demo.tinker.click`, which is where it is going. Everything below is the
server's side of it; nothing here needs a code change.

**DNS.** Two records, both pointing at the server: `demo.tinker.click`, and the wildcard
`*.widget.demo.tinker.click` for the generated apps, each of which is served on a host of
its own. A certificate covering a wildcard cannot be got over HTTP-01, so Caddy needs a
build with the DNS plugin for the zone's provider and credentials for it. If that is
awkward, `TENKTS_WEB_APP_HOST` moves the apps to any other name instead.

**Caddy.** The event stream is the one thing a default reverse-proxy config breaks: it
buffers, and the page then sees nothing until a turn ends. The server already sends
`x-accel-buffering: no` for nginx; Caddy needs telling directly.

```
demo.tinker.click, *.widget.demo.tinker.click {
	reverse_proxy 127.0.0.1:8799 {
		flush_interval -1
	}
}
```

**Settings.** `TENKTS_WEB=1` turns it on; without it the server is exactly as before.
`TENKTS_WEB_NODE_TOKEN` is a session token for an account on the node the model comes from
(`TENKTS_WEB_NODE`, `https://app.tinker.click` by default). `TENKTS_SERVER_PUBLIC_URL`
should be `https://demo.tinker.click`: the session cookie takes its `Secure` flag and its
`__Host-` prefix from that. `TENKTS_SERVER_ALLOW` must be set — the server will not start
without it — but should not be `*`, which would let anyone make an account through the
plain `/v1` API with no invite. An invite code admits an account whatever the list says, so
a value that matches nobody, such as `@invalid`, keeps the page invite-only.
`TENKTS_SERVER_DATA` wants a real folder with the usual backups — it holds the accounts and
every library.

**Accounts on the node instead.** `TENKTS_WEB_ACCOUNTS=node` drops this server's own
accounts and the shared `TENKTS_WEB_NODE_TOKEN`: people sign in with the email and password
of their account on the node (`app.tinker.click`), exactly as the desktop app does. Each
browser then holds a session of its own there, so the library on screen is that person's
library on the node, and the model is the node's model login for that account, metered and
charged to them. Creating an account, "Forgot password?" and confirming an address all go
to the node too, under its own rules. This server keeps only the cookie that says which
browser is which; `TENKTS_SERVER_ALLOW` still has to be set for it to start. Every sign-in
reaches the node from this server's one address, so the node's limit on sign-in attempts
per address is shared by every visitor: keep each visitor's own limit well inside it at
the proxy (deployed: 4 a minute, burst 4, on `/v1/host/(auth_password|web_auth_password|forgot_password)`).

**Letting people in** (with this server's own accounts). `tinker-cli invites new --name <batch> --count <n>` prints the
codes, once. Each works for one account, makes it a power user with the batch's model
credit, and counts as a confirmed address, so no mail needs to be set up for sign-up to
work. Without mail, "Forgot password?" says so plainly and `tinker-cli users verify` is the
way to confirm an address by hand.

**What is still true on that host.** `demo.tinker.click` shares its registrable domain with
`app.tinker.click` and with the pages people publish at `tinker.click/<handle>/<name>`,
which are HTML they wrote. The session cookie is `__Host-` prefixed over https, which no
other host on the domain can set or overwrite, so the obvious attack on it is closed. What
remains is that a generated app, which is code a model wrote, runs on
`*.widget.demo.tinker.click` and can set cookies for `.tinker.click` that the library
server will receive. Giving the apps a domain of their own with `TENKTS_WEB_APP_HOST` is
what closes that, and is worth doing if the demo outlives its first audience.

Two smaller things to know: a page is kept in one map shared by every browser, so anyone
with an app's id can fetch its HTML, and `/v1/host/*` has no per-IP limit except on the
sign-in commands.

## Three products, kept apart

A "web version" is three different things, and running them together is the main way this
goes wrong:

1. **The page runner** — `tinker.click/<handle>/<name>`, a published app in anyone's browser,
   with answers from its visitors. **This already exists** (`core/src/publish.rs`,
   `server/src/auth/shared.rs`, `pages_service.py` on the site).
2. **The web authoring client** — the composer, the stage and the library in a browser, for
   someone signed in to a server. This is the new thing, and the rest of this document is
   about it.
3. **The desktop app as a privileged local agent** — paired to the account, running the tools
   a browser cannot. This is the answer to the hard half, and it makes the desktop app more
   valuable rather than redundant.

## What the code already gives us

Three seams decide the cost, and two of them are already in the right place.

| Seam | Where | Why it matters |
|---|---|---|
| The agent loop is host-agnostic | `Host` in `core/src/agent.rs` | Two implementations exist (`src-tauri`, `ffi`). A web version is a third `Host`, in `tenkts-server`. All of `core/` (prompts, library lookup, fuzzy matching, clarifier, coach, OpenUI, the window tree, diffing, the privacy scrubber, the shared-page rules) and all of `store/` are untouched. |
| The UI reaches the backend through one function | `call(cmd, args)` in `ui/js/core/api.js`, 326 call sites | `call` is `invoke` plus a session token; events arrive through `listen` as `agent://…`. Replace `call` with `fetch` and `listen` with SSE and the 326 sites do not change. The frontend is plain ES modules with no build step, so it serves off a static host as it is. |
| The server is already most of the backend | `store/src/api.rs`, `server/src/llm_proxy.rs`, `server/src/auth/` | The library is already HTTP. Model calls already stream through the server with per-call metering. Auth is done: email and password, Google, GitHub, Apple, sessions, verification, invite codes. |

The widget scheme was written with this in mind. `src-tauri/src/widgets.rs` already
parameterises the CSP for `http://widget.{HOST}` and `https://widget.{HOST}`, and every page
already gets an origin of its own (`<id>.localhost`). The isolation model moves onto the web
directly: `<id>.<user-content-domain>`, the same CSP.

One more thing is already specified: `Role::Guest` in `store/src/api.rs` ("browses the
gallery, copies apps and runs their copies; no model at all") is an anonymous web demo that
needs no new rules.

## The capability floor

The honest baseline is **what the mobile apps already live with**: "no shell or file system
beyond the shared folders, as on iOS" (`android/README.md`). Those two apps are the proof
that the product survives the cut. A web version should aim at that line and not pretend to
the desktop's.

## Easy

Transport or configuration work, not design work.

| Area | Note |
|---|---|
| The UI shell | Composer, slash commands, stage, window tiling, split, resize, drag, rail, overlays, themes, i18n, intro. DOM already. |
| Library, versions, diffs, my-apps, purge, rename, undo and redo | Already server-side. |
| Model calls, `/model`, `/effort`, step limits, `/stats` | `llm_proxy` widened from the `user` role to everyone. |
| Auth, accounts, roles, metering, invites, inbox, send-app, gallery, discover, publish, shared page data | Already web-facing and running. |
| Rendering generated apps | Per-origin iframes, the CSP as written. |
| Stored files, shared folders as database rows, tabular (CSV and Excel to SQLite) | `rusqlite` server-side is fine. |
| `tk.synth` and SoundFonts | spessasynth is Web Audio plus a worklet: already pure web. |
| Text to speech | `speechSynthesis` is native in browsers. The Kokoro and Piper native path can go. |
| PowerPoint export | PptxGenJS is client-side JS. |
| PDF | `window.print()`. The Windows-only silent `export_pdf` tool is lost. |
| Debug window, prompts window | Data reads; they become panels. |

Of the 271 `#[tauri::command]`s, roughly 190 fall here (`settings`, `library`, `auth`,
`layouts`, `publish`, `public`, `design_systems`, `themes`, `versions`, `inbox`, `turns`,
`chat`, `vfiles`, `coach`).

## Hard but doable

- **`http_request` and `tinker.fetch`.** They move to the server behind an egress proxy. The
  semantics change: today "no CORS limits" holds because the call runs on the person's
  machine, in their network position, from their address. Server-side it loses their LAN and
  their geography, so some apps that work on the desktop will not work on the web. The
  approval-per-host dialog still makes sense, but it now approves *the server* to fetch,
  which is a different promise and needs different wording.
- **Speech to text.** Use the browser's `SpeechRecognition` where it exists; the bridge in
  `docs/speech-protocol.md` already exists for mobile. Whisper through WASM is possible but
  it is a download of hundreds of megabytes and slow: not for a first version.
- **MIDI.** Web MIDI is native in Chromium, absent in Safari and Firefox. The polyfill
  becomes a no-op there.
- **Files on the person's computer.** The File System Access API gives persistent directory
  handles with consent, which would keep the `folder_*` tools working *in the browser* —
  better than server-side, since the data never leaves the machine. But it is Chromium-only,
  and the handles live on the app origin, so the host has to broker for the widget, which is
  already the shape of the bridge.
- **Camera and microphone.** `src-tauri/src/media_gate.rs` is a Tauri-specific workaround and
  does not transfer. Browsers prompt per origin, and the widget origin changes with every app
  id, so a person gets a fresh prompt for every app, naming the user-content domain rather
  than the app. The iframe also needs `allow="camera; microphone"`, which reopens exactly the
  hole the gate closes, so the host must attach it per frame and only after its own dialog has
  allowed one.

## Not possible, or not advisable

- **`run_command` and `tinker.run`.** Server-side this is remote code execution as a service
  for anyone with an account, driven by a model that can be injected through tool results
  (mail bodies, fetched pages). It can be done with a disposable per-account sandbox (gVisor
  or Firecracker, no egress, hard quotas, billed separately), but that is a product of its
  own. Leave it out.
- **`read_file`, `write_file`, `list_dir` by path.** No browser equivalent, and meaningless
  server-side.
- **Database and mail connectors.** The real blocker. Raw TCP from a browser is impossible,
  so IMAP, SMTP, Postgres and SQL Server would have to run server-side. That means (a) the
  server holds customers' mail and database credentials, (b) it must be able to decrypt them
  during a request, so the vault key can no longer live in the person's keychain or behind a
  startup password, which is the whole point of `src-tauri/src/vault.rs`, and (c) it must be
  able to reach their database, which for most real databases sits in a private network it
  cannot route to. Hosted connectors are therefore a liability for the cases that work and
  useless for the common case. They belong on the local agent.
- **The browser view.** The web cannot be put in an iframe: most sites send
  `X-Frame-Options` or `frame-ancestors`. Proxying and rewriting is fragile, makes the server
  an open proxy, and invites terms-of-service and copyright trouble. The best available
  behaviour is an interstitial and then a real new tab, and telling the model the browser
  view does not exist on the web.
- **The OS keychain.** There is no client-side secret storage. Provider keys for the
  `administrator` and `power-user` roles have to be encrypted server-side, which means taking
  custody of API keys.
- **Local models.** Ollama and LM Studio on `localhost` are blocked from an HTTPS page by
  mixed content and CORS. They need the local agent, or a person willing to run a
  CORS-enabled endpoint.
- **Offline and local-library mode**, `--host-local`, `/import-all`, `/import-local-db`, and
  the `/security` startup password.
- **Desktop widgets, the tray, autostart, window state, extra OS windows, `vfile_open`,
  `/check-update`.**
- **MCP over stdio.** MCP servers over HTTP and SSE are fine.
- **The privacy scrubber changes meaning.** Pseudonymize and private currently mask *on the
  person's machine*, so the real values never leave it. Server-side the masking still happens
  before the provider sees anything, but the server sees it first. That has to be stated in
  the privacy notice, not inherited quietly.

## The security model on the web

### The domain split, first of all

The app server is `app.tinker.click` (`src-tauri/src/commands/public.rs`), and published,
attacker-controlled HTML is served at `tinker.click/<handle>/<name>`. Today that is tolerable
because the client is native and there is no cookie jar to attack. The moment the authoring
client is a page on `app.tinker.click`, a published page can set `document.cookie` with
`domain=.tinker.click` and have the API receive it (cookie tossing, session fixation), and
can read any parent-domain cookie that lacks a `__Host-` prefix.

**All user-generated content moves to a separate registrable domain — not a subdomain — with
a per-app subdomain under it.** Cookies on the app origin get the `__Host-` prefix, or the
session is an in-memory bearer token. This is cheap now and expensive later.

### Replacing the session token

Tauri injects its IPC object into iframes, so today every command needs a random token
fetched once at startup. In a browser the threat is different: the widget's origin is
network-reachable, so what protects the API is the origin split plus the absence of
credentials on the user-content origin, plus CSRF defence on the app origin. The same
guarantee, a different mechanism. It has to be designed, not translated.

### Approvals can be spoofed in a new way

An iframe cannot paint outside itself, but it can draw a convincing fake approval card inside
itself and train the habit of clicking *Always allow*. A page's own `requestFullscreen()`
works (it does on Android), which lets a widget paint the whole viewport, fake browser chrome
included. Two rules follow: fullscreen is refused while an approval is pending, and the real
dialog never appears inside the app's visual frame.

### Server-side `http_request` is SSRF

Internal services, the cloud metadata address, DNS rebinding, redirect chains into private
ranges — and the server becomes an open proxy reachable by anyone who can get a generated app
to call it. It needs IP deny-listing after DNS resolution and re-checked on every hop,
redirects refused or revalidated, size and time caps, and per-account rate limits.

### The CDN allowance becomes an exfiltration channel

The widget CSP allows `script-src` from jsdelivr, cdnjs, unpkg and esm.sh, and `style-src`
and `font-src` from those and Google Fonts. A generated app can put data in a script URL and
leak it with a GET, despite the "no network access" promise. On a single-user desktop that is
a small hole; hosted and multi-tenant it is both a data-exfiltration path and a supply-chain
path, since a compromised package runs inside every app that loads it. Consider mirroring a
pinned set of libraries on the user-content origin and dropping the CDN hosts, or at the very
least pinning with SRI.

### Popup CSP inheritance needs checking per engine

`src-tauri/src/popups.rs` relies on a blank popup inheriting the widget's origin, sandbox and
CSP. That inheritance is well defined for `about:blank` in current browsers but has been
inconsistent historically, and on a remote origin a popup that loses its CSP gets the network
back. Test it in each engine before relying on it.

### Blast radius and injection

Today a stolen session token gets the library. On the web it gets the library, a live
authoring session, and whatever the server-side tools can reach, with a model in the loop
that reads untrusted tool results. The system prompt already treats tool results as untrusted
data; keep that, and assume injection will try to drive the server-side tools.

### Abuse and cost

A public web client makes free model credit the main target: signup abuse and automated
prompt farms. Metering (`server/src/auth/metering.rs`), the roles and the invite-code design
are most of the answer already. Add per-address signup limits.

## The local agent

The desktop app (or a small headless daemon) pairs with the account and runs the tools a
browser cannot: files, shared folders, the shell, models on `localhost`, and the connectors.
Credentials and the vault key stay on the person's machine, which is a better security story
than hosted connectors could ever be, and it recovers the features the web version would
otherwise lose outright. The `Host` trait is already the right shape for this: the agent is a
fourth host, reached through the server.

## Phases

1. **Read, run, share.** Transport swap, a server `Host`, widget origins, cookie auth.
   Gallery, my apps, open, run, follow-up edits, publish. Guests for an anonymous demo. No
   local anything.
2. **Server-side tools.** `http_request` behind an egress proxy, stored files, tabular,
   design systems, speech through browser APIs.
3. **The local agent.** Files, folders, shell, local models and connectors come back, on the
   person's own machine.

## Where the work actually is

Not in the architecture. It is in the roughly 60 of the 271 commands that are genuinely local
(`speech`, `desktop_widgets`, `folders`, `browser`, `soundfonts`, `update`, `vault`,
`app_files`) and in the places the UI quietly assumes a desktop: file pickers, the menu bar,
window state, the save dialog behind `/save-app`, the file dialog behind `/open-app`. Each is
small, and there are many.

## Open decisions

- Which registrable domain user content gets, and whether published pages move to it too
  (they should).
- Whether the web client offers the model at all to the `administrator` and `power-user`
  roles, given that it means taking custody of their API keys, or whether those roles stay
  desktop-only.
- Whether a browser without the File System Access API (Safari, Firefox) is a supported
  client with fewer features, or unsupported.
- Whether the browser view is a new tab behind an interstitial, or simply absent from the web
  version's tool list.
- Whether the local agent is the desktop app itself or a separate small daemon, and how
  pairing works.
