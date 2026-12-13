# Design: the clarifier's key stays on the server

Status: packages A, B and D built (`server/src/clarifier_proxy.rs`, `server/src/auth/clarifier_usage.rs`);
C (the apps' `upstream` and privacy) not yet. Beyond §5, `tinker-cli clarifier-logins limits` and
`set-limit` show and change the two limits. Date: 2026-11-22. Follows `docs/CLARIFIER-DESIGN.md` (§9 already
names this as the way out) and copies the model proxy (`server/src/llm_proxy.rs`).

This document is written to be handed to building agents. Each work package in §8 can be given to
one agent with this file as its brief; §3 to §6 are the contract they share.

## 1. The problem

`GET /v1/clarifier-login` (`server/src/lib.rs`, `clarifier_login`) answers every signed-in person
who may use a model with `{endpoint, api_key, model}`, where `api_key` is the server's TypeSafe key,
unsealed (`Auth::clarifier_login_for`, `server/src/auth.rs`). The app then calls TypeSafe itself
(`tinker_core::clarify::ask`: `POST {endpoint}/v1/systemone`, `Authorization: Bearer {api_key}`).

So anyone with an account can read the key from memory or from the response and use the TypeSafe
account without limit, and switching a login off only takes effect at each person's next sign-in.

The model login had the same problem and solved it: `GET /v1/model-login` now answers with the
server's own address and the person's session token in place of the provider's address and key, and
`/v1/llm/...` forwards the calls. The clarifier gets the same treatment.

## 2. The design in one paragraph

`GET /v1/clarifier-login` keeps its shape but answers `endpoint = <this server>/v1/clarifier` and
`api_key = <the caller's session token>`. A new route, `POST /v1/clarifier/v1/systemone`, takes the
body the app already builds, checks the session, finds the person's clarifier login, puts the real
key on the request and forwards it to TypeSafe, and passes the answer back. Because the app builds
its URL as `{endpoint}/v1/systemone` and sends `api_key` as a bearer token, **no client changes are
needed and every app version already released stops receiving the key the moment the server is
updated.** The key must then be rotated, since the old one has been handed out.

```
before   app ── GET /v1/clarifier-login ──> server      (gets the TypeSafe key)
         app ── POST /v1/systemone, Bearer <TypeSafe key> ──> api.typesafe.ai

after    app ── GET /v1/clarifier-login ──> server      (gets server address + own session token)
         app ── POST /v1/clarifier/v1/systemone, Bearer <session> ──> server
                                   server ── POST /v1/systemone, Bearer <TypeSafe key> ──> api.typesafe.ai
```

### Goals

- The TypeSafe key never leaves the server.
- No change to the wire the apps speak, so old and new apps both work against the new server, and
  new apps work against an old server.
- Per-person limits and a count of use, which were impossible while people held the key.
- Switching a login off, or reassigning a person, takes effect on the next call.
- The clarifier stays optional and silent: every failure still ends in the coach's own rules.

### Not in scope

- The login an administrator sets up on their own device (`/classification-login`: desktop
  `src-tauri/src/clarifier.rs` `own`, iOS and Android `ownClarifier`). That key is typed by its
  owner and kept in their keychain; it is not handed out by the server and keeps calling its
  address directly.
- Charging Tinker credit for clarifier calls (at $0.042 per million input tokens it is not worth a
  ledger entry; §5 counts it instead).
- Building the Jev request on the server from `{request, lang}`. It would let the server refuse
  anything but our own questions, but it breaks released apps, ties the server to the app's coach
  catalog version, and the compose request depends on client state (tools, prompt parts, windows).
  Limits (§5) cover the abuse case instead.

## 3. Contract: `GET /v1/clarifier-login` (changed answer, same shape)

Same gating as today: `204` for a role that does not use a model, an unconfirmed address, no login,
or a login that is off. Otherwise:

```jsonc
200, Cache-Control: no-store
{
  "endpoint": "https://tinker.example/v1/clarifier",  // this server, as the caller reaches it
  "api_key":  "<the caller's own session token>",      // bearer(&headers), as model_login does
  "model":    "jev-latest",                            // the login's model, default CLARIFIER_MODEL
  "upstream": "https://api.typesafe.ai"                // new, optional: where the text really goes
}
```

- `endpoint` is built like `llm_proxy::proxy_address` (the server's public address, else
  `x-forwarded-proto` + `host`), with `/v1/clarifier` in place of `/v1/llm`. Share one helper.
- `upstream` is the login's endpoint (default `CLARIFIER_ENDPOINT`), without path or key. Old apps
  ignore it. New apps use it for the privacy decision (§7). Nothing else reads it.
- `Auth::clarifier_login_for` must stop unsealing the key for this route. Split it: one function
  that returns what the route needs (name, endpoint, model, on/off) with no key, and one for the
  proxy that also unseals. No struct that is `Serialize` may carry the unsealed key.

## 4. Contract: `POST /v1/clarifier/v1/systemone` (new)

Mounted with the routes behind `authorize` in `server/src/lib.rs` (bearer session, `AuthUser`
extension), handler in a new `server/src/clarifier_proxy.rs`. Body limit 512 KB
(`DefaultBodyLimit`): the largest body today is the automatic prompt's (`compose`), tens of KB.

Steps, in order:

1. **Who.** As the login route: role `uses_model()`, not `awaits_verification`, and a clarifier
   login that exists and is on, looked up per call (one `blocking` DB read) so off and reassign
   are immediate.
2. **Limits** (§5).
3. **Body.** Must be a JSON object with an object `state` and a non-empty object `questions`, at
   most 400 questions. Set `model` to the login's model whatever the body says (the app only knows
   the model from the login anyway). Forward nothing else from the caller: no headers, no query.
4. **Send.** `POST {login.endpoint}/v1/systemone` with the unsealed key as bearer, through one
   shared `reqwest::Client` (as `llm_proxy::http`, kept alive between calls so most calls skip the
   TLS handshake), connect timeout 2 s, whole-call timeout 3 s. No retry: the app's own deadline
   (600 ms typing, 1.2 s elsewhere) will have passed. When the app gives up and closes the
   connection, axum drops the handler and the upstream call with it; do not spawn the send.
5. **Answer.** Pass the upstream status and body through, except as the table says. Add
   `Cache-Control: no-store` and `x-tinker-upstream-ms: <n>` (time spent at TypeSafe, for telling
   our hop from theirs).
6. **Count** (§5), on a spawned blocking task so it never delays the answer.

The statuses matter because released apps already act on them (`clarify::failure` and `Breaker` in
`core/src/clarify.rs`). Errors the server makes itself use TypeSafe's shape, `{"detail": "..."}`,
which `clarify::failure` reads.

| Case | Status to the app | What the app does (unchanged code) | Server also |
|---|---|---|---|
| Upstream 200 | 200, body as is | uses the answer | counts tokens from `usage` |
| No or dead session | 401 (from `authorize`) | stops asking until next sign-in or start | |
| Guest, unconfirmed, no login, login off | 403 | stops asking until next sign-in or start, when the login route says 204 | |
| Over the person's limit | 429 + `Retry-After` | backs off 1, 5, 15 minutes | |
| Too many calls in flight, or login paused (below) | 529 | backs off 1, 5, 15 minutes | |
| Body not as step 3 asks, or too large | 400 / 413 | pauses 15 minutes and sends one error report (a bug in the app) | |
| Upstream 400, 413, 415, 422 | passed through | same | |
| Upstream 429, 529 | passed through | backs off | |
| **Upstream 401, 402, 403** (key refused, account cannot pay) | **502** | counts as a plain failure: three in a row pause 5 minutes, no report, recovers by itself once the key is fixed | pauses the login, one `report_server_error("clarifier", ...)` |
| Upstream 5xx, connection failed | 502 | plain failure | `report_server_error` (rate-limited as the model proxy's) |
| Upstream slower than 3 s | 504 | plain failure | |

Why upstream 401 to 403 must not pass through: the app would read it as its own account being
refused, stop until the next sign-in, and every app would file its own error report. It is the
server's key that is wrong, so the server reports it once and the apps just fall back.

**Pausing a login.** After an upstream 401, 402 or 403 the server stops calling TypeSafe with that
login for 10 minutes and answers 529 without a call; the pause ends early when the login's key,
address or model is changed. In memory, per login name, per process. This replaces what each app's
breaker did for the shared key.

**What is never logged or stored:** the request body, the answer, the key. Only counts (§5).

## 5. Limits and counting

New, because until now the server never saw these calls.

- **Per person, per minute:** 120 calls, an in-memory window per user id (the app asks once per
  300 ms pause in typing, plus up to four times per request sent). Over it: 429, `Retry-After` the
  seconds left in the window.
- **Per person, per day:** 3000 calls, read from the table below. Over it: 429, `Retry-After` until
  midnight UTC.
- **Whole server:** at most 64 upstream calls in flight (a `Semaphore`, `try_acquire`); full: 529.
- Both numbers are `server_settings` keys (`clarifier.per_minute`, `clarifier.per_day`), read
  through the existing settings getter, with those defaults when absent. `0` means no limit.

```sql
CREATE TABLE IF NOT EXISTS clarifier_usage (
    user_id      TEXT    NOT NULL,
    day          INTEGER NOT NULL,              -- days since the epoch, UTC
    login        TEXT    NOT NULL,              -- the clarifier login's name
    calls        INTEGER NOT NULL DEFAULT 0,    -- every call that reached step 4
    answered     INTEGER NOT NULL DEFAULT 0,    -- upstream 200
    input_tokens INTEGER NOT NULL DEFAULT 0,    -- from the answer's usage
    PRIMARY KEY (user_id, day, login)
);
```

One upsert per call. `tinker-cli clarifier-logins usage [--days N]` prints it per person and per
login (text and JSON, like the other `clarifier-logins` subcommands, never a key); `tinker-tui`'s
Class. Models tab can show the same later. Rows older than 90 days are deleted wherever the
server already prunes old rows.

## 6. Compatibility and rollout

| App | Server | Result |
|---|---|---|
| any released app | new | works through the proxy, never sees the key |
| new app | old | gets the real key and address as today, works |

Order of work:

1. Ship the server (§8, packages A and B). Nothing else is required for the key to stop leaving.
2. **Rotate every clarifier key** at TypeSafe and store the new one
   (`tinker-cli clarifier-logins edit <name> --api-key -`). Every key in use before step 1 has been
   handed to apps and must be treated as known. This is an operator step; put it in the release
   notes and in `SERVER-SETUP.md`.
3. Ship the app changes (package C) with the next ordinary release. They are refinements, not
   required for the fix.

Latency is the one thing to measure before step 1 is called done: the hop adds the app-to-server
round trip. From a signed-in desktop app, compare the `clarifier` events' `ms` in `/debug` before
and after, against the 600 ms typing deadline; `x-tinker-upstream-ms` says how much is TypeSafe.
If the fallback rate rises, raise the typing deadline in `core` rather than weaken the proxy.

## 7. What changes for the apps (small, and later)

- **Privacy.** `guards_endpoint` (desktop `src-tauri/src/privacy/mod.rs`) and the mobile
  `clarifier_guarded` logic decide whether to scrub text by `is_remote_url(endpoint)`. Through the
  proxy `endpoint` is the Tinker server, so a server on `localhost` (development) looks local while
  the text goes on to TypeSafe. Fix: carry `upstream` from the login into `clarify::Login` (an
  optional field), and have the privacy decision and the privacy log use `upstream` when present,
  else `endpoint`. Affects `core/src/clarify.rs` (`Login`, the `ON_SENT` hook's address,
  `Clarifier::endpoint`), `store/src/api.rs` (`ClarifierLogin`), `src-tauri/src/clarifier.rs`
  (`fetch`), `ffi/src/coach.rs` (`Clarifier::new` gains an optional upstream; regenerate the Swift
  and Kotlin bindings), `ios/Tinker/API.swift` + `AppModel.swift`, Android `LibraryApi.kt` +
  `AppModel.kt`. Released apps on a real server are unaffected: its address is remote either way.
- **Wording only.** Comments that say the app holds the key "in memory only" (`core/src/clarify.rs`
  header, `ffi/src/coach.rs`, `API.swift`, `LibraryApi.kt`, `src-tauri/src/clarifier.rs`) now
  describe a session token.
- Nothing else: `Clarifier`, the breaker, the remembered answer, the coach fallback, deadlines and
  the `/debug` trace stay as they are.

## 8. Work packages

Each is independent of the others once §3 to §5 are fixed, except that B needs A's routes.

**A. Server: proxy and login route** (`server/src/clarifier_proxy.rs` new, `server/src/lib.rs`,
`server/src/auth.rs`)
- §3 and §4 in full, the pause, the in-flight cap. Reuse `blocking`, `bearer`,
  `report_server_error`, and the address helper shared with `llm_proxy`.
- Tests (`server/tests/api.rs`, with a local stand-in for TypeSafe as
  `core/src/clarify.rs`'s `answer_once` does): the login route's body holds the session token and
  the server's address and never the stored key; a call through the proxy reaches the stand-in with
  the stored key and the login's model, and the answer comes back whole; each row of §4's table;
  a login switched off refuses the very next call; `a_registered_address_gets_no_keys_until_it_is_confirmed`
  also covers the proxy route (403).
- Done when: `cargo test -p tenkts-server` passes and
  `tinker_core::clarify::check` against `{server}/v1/clarifier` with a session token succeeds in a
  test (the proof that released apps work unchanged).

**B. Server: limits, counting, CLI** (`server/src/auth.rs` or a new `server/src/auth/clarifier_usage.rs`,
`server/src/tinker_cli.rs`)
- §5 in full: table, upsert, the two limits, the settings keys, `clarifier-logins usage`, pruning.
- Tests: the limits answer 429 with `Retry-After`; counts add up; the CLI's JSON shape.

**C. Apps: `upstream` and privacy** (files in §7)
- Done when: with a server on `localhost` and a database's privacy on, the request text is
  scrubbed before the clarifier is asked and the privacy log names TypeSafe's address; against an
  old server (no `upstream`) behaviour is as today. Build desktop, iOS and Android.

**D. Documents** (`docs/SERVER.md` "Prompt clarifier" and the line near 271 about keys,
`docs/CLARIFIER-DESIGN.md` §5 and §9, `SERVER-SETUP.md`, the next release notes)
- The key no longer reaches the app; the new route, limits and `usage` command; the rotation step;
  the Tinker server now relays first requests to TypeSafe (it sees them in passing and keeps
  nothing), which the privacy text should say.

## 9. Open questions

1. The limit defaults (120 a minute, 3000 a day) are estimates from how the apps ask. Check them
   against a week of `clarifier_usage` before treating a 429 as abuse.
2. Should the server refuse bodies that are not shaped like ours (for example, question ids outside
   the app's known set)? Left out: it would tie the server to each app version's catalog. Revisit
   only if `usage` shows a person using the proxy for something else.
3. Does TypeSafe allow many end users behind one server address without rate-limiting by IP? All
   calls now come from the server's address instead of each person's. Ask before step 1 of §6.
