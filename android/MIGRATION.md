# Migrating the iOS app (Tinker) to Android

The plan and how far it has got; the work is on `main`. For the app as it is, see `README.md`. Goal: an Android app with the iOS app's features
(`ios/README.md`), built the same way: the Rust engine (`ffi/`, `tinker-ffi`) does the work,
the platform code is UI and glue. Test device: Lenovo Idea Tab (arm64, tablet layout first).

## Starting point

* `android/` held an older prototype (`com.gepsoft.tenkts`, "TenKts"): sign-in, a read-only
  library and a WebView runner, talking HTTP to the server directly (`Api.kt`). No engine.
* `ios/` was the full app: ~10.6k lines of SwiftUI over the engine through UniFFI
  (`ios/Tinker/Generated/tinker_ffi.swift`, built by `scripts/build-ios-core.sh`).

## Decisions

* **Same engine, through UniFFI's Kotlin bindings.** `tinker-ffi` uses proc-macros
  (`uniffi::setup_scaffolding!`), so Kotlin bindings come from the same library with
  `uniffi-bindgen generate --language kotlin`. The library is built as a `cdylib`
  (`libtinker_ffi.so`) with `cargo-ndk` and loaded through JNA.
* **ABIs:** `arm64-v8a` (devices, the tablet) and `x86_64` (emulator).
* **Identity:** the app becomes Tinker, `com.gepsoft.tinker`, as on iOS. The prototype's
  package `com.gepsoft.tenkts` is renamed; nothing has shipped under it.
* **UI:** Jetpack Compose, Material 3, adaptive layouts (`WindowSizeClass`): the iPad layout
  on the tablet (stage + rail + overlays), the iPhone layout (tabs) on compact widths.
* **Shared assets** are copied at build time by Gradle (as `copyRuntime` already does) rather
  than committed: the widget runtime, PptxGenJS, samples, `themes.json`,
  `commands.json`.
* **Localisation:** as on iOS, the English text is the key (`tr("…")`, `Strings.kt`), so a string
  iOS has is translated once: the Gradle task `copyStrings` makes a table per language from
  `ios/Tinker/Localizable.xcstrings` and `android/strings-android.json` (what only Android says),
  same languages as iOS. (Android's `strings.xml` would have meant a resource name for every
  string, apart from iOS's catalog.)

## Phases

Each phase ends with the app built and run on the tablet.

Done: 1 to 9, except what follows. Still to come: the Play listing itself (README.md, Release). The theme's corner
picture (`CornerArt.kt`), fitting apps locked to the screen's height (`Fit` in WidgetWebView.kt)
and the message box's suggestions came after phase 9. Fit counts a layout as short of room up to
3000 CSS pixels however short the stage (iOS: three stage heights), because a tablet in landscape
leaves too little height for apps made on a desktop. What the model reads (tool results, prompts,
errors from the bridge) stays in English, as on iOS.

Caught up with iOS as of e458019 (the iOS parity work since 3d293a6): the Share menu (make public
with a category, publish as a web page, send, inbox, published), comments and categories in
Discover, public themes, connectors (remote MCP servers) and /databases, design systems, the prompt
coach and the chatter box, system prompts as parts with the automatic prompt, /open-ui and OpenUI
apps, earlier requests with their follow-ups and costs, Send feedback, Always add citations, stored
files in folders, attachments and SoundFonts. SoundFonts are served through the web view's request
interception on the page's own https origin rather than iOS's `tinker-sf:` scheme. Create database came later (below);
attached spreadsheets get one for the turn.

Caught up with the desktop as of 9b8cd86: Share > Send by email (and /send-email), zooming the
stage's apps with Ctrl +/−/0 (CSS zoom; a zoomed app is not fitted to its height, which would grow
without end), "Also make its prompts public", Save current and Import in the Layouts dialog,
Duplicate (and /app-duplicate), a notification when a request ends while Tinker is in the
background, zip files unpacked into the stored files, Ask a question (`chat_ask` in the ffi), and
the windows as the desktop has them now: a selected window (tap its bar or press in its page) that
picked and generated apps go to (`Conversation::set_render_window`), the close button emptying a
window before closing it, and split arrows that add an empty window.

Caught up with the desktop as of 839c726: Ask a question kept in the library (the `chat` meta entry),
a Sort menu in My apps and the Gallery and a Show filter in My apps, Settings > Files (count, and
Delete all my files behind a ticked warning), Reuse saved apps always on, Reduce motion (System, On,
Off; `Motion.kt`), the inbox checked every few minutes with a notification (`InboxWatch`, while
Android keeps Tinker alive: no background job), the make-public card's prompts switch under the
preview, /model gone while the server's login names the model and /effort only with your own
Anthropic login, the chat cleared at sign-out, this app's prompts beside the message box
(`AppPrompts.kt`), the `read_window` tool (`Screen::read_window`), the soft offer to see the app
during a long turn (the progress panel steps aside; Android has no veil), the new icon and
wordmark, and shared page data (`SharedData.kt`: the owner's `shared_list`/`shared_op` against the
published page, a draft on the device before publishing; publishing sends the app's lasting id).
Attached CSV and Excel files become one read-only SQLite database per turn, queried with
`sqlite_schema` and `sqlite_query` (`Tabular.kt`, Kotlin readers; no `.xls`). Not yet: desktop
widgets (a home-screen widget cannot host a web view).

Caught up with the desktop and iOS as of 33ef766: the first start's intro (`Intro.kt`) and the tutorial, the form of address, `/like-app`, `/rename`, `/app-undo` and `/app-redo`, each provider's limit on steps per request (`Conversation::set_max_steps`), Classification Login and Logout (`clarifier_check`), Allowed domains, allowing for the session answering the prompts already waiting, the server's Ask a question switch, parked apps kept alive (`LiveWebs.kt`), dragging windows and apps onto windows, the set-aside arrow (extra windows with a saved app; no arrow on a phone), saving a web page as an app, the three-way design system filter, built-in themes' corner art, public theme logos, and the Publish card's answers (access code, open or closed, keep or delete). Default shared folders are Tinker's own external folders, not the device's shared Documents and Pictures: Android gives no folder without asking. Not ported: Kokoro and Piper voices (`Speaker.kt` uses the system's), `.xls` attached to a request (Create database takes it, through the engine), and choosing between the server's model login and your own (the server's wins, as on iOS).

Since then, with iOS and the desktop: MIDI (`Midi.kt`), speech recognition (`Speech.kt`), the system's
voices for apps (`Speaker.kt`), full screen on phones too (`FullScreen.kt`, `/present`, F11), update reminders
(`Update.kt`) and building the engine from Windows (`vendor/README.md`).

Caught up with iOS as of 88b7946 (the desktop's connectors, privacy, vault and newer commands): the engine's `connectors`
feature, so `/connectors` has SQLite, Postgres, SQL Server, email and plugins (`DataConnectors.kt`; *Add a plugin…* takes a
`connector.toml` from the device, used once approved for its SHA-256), their settings in the library and their secrets
sealed by the vault (`/security`, `Security.kt`; the device's key in the encrypted store, or a password's), database privacy
with `/privacy-log` (the request, tool results and `tinker.ask` scrubbed for a model elsewhere; the log in `no_backup`),
Create database in `/databases` (`create_database`, the engine's readers), `/prompt-test` (the report takes the stage like
`/stats`), `/import-all` on a device library, each MCP server's tools in `/model-tools`, the classification model in
`/status`, the corner picture's distance and extra CSS (`/art`), and `/allowed-domains`, `/ask-question`,
`/app-make-public`, `/app-publish-to-web`, `/app-unpublish` and `/app-export-to-html`. Once the SQLite connector is set
up it answers `sqlite_schema` and `sqlite_query` instead of `Tabular.kt` (with its privacy, and the databases made here).

Caught up with the desktop and iOS as of 9694a5f6: a context window per model (Model settings), leaving app
pictures out of the context (`TurnRequest::stub_images`) and shrinking web pictures for the model
(`webRequestForModel`, Settings > the largest web picture), as on the desktop; iOS's remaining privacy protections
(7724dd7a): Ask a question, name suggestions and `/prompt-test` scrubbed for a model elsewhere, with `chat` and
`name` entries in `/privacy-log` labelled by their kind, the prompt clarifier given scrubbed text when it is
elsewhere (the request, the coach, the library lookup; not asked when that can't be done), and real values on
screen (the reveal script in app pages, titles and activity lines reversed); and the invite code when creating an
account, with a password or in the browser (`LoginScreen.kt`). Metered model logins need nothing here: the
server hands out its own address and the person's session in place of the provider's. Not ported (iOS neither):
the desktop's column origins and `run_command` refusals, which have no counterpart on Android.

Caught up with the desktop and iOS as of d860e0b2: a provider of one's own for anyone but a guest (Model settings'
*Use my own provider* on the server's model login, `/model-login`, `/model-logout`, `/model` and `/effort` as on
iOS; the classification login stays an administrator's), the server's out-of-credit message in the app's language,
and the model's `database_exists` and `convert_datafile_to_db` (the engine's `database_search` and
`database_exists_answer`, with the shared folders searched in `Folders.kt`; converting asks every time).

Phase 9 notes: release builds use R8, which needs keep rules for JNA and the UniFFI bindings
(`app/proguard-rules.pro`); the engine is built for release without stripping
(`CARGO_PROFILE_RELEASE_STRIP=false`) because UniFFI reads the bindings from its symbols, and
packaging strips it for the APK.

Phase 8 notes: shared folders are Android document trees (the folder picker), so the folder tools
are written in Kotlin over `DocumentsContract` (`Folders.kt`) with the engine's rules and answers
rather than through `folder_tool`, which needs paths. `create_presentation` runs PptxGenJS in a
hidden web view (there is no bare JavaScript engine), without the desktop's prelude. `/export-to-pdf`
opens Android's print dialog (Save as PDF).

1. **Toolchain and engine** — NDK, Rust targets, `cargo-ndk`; the Gradle tasks `buildCore` and
   `generateBindings` build `libtinker_ffi.so` per ABI and generate `uniffi/tinker_ffi/tinker_ffi.kt`. Smoke test: the app calls an engine
   function and shows its version.
2. **Rename and skeleton** — `com.gepsoft.tinker`, Tinker icon/wordmark, app model,
   secure store (Keystore), navigation shell with tablet/phone layouts.
3. **Sign-in and local mode** — `LoginView`, `API.swift`, `Local.swift`, `Offline.swift`:
   server sign-in (password, Google/GitHub device flow, registration) and the on-device library.
4. **Library** — `LibraryAPI`, `LibraryViews`, `LibraryOverlay`, `LibraryActions`,
   `LibraryTools`, `Creations`: My apps, Discover/Gallery, versions, share, rename, category,
   delete/undo, recently deleted, open a file.
5. **Running apps** — `WidgetWebView`, `Bridge`, `Themes`: WebView + full `window.tinker`
   bridge (storage, files, folders, peer, fetch, ask), live theme tokens.
6. **Stage and making apps** — `StageSession`, `StageView`, `Workbench`, `MarkdownView`,
   `ModelConfig`, `ModelSettingsView`, `Prompts`: the message box, streaming conversation
   with the model through the engine, refine/restart/rebuild, settings and system prompts.
7. **Windows, rail, layouts** — `Windows`, `Layouts`, `MainView`: split windows (`Screen`
   from the engine), the rail of parked apps, saved layouts.
8. **The rest** — `SlashCommands`, `CommandViews`, `FilesView`, `SharedFolders`, `Browser`,
   `Diagnostics`, `Welcome`; localisation; keyboard shortcuts on the tablet.
9. **Polish and release** — icons, edge-to-edge, signing config, R8, Play listing notes.

## iOS → Android map

| iOS | Android |
|---|---|
| `TinkerApp.swift`, `MainView.swift` | `MainActivity.kt`, `MainScreen.kt` |
| `AppModel.swift` | `AppModel.kt` (ViewModel, `StateFlow`) |
| `Keychain.swift` | `SecureStore.kt` |
| `API.swift`, `LibraryAPI.swift` | `Api.kt`, `LibraryApi.kt` |
| `Local.swift`, `Offline.swift` | `Local.kt`, `Offline.kt` |
| `WidgetWebView.swift`, `Bridge.swift` | `WidgetWebView.kt`, `Bridge.kt` |
| `StageSession.swift`, `StageView.swift` | `StageSession.kt`, `Stage.kt` |
| `Localizable.xcstrings` | the tables `copyStrings` generates, read through `Strings.kt` |
| `Generated/tinker_ffi.swift` | `uniffi/tinker_ffi/tinker_ffi.kt` (generated) |

## Setting up a machine

* Android Studio, with SDK Manager → SDK Tools: **NDK (Side by side)** and
  **Android SDK Command-line Tools**.
* `rustup target add aarch64-linux-android x86_64-linux-android`
* `cargo install cargo-ndk`
* cmake and ninja, for `whisper.cpp`: SDK Manager → SDK Tools → **CMake**, or both on the `PATH`.
  On Windows the ninja of a Visual Studio with its CMake tools also does, and `libclang` is needed
  (LLVM for Windows, as for the desktop build).
* A device with USB debugging on (Settings → About tablet → tap *Build number* seven
  times → Developer options → *USB debugging*), accepted on the device.
