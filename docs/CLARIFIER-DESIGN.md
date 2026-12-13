# Design: the clarifier (Jev in front of the prompt coach)

Status: phase 1 built for the server, `tinker-tui`, the desktop app, iOS and Android. Date: 2026-10-29.

**Where the build differs from this design** (the rest of the document is the original proposal):

- **Several logins, as first proposed, came after one for the whole server.** The `clarifier_logins`
  table has an on/off switch per login, and a person on a login that is off gets none. Manage them with
  `tinker-cli clarifier-logins`, or on the Class. Models tab of `tinker-tui`. See `docs/SERVER.md`,
  "Prompt clarifier".
- **Thresholds are constants** in `core/src/clarify.rs`, not tuning sent by the server.
- **Deadlines**: 600 ms while typing (after a 300 ms pause in typing, so Jev is not asked at every
  key), 1.2 s at the send gate. The last answer is remembered, so the send gate does not ask again for
  what the ✎ row just asked.
- **Shared logic**: asking, the breaker, the remembered answer and the fallback live in
  `tinker_core::clarify::Clarifier`, used by the desktop and, through `tinker-ffi`'s `Clarifier`
  object, by iOS and Android. The mobile coach stays synchronous: while the person types (after the
  same 300 ms pause) the app asks Jev, and the ✎ row and the send gate use its answer once it has one.
  A request sent before Jev has answered gets the coach's own rules.
- **Phase 1 only**: `generic` and `kind`; no facet questions yet.
- **The key stays on the server** (`docs/CLARIFIER-PROXY-DESIGN.md`): `GET /v1/clarifier-login`
  answers the server's own address (`/v1/clarifier`) and the person's session token in place of
  TypeSafe's address and key, and `POST /v1/clarifier/v1/systemone` (`server/src/clarifier_proxy.rs`)
  sends each call on with the key, limited and counted per person. §5 and §9 below describe the first
  build, which handed the key to the apps.
- **Added: picking the system prompt.** The same request asks a third question, `route` (a Choice:
  `chat`, `scholar`, `form`, `app`; under 0.5 confidence it counts as `app`). The conversation's first
  request gets the prompt it names: Chat (no tools), Scholar or OpenUI, which then stay as with
  `/scholar` and `/open-ui`, or the prompt in use. While it says Chat, each request asks again
  (`clarify::Routing`); once it says anything else, or cannot answer (1.2 s), the choice stays.
  Explicit `/scholar`, `/open-ui`, an OpenUI app on screen and `/stats` decide instead. The desktop
  does it in `agent/turn.rs` (`route`), iOS and Android in `tinker-ffi`'s `Conversation::route`.
- **Added: picking the tools by section.** The request also asks one Noul per tool section of the
  built-in prompts (`clarify::tool_sections`: each block whose comment names tools, one per set of
  tools, without Scholar's citations), described by its title and opening paragraph. On every request
  (but Chat and `/stats`; the first reuses the routing answer) the tools whose every section scored
  under 0.2 are not offered (`clarify::pick_tools`), except tools the conversation already called;
  the manual prompt mode then leaves out the sections about tools none of which is offered
  (`guide::whole_parts_offered`). The design system's text is read before, so it is sent either way.
- **Added: which saved apps fit.** When the scores leave a fresh request unsure (one match in 0.5–0.8,
  or only 0.2–0.5), a separate request asks one Noul per candidate, at most six (`clarify::fits_body`,
  `library::decide`); from 0.5 it fits. It replaces the check that asked the main model. Without an answer
  (1.2 s), the one uncertain match is offered as a choice and loose overlaps count as no match.
- **Added: the automatic prompt.** The automatic prompt mode (the first row of `/prompt-select-system`,
  off by default) no longer picks sections by the `when` words of their comments (the former matching
  patterns, removed; old comments are still stripped). Instead `compose::compose` sends Jev a request
  of its own for every request but `/stats`, and nothing routes first (no Chat, Scholar or OpenUI
  pick): one Noul per part of every prompt but Chat, whichever is the default, without the usual prompt's sections for the other screen (`compose::pool_of`; its
  title and opening paragraph) and per tool (its name and description,
  `render_ui`, `set_citations` and `render_openui` included), with the conversation's earlier requests
  and the tools it used. A part or tool under 0.3 is left out; the text before the first heading
  always goes, and so do tools already used or asked for with `/scholar` or `/open-ui` and their
  parts; a part marked `tools` needs one of its tools offered, `screen: windows` more than one window,
  and a part inside one left out goes with it. Without an answer (1.2 s) the request gets Compact
  (Multiple windows with several on screen) and every tool but Scholar's and OpenUI's. The manual mode keeps routing and `pick_tools`.
- **Added: a login on the computer.** On the desktop, an administrator can use Model > Classification
  Login… (`/classification-login`), a card opening on Jev's address and model with every field editable.
  It works without a server, so a local library can have a clarifier too (open question 2 below). The
  key is in the OS keychain (or `TENKTS_CLARIFIER_KEY`) and the rest in `config.toml`. For whoever may change
  the model it wins over the server's (`AppState::clarifier_in_use`); `/classification-logout` forgets it and
  the server's applies again. Connecting asks one small question first, and nothing is saved if it fails;
  the stored key is not sent to a changed address unless typed again. Another provider must answer
  `POST {address}/v1/systemone` as Jev does: there is no adapter for chat models. §5's "Invisible" holds
  for everyone else. iOS, Android and `tinker-tui` do not have it.
- **Decisions in `/debug`**: `routing`, `tools`, `compose` (each part and tool, kept or not, Jev's
  chance and why) and `coach` events, besides each Jev query.
- Not done yet: the `tinker-eval` mode (§8) and logging which path answered in the turn record (it goes
  to the `/debug` feed only).

The model is **Jev**, TypeSafe's first "System One" model
([announcement](https://typesafe.ai/blog/introducing-system-one-models-and-jev),
[docs](https://docs.typesafe.ai)). Jev does not write text: it takes a `state` and a set of typed
questions and returns typed answers with calibrated probabilities, in 70–500 ms, for $0.042 per
million input tokens (output free). That is exactly the shape of the decision we need before a request
is sent.

## 1. Goal

Before a first request is sent, decide two things the prompt coach decides today with hand-written rules:

1. **Is the request too generic?** ("a tracker", "something for my shop") If so, expand it with a few
   questions before the main model builds anything.
2. **Is it ambiguous?** ("a tracker" may mean habits, expenses, workouts or parcels.) If so, ask which
   one first, then ask that kind's questions.

The clarifier **does not replace** the coach. It is an optional first opinion. Whenever it is missing,
slow, failing, or out of credit, the app behaves exactly as it does today.

## 2. What exists today (and is kept)

| Piece | Where | What it decides |
|---|---|---|
| Coach rules | `core/coach/rules.toml` (37 rules, 76 questions), `core/coach/<lang>.toml` | per kind of app: questions, choices, the sentence each choice adds |
| Matching | `core/src/coach.rs` `suggest()` | "generic" = at most `max_words` words **and** a pattern matches; "which kind" = the highest-scoring pattern |
| Composing | `core/src/coach.rs` `compose()` | the request plus the picked choices' sentences |
| Desktop command | `src-tauri/src/commands/coach.rs` `coach_match`, `coach_compose` | |
| UI | `ui/js/composer/coach.js` (✎ suggestion or the Ask-before-sending gate), `ios/Tinker/Coach.swift`, `android/.../Coach.kt` | |
| Server credentials pattern | `GET /v1/model-login` → `ModelLogin` (`store/src/api.rs`), kept only in `AppState::model_login`, fetched in `AppState::new`, `auth::signed_in`, `public.rs`, cleared in `sign_out` | |
| Prompt sets | `eval/short-prompts.txt`, `eval/vague-prompts.txt` | |

The coach's two weak spots are exactly the two decisions above: *generic* is a word count, and *which
kind* is pattern matching, so a request that matches no pattern ("something for my shop") or several
("a tracker") is handled badly or not at all. Jev replaces those two decisions, and also tells which of
the kind's questions the request already answers. The questions, their translations, `compose()` and
every UI stay as they are.

## 3. The key idea: Jev picks ids, the coach supplies the words

Jev answers with option ids. The client turns them into an ordinary `coach::Suggestion` built from the
existing rule catalog, so:

- the questions come in every interface language for free (they are the coach's translated texts);
- `coach_compose`, `coach.js`, `Coach.swift` and `Coach.kt` do not change;
- the fallback is trivially the same type: `coach::suggest(request, lang)`.

**Ambiguity is a question too.** When Jev splits its probability between two or more kinds, the client
builds one combined suggestion:

```
question "meaning"      single choice   one option per candidate rule ("Habits", "Expenses", "Workouts")
                                        each option adds the rule's short definition sentence
question "habit.kind"   after = ["meaning.habit"]     (that rule's questions, ids prefixed)
question "budget.kind"  after = ["meaning.budget"]
...
```

The coach's `after` mechanism already hides a question until a choice it depends on is picked, so the
strip first asks *which one*, then that kind's questions. Nothing in the UI needs to know.

New catalog texts this needs, per rule: `definition` (English, sent to Jev as the option's description,
in `en.toml` only) and, in every language, `meaning` (the option label) and `meaning.adds` (the sentence),
plus one shared text for "What do you mean?". The existing `every_interface_language_is_translated` test
enforces them.

## 4. The Jev request

`POST https://api.typesafe.ai/v1/systemone`, `Authorization: Bearer <key>`, `"model": "jev-latest"`
(the server can pin a version, e.g. `jev-1.13.0`). One request per first request, built from the
catalog with the **fan-out** pattern the TypeSafe docs recommend: every question we might need goes in
the same request, they are answered in parallel against the same state, and our code ignores the ones
that turn out not to apply. Adding questions "usually has little effect on response time".

```jsonc
{
  "model": "jev-latest",
  "state": {
    "request": "a tracker",                 // what the person typed, any language
    "language": "en",                       // the interface language
    "situation": "The first request to an assistant that builds a small app from it."
  },
  "questions": {
    // 1. Too generic?
    "generic": { "type": "noul",
      "instructions": "Does the request leave out what the app should do, so that a builder would have to guess?",
      "criteria": { "true": "Only names a kind of app, or is vague about what it is for",
                    "false": "Says what it does and the details that matter, or is not a request for an app" } },

    // 2. Which kind? One option per coach rule, plus two way out.
    "kind": { "type": "choice",
      "instructions": "Which kind of app is the person asking for?",
      "criteria": {
        "timer":   "A timer, countdown, stopwatch or Pomodoro clock",
        "habit":   "Tracking daily habits or streaks",
        "budget":  "Tracking money: expenses, income, a budget",
        // ... all 37 rules, from en.toml `definition`
        "app":     "An app, but nothing says what kind",
        "none":    "Not a request for an app (a question, chat, a web page to open)" } },

    // 3. Facets, speculative: does the request already answer each coach question?
    //    A single-choice question becomes a Choice with its options plus "unsaid".
    "timer.kind":  { "type": "choice", "instructions": "Which kind of timer does the request ask for?",
                     "criteria": { "pomodoro": "...", "countdown": "...", "stopwatch": "...",
                                   "unsaid": "The request does not say" } },
    //    A multi-choice question becomes one Noul per option.
    "timer.extras.big": { "type": "noul", "instructions": "Does the request ask for large, easy-to-read digits?" }
    // ... every question of every rule
  }
}
```

The facet texts come from the English catalog (`<q>.<o>.adds` describes each option already), so
nothing new is written by hand for them. 76 questions plus their options is a few thousand input tokens:
well under a tenth of a cent per request. If the fan-out ever proves slow, the fallback is to send only
`generic`, `kind` and the facets of the coach's own top-3 pattern matches.

The response (per the docs): `answers.<id>` with `choice`, `probabilities` (summing to 1) and
`confidence` (0–1, from how spread the probabilities are) for a Choice, and `noul` (0–1, no confidence)
for a Noul; plus `model` (the exact version) and `usage`.

### Client decision rule

Thresholds come from the server with the credentials (§5), so they can be tuned without a release.

```
generic.noul < T_generic                 -> no suggestion: the request is fine as it is
kind.choice == "none"                    -> no suggestion
candidates = kind options with p >= P_min, at most N_max, excluding "none"
  kind.confidence >= C_kind, or 1 cand.  -> that rule's suggestion
  else 2+ candidates                     -> the combined "meaning" suggestion (§3)
  "app" only                             -> the coach's general "app" rule
then for each question of the rule(s) shown:
  facet choice != "unsaid" with confidence >= C_facet  -> that choice starts picked (Choice::chosen)
  multi option noul >= T_facet                         -> that choice starts picked
```

Starting values: `T_generic 0.6`, `P_min 0.15`, `N_max 4`, `C_kind 0.7`, `C_facet 0.8`, `T_facet 0.8`,
checked against the eval sets (§8). This is the docs' *confidence routing* pattern: the answer tells us
what, the confidence tells us whether to act on it alone or to ask.

Unknown ids in an answer (Jev should never produce one, being typed, but a catalog version skew could)
are dropped; if nothing usable is left, fall back.

## 5. Credentials: from the server, invisible to the person

Mirrors the model login, so it inherits its lifecycle and its tests.

**Server** (`server/src/auth.rs`, `server/src/lib.rs`, `server/src/tinker_cli.rs`)

```sql
CREATE TABLE IF NOT EXISTS clarifier_logins (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL UNIQUE,
    endpoint   TEXT NOT NULL DEFAULT 'https://api.typesafe.ai',
    api_key    TEXT NOT NULL DEFAULT '',      -- sealed (enc1:) like model_logins.api_key
    model      TEXT NOT NULL DEFAULT 'jev-latest',
    tuning     TEXT NOT NULL DEFAULT '{}',    -- JSON: thresholds and deadlines (§4, §6)
    enabled    INTEGER NOT NULL DEFAULT 1,    -- the administrator's off switch (e.g. credit ran out)
    is_default INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);
-- users.clarifier_login_id INTEGER, NULL = the default, as with model_login_id
```

- `GET /v1/clarifier-login` (signed in): `200 {endpoint, api_key, model, tuning}`, or `404` when there is
  none, it is disabled, or the person's role should not have one. An older server answers 404 too, which
  is the fallback.
- Admin CLI: `clarifier-login add|update|remove|default|assign|enable|disable|test`, same shape as the
  model login commands. `test` calls TypeSafe's list-models endpoint with the key, so a dead key or empty
  account is noticed by the administrator, not by users.
- A separate endpoint rather than a field on `/v1/model-login`: someone who uses their own model provider
  (`own_login`) still gets the clarifier, and the two can be switched off independently.

**Client**

- `store/src/api.rs`: `ClarifierLogin` (with a `Debug` that never prints the key) and
  `ApiStore::clarifier_login()`, a copy of `model_login()`.
- `src-tauri/src/state.rs`: `AppState::clarifier: Clarifier`, holding `Mutex<Option<ClarifierLogin>>`
  plus the breaker state (§6). Filled wherever `model_login` is filled (`AppState::new`, `auth::signed_in`,
  `public.rs`), emptied in `sign_out`. **Memory only**: never in `config.toml`, the keychain or the library.
- iOS `AppModel.swift` / Android: fetched next to `modelLogin()` and kept in memory the same way.

**Invisible**: no slash command, no setting, nothing in `/status` or the Status card. It shows only in the
`/debug` trace (which path answered, timings, Jev's version, never the key) and in error reports.
`/coach off` still turns the whole thing off, because the clarifier only ever feeds the coach.

## 6. Fallback: when Jev is not used

Jev is tried first and the coach answers whenever it does not. Every failure is silent to the person.

| Situation | Detected by | Behaviour |
|---|---|---|
| No credentials (local library, signed out, older server, none assigned, disabled by admin) | `clarifier_login` is `None` | coach only |
| Too slow | per-call deadline from `tuning`: 600 ms while typing (✎), 1000 ms at the send gate (ask mode) | coach for this request |
| `429` rate limit, `529` overloaded | status | coach; breaker open 1 minute, then 5, then 15 (no retries: a retry would miss the deadline anyway) |
| Network error, `5xx`, unparseable answer | the call | coach; 3 in a row open the breaker for 5 minutes |
| `400`, `413`, `422` | status | coach; one error report (`kind = "clarifier"`): our request is wrong, a code bug |
| **Key revoked, subscription ended, out of credit** | `401`, `402`, `403` | coach; breaker open until the next sign-in or app start (credentials are refetched then), plus one error report so the administrator learns |
| Answer with only unknown ids | client mapping | coach for this request |

TypeSafe documents `401` (missing or invalid key), `429` and `529`, but not what an account out of credit
returns. The table treats `402`/`403` as account problems in case they appear, and a `429` that keeps
coming back for over 15 minutes is reported to the administrator as a probable quota problem. To confirm
with TypeSafe before shipping (open question 1).

The coach runs **in parallel**: `coach::suggest` is instant, so it is computed alongside the call and used
the moment Jev misses its deadline. The person never waits longer than today plus the deadline, and in
the ✎ mode not at all (the ✎ row can appear from the coach and be upgraded if Jev answers before it is
opened). Jev's quoted 70–500 ms was measured from the US West Coast; the deadlines are set from our own
measurements from where our users are (§8).

## 7. Where the code goes

```
core/src/clarify.rs          (new, shared with iOS/Android through ffi)
  ClarifierLogin, Tuning                  from the server
  fn request(request, lang) -> serde_json::Value        the Jev body, built from the coach catalog
  JevAnswer                               answers: Choice {choice, probabilities, confidence} | Noul {noul}
  fn to_suggestion(answer, request, lang, tuning) -> Option<Option<coach::Suggestion>>
        Some(None)  = the request is fine (or not for an app): no questions
        Some(Some)  = its questions (one rule, or the combined "meaning" suggestion), facets pre-picked
        None        = unusable answer: fall back
  async fn ask(http, login, body, deadline) -> Result<JevAnswer, ClarifyError>   (behind the llm feature)
  ClarifyError::{Timeout, Network, RateLimited, Account, Rejected, Bad}

core/src/coach.rs            the rule catalog read by clarify.rs (rules, English definitions, option
                             descriptions), suggest_rule(id, request, lang), and
                             combine(rules, request, lang) for the "meaning" suggestion

src-tauri/src/commands/coach.rs
  coach_match: race clarify::ask against the deadline; on any miss return coach::suggest
  (signature unchanged, so coach.js is unchanged)

ffi/src/coach.rs             clarify_match(login, request, lang, deadline_ms) for Swift/Kotlin,
                             falling back inside, so the mobile apps make one call as they do now
```

There is no Rust SDK, but the API is one endpoint with three small types; they are written by hand
against `https://api.typesafe.ai/openapi.json`, with a test that parses the docs' example response.
`roles.rs` already lists `coach_match` among the model commands, so nobody gains a new command.

`request()` is pure and deterministic, so the body for a given catalog is the same every time; a test
snapshots it, and every rule and option in `rules.toml` must appear in it with a non-empty description.

## 8. Measuring it

- `eval/`: add a `clarify` mode to `tinker-eval` that runs `eval/vague-prompts.txt` plus a new labelled
  set (`eval/clarify-gold.toml`: request, language, generic yes/no, acceptable rules, facets already
  answered) through both paths and reports precision and recall of *generic*, top-1 and top-k kind
  accuracy, ambiguity detection, facet accuracy, and latency percentiles from here. The gold set covers
  every interface language, since Jev's multilingual quality is not documented. Phase 1 ships only if Jev
  beats the coach on the gold set and its p95 is under the deadline.
- Check the gold set against TypeSafe's published list of known weak spots for the pinned version
  (`docs.typesafe.ai/model-jaggedness/`).
- In use: log per first request which path answered (`jev`, `coach`, `fallback:<reason>`), Jev's version,
  and whether the person picked or changed any choice, in the turn record, so `/stats` can show it to
  administrators. Tuning then moves thresholds on the server.

## 9. Privacy and security

- First requests go to one more third party (TypeSafe). The terms and privacy policy that cover the model
  provider must name it before it is switched on; a server without a clarifier login sends nothing new.
- ~~The key is in the app's memory, as the model login's is.~~ Built since: the server proxies
  `/v1/systemone` with its own key and per-user limits, and `off` takes effect on the next call
  (`docs/CLARIFIER-PROXY-DESIGN.md`). The first requests now pass through the Tinker server on their way
  to TypeSafe; it keeps nothing of them.
- The request text and interface language are sent, with no account details. When the scores leave a fresh
  request unsure, so are the titles and original requests of up to six candidate apps (clipped to 400
  characters each), never an app's page. The terms and privacy policy must cover this too.

## 10. Phases

1. **Generic, kind and ambiguity.** Server table, endpoint, CLI; client fetch and breaker; `core::clarify`
   with `generic` and `kind` only, mapped onto existing rules with the "meaning" question; eval mode.
   No UI change.
2. **Facets.** Add the fan-out facet questions: pre-pick what the request already says, and skip
   questions it fully answers.
3. **Beyond the catalog.** Requests that fit no rule: the server publishes extra rules (same TOML format,
   per language) that are added to the `kind` choice and merged into the coach catalog in memory. Still no
   generated text reaches the person.

## Open questions

1. What does TypeSafe return when an account runs out of credit or the subscription ends, and is there a
   balance endpoint the server could watch? (Not in the docs as of 2026-10-29.) Jev is in early access
   with a waitlist: what are the rate limits and the uptime commitment?
2. Should someone on a local library (no server) ever get it? Settled: yes, with their own key, through
   `/classification-login`.
3. Should Jev also judge follow-ups ("make it better"), or only first requests as the coach does? As
   designed, first requests only; follow-ups would be a separate set of questions.
