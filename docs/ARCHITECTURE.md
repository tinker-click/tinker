# Architecture

```
┌──────────────────────── Tauri window (webview) ────────────────────────┐
│ ui/  host page  (app.js, js/)                                          │
│   composer · slash commands · overlays · approval dialogs              │
│   ┌──────────── sandboxed <iframe src="widget://…"> ────────────┐      │
│   │ model-generated HTML + injected runtime (window.tinker)     │      │
│   └──────────── postMessage ▲▼ ─────────────────────────────────┘      │
│                    invoke (with session token) ▲▼ events               │
└────────────────────────────────────────────────────────────────────────┘
                     Rust (src-tauri)
   commands/ ─► agent/ ─► core: agent loop ─► llm/ (Anthropic | OpenAI-compatible, SSE)
                  │
                  ├─► tools/ (render_ui, read/write/list, http, shell)
                  ├─► approval.rs (ask the UI, wait for the decision)
                  └─► widgets.rs (store HTML, serve widget:// with CSP)
```

## Source layout

The larger areas are folders with one file per feature. Each file starts with a comment saying what it holds; `mod.rs` re-exports, so paths such as `tools::SysOp` and `agent::split_ui` keep working.

**`src-tauri/src/commands/`**: Tauri commands invoked by the host page.

| File | Holds |
|---|---|
| `mod.rs` | `get_session_token`, `get_status` (the status report) |
| `auth.rs` | signing in to a model provider and to a TenKts library server |
| `settings.rs` | preferences from `/settings` and the slash commands, the system prompt |
| `chat.rs` | File > Ask a question: questions to the model, answered in text under the Chat prompt and kept in the library |
| `coach.rs` | the prompt coach: the questions the composer offers |
| `prompt_test.rs` | Model > Test…: one request under the manual and the automatic prompt, compared (the comparison and the report are `tinker_core::prompt_test`) |
| `turns.rs` | `send_message` (with the text of attached documents), stopping, tasks, answers from the page (approvals, library choices, `widget_call`) |
| `app_window.rs` | full screen, the debug window, the prompts window, app mode, quitting |
| `folders.rs` | shared folders |
| `themes.rs`, `design_systems.rs` | custom themes and design systems, kept in the library |
| `soundfonts.rs`, `speech.rs` | the Soundfonts and Speech cards: listing, downloading, choosing |
| `samples.rs` | the first-run tour's sample apps |
| `desktop_widgets.rs` | App > Export to desktop widget: adding and keeping them (see `desktop_widgets.rs` below) |
| `vfiles.rs` | stored files (`/files`); `extract_text`, the text of a document or text file dropped on the message box (`tinker_core::documents`) |
| `vault.rs` | security (vault) |
| `connectors.rs` | connectors |
| `browser.rs` | browser view |
| `library.rs` | saved apps: listing, cache, suggestions, deleting with undo, restore, purge |
| `app_files.rs` | saving, exporting, importing and opening apps, answers and libraries |
| `public.rs` | public apps on a server: making an app public, `/discover`, ratings |
| `inbox.rs` | sending the app on screen to someone on the same server (Share > Send to…) and the inbox of apps sent to you (Share > View Inbox); a sent app is kept on the server (`server/src/auth/inbox.rs`) and joins your library only when you accept it |
| `groups.rs` | Groups: one call to the server's `/v1/groups…` and `/v1/blocks…` (`group_call`, nothing else reachable through it), putting the app on screen in a group's gallery, and copying an app of a gallery into your library to open it |
| `publish.rs` | publishing the app on screen as a web page at `tinker.click/<handle>/<name>` (the Publish button): handle, page name, unpublish, and a check for the parts of `window.tinker` that do not work on the web. The site's wrapper puts the Tinker tile in the page's corner unless the server's `badge` capability is off (`"badge": false` in `GET /v1/site/<handle>/<name>`) |
| (`tinker_core::shared`) | the `tinker-shared` block a published page declares its shared data in (collections: who writes, who reads, limits), read by the server when the page is published and by the Publish dialog |
| (`tinker_core::publish`) | the pictures a published page carries (checking them by their bytes, stripping metadata from JPEG, PNG, GIF and WebP, writing them into the page as one JSON block) and the page's name and title, shared with the iOS and Android apps; it was `commands/publish_files.rs` |
| `versions.rs` | app versions |
| `update.rs` | `check_update`: whether the server announces a newer version of the app; `install_update`: install it in place |
| `layouts.rs` | closing, resizing, moving and splitting windows; saved layouts |

**`core/`** (`tinker-core`): the engine shared with the iOS and Android apps. It has no UI and no storage. Without its default `llm` feature it is only the parts the store and server need (`fuzzy`, `library` decisions, `prompt`, `provider`). The features `documents`, `tabular`, `soundfonts` and `speech` (which needs cmake for whisper.cpp) are on for the desktop and the mobile apps; `voices` only for the desktop.

| File | Holds |
|---|---|
| `provider.rs` | `ProviderId`, `Wire`: the model providers and the API each one speaks |
| `llm/` | the streaming clients (Anthropic, OpenAI-compatible, Responses) |
| `tools.rs` | the tool definitions sent to the model, tool labels, `truncate`, `extract_html` |
| `library_tools.rs` | the app library as tools (`apps_*`) |
| `like_app.rs` | `/like-app`: a request that builds on a saved app's page |
| `screen.rs`, `layouts.rs` | the window tree and `split_ui` (see "Window tree and layouts"); saved layouts |
| `folders.rs` | shared folders: the rules and file operations |
| `theme.rs`, `design.rs` | checking `create_theme` calls (`theme_spec`); design systems |
| `documents.rs`, `tabular.rs` | the text of a dropped document; CSV and Excel files as SQLite databases |
| `soundfonts.rs`, `speech.rs`, `voices.rs` | the SoundFont catalog and built-in font; Whisper speech to text; Kokoro and Piper text to speech (`docs/speech-protocol.md`) |
| `shared.rs` | shared page data: the `tinker-shared` block (see "Shared page data") |
| `blocks.rs` | the prompts as parts: the blocks (`core/prompts/blocks/<id>.md`, embedded by `core/build.rs`), the recipes that join them into the built-in prompts (`core/prompts/recipes.toml`), and `split`, which turns a whole prompt's text back into parts |
| `guide.rs` | picking a prompt's parts for a request: each part kept or left out whole by the marker comment under its heading (`tools`, `mode: auto`, `screen: windows`; `whole_parts` in the manual mode), or one by one (`pick_each`, for `compose`); a prompt that is only text is picked the same way, one part per section |
| `compose.rs` | the automatic prompt mode: no prompt is picked: the prompt clarifier (Jev) is asked about each part of every prompt (`pool_of`, whichever prompt is the default) and each tool (one Noul each), and the request gets only those it needs (`compose`, `body`), the decisions going to the `/debug` feed's `compose` event; `render_ui` and the How to respond part always go, whatever it answers; without an answer, Compact (or Multiple windows, with several on screen) and every tool but Scholar's and OpenUI's |
| `prompt.rs` | the built-in guides (built from `core/prompts/blocks/` by `blocks.rs`), the language and theme sections, `compose`, and `ask_system` for apps' own questions |
| `prompts.rs` | the system prompt library in `prompts/`: built-in and own prompts, parts, migrating older files |
| `markers.rs` | markers in a prompt's text (`<now/>`, `<window_count/>`, …), replaced with the current value on each request |
| `agent.rs` | the loop (`MAX_STEPS`): stream, run tool calls through a `Host`, repeat; seeding a reopened screen; the error context |
| `appfile.rs` | saved-app `.html` files: the app with its title and request in a first-line comment |
| `publish.rs` | what publishing an app as a web page needs besides the server: the page name from the title (`slugify`), the pictures a page carries (checked by their bytes, cleaned of metadata, written into the page as one JSON block) and the page's size limits; the desktop's Publish card and the iOS Share menu both use it |
| `mcp.rs` | Model Context Protocol servers as connectors: a server's tools as assistant tools (`parse_tool`, `tool_name`), how a call's answer is read (`call_result`), and `HttpClient`, the protocol over streamable HTTP (JSON or event-stream answers, `Mcp-Session-Id`, a session the server ended is started again) and, for servers that refuse a POST of `initialize` with 400, 404 or 405 and open an event stream on a GET, the older HTTP+SSE transport (answers on the stream, messages POSTed to the address it names on the same server). The desktop's stdio client (`src-tauri/src/connectors/mcp/client.rs`) uses the first three; the iOS app, which cannot start programs, uses `HttpClient` |
| `fuzzy.rs` | scoring a request against saved apps (the store re-exports it) |
| `coach.rs` | the prompt coach: rules in `core/coach/` whose questions add sentences to a short first request (`suggest`, `compose`), a rule's questions by id (`suggest_rule`), and "What do you mean?" over several rules (`combine`) |
| `clarify.rs` | the prompt clarifier: asking TypeSafe's Jev whether a first request is too vague and which coach rule it is (`body`, `ask`), what its answer means (`suggestion`; `route`, the system prompt a request gets, and `Routing`, how long a conversation keeps asking; `tool_sections` and `pick_tools`, the tools a request is offered), the `Breaker` that stops asking after failures, and `Clarifier`, which the apps keep while signed in (falling back to the coach). The desktop gets it in `src-tauri/src/clarifier.rs`, iOS and Android through `tinker-ffi`'s `Clarifier`; the login comes from the server (`GET /v1/clarifier-login`) |
| `openui.rs` | OpenUI apps (`render_openui`): the openui-lang program kept in an HTML page (`wrap`, `extract`), patches, and reading a call's arguments while they stream (`partial`) for the preview page (`stream_page`; `Preview` in `src-tauri/src/agent/turn.rs` sends it the program so far as `agent://openui`). The renderer (served once as `widget://…/_openui.js`, inline in saved pages) and the OpenUI prompt's block are built from `tools/openui/` (`node build.mjs`); the outputs (`src-tauri/src/openui_renderer.js`, `core/prompts/blocks/openui.md`) are committed |
| `library.rs` | whether a request opens a saved app (`decide`, `decide_strict`), new app or new version (`save_action`), `clean_title` |
| `web.rs` | turning what someone typed into an address (`normalize`), and web requests (`HttpRequest`: parsing, limits, base64) |
| `image_fit.rs` (feature `images`) | pictures the model fetches from the web, scaled down and re-encoded as a JPEG to fit the size set in Settings (10 to 150 KB) before they enter its context; the desktop's turn and the mobile apps' `web_request_for_model` use it (it was `src-tauri/src/tools/image_fit.rs`) |
| `trace.rs` | `Tracer`: where requests, raw events and errors are reported (the desktop forwards to `/debug` and error reports) |
| `prompt_test.rs`, `prompt_test.html` | the prompt test (Model > Test…, `/prompt-test`): a `Side` per prompt, the one model call each gets (`call`) and the report page (`report`), shared by the desktop and the mobile apps |
| `connectors/` (feature `connectors`) | the `Connector` trait and its fields and tools, and the built-in connectors that need no app state: `sql.rs`, `sqlite.rs` (its folders set by each app, `set_folders`), `postgres.rs`, `sqlserver.rs`, `email/` and `plugin/` (`discover` takes the folders to look in). The desktop adds its registry, settings and the app library (`src-tauri/src/connectors`); iOS and Android reach them through `ffi/src/connectors.rs` |
| `privacy/` (feature `connectors`) | what the model sees of databases: the detectors, classification, masking, placeholders (`tokens.rs`), the scrubber and the log, and `Session`, which holds them for an app with the vault's seal and open passed in |
| `vault.rs` (feature `connectors`) | the vault's cryptography: sealing and opening a secret, a password's key (Argon2id) with the salt and check value the library keeps; where the key lives is each app's (the desktop's `src-tauri/src/vault.rs`, `ffi/src/vault.rs`) |

**`ffi/`** (`tinker-ffi`): `tinker-core` for the iOS and Android apps through UniFFI (`Conversation`, `listModels`, `ask`, a `TurnListener` in Swift or Kotlin). `scripts/build-ios-core.sh` builds it and generates the Swift bindings; the Android Gradle build does the same with `cargo-ndk` and generates the Kotlin ones.

**`src-tauri/src/tools/`**: tools for the model and (through the bridge) for widgets.

| File | Holds |
|---|---|
| `mod.rs` | path helpers, re-exports (tool names and specs come from `tinker_core::tools`) |
| `sysop.rs` | `SysOp`, parsed from a tool call, and its approval wording |
| `args.rs` | parsing shared tool arguments (`window`, …) |
| `exec/mod.rs` | what each `SysOp` does once allowed, by area |
| `exec/fs.rs` | files and folders anywhere on the computer |
| `exec/http.rs` | web requests |
| `exec/run.rs` | running a shell command |
| `exec/folders.rs` | the user's shared folders |
| `exec/vfiles.rs` | stored files |
| `exec/databases.rs` | `database_exists` |
| `exec/invites.rs` | invite codes on the server (`invites_*`, `tinker.invites`), for an administrator only |
| `exec/pptx.rs`, `exec/pptx_prelude.js` | `create_presentation`: PptxGenJS in an embedded JavaScript engine |

**`src-tauri/src/agent/`**: the desktop around the shared loop.

| File | Holds |
|---|---|
| `mod.rs` | `Conversation`, `Turn`, `emit` |
| `turn.rs` | one model turn: the library lookup, then `tinker_core::agent::run` with `DesktopHost` (approvals, `execute_tool`, saving, statistics) |
| `windows.rs` | placing and splitting windows (`split_ui`, `apps_open`, `/w`, resizing, closing) |
| `like.rs` | `/like-app`: the saved apps a request names, found in the library |
| `library.rs` | running the library lookup and saving against the store (the decisions are `tinker_core::library`), `show_screen` |
| `widget.rs` | calls from a running widget (`widget_op`) |

**`src-tauri/src/connectors/`**: integrations the model and apps can use.

| File | Holds |
|---|---|
| `mod.rs` | the `Connector` trait, the registry (`all`, `reload_plugins`), settings values, `call` |
| `settings.rs` | the `/connectors` settings pages: showing, saving, clearing, testing, approving |
| `email/` | `config.rs` (settings, connecting), `tls.rs` (STARTTLS), `imap_tools.rs` (folders, list, search, read, flags), `smtp.rs` (sending) |
| `mcp/` | Model Context Protocol servers run as programs: `manifest.rs` (`mcp.toml`), `client.rs` (the stdio client) |
| `plugin/` | `manifest.rs` (`connector.toml` as written), `model.rs` (a compiled plugin), `compile.rs` (checking a manifest), `request.rs` (running a tool's request), `connector.rs` (a plugin as a `Connector`), `discover.rs` (finding plugin folders) |
| `sql.rs`, `sqlite.rs`, `postgres.rs`, `sqlserver.rs` | the database connectors and what they share |
| `apps.rs` | the app library itself (apps, HTML, versions) |

**`src-tauri/src/`**: the rest of the desktop backend, one file per concern.

| File | Holds |
|---|---|
| `lib.rs`, `main.rs` | startup, the command list, `--host-local` / `--host-api` |
| `state.rs`, `config.rs`, `secrets.rs`, `vault.rs` | app state and the store it picks; `config.toml`; the OS keychain; sealing saved passwords |
| `roles.rs` | what each role may call from the app |
| `approval.rs`, `widgets.rs`, `widget_runtime.*`, `widget_kit.*`, `openui_renderer.js` | permission prompts; the `widget://` scheme and its CSP; what is injected into apps |
| `browser.rs`, `popups.rs`, `desktop_widgets.rs`, `prompts_window.rs`, `winstate.rs` | the browser view; `window.open` windows; apps in small windows of their own; the window inside the main one with an app's prompts; the main window's place |
| `pdf.rs` | printing a page to a PDF or PNG (`/export-to-pdf`, `export_pdf`, `export_png`) |
| `files.rs`, `folders.rs`, `databases.rs`, `tabular.rs` | stored files; shared folders; databases made from CSV and Excel files |
| `midi.rs`, `speech.rs`, `soundfonts.rs` | the native side of MIDI, speech and SoundFonts |
| `clarifier.rs`, `prompt.rs` | the prompt clarifier's login; the Environment section of the prompt |
| `debug.rs`, `report.rs` | the `/debug` feed; error reports |

**`store/src/sqlite/`**: the local SQLite library (`SqliteStore`).

| File | Holds |
|---|---|
| `mod.rs` | `SqliteStore`, opening the file |
| `schema.rs` | the schema and upgrading older files |
| `transfer.rs` | export, import, merging another library in |
| `settings.rs` | allowed hosts, shared folders, meta values |
| `vfiles.rs` | stored files |
| `connectors.rs` | connector settings and secrets, plugin approvals, resealing |
| `apps.rs` | prompts and apps: logging, saving, editing, windows, the list |
| `search.rs` | finding saved apps for a request, earlier prompts |
| `sharing.rs` | public apps and gallery pictures |
| `versions.rs` | recording, listing, comparing and restoring versions |
| `trash.rs` | deleting apps and versions, restoring, purging |
| `turns.rs` | turn records and `/stats` |

**`ui/app.js` and `ui/js/`**: the host page. `app.js` only boots it and imports every module.

| File | Holds |
|---|---|
| `core/api.js` | `invoke`, `listen`, the session token, `call` |
| `core/dom.js` | the page's fixed elements |
| `core/i18n.js` | `L` and translating backend labels |
| `core/util.js` | escaping, a little Markdown, host names, relative times |
| `core/wire.js` | the model's streamed events, whichever wire they came over (for `/debug` and the chatter box) |
| `stage/layout.js` | idle or docked, busy, caption and answer, full screen |
| `stage/tasks.js` | tasks: in front or parked in the rail |
| `stage/browser.js` | the native browser view |
| `stage/choices.js` | library choices |
| `stage/chatter.js` | the chatter box: what the model is saying, under the busy spinner |
| `stage/replies.js` | the model's reply after it changed an open app: a one-line note floating over the app's bottom, which fades into a badge on the menu button that opens the earlier replies |
| `widgets/frames.js` | the sandboxed iframes apps run in |
| `widgets/bridge.js` | the bridge between widgets and the backend |
| `widgets/windows.js` | opening and closing windows, relaying peer messages |
| `widgets/split.js`, `widgets/resize.js` | split screen and its dividers |
| `widgets/autofix.js` | sending a widget's errors back to the model |
| `widgets/midi.js` | MIDI calls and events for a frame |
| `widgets/shared-draft.js` | `tinker.shared` for an app not published yet |
| `widgets/zoom.js` | zooming the windows on the stage |
| `composer/input.js` | the message box: typing, the slash menu, sending |
| `composer/menu.js`, `shortcuts.js`, `suggest.js` | the command menu, keyboard shortcuts, suggestions and history |
| `composer/attachments.js`, `drop.js`, `image.js`, `fileicon.js` | files dropped on the message box |
| `composer/coach.js`, `ds-ask.js` | the prompt coach; the design system question |
| `commands/registry.js` | the slash command list, its sections, `/help` |
| `commands/*.js` | the slash commands by area (`account`, `settings`, `my-apps`, `connectors`, …) |
| `agent.js` | sending a request and the events streamed back |
| `overlays.js` | pickers, forms, information cards, approval dialogs |
| `menu.js` | the window's menu bar |
| `share.js` | sharing and rating the app on screen, its gallery picture |
| `publish.js` | publishing the app on screen as a web page |
| `inbox-watch.js` | checking the inbox every few minutes (apps, invitations to groups and requests to join yours) |
| `commands/groups.js` | the Groups menu: My groups, a group's card (members, chat, gallery), New group and inviting, Join a group, Share this app with a group, Invitations and requests (also in the Inbox), Blocked people |
| `data/group-chat.js` | a group's chat, drawn from this account's data host (`mountChat`) |
| `intro.js`, `intro-orb.js`, `onboarding.js`, `tutorial.js` | the animation on the first start, then (if chosen) the first-run tour (`/welcome`) and its Tutorial chip |
| `desktop-widget.js` | one app in a desktop widget's window (`desktop-widget.html`) |
| `prompts-window.js` | the prompts of the app on screen, in the window inside the main one (`prompts-window.html`) |
| `feedback.js`, `errors.js` | Send feedback; uncaught page errors |
| `status.js` | the backend's status, the language, the meta line |
| `update.js` | asking people to update when the server announces a newer version and installing it, `/check-update` |
| `theme-sync.js`, `custom-themes.js` | pushing the theme to widgets and describing it to the model; custom themes kept with the account |

**`ui/css/`**: the host page's styles, loaded by `index.html` in this order: `base` (tokens), `layout`, `tasks`, `windows`, `orb`, `rail`, `browser`, `choices`, `dock`, `replies`, `menus`, `cards`, `signin`, `card-parts`, `card-lists`, `card-forms`, `explorer`, `gallery`, `ratings`, `publish`, `groups`, `onboarding`, `intro`, `coach`, `feedback`, `layouts`, `chat`, `motion`.

**`ui/fonts/`**: Anton and Geist, used by the intro, each with its licence (SIL Open Font License).

**`ui/brand/`**: `tinker-mark.svg`, and `launch-ceremony.html`, the Tinker OS launch ceremony: a looping full-screen animation in the tinker.click look, with its fonts embedded so the file plays on its own. The app does not load it.

**`ui/locales/<code>/`**: one folder per language or form of address (`de-formal`, `es-formal`, `nl-formal`, `pt-informal`, as well as `fr-ca` and `pt-br`), one file per area: `core.js` (the language's name, the window chrome), `messages.js` (activity labels, messages, errors), `account.js`, `settings.js`, `library.js`, `data.js` (`/folders`, `/files`, `/connectors`), `publish.js`, `help.js`, `groups.js` (the Groups menu, its cards and the server's refusals about groups). `en/` is the reference.

**Where new things go**

- A new Tauri command goes in the matching `commands/` module and is registered in `lib.rs` (grouped by module).
- A new model tool needs its spec in `core/src/tools.rs`, its parsing and approval wording in `tools/sysop.rs`, and its work in `tools/exec/`.
- A new slash command goes in a `ui/js/commands/` module and is listed in `commands/registry.js`.
- A new string goes in the matching area file under every `ui/locales/<code>/` folder (`en/` is the reference).
- The `ui/css/` files load in order from `index.html` and must stay in that order.

## A turn

1. The user presses Enter. The host page animates the composer to the bottom (FLIP, `ui/js/stage/layout.js`) and calls `send_message` (`ui/js/agent.js`).
2. `agent::run_turn` appends the message to the conversation and streams a model response. Text deltas, "thinking" and tool starts are emitted as `agent://…` events, so the UI shows progress live.
3. Tool calls run in order:
   - `render_ui` stores the HTML under a fresh id and emits `agent://render`. The UI loads `widget://<id>` in a new iframe and cross-fades it in.
   - System tools (`read_file`, `write_file`, `list_dir`, `http_request`, `run_command`; of the stored-file tools, those "Stored files" below says ask) emit `approval://request` and wait for the user's decision before running. The shared-folder tools (`list_folders`, `folder_list`, `folder_search`, `folder_read`, `folder_write`; folders are stored in the database `folders` table, seeded with Pictures and Documents and edited with `/folders`) run without a prompt but are confined to those folders and never overwrite; `folder_delete` always asks.
4. Results are appended, and the loop repeats until the model ends its turn (at most 30 steps by default; each provider can set its own limit in `/model-login`). `agent://done` carries the final short caption.

Esc aborts the task. On the next turn, `Conversation::repair` closes any tool calls left without results, so the history stays valid.

## Split screen (`split_ui`)

A screen holds up to 100 windows as a tree of splits (`core/src/screen.rs`; its rules are under "Window tree and layouts" below). Window 0 is the app (`render_ui`); windows 1, 2, … are the extra ones, numbered one after another, and closing one moves the later ones up a number. While a screen is still a plain grid, new windows fill rows of `columns` (4 by default, the `window_columns` setting, 1–20; stamped on a screen when it opens its first extra window and saved with it).

`split_ui` (`agent::split_ui`) opens or replaces window `window` (default 1) with `html`, places a window with `beside` + `side`, or closes one window (`close` + `window`) or all of them (`close` alone). The assistant's `apps_open` (`agent::open_app`) and a widget's `tinker.connector("apps", "open", {id, window})` (`agent::widget_op`) put a library app in window 0 or an extra window through the same `put_window`. Every change emits `agent://split` with `index`, `id`, `title` and the full layout (`columns`, `tree`, `pending`), or the layout alone, or `close` (a number, or `"all"`). The page keeps the extra iframes (`t.extras`, class `extra`) in the same `.frame-wrap` as the main one and places each from `t.tree` (`layoutSplit`). A `render_ui` replaces only window 0; opening a saved app, a fresh conversation or `/clear` closes the extra windows.

**Saved with the app, not tracked.** `Conversation::windows` mirrors the screen. The extra windows live in `app_windows` (`app_id`, `idx`, `title`, `html`) with `{columns, tree}` in `apps.layout` (older grids, `{columns, widths, heights}`, load as the equivalent tree). `Cache::set_windows` rewrites them when they change and records nothing else: no version, no change of the app's date, and restoring a version, `/app-delete` and undo leave them alone. Only window 0 has `app_versions`. Opening a saved app emits one `agent://split` per window right after `agent://render` and seeds the history with matching `split_ui` calls. `/app-export-to-html`, `/save-app` and `/app-save` save only window 0.

**`/w` and `/ws`.** `/w` (or `/window`) anywhere in a prompt is stripped by `submit` (like `/r`) and sent as `inWindow`. While an app is on screen, the library lookup then runs in full (no strict mid-conversation match, and the conversation is not reset), and a matching app opens in the window after the selected one, replacing what it shows, or in a new window when that is past the last or `/w below 1` and the like placed it (`target_window` in `agent/turn.rs`, `agent::open_in_window`), instead of replacing window 0. The window is saved with the app and the history gets a matching `split_ui` call. `/ws` also sets `shell`: the shell alone opens the window, so the prompt is not logged or kept (`record_prompt` is skipped unless nothing matched), the history and the app's saved windows are not touched (`Window::shell`, `Windows::persisted`), and only the opened app's own "last used" is updated. With nothing on screen, no match, or the library off, the prompt is handled as usual. Extra windows close with the ✕ on them or `/close-window [n]` (`agent::close_window`: the window leaves the screen and what is saved).

**Peer bridge.** Frames can't reach each other, so `tinker.peer` goes through the host: a widget posts `{__tenkts: "peer", payload, to}`, `relayPeer` (`ui/js/widgets/windows.js`) finds the sender among the task's frames and forwards the opaque payload, with the sender's number as `from`, to window `to` or to every other window, holding up to 200 messages per frame until its runtime has sent `ready`. The host also sends `peer-state` (`index`, `count`, `role`, `open`) whenever a window loads or the layout changes. `widget_runtime.js` builds `send` / `on` and request/response (`request` / `handle`, with ids, a target and a timeout; replies go back to the requester) on top of that and keeps incoming messages until the page registers a handler. Payloads never pass through Rust, and each window has its own `widget://` page and the same approvals as any other widget.

## Tasks (multitask mode)

`AppState` keeps a map of `Task`s (`state.rs`), each with its own `Conversation`, running turn and provider session id. The host page picks the task ids and passes `task` to every conversation command (`send_message`, `cancel`, `new_conversation`, `close_task`, `widget_call`, the save/open commands). Every `agent://…` event carries `task`, so a parked task keeps streaming into its own view. Approvals, library choices and "Allow for session" grants are scoped to the task that asked; stopping a task only cancels its own dialogs.

In the page, each task has its own view (answer + iframe). Moving an iframe in the DOM reloads it, so all views stay in `#tasks` and are placed with a transform: the front one over `#stage`, parked ones scaled down over their slot in `#rail`. The single native browser view belongs to one task at a time; it is hidden while that task is parked and reopened when it comes back. `/mode` (`Config::multitask`, on by default) shows the rail; with it off the app behaves as a single task.

## App library (`store/src/sqlite/`)

SQLite (bundled, with FTS5) in the OS data directory, or in `$TENKTS_HOME`:

**Storage.** The library (apps, versions, prompts, statistics, files, connector settings, vault metadata) sits behind the `Store` trait in the `tenkts-store` crate (`store/`, no UI dependencies). `SqliteStore` is the SQLite file above, written once against `db.rs`, a small value/row shim over rusqlite; it needs no network and is used only when the person picks local mode or passes `--host-local`. `ApiStore`, the default, keeps the library on a `tenkts-server` instead (`server/`, Axum; the server itself stores into the same `SqliteStore`). Choose with `[storage] mode = "local" | "api"` and `api_url` in `config.toml`, or per run with `--host-local` / `--host-api`; with a server the app asks the person to sign in when it is needed (`/tinker-login`, `/tinker-logout`; the local library never asks) and keeps the session token in the OS keychain (or `TENKTS_API_TOKEN`). The server (`server/src/auth.rs`) keeps everything in one file, `tinker.sqlite`, where each library row carries its owner, so one person's apps are never visible to another. The sign-in card takes an email and password (Argon2id, throttled per address); that address is unverified until its owner opens the link the server mails (or an administrator vouches for it), so such accounts are admitted by the exact address in the allow list only and get no model login before then, and an OAuth sign-in with the same (verified) address takes the account over, removing the password and ending its sessions. The server is also the OAuth client for Google, GitHub and Apple, which the desktop, iOS and Android apps offer on the same card: the app finds out the sign-in finished by polling, and the server's confirmation page shows a code that must match the one in the app. There is no fallback from the API to the local file, so apps never end up split between two stores. One method list in `store/src/store.rs` generates the trait, the SQLite forwarding and the HTTP client; `api::dispatch` is the server end (`POST /v1/rpc/<method>`, JSON arguments), and `api::testing::conformance` runs the same checks against both. Secrets are sealed by the app (vault) before they reach the store, so the server only ever holds ciphertext. `/import-local-db` adds another TenKts SQLite file to the library (a local library moves to a server this way); `/export-all` works with both stores, `/import-all` (replace everything) is local only. Setup of the server: `docs/SERVER.md`.

- `prompts`: every user message, linked to the app it produced or reopened (`from_cache`).
- `apps`: generated HTML with its title and the request chain that produced it ("timer → add a stopwatch"), plus provider and model.
- `turns`: one row per request that reached the agent: provider, model, effort, source (model or library), outcome (`ok`, `error`, `refused`, `cancelled`), wall-clock time, the part of it spent waiting for the user (approvals, choices), library lookup time, time to first token, model calls, tool calls, renders, app size and token counts (input, output, cache read, cache write). `agent::TurnLog` fills the record and writes it when dropped, so a turn stopped with Esc is still logged. `llm::Usage` is parsed from each wire format; OpenAI-style counts are normalised so `input` excludes cached tokens. Turns survive deleting apps.

`/stats` calls `send_message` with `stats: true`. The backend aggregates `turns` (`Cache::stats`: medians and p90s, per-model speed, per-day and per-hour activity, slowest builds, cache hit ratio, time saved by reopening) into JSON, appends it with a brief to the turn and asks the model to render the dashboard and an analysis. The numbers are the person's own requests (`scope: "own"`, the turns of their owner). On a server, an administrator's `stats` call is answered from every owner's turns together instead (`SqliteStore::system_stats`, `scope: "system"`): the same report plus how many people made requests, without anyone's prompt text or app titles. A stats turn is not logged, not saved as an app and not counted in the statistics.

The lookup always runs (unless the request asks to skip the cache). On the first message of a conversation it uses the full rules below. Later messages are normally refinements of the app on screen, so they only count as a new request when **every** meaningful word matches a saved app's title or original request (`fuzzy::covers`; earlier refinements in the chain are ignored). For example, "tic tac toe" counts as new, "tic tac toe with a bigger board" does not. No model or clarifier is asked mid-conversation. A new request mid-conversation starts a fresh conversation (`agent://fresh`). `fuzzy::app_score` compares the request with each app's title, original request and request chain, and takes the best of two scores:

- **Words:** an F-score of how many meaningful words of each side appear in the other. Stopwords such as "I want to play" and "please" are dropped. Words match when they are equal, one starts with the other and the shorter has 4 or more characters ("timer"/"timers"), or are within a small edit distance ("tik"/"tic").
- **Characters:** 0.9 × the Dice coefficient of character trigrams on the joined words, so "tictactoe" matches "tic tac toe".

Then (`agent::search_library`):

| Scores | Action |
|---|---|
| exactly one ≥ 0.8, no others ≥ 0.5 | open it directly |
| several ≥ 0.5 | `agent://choose`: the UI shows buttons plus "Create a new one"; the turn waits on `resolve_choice` |
| one in 0.5–0.8 | `Clarifier::fitting` (within 1.2 s): one fits → open, none → build; no clarifier or no answer → choose |
| only 0.2–0.5 | `Clarifier::fitting` on the best six: one fits → open, several → choose, none → build; no clarifier or no answer → build |
| nothing ≥ 0.2 | build |

The prompt clarifier is the only model asked about saved apps; the model that builds them never is.

Opening a saved app seeds the history with a synthetic `render_ui` call and result, so follow-ups refine it normally. Esc while the choices are showing cancels the turn.

A render while an app is on screen is always a refinement: it updates that row and adds a version, and the app keeps its name whatever title the model gave the render (only `/rename` changes the name). A new app is made from one on screen only by `/app-duplicate`. A render with no app on screen inserts a new app (`tinker_core::library::save_action`).

## App versions (`store/src/sqlite/versions.rs`, `store/src/diff.rs`)

`apps` always holds the app as it stands, and it is the only table the library searches or reopens, so older versions are never offered for a new prompt. `app_versions` keeps one row per saved state: version number, kind (`created`, `refined`, `edited`, `restored`, `migrated`), the request behind it, the whole request chain, title, HTML with size and SHA-256, lines added and removed against the previous version, provider, model and time. `Cache::insert_app` and `update_app` record a version themselves, so every save path is covered; a save that changes neither HTML nor title adds nothing. Deleting an app deletes its versions.

`/app-versions` (`app_versions`, `app_version_diff`, `app_version_restore`) works on the app on screen. The diff is a line diff computed in Rust (`store/src/diff.rs`, with three lines of context). Making an older version current copies its HTML, title and request chain back into `apps` and records that as a new `restored` version, so history only grows, then reopens the app as a fresh conversation. `/app-undo` and `/app-redo` (also Edit > Undo, Redo; `app_step`) instead move to the neighbouring version without recording anything: `step_version` copies that version into `apps` and remembers it in the `rev.<app id>` meta entry, which tells apart versions with identical content.

`/app-delete` is a soft delete: `apps.deleted_at` and `app_versions.deleted_at` mark what was deleted, and every library query skips marked rows. It marks the current version (the newest unmarked one) deleted; if an older version is left, its content is copied into `apps` and shown, otherwise the app itself is marked. Version numbers are never reused. Undo (`restore_deleted`) clears the marks, and makes the version current again only if it is newer than the current one. `/purge-deleted-apps` lists marked apps and versions, and restores them or deletes them for good (`purge`, `purge_all`; only marked rows can be purged). `/my-apps` still deletes immediately, after its confirmation click.

Databases from before versioning have no rows. Run `python tools/migrate_app_versions.py [library.sqlite] [--dry-run]` once with TenKts closed; it backs the file up and gives every app a version 1. It is not part of the app.

## Stored files (`files.rs`, `store/src/sqlite/vfiles.rs`)

Virtual files live in the library database, not on disk: `vfiles` holds the metadata (name, mime, size, SHA-256, description, tags, source, original path and modification time, created / updated / last opened, open count) and `vfile_data` the bytes, so listing and searching never load contents. The tools are `vfile_save`, `vfile_list`, `vfile_info`, `vfile_read`, `vfile_open`, `vfile_export` and `vfile_delete`, also reachable from apps as `tinker.files.*`. Files up to 25 MB; saving the same name and content twice returns the existing row. Files are kept in folders: `vfolders` (id, `parent_id`, name; a folder's contents go with it) and `vfiles.folder_id` (`NULL` is the root, where every file stored before schema version 20 stays). `vfile_save` takes a `folder` path (created when missing), and `vfile_list`, `vfile_info`, `vfile_read` and `vfile_save` show each file's `folder`; the path helpers are in `tenkts_store::files` (`split_path`, `place`, `folder_paths`, `with_folder`), shared with the iOS and Android apps.

Saving from content, listing, reading and info run without a prompt; importing from a disk path, opening, exporting and deleting ask (the dialog names the file). Opening writes a read-only copy to `<temp>/tenkts-files/<id>/` and hands it to the system's default app (`explorer.exe`, `open` or `xdg-open`), so any program that opens files can show it; edits are not saved back. Programs and scripts (`.exe`, `.bat`, `.ps1`, ...) are never launched, only exported. Exporting never overwrites. The tables are part of `library.sqlite`, so `/export-all` carries them along. `/files` (`cmdFiles` in `ui/js/commands/files.js`, `vfiles_*` / `vfile_*_ui` commands) is the user's own view of the same table: search, add files from disk, open, save as, edit name / description / tags, and delete. These are the user's actions, so they don't go through approvals.

## Long lists

No screen asks for a whole list just to show part of it, and nothing that serves many people walks over every account per request. Each paged call below falls back on an older server, which only has whole lists: the client makes the page itself (`PublicQuery::page_of`, `AppsQuery::page_of`, `VFileQuery::page_of`, and their mobile equivalents). `Health.public_pages` tells the desktop whether the public lists have pages; for library calls, an unknown method is the sign.

**The gallery (`server/src/gallery.rs`).** All the libraries are in one SQLite file, so the server reads the public apps with one query across owners (`SqliteStore::public_listing`, which is not part of `Store` and so not reachable over RPC) and keeps them in memory, with the ratings. The list is read again in full at most once a minute. A change made through this server marks its owner (`GALLERY_CALLS` in `rpc`, ratings, merge), and the next reader re-reads only that owner's apps, so it shows at once. What the process cannot see (`tinker-cli` disabling or renaming an account, another process on the same file) waits for the full read. What a viewer gets is worked out per request (`Viewer`): anonymous visitors only see `anon_readable` apps, and a request whose owner keeps it private is blanked and never searched. Public themes and design systems are kept the same way (`Gallery::shared`, one query over `meta` through `SqliteStore::meta_of_everyone`).

**Public apps.** `GET /v1/public/apps` with `limit` answers a `PublicPage` (`apps`, `next`, `total`, `all`, `mine`, `designs`); without it, the whole list as before, for the apps that do not ask for pages yet. `GET /v1/public/apps/<owner>/<id>/info` is one app without its HTML, for the rating bar and the versions and prompts windows. Discover asks for 40 at a time as you scroll and leaves filters and sort to the server; the composer panel asks for 4 and suggestions for 20 once typing pauses.

**Pictures.** `app_thumbs.rev` (schema version 24) is a fingerprint kept with each picture, so listing reads no images. Desktop windows fetch only the pictures near the view that are missing or out of date, and the copies kept in `localStorage` (`thumbCache`) are capped at 200, dropping the older half when even those do not fit. Mobile compares `app_thumb_revs` with its kept fingerprints and fetches what changed, or everything at once when more than 20 did.

**My Apps and stored files.** On the desktop, `apps_page` and `vfile_page` page, filter and sort in SQL (`unicode_lower` for case, since SQLite's `lower` only knows ASCII). `apps_page` searches every request of an app but answers only the first (`app_briefs` likewise, for Recent apps, suggestions and the export picker). Select All and Shift-click in the explorer cover the files loaded so far. The mobile file lists use `vfile_page` too. The mobile app list stays complete, because it is the offline copy and renaming sends the request chain back: `app_revs` gives one fingerprint per app, and only the changed ones are fetched with `apps_by_ids`, so opening one app costs one row.

**Themes, design systems, inbox.** With `?brief=true`, the public lists leave out logos and guides, and `/v1/public/themes/<id>` and `/v1/public/design-systems/<id>` have one in full. A theme carries `logo_rev`, so the desktop fetches only the logo of the theme in use, and again only when it changes. The inbox check every few minutes asks with `?pictures=false`, and the inbox screen fetches each row's picture from `/v1/inbox/<id>/thumb` as it comes into view.

## Shared page data (`tinker.shared`, `tinker_core::shared`, `ui/js/data/`)

A published page can take answers from its visitors, and the owner sees them in the original app: one app, two views. The app declares its collections in a `tinker-shared` JSON block (`write`: owner, visitors or members; `read`: public, private or members, private meaning everyone sees which keys are taken but only the owner and the sender see what is in them; `perVisitor`, `max`). `tinker.shared` in the runtime (`role`, `info`, `list`, `watch`, `claim`, `add`, `remove`, `put`, `clear`) keeps the last `shared_list` answer and its `seq`; watchers poll with `since`, and an unchanged page answers `{seq, unchanged}` only. An app that is not published, or shares nothing yet, gets `{unpublished, app, collections}` from `shared_call` (`commands/publish.rs`) and the bridge answers from a draft in localStorage (`widgets/shared-draft.js`, role `unpublished`), keyed by the app's lasting id (`app-uid:<id>` in meta, a random id made when first needed; library ids repeat across libraries and accounts). The Publish dialog lists the collections, sets the access code and whether answers are taken (shown again from the space when publishing again), and asks on unpublishing whether the data goes too (otherwise it is kept 30 days). The prompt block `shared-page-data` (triggered by words such as booking, sign-up, poll) tells the model about it, with one line in the bridge block. The iOS and Android apps answer `tinker.shared` the same way, with a draft kept on the device (`SharedData`).

**On GUN** (`docs/GUN-SHARED-DATA-DESIGN.md`). The data lives in a [GUN](https://gun.eco/docs/) graph, which needs a super node on the server (`TENKTS_GUN_*`, `gun_relay` and `gun_arbiter` in `/v1/health`): one space per app, `~<owner pub>/apps/<app uid>/…`, signed by the owner's key. The same calls reach it (`shared_list`, `shared_op`), but the bridge answers them in the host page, from its own copy: `shared_call` returns `{gun: {owner, uid}}` for such an app (`published-gun:<slug>` in meta, or `gun-space:<id>` for an app whose data someone shared with you; a published page this library does not know the space of is asked of the server, `GET /v1/site/me`), and `ui/js/data/desktop.js` runs the data host (`ui/js/data/gun-host.js`) with this account's key pair, made in the host page and kept in the keychain (`gun-pair:<server>:<account>`, `commands/gun.rs`); the server registers its public halves and keeps the whole pair sealed with its secret (`gun_keys`), so every device of the account signs as the same owner (`GET /v1/gun/pair`). Apps never see the network or the keys. The rules every participant applies (keys that end in their writer's pub, limits, epochs for `clear`, claims) are in `ui/js/data/shared-rules.js`, shared with the super node (`gun-node/`), a GUN relay with radisk that keeps every pinned space, refuses writes that break those rules, and decides claims with its own key. Visitors write with a certificate the owner signs; private records are sealed between their writer and the owner, `members` collections with a group key, and a page with an access code under a page key the code unwraps. Publishing pins the space (`server/src/auth/gun.rs`, the super node's control API) before the Publish dialog writes the rules into it. Share > Send to… can share the data too: the receiver becomes a member, and the inbox item carries `gun` (`<owner>/<uid>`) so the accepted copy uses the sender's space. GUN's browser files are pinned in `ui/vendor/gun/` (`scripts/vendor-gun.sh`, from `gun-node/package.json`). The iOS and Android apps run the same data host in a web view they never show (`DataHost.swift`, `DataHost.kt`), loading `ui/js/data/datahost.html` with the data host as one classic script (`ui/vendor/gun/tinker-data-host.js`, `scripts/bundle-data-host.mjs`), and answer `tinker.shared` from it for apps on GUN, as the desktop does.

## Groups (`server/src/auth/groups.rs`, `ui/js/commands/groups.js`)

People on one server make groups of each other (`docs/GROUPS-DESIGN.md`). The server keeps them (`user_groups`, `group_members`, `group_invites`, `group_requests`, `group_apps`, `user_blocks`; routes in `server/src/groups.rs`); the desktop reaches them through one Tauri command (`group_call`), and the phones through their own clients (`Groups.kt`, `GroupsAPI.swift`).

- **Invitations** are kept by address, so one to someone without an account waits for an account with that confirmed address; the server emails such people in the inviter's name (`server/src/group_mail.rs`, 12 languages), and an invited address passes a server's allow list. **Requests to join** name the group and its owner's address, and are answered the same whether such a group exists or not. **Blocking** is silent and one way, and also drops apps sent with Send to….
- **The gallery** keeps only references (group, owner, app id): each app is read from its owner's library when listed, and leaves when it is deleted there or its owner leaves the group. Opening one copies it into your library, as the public gallery does.
- **The chat** is a GUN space of the group's owner (`<owner pub>/group-<id>`) whose `messages` only members read and write, sealed with the group key. The owner's app may be closed when people join or leave, so the server keeps the space's members in step through the super node (`POST /group`, signed with the owner's pair it keeps; `Auth::sync_group_chat`), after each change, when someone's key is registered, and every ten minutes for what failed. The desktop draws it from its data host (`ui/js/data/group-chat.js`); the phones from theirs, natively.

## Connectors (`connectors/`, `vault.rs`)

A connector links TenKts to an outside service. It is one file that implements the `Connector` trait (`tinker_core::connectors`, shared with the iOS and Android apps) and is listed in `connectors::all()` (`src-tauri/src/connectors`; the mobile apps' list is in `ffi/src/connectors.rs`):

- `fields()`: the configuration it needs (`Text`, `Number`, `Password`, `Select`, `Bool`; required or not; default; help text). `/connectors` draws the settings form from this list, so a new connector needs no UI code.
- `tools()`: the operations it offers, named `<id>_<verb>` (`email_list_messages`, …), each with a JSON schema and an `Access` level: `Read` and `Change` ask once per session, `Send` (anything that reaches other people) asks every time and shows the full content. A connector can waive the question where nothing is at risk (`needs_no_approval`): the app library for everything it offers, SQLite for attached databases and for reads of the ones made from files.
- `test()`, `call()`, `describe()`: the connection test behind **Save and test**, the implementation, and the text of the permission dialog.

Storage is two tables, `connectors` (id, enabled) and `connector_values` (connector, key, value, secret). Values of `Password` fields are stored sealed. The model and generated apps never see a value: `connectors::runtime` reads and decrypts the settings inside the Rust process when a tool runs.

A connector is **ready** when it is saved, enabled and all required fields are filled. Only ready connectors contribute tools (`tools::specs` + `connectors::specs`) and a line in the system prompt's Environment section; for a connector that is not ready the prompt tells the model to send the user to `/connectors` instead of asking for credentials. Apps reach connectors through `tinker.connector(id, tool, args)` and `tinker.connectors()` (`widget_runtime.js`), which become the `connector` / `list_connectors` bridge methods and then an ordinary `SysOp::Connector`, so approvals work as for every other system operation.

**Email** (`connectors/email/`) uses the `imap` crate (blocking, run on a blocking thread, one short-lived connection per call) over rustls, with STARTTLS done by hand, and `lettre` for SMTP. It lists folders and messages, searches, reads (plain-text body, attachment list), flags, and sends. A read also returns the HTML part cleaned with `ammonia` (scripts, frames, forms and handlers removed; web pictures dropped and counted; pictures sent inside the message embedded as `data:` URLs); apps must show it only in a script-free sandboxed iframe. "Accept untrusted certificates" exists for local mail bridges with self-signed certificates; unencrypted connections are only accepted for localhost.

**App library** (`connectors/apps.rs`) lets an app (a source editor, an IDE) read the generated apps and save edits. It has no SQL tool on purpose: `library.sqlite` also holds the sealed connector secrets, so the tools (`apps_list`, `apps_get`, `apps_versions`, `apps_diff`, `apps_open`, `apps_save`, `apps_create`, `apps_restore`) go through `Cache` methods that only touch `apps` and `app_versions`. Saves and restores are recorded as new versions (kind `edited` / `restored`), nothing can be deleted, and the connector's Access setting ("Read and write", the default, or "Read only") turns the three write tools off. It needs the app state, so the `Connector` trait has `call_local`, which defaults to `call`. A save never replaces a page already on screen. From a widget, `apps_open` with a `window` of 1 or more puts the app in that window and leaves the caller alone (`agent::widget_op`). Otherwise it only checks that the app exists, and the page then shows it (`showLibraryApp` in `ui/js/commands/layouts.js`, via the same path as `/library`): in a new task when multitasking is on, otherwise in place of the caller.

**Vault.** Secrets are sealed with XChaCha20-Poly1305; the associated data is `<connector>/<field>`, so a value copied to another field does not decrypt. The 256-bit key comes from one of two places, chosen with `/security`:

| Mode | Key | Startup |
|---|---|---|
| Keychain (default) | random, held in the OS credential store | no prompt |
| Password | Argon2id(password, salt), memory only. The database holds just the salt and an encrypted check value | `unlockIfNeeded()` in `ui/js/commands/security.js` asks before anything else; `AppState::check` refuses every command but `vault_status`/`vault_unlock`/`vault_reset` until then |

Changing or removing the password re-seals all values in one transaction. "Forgot password" erases the saved connectors and the password and keeps the library. Only the secrets are encrypted: prompts, apps and statistics in `library.sqlite` are plain SQLite (encrypting the whole file with SQLCipher was left out: it needs OpenSSL built from source, which on Windows needs a full Perl install). `/export-all` copies sealed values along with the vault settings, so a keychain-mode export restored on another computer asks for the secrets again.

To add a built-in connector: create `connectors/<name>.rs`, implement `Connector`, add it to `builtin()`, and describe its tools for the model in the prompt blocks (`core/prompts/blocks/connectors*.md`, or a block of its own listed in `recipes.toml`).

**Connector plugins** (`connectors/plugin/`) let an organization add connectors without rebuilding TenKts. `connectors::all()` is the built-ins plus the plugins found by `reload_plugins()` (at startup and from the "Rescan plugins" button). A plugin is a folder with a `connector.toml` that declares the settings form, the tools (parameters, `access`) and, per tool, one HTTP request template (`{{field}}` and `{{args.name}}` placeholders; secrets are filled in inside the Rust process). It contains no code. Folders are read from the machine-wide location (`%ProgramData%\TenKts\connectors`, `/Library/Application Support/TenKts/connectors`, `/etc/tenkts/connectors`) and then the user's `<data folder>/connectors`; the machine-wide plugin wins on a duplicate id, and a plugin can never take a built-in id. Containment: the final URL must be https (or http on this computer) on a host from `allowed_hosts`, redirects are not followed, a non-GET tool cannot be declared `read`, and secrets are removed from error text. Trust: a plugin is off until the user approves it on a card (hosts, tools, settings, instructions); the approval stores the SHA-256 of the manifest in `connector_plugins`, so a changed file is not usable until approved again, and `connectors::runtime`, `save` and `test` all check it. The strings of an accepted plugin are leaked for the life of the process (the `Connector` trait uses `&'static str`); compiled plugins are cached by manifest hash so rescanning does not leak them again. The authoring guide is `docs/CONNECTORS.md`.

## Window tree and layouts

- **Tiling.** `core/src/screen.rs` keeps the windows as a tree: a pane is one window (0 is the app), a split lays its children `right` (side by side) or `down`, each child with a share in whole percent. `Windows::check` states the rules (every window once; every split two or more children, sizes adding up to 100; no split directly inside a split of the same direction), and every change ends with `settle`, which tidies the tree (collapses one-child splits, flattens same-direction nesting, renormalises) and asserts the rules in debug builds. One placement vocabulary, `beside` + `side` (`right`, `left`, `below`, `above`), serves `split_ui`, `/w below 1`, the split buttons and drag-and-drop. A new window without a place fills the old grid while the screen is still one (the "Window columns" setting), otherwise splits the largest pane. `pending` is room kept by `/w` words (`/w below 1`) for the next window; it is never saved. Grids saved before the tree (library rows, layout files v1) load as the equivalent tree (`grid()`).
- **Host page.** `rects()` in `ui/js/widgets/split.js` walks the tree once for every pane's box and every divider. Each window carries a bar (grip, set aside, split right, split down, and ✕: on an extra window it closes the app, or the window when it is empty; on the only one it closes the app; on window 0 with others open it starts a new app, as Ctrl+R does); one window is the selected one (`t.selected`), sent with every message so an app opened or created goes there (`target_window` in `agent/turn.rs`). Dividers go through `resizer()` (`ui/js/widgets/resize.js`) and are saved per split with `resize_split`, which uses `agent::edit_screen` (it changes a copy and keeps it only if the change is valid). The split buttons add an empty window with `add_window`; dragging a grip onto another window's edge moves the window there (`move_window`) and onto its middle swaps the two (`swap_windows`), reorganizing the tiling with every app kept; dragging a set-aside single app from the rail puts it in a window with `take_app`, which leaves the tiling as it is. The set-aside arrow (multitasking only) sets the whole task aside when it is the only window; otherwise `set_aside_app` makes its app a new task in the rail and leaves the window empty. While a drag is on, the iframes ignore the pointer.
> **A little history: what this has to do with Doom.** The window tree belongs to an old family: *binary space partitioning* (BSP), described by Fuchs, Kedem and Naylor in 1980. Cut a space in two, then cut each half again, and you get a tree that tells you what is where. In 1993 Doom made BSP famous: id Software's tools pre-cut every level along its walls, so a 386 could draw the walls front to back fast enough to play. Windows tiled their screens long before that idea reached window managers, but the tree came back there too: i3 keeps windows in a tree of containers, and bspwm is named after BSP outright. Tinker's' tree is the window-manager branch of the family, not the rendering one. Doom cuts at any angle and always in two; Tinker cuts only straight across or straight down, and lets one split hold many children (`tidy` folds `right[a, right[b, c]]` into `right[a, b, c]`, so every gap gets one divider). When a new window arrives with nowhere to go, Tinker does what bspwm does: it splits the largest pane along its longer side. No demons were harmed.

- **Layouts** (`layouts.rs`). A layout is a snapshot: every window's title and HTML (the `/w` ones too) and the sizes, as a versioned JSON file (`"tinker_layout": 2` holds the tree; version 1 files with a grid still open, and so do `.tenkts-layout` files with `"tenkts_layout"` from before the app was called Tinker) in `<data dir>/layouts/`. `/layout export` and `/layout import` copy files in and out. Opening one goes through `agent::show_screen`, the same code that reopens a library app, and the layout's windows stay shell windows, so they are not saved into any app. A file's HTML is untrusted: it only renders in the sandboxed widget iframe. Saving never overwrites silently (`OnConflict`), import keeps both, delete can be undone, and a newer file version is refused with a reason.

## Browser view (`browser.rs`)

A native child webview (Tauri `unstable` feature, `Window::add_child`) labelled `browser`, positioned over `#browser-view` in the stage:

- **Opening.** `open_url` (model tool) and `tinker.browse` (widget bridge) are approved like other system operations, then the host calls `browser_open` with the measured rect. Addresses the user types in the toolbar go straight to `browser_open`, since that is the user's own action.
- **Layout.** A `ResizeObserver` keeps the bounds in sync. Native webviews always draw above the page, so the view is hidden while an overlay (approvals, `/model-login`, …) or the slash menu is open. A new render, the choice list or `/clear` closes it. On macOS the main webview can extend under the title bar (it does on macOS 26) while its page starts below it, and wry places the child against the full frame; `browser::position` moves the view down by the main webview's top safe-area inset, which is 0 in full screen and on systems that keep content below the title bar.
- **Restrictions.** Navigation is limited to `http`/`https` (plus `about`, `blob`, `data`). New-window requests open in the same view. Page loads and title changes are reported to the toolbar via `browser://state` / `browser://title`.
- **Threading.** The browser commands are `async`. Creating a child webview from a synchronous command, which runs on the main thread, deadlocks.

## Providers

`llm::Client` exposes a neutral message model (`Block::Text / ToolUse / ToolResult / Opaque`) and three wire formats:

- **Anthropic Messages API** (`core/src/llm/anthropic.rs`): raw HTTP, because there is no official Rust SDK. It streams with `eager_input_streaming` on the large `render_ui` input and uses top-level prompt caching. On models that support them, it also sends `output_config.effort` and server-side refusal `fallbacks`. Thinking blocks are kept as `Opaque` and replayed unchanged.
- **OpenAI Responses API** (`core/src/llm/responses.rs`): `instructions` + `input` items, `function_call` / `function_call_output`, `store: false`; streamed via `response.*` events. Reasoning items are not replayed.
- **Per-model routing** (`Client::wire`): OpenCode Go serves MiniMax, Qwen and Claude on `/messages`, Grok/GPT/Muse on `/responses` and everything else on `/chat/completions`. The Anthropic client accepts a base URL ending in `/v1`, and sends Claude-only parameters (prompt caching, effort, thinking, fallbacks) only to `claude-*` models. OpenCode Go requests carry `x-opencode-session` (`AppState::session`, renewed by `/clear`).
- **OpenAI-compatible Chat Completions** (`core/src/llm/openai.rs`): OpenAI, OpenCode Go, Mistral, OpenRouter, Ollama, LM Studio, llama.cpp, vLLM. It handles streamed and non-streamed responses, `reasoning_content`, Mistral's `content` as a list of `thinking` and `text` chunks, and tool calls with or without `index`. Mistral gets no `stream_options`, and its model list keeps only the models that chat and call tools. For OpenRouter only, it lists just the models with tool calling, asks for prompt caching on `anthropic/*` models (top-level `cache_control`), and replays `reasoning_details` after a tool call.

## Security model

Generated code is untrusted. Several layers keep it contained:

| Layer | What it does |
|---|---|
| `sandbox="allow-scripts allow-same-origin …"` | The widget keeps its own `widget://` origin (needed for camera and microphone access), which is separate from the host page: it can't read the host page, and has no network or IPC. |
| CSP on `widget://` responses | `connect-src` allows only the SoundFont at `/_soundfont/` on the widget scheme: no other fetch/XHR/WebSocket. Scripts only inline, `blob:`, from the widget scheme (the OpenUI renderer) or from jsDelivr, cdnjs, unpkg and esm.sh. Images and media only `data:`/`blob:`. |
| Popups (`popups.rs`) | `allow-popups` (never `allow-popups-to-escape-sandbox`) lets `window.open` open a second window, for a presenter view on another screen. A popup is top-level, so the host's `frame-src` no longer limits it: the main window's new-window handler opens only `about:` pages (at most 8), each popup may only navigate within `about:` and cannot open further windows, and web addresses are refused (the widget runtime sends `http(s)` to the browser view, with approval). The blank popup inherits the widget's origin, sandbox and CSP. |
| Session token | Tauri injects its IPC object into iframes too, so every command requires a random token. The host page fetches it once at startup, before any widget exists; it is never issued again. |
| Host-side bridge | Widgets talk to the host only via `postMessage`. The host checks that the sender is the current widget's window and maps calls onto a fixed set of operations. |
| Approvals | Every file, network or shell operation, whether from the model or a widget, is shown to the user first, except those confined to the shared folders and the stored files that "A turn" and "Stored files" name. "Allow for session" is scoped: all reads, one file path for writes, one host for HTTP and the browser view (remembered across tasks and restarts in the library database), one exact command line. |
| Keychain | API keys are stored in the OS credential store, never in `config.toml`. |
| Vault | Connector passwords are encrypted in the database (keychain key or startup password) and read only inside the Rust process; the model and widgets never see them. |
| Microphone, camera, MIDI | The page records the microphone itself, so its prompt is the permission for speech recognition, and transcription stays on the device. MIDI asks first and asks again for system exclusive, which the host enforces in both directions (`docs/midi-protocol.md`). |
| Connector access | Reading mail asks once per session, changing flags asks once per session, sending asks every time with the whole message. Tool results are treated as untrusted data in the system prompt. |

## Languages (`ui/i18n.js`, `ui/locales/`)

All text the UI shows comes from `ui/locales/<code>/` (one file per area; `core.js` names the language) through `L("key", { params })` (`ui/js/core/i18n.js`) (or `data-i18n*` attributes in `index.html`). `en/` is the reference: a key missing from another language falls back to it. A numeric `n` parameter picks `<key>.one` or `<key>.other`. Backend activity labels are translated in the UI by their English text (`act.<label>` keys). Slash commands, the system prompt and the debug window stay in English.

The language is the one saved in `config.toml` (`language`, set in `/settings`), otherwise the first supported entry of `navigator.languages` (the OS language). It is sent with every message, and `prompt::language_section` tells the model to answer, and build interfaces, in it.

Only `en/` is loaded by `index.html`; another language's files are fetched by `i18n.js` when that language is first set, so a page load brings one language rather than all twelve. To add a language: copy the `en/` folder, translate the values (and the name in `core.js`), add its code and name to `LANGUAGES` in `ui/i18n.js`, and add its code to `LANGUAGES` in `core/src/prompt.rs`.

## Extending

- **New tool:** add a `ToolSpec` in `core/src/tools.rs`, a `SysOp` variant in `tools/sysop.rs` and its work in `tools/exec/`, a method in `widget_runtime.js` if widgets should use it, and a line in the prompt block it belongs to (`core/prompts/blocks/`).
- **New provider:** add a `ProviderId` in `core/src/provider.rs` (label, default base URL, wire format, key env var). OpenAI-compatible providers need nothing else.
- **Prompt changes:** the built-in prompts are made of blocks, one section each (`core/prompts/blocks/<id>.md`: a heading, its marker comment and its text), and `core/prompts/recipes.toml` lists each prompt's blocks in order: Compact (the default, also used by the mobile apps), Original (its own variants, the `*-original` blocks), Scholar (Compact plus `citations`), OpenUI (Compact plus `openui`), Multiple windows (used in place of Compact when more than one window is on screen) and Chat (answers in words, with no tools). A block shared by several prompts is changed once; a new block file is compiled in by `core/build.rs` and appears in the parts editor even before a recipe uses it. Keep block ids stable: the user's prompts refer to them. Scholar is used when it is the default or the request contains `/scholar` (and for the refinements of what such a request built); the desktop then offers the `set_citations` tool, whose sources (checked by `tinker_core::tools::citations`) are saved as a JSON array in `apps.citations`. `/prompt-select-system` picks the default, edits a prompt and copies prompts into the user's own. A prompt is never edited as a whole: its Edit card lists its parts, each edited on its own (a block's text, or a part of the user's own), and blocks are added, removed and reordered; the whole prompt is only shown read-only, as it is sent. The library lives in `prompts/` next to `config.toml` (`index.json` plus `<id>.json` per edited or own prompt: its parts, each a block as it is, a block with the user's text, or text of the user's own) and is read on every request. Blocks used as they are follow the built-in ones when the app updates. Text saved whole (the iPad and iPhone app's editor) is split back into parts (`blocks::split`); a prompt saved as `<id>.md` by an older version is split the same way when first read, and the file kept as `<id>.md.migrated`. The `# Environment` section (OS, home directory, shell, date) is always generated and appended.

## Custom themes (`create_theme`)

The model can design a look from a brand or website: it researches with `http_request`, then calls `create_theme` (`tinker_core::theme::theme_spec` whitelists hex colors, plain font lists and small numbers). `agent://theme` carries the normalised spec to the page, where `tkThemes.addCustom` (`ui/theme.js`) keeps a copy in localStorage (`tenkts-custom-themes`), builds the CSS (light palette, `prefers-color-scheme: dark` palette, radius, shadow) into a `<style>` element and applies it. Custom themes appear in `/theme` and are removed with the ✕ on each.

The themes belong to the account, not the device: the backend also saves each one in the library's `custom_themes` meta entry (`commands/themes.rs`: a JSON array of specs, each with its `id`, newest last), so on a server every device signed in to the account gets them. At each sign-in `ui/js/custom-themes.js` takes that list in place of the window's copy (`tkThemes.replaceCustoms`, which drops any spec that could break out of its CSS rule); the first time, when the account has none, the window's own themes are saved there. Deleting goes to the account too. The iOS and Android apps (`ThemeStore` in `ios/Tinker/Themes.swift`, `Themes.kt`) read and write the same entry, with the same ASCII ids. A theme made while the server is unreachable stays on that device until the next sign-in replaces the list.

**Public themes.** On a server, `/theme` shows two columns: the built-in themes and the user's own on the left, where each of their own has *Make public* / *Unpublish* (`set_custom_theme_public` sets or clears `"public": true` on its entry), and on the right the themes other people made public. `GET /v1/public/themes` (`server/src/gallery.rs`, signed in; see "Long lists") reads the `custom_themes` of every active account, keeps the public entries of everyone but the caller, passes on only the theme's own fields plus `owner_name`, and gives each the id `public-<owner hash>-<slug>`, the same every time. The window fetches the list at sign-in and each time the card opens (`loadPublicThemes`), keeps it in localStorage (`tenkts-public-themes`) so a chosen public theme applies at the next start, and drops any spec that could break out of its CSS rule. When the theme in use is no longer in the list (deleted or made private), the default theme (Tinker.click, `DEFAULT` in `ui/theme.js`) comes back. The iOS app lists them in Settings > Theme (`ThemeStore.loadPublic`, kept in UserDefaults like the desktop's localStorage copy), lets its own custom themes be made public (the same `public` flag, set in the account's `custom_themes` entry), and keeps a theme public when `create_theme` makes it again; Android does the same (`ThemeSharing.kt`).

## Design systems (`create_design_system`)

The model can write a design system from a website (researched with `http_request`) or an attached picture: `create_design_system` takes a name, a short description, what it is based on, the colors (name, hex, use), the fonts (role, font-family list, use) and a Markdown guide (type scale, spacing, radii, components, voice). `tinker_core::design::design_system_spec` checks and normalises it (hex colors, plain font lists, length limits) and gives it the id `ds-<slug of the name>`. The backend keeps the list in the library's `design_systems` meta entry (`commands/design_systems.rs`: a JSON array, newest last, replaced by id), so it belongs to the account like the themes; `agent://design-system` only tells the window to say so. It never changes the window's look (that is `create_theme`).

`/design-systems` (Tools > Design systems, `ui/js/commands/design-systems.js`) lists them with their first colors; picking one edits its fields, with colors and fonts as one `name: value — use` line each. *Save* sends it through `save_design_system`, which runs the same check and replaces it where it was (a renamed one keeps its place, a name already taken is refused); *Delete* calls `delete_design_system`; *Use for new apps* / *Stop using for new apps* selects the one new apps use (the list marks it *In use*). To build an app in one, the model reads it with `get_design_system` (`design_system_text`: the colors, fonts and guide as Markdown; without a name it lists them), and the prompts' *Design systems* section tells it to follow it instead of the `--tk-*` theme tokens. The iOS and Android apps offer the same tools and card (`DesignSystems.swift`, `DesignSystems.kt`).

**Built-in design systems.** A set ships with the app in `core/design-systems.json` (Studio White, Faceplate, Luminous Docs, Midnight Console, Primary Blocks and others): `tinker_core::design::builtin_design_systems` checks each with `design_system_spec` once and marks it `"builtin": true`. They are never stored in an account; `tinker_core::design::all` lists the account's own and then every built-in one, and `get_design_systems`, `get_design_system` and the card all read that list. A built-in one always wins: an entry of the account with its id (older accounts have some) stays stored but is not shown, and neither `save_design_system` nor `create_design_system` can take such a name. In the card a built-in one is read-only, with a note, no *Delete*, no *Save* and no *Make public*; *Copy…* asks for a name and `copy_design_system` (`copy_builtin`) refuses one the list already has, so the copy is the account's own to change and share. To add or change one, edit the JSON; the `the_built_in_design_systems_are_valid_and_distinct` test checks it.

**Renamed built-ins.** The built-ins once carried the names of real brands. They now have neutral names, with brand names, slogans, proprietary fonts and source links gone from their data. `tinker_core::design::RENAMED` lists old and new names so saved data carries over: `current_id` resolves a selected old id in the account's choice, and version 23 of the schema rewrites `apps.design_system`. `is_builtin_design_system` still answers true for an old id, so those names stay reserved and older accounts' entries under them stay hidden. `get_design_system` does not resolve an old name.

**The design system new apps use.** The account keeps it in the `design_system_choice` meta entry (`{"selected": id or null, "skipped": bool}`, `get_design_system_choice` / `set_design_system_choice`; a selected one that is deleted counts as none, and one renamed in the card stays selected). While one is selected, `agent/turn.rs` puts its whole text (`design_system_text`) in the system prompt as *The user's design system* (`prompt::system`), so a request that builds an app follows it without a `get_design_system` call first. The composer asks for it: from the person's second app on (they have at least one in the library), while the stage is empty and they have neither selected one nor skipped, `ui/js/composer/ds-ask.js` shows a strip above the message box with the first eight design systems as chips (the account's own first), *More…* (the Design systems card) and *Skip it*. It never holds a request back; a pick or *Skip it* is kept with the account, so it is not asked again on any device.

**Filtering the Gallery by design system.** Each time a turn saves an app, the name of the design system selected at that moment goes in `apps.design_system`, replacing the last turn's (`record_design_system` in `agent/library.rs`, `record` in the iOS and Android `DesignSystems`). Only a built-in or public one's name is kept (`tinker_core::design::gallery_name`), since `GET /v1/public/apps` shows it to everyone; with a private one or none selected the column is NULL, and the Gallery shows that as *None*. Apps saved before version 22 of the schema and copies of other people's apps are NULL too. It is a snapshot of the name: renaming, deleting or unpublishing the design system later leaves saved apps as they are. The Gallery's filter is built from the names in the list and stays hidden until an app has one (`ui/js/commands/discover.js`, `GalleryOverlay` on iOS and Android tablets).

**Public design systems.** On a server, `set_design_system_public` puts `"public": true` on one of the account's own (`tinker_core::design::set_public`; `save` and `keep` hold on to it, so no edit unpublishes one). `GET /v1/public/design-systems` lists other people's, with only the design system's own fields, the owner's name and an id `public-<owner hash>-<slug>`, the same way as public themes (`Gallery::shared` in the server). The clients ask for the list without guides and fetch the guide of the one being read. The card's filter (Default, My own, Public) switches to them (fetched afresh each time, read-only); `use_public_design_system` fetches the one picked again, adds a copy to the account's own (`copy_public`: private, a free name, and an unchanged copy already there is used again), and selects it. So a copy can be changed and made public like any other. The iOS and Android cards do the same through the engine (`design_set_public`, `design_public_list`, `design_copy_public` in `ffi/src/design.rs`); on a library kept on the device they show no list to switch and no button.

## Speech, MIDI and instruments

Apps use standard web APIs, and the runtime supplies what the platform lacks. All three have the same shape: a page-side polyfill or kit in `widget_runtime.js` / `widget_kit.js`, a call over the bridge, native code on each platform, and a card for what is installed. The polyfills install only where the page has a host: inside a frame on the desktop, or with the native handler on iOS and Android, where the page is top level.

- **Speech to text** (`docs/speech-protocol.md`): the page records and cuts utterances, and the host transcribes them with Whisper (`tinker_core::speech`). `/speech` manages the models, and `speech_offer` offers Whisper Tiny when an app starts listening with none.
- **Text to speech** (the same document): the system's voices through `speechSynthesis`. On the desktop, Kokoro or Piper voices (`tinker_core::voices`) join them while a model is in use. Android's WebView has no `speechSynthesis`, so the runtime installs it there, over `Speaker.kt`.
- **MIDI** (`docs/midi-protocol.md`): `src-tauri/src/midi.rs` (midir), `ios/Tinker/Midi.swift` (CoreMIDI) and `Midi.kt` (`android.media.midi`).
- **Instruments**: `tk.synth` plays through SpessaSynth with the SoundFont chosen in `/soundfonts` (`core/soundfonts/`). `tk.synth.connectMidi` plays it from a MIDI input.

## Desktop widgets (`desktop_widgets.rs`)

App > Export to desktop widget (macOS and Linux; on Windows App > Add to Start menu takes its place) puts a library app in a small window of its own (`ui/desktop-widget.html`, `ui/js/desktop-widget.js`). It follows the theme, asks for the same approvals as the main window, and reopens where it was at the next start. A tray icon has Show and Quit; closing the main window while widgets are open hides it to the tray, and *Run at startup* with widgets starts in the tray.

## Updates (`commands/update.rs`, `ui/js/update.js`)

The server announces a version (`release` in `/v1/health`), and the app asks people to update. A copy the bundler made can also install the update in place: **Update now** reads the signed `latest.json`, checks the download's signature and restarts. `docs/SERVER.md`, "Asking people to update", has how to announce and publish one.
