# Tinker for iPhone and iPad

A SwiftUI app (bundle id `com.gepsoft.tinker`, iOS 17+, iPhone and iPad) that signs in to a
`tenkts-server`, or keeps its library on the device, runs the apps in your library, and
builds new ones: describe a tool and the model makes it, as on the desktop. The interface is in English, German, French
(and Canadian French), Spanish, Dutch and Portuguese (and Brazilian Portuguese), following
iOS's per-app language, with a choice of formal or informal address where a language has one
(Sie/du, usted/tú, u/je, tu/você; `Tone.swift`). What a phone cannot do stays on the desktop: running programs
(`run`, MCP servers started as programs), the computer's file system beyond shared folders, desktop widgets and quitting.

* **Sign in**: server address, then email and password, or Google / GitHub / Apple when the
  server offers them (the browser opens; check that the code matches and confirm).
  *Create an account* registers with a name, email and password where the server allows it; an
  invite code typed there makes the account a power user with model credit (a refused code is explained).
  The session token is kept in the keychain.
* **Avatar** (`Avatar.swift`): the create-account card takes an optional picture (cut to a
  256-pixel square JPEG and sent with `PUT /v1/account/avatar` once the account exists; a
  failure there does not stop the sign-up), and My account changes or removes it. Without one,
  the first two letters of the name (or of the email) are drawn like the wordmark, in Anton
  (`Runtime/Anton-Regular.ttf`). It sits in a circle in the bottom-left corner of the main screen
  (on an iPhone just above the tab bar) and a tap opens My account.
* **Without a server** (the desktop's `/app-mode local`): *Use Tinker without a server* on the
  sign-in screen keeps the library on the device, in the same SQLite format a server keeps for
  each person. The engine answers the app's library calls with the server's own dispatcher
  (`ffi/src/local.rs`, `Local.swift`), so everything works the same, with the model set up on
  the device; Discover, making apps public and ratings need a server and are not offered.
  *Use a Tinker server…* in the account menu goes back to sign-in and keeps the device's
  library for next time; to move it, export the library in Settings and add it on the server.
* **iPad**: the stage fills the window (with the rail of other open apps beside it, when
  there are some). It opens empty, with only the wordmark and the message box, which glides to
  the bottom once a request is sent. The stage's bar has *My apps* (⌘O), *Gallery* (⌘G) and
  the account menu on the left, and *New app* and *Close app* on the right. **My apps** opens
  over the stage, as on the desktop: a filter, a category menu, gallery or list, and the
  sections *Most used* (apps opened more than once), *My apps* and *Downloaded apps*. Each card
  shows the picture, how often and when it was opened and its request, with its category
  and ✕ to delete it (with Undo); a tap opens it and a long press gives the app's menu. Its
  ⋯ menu has Recently Deleted, Layouts, Stored Files and Open a file. A tap outside the card,
  ✕ or Esc closes it. The arrows put the app on the whole screen, without the bar, the
  message box or the status bar; the button in its corner, Esc or ⌃⌘F bring them back. On a
  narrow stage, Restart and Rebuild share one menu.
* **iPhone** (and an iPad in Slide Over or a narrow Split View): tabs. *Discover* (below) is there
  with a server, and *New* for the roles that may build. *Library* lists
  the apps, newest first; tapping one opens it full screen with two small floating buttons:
  close, and a menu with *Refine…* (the message box as a sheet that stays small enough to
  keep using the app, steps aside once the change is on screen, and grows to read the
  answer), *Restart app* and *Rebuild from scratch*. *New* is a stage for making apps
  (the pencil starts over). The keyboard goes away after sending, so the result is visible.
  What is open survives switching between the iPad and phone layouts.
* **Managing the library**: apps show their pictures (taken from the app the first time it
  runs, or with *Use as the app's picture*; a coloured tile until then). Each app's context
  menu (and the menu on the stage) has *Versions…* (every saved version, what each changed
  line by line, and *Make current*), *View source…* (the desktop's App menu item, `ViewSource.swift`: the
  app's HTML with line numbers, colored by the desktop's own highlighter, *Copy*, and *Explain*, which
  splits the screen and streams in the model's walk through the code, the desktop's prompt from
  `tinker_core::prompt::explain_*`; a "Lines 12–40" in it scrolls the code there and marks those lines), *Share…* (the app as an `.html` file, the same format as
  the desktop's `/save-app`), *Rename…*, *Category*, *Make public…* / *Make private…*, and
  *Delete*, which offers Undo for a few seconds. On a phone, swipe a row to delete or share it.
* **Share** (the desktop's Share menu; the stage bar's button on an iPad, *Share* in an app's menu
  everywhere; a server only): *Share as a file…*; *Make public…*, which asks for the gallery
  category first (as the desktop's confirm card) and *Make private…*; *Publish as a web page…* at
  `tinker.click/<handle>/<name>`: the first time a handle (suggested from your name), then the
  page title, its name and the stored pictures the page carries (the ones the app's code names are
  ticked; they are checked and cleaned of metadata by `tinker_core::publish`, the desktop's own
  code; a HEIC photo goes as a JPEG of at most 2560 pixels, which browsers can show). *Preview as a visitor* runs the page as Publish would send it, with the pictures ticked, answered the way the site answers a published page (saved data starts empty, the rest refused): the desktop's `visitorBridge` (`ui/js/publish-preview.js`, copied to `Runtime/publish_preview.js`) answers in the page itself, with the pictures from `publish_visitor_pictures`, and lists under it what the page cannot give the app. Then the address to copy or open; *My published apps* (`/published`) opens a page in
  Safari or the app it came from, or unpublishes it; *Send to…* (`/send-app`) sends a copy to
  someone on the server by their address, and *View Inbox* (`/inbox`) accepts or declines what
  people sent you (accepted apps join the library private). Sending and the inbox are for accounts
  that may create apps.
  *Send by email…* (`/send-email`) writes an email about the app: the server sends it in your name when
  it has SMTP (`health.mail`), otherwise the email app opens with it (the address of a published page goes in the message).
  ⌘+, ⌘− and ⌘0 zoom the apps on the stage (App menu; `StageZoom`, saved).
  *Recently Deleted* (the iPad's sidebar; the phone's Library menu) restores or deletes for good.
  *Open a file…* adds an `.html` app file to the library and opens it.
* **Answers from visitors** (`tinker.shared`, `SharedData.swift`): a published page can take bookings,
  sign-ups and votes, and the owner sees them in the original app. The app reads and writes the
  page's data as its owner, with a draft on the device before it is published.
* **Inbox notifications** (`InboxWatch.swift`): the inbox is checked every few minutes (Settings,
  never fewer than 3), and a new app, an invitation to a group or a request to join yours brings a
  notification. While anything waits, its count sits on the message box's top edge (as on the
  desktop); a tap opens the inbox, and the count is taken again when the inbox closes.
* **Finished requests** (`TurnNotice.swift`, the desktop's `notify_turn_end`): a request keeps
  running for as long as iOS lets an app finish its work after you leave Tinker, and when it ends
  with Tinker in the background a notification titled with the app says it is done (or ran into a
  problem); none for a request you stopped.
* **Reduce motion** (Settings, `Motion.swift`, the desktop's): System follows iOS's Reduce Motion,
  On and Off force it; with it on the app's own animations stop (apps keep theirs).
* **Lock and Edit** (an app's menu, `/app-lock`, `/app-edit`, the desktop's App menu): a locked
  app stays as it is, errors and all. A request for it stops before the model is asked, auto-fix
  leaves it alone and the library refuses other versions, until Edit. A lock marks it in My apps.
* **iPhone Duo** (`DeviceKind.swift`): the layout follows the window's size class, so the
  folded phone has the phone's tabs and the opened one the iPad's workspace; what is open carries
  over when it folds or opens (`Workbench.layoutChanged`). Opened, it offers Open in New Window
  and the rail setting, and the model is told it has an almost square screen that folds. Opened
  in landscape the bar runs down the side with little height, so the stage uses its compact
  toolbar there (`StageView`), and My apps puts its filter on a row of its own when the menus
  leave it no room (`LibraryOverlay`).
* **A page's own full screen** (`element.requestFullscreen()`, `WidgetWebView.swift`): as the
  desktop's frames allow and Android's `FullScreen.kt` gives.
* **Discover** (the iPad's *Gallery*, over the stage like My apps; a tab on the phone): the
  apps people on the server share, with their pictures and ratings, a filter, a category
  menu and *Hide my apps*. A shared app's page shows its ratings and comments, takes
  yours (1–5 stars and a comment, not on your own), and *Open a copy* puts a copy in your
  library (yours to change; the original stays theirs) and opens it. Each app shows its category
  and a speech bubble that lists everything people said about it.
* **Settings** (account menu, *Model and settings*): besides the model, the **theme** (the
  desktop's themes, exported from `ui/themes` by `scripts/export-themes.py` into
  `Runtime/themes.json`: running apps get its tokens live, the model gets its description so
  new apps match, and the stage and buttons take its colours), the **system prompt library** (`/prompt-select-system`: the built-in
  Compact, Original, Scholar and OpenUI guides and your own prompts, kept in the desktop's
  format in Application Support; the checked one goes with every request, and the device
  section is added after it). A prompt is edited as **parts**, as on the desktop (`tinker_core::blocks`):
  each a built-in block as it is, a block with your own text, or text of your own; move,
  edit, remove or add them (the blocks a prompt lacks, the Original variants among them),
  bring an edited block back to the built-in one, and read the prompt as sent. A new prompt
  starts with the default blocks. The prompt is built for every request: all its parts, or with
  *Automatic prompt* (off by default, `prompt_mode` in the library) only the parts and tools
  the prompt clarifier (Jev) says the request needs (`tinker_core::compose`). *Always add
  citations* makes Scholar the prompt in use. *Send feedback…* (Settings, with a server)
  sends stars and a comment to it. *Earlier requests* (`/prompts-show`) lists conversations
  with their follow-ups, each with the time, tokens and model of its latest turn, **Usage statistics** (`/stats`: the model draws a dashboard of how Tinker has
  been doing with your own requests, or the whole server's for an administrator; the report is not saved or counted), the **Welcome tour** (`/welcome`: the
  desktop's four sample apps, copied from `src-tauri/samples` into `Samples/`, open on an empty
  stage even before a model is set up, and the *How it works* animation, `Tutorial.swift`), **Stored files**
  (`SettingsFiles.swift`: how many are kept, and *Delete all my files*), and what is running (versions, server, account, role).
* **Intro animation** (the desktop's first-start intro, `ui/js/intro.js`): on the very first start, and again with
  `/welcome` or Settings → *Welcome tour*, a full-screen animation of what the app does (ask, get a tool, change it,
  share it), ending on *Show me around* (the tour's *How it works*) or *Skip for now*. It is the desktop's own page,
  played in a web view (`Intro.swift`, `Runtime/intro.html`); `node scripts/export-ios-intro.mjs` makes the page and
  copies its fonts after the desktop's intro or its words change.
* **Windows beside the app** (the desktop's split windows): the model opens more windows
  next to the app with `split_ui` (the same tiling rules as the desktop: they live in
  `tinker_core::screen` and reach Swift as `Screen`), and they talk to each other with
  `tinker.peer`; the model reads what a window shows with `read_window`. On an iPad they are tiled: drag a divider to share the space, and use a
  window's bar to move it next to another window, swap it or close it, or drag the bar onto
  another window (an edge puts it on that side, the middle swaps them). *Open Beside* in an
  app's menu, or dragging an app from the library onto a window, opens a saved app beside
  the one on screen (the desktop's `/w`); the model is told, so follow-ups know it is there.
  The windows are saved with the app and come back when it is opened, on the desktop too.
  A phone shows one window at a time, with tabs under it.
* **Update reminders** (`Update.swift`): when the server announces a newer version, *Download*, *Later*
  (a week) and *Skip this version*, or *Download* and *Not now* below the minimum.
* **Multitasking** (iPad): opening another app or a new one parks the one on the stage in
  a rail on the left (the desktop's rail, `/mode`). Parked apps keep working (a ring shows
  while they do). Their web views stay alive, moved off screen (`LiveWebs.swift`): timers, audio and
  widget state keep going and nothing reloads on return. The 4 most recently parked stay live; older ones
  (and all of them on a memory warning) reload when brought back. Tap one to bring it back, ⌃Tab / ⌃⇧Tab to go through them, or close one
  from its menu. *Settings* can turn the rail off. **Several windows**: *Open in New Window*
  in an app's menu, or ⌥⌘N, opens another Tinker window (Split View, Stage Manager), each
  with its own stage and rail.
* **Saved layouts** (the desktop's `/layout`; the iPad's stage bar, the library): *Save
  Layout…* keeps the whole screen (the app and the windows beside it) as a `.tinker-layout`
  file in the app's documents; *Layouts* opens, shares or deletes them (with Undo), and *Open a
  file…* adds one someone shared. The format is the desktop's (`tinker_core::layouts`).
* **Stored files** (the desktop's `/files`; the iPad's sidebar, the phone's Library menu):
  the files apps and the assistant keep, in folders like on a disk (a folder tree beside the
  list on a wide screen, *Up* and a *Folders* sheet on a phone). Search them all, add files
  from Files or a whole folder (*Import Folder…*), make, rename, move (*Move to…*) and delete
  folders (with what is in them) and files, open a file in Quick Look, share it, attach it to
  the next message, edit its name, description and tags, or turn a HEIC picture into a JPG
  (*Convert to JPG*). A picture you add that not every browser shows (HEIC, HEIF, AVIF, BMP, TIFF, ICO) is
  kept as a JPG, as on the desktop (`WebPictures.swift`); one named `.heic` that is really a JPEG, PNG or
  WebP is only renamed. The `vfile_*` tools and `tinker.files.save` take a `folder` (a path,
  made when missing) and show each file's folder; the shared parts are in
  `tenkts_store::files` and the store's `vfolder_*` methods, which local mode and the server
  both answer.
* **Attached files** (the message box's paperclip: Photos, Files, or Paste Picture when the
  clipboard holds one; or a file dropped on the box): Word, PowerPoint,
  OpenDocument and PDF files and text or code in any language are read by the engine
  (`tinker_core::documents`) and shown as chips above the box; their text goes to the model with
  the next request (never into the box), which no saved app then answers. CSV and Excel files are
  stored with your files and attached as they are: when the request is sent, their data goes into one
  SQLite database for that turn, which the model reads with `sqlite_schema` and `sqlite_query`. Pictures
  (at most 8) are chips with a thumbnail (a tap shows it larger) and go to the model as pictures,
  scaled to fit 1568 pixels and sent as JPEG, each named so a name in the request is known to be that
  picture (the engine's `TurnRequest.images`, `tinker_core::agent::push_user`). One from Files or a
  drop is also kept with the stored files, as the desktop keeps a dropped one; one from Photos or the
  clipboard only goes with the request; a stored picture attached from the Stored Files screen goes as a picture too.
* **SoundFonts** (the desktop's `/soundfonts`; Settings → Library → SoundFonts): the instruments
  music apps play through `tk.synth`. The built-in Super Small 'Font is in the app; larger ones
  from the catalog (`core/soundfonts/catalog.toml`) are downloaded, checked against a pinned
  size and SHA-256, and kept on the device, as are fonts added from a link or a file (`.sf2`,
  `.sf3`, `.dls` or a zip). Choosing one switches open apps at once. The synthesizer
  (SpessaSynth, `Runtime/spessasynth*.js`) and the font load from the `tinker-sf` URL scheme
  only when an app first makes a sound (`SoundFonts.swift`), the one thing besides the app's
  own code a page's CSP lets it fetch; saved pages that play carry the built-in font inline.
* **Speech recognition** (the desktop's `/speech`; Settings → Library → Speech recognition): the
  Whisper model that apps dictate with, through the page's `SpeechRecognition` and
  `tk.speech.listen`. An app that starts listening with no model asks whether to download Whisper
  Tiny (`speech_offer`). Apps speak with the system's voices. No model ships with the app: the card lists the catalog
  (`core/speech/catalog.toml`) and downloads one on demand into Application Support/speech
  (kept out of backups), with Cancel, Resume (the part file is appended to with a Range
  request, then the engine checks size and SHA-256) and Delete, *Add from a link…* and *Add from a
  file…* for a whisper.cpp `.bin` of your own (with Remove), the disk used, and a question
  first on a cellular or low-data connection (`NWPathMonitor`). The chosen model is the
  `speech_model` setting. The page records the microphone itself (the existing microphone
  approval) and sends utterances to the `speech_status` and `speech_transcribe` bridge calls
  (`Bridge.swift`); the engine, whisper.cpp with Metal (`tinker_core::speech`; building needs
  cmake), transcribes on a background queue and unloads the model after 5 idle minutes
  (`Speech.swift`). The page's CSP allows `blob:` scripts for its audio worklet.
* **Shared folders** (the desktop's `/folders`; Settings → Library): folders picked in Files,
  under a name the model and apps use (`folder_*` tools, `tinker.folder`): list, search, read
  and add files freely, delete only after asking; every path stays inside its folder
  (`tinker_core::folders`). The app keeps a bookmark and holds access only during a call.
  As on the desktop (Pictures and Documents, seeded once), a first run shares two default
  folders, `documents` (the app's Documents folder) and `pictures` (a Pictures folder in it);
  Files shows them under On My iPhone > Tinker, so you can drop files in. Stop sharing either
  and it stays off.
* **The app library as tools** (the desktop's App library connector): the model and apps
  (`tinker.connector("apps", …)`) list, read, compare, save, create and restore apps, and
  `apps_open` shows one in window 0 or beside it. Saving asks first.
* **Design systems** (the desktop's `/design-systems`; `tinker_core::design`): the model writes
  one from a website or a picture (`create_design_system`) and reads one back
  (`get_design_system`); the built-in ones (`core/design-systems.json`) come with the app. The
  account's own are kept in the library's `design_systems` entry, so they follow it between
  devices and the desktop. `/design-systems` lists them (swipe to delete one of your own), edits
  one (a built-in one is read-only and is copied under a new name) and selects the one new apps
  use: its whole text goes in the system prompt of every request. From your second app on, an
  empty stage asks which one to use (a few chips, *More…* and *Skip it*; asked once).
* **Prompt coach** (`/coach`, Settings; `tinker_core::coach`): a short first request gets a
  “Make this request better…” suggestion, whose few questions add a sentence each to the
  request. With *Ask before sending* the questions are buttons above the message box and the
  request goes once they are answered (*Send*) or with *Do it anyway*.
* **Chatter box**: tapping the busy badge on the stage shows what the model is streaming
  (thinking, text, tool calls), or “Waiting for the model…”, and closes when the turn ends. The
  engine keeps only the tail of the few rows that fit (`chatterRows`).
* **Connectors** (`/connectors`; the desktop's MCP client, `tinker_core::mcp`): *Add an MCP server…*
  by its address (`https://…`, or `http://` on your network) with an optional token that is kept in
  the keychain and sent in a header (`Authorization` by default). The server's tools are listed, go
  to the model with the server's own instructions in the system prompt, and apps call them with
  `tinker.connector("<id>", "<tool>", {…})`; the first use of a server's reading tools, and of each
  other tool, asks per session. Each server can be switched off or removed. Servers of the older
  HTTP+SSE transport are found the way the specification says (`tinker_core::mcp`). Each connected
  server's tools are listed under its name in `/model-tools`. **Not here:** servers that run as
  programs on a computer (stdio, the desktop's `mcp.toml`).
* **Databases, email and plugins** (`/connectors`, `DataConnectors.swift`; the desktop's own connectors,
  `tinker_core::connectors` through `ffi/src/connectors.rs`): SQLite (files in the app's Documents, plus the
  databases Create database makes and a turn's spreadsheets), Postgres and SQL Server, email (IMAP and
  SMTP) and an organization's plugins (*Add a plugin…* takes a `connector.toml` from Files; it is used only
  once approved, for that file's SHA-256). Their settings are kept in the library like the desktop's
  (`connector_values`), so they follow the account; secrets are sealed by the vault. Reads ask once a
  session, changes once a session for each tool, and sending asks every time with what is sent.
* **Data privacy** (each database connector's *Privacy*; `ffi/src/privacy.rs`, `tinker_core::privacy`):
  *pseudonymize* gives the model placeholders for personal data, *private* only structure and summaries;
  while one is on, the request, every tool result and an app's `tinker.ask` going to a model elsewhere pass
  through the scrubber, and answers show the real values again. `/privacy-log` lists what was sent, with
  the real values shown on request (on screen only); the placeholders and the log stay on the device.
* **The vault** (`/security`, `Security.swift`, the desktop's format through `ffi/src/vault.rs`): the
  connectors' secrets are sealed with a key in this device's keychain, or with one a password gives (its
  salt and check value are in the library), so a library with a password opens on every device and on the
  desktop. Set, change or remove the password, unlock, or *Forgot the password…* (the saved connectors go).
* **Classification login** (`/classification-login`, `/classification-logout`; Settings, administrators):
  the prompt clarifier set up on this device (TypeSafe's Jev by default, any provider with its API),
  checked before it is kept, its key in the keychain; it is used instead of the server's.
* **Allowed domains** (`/allowed-domains`; Settings > About): the hosts whose web requests and pages open
  without asking, to remove.
* **Databases** (`/databases`): the `.sqlite` files in the app's `Databases` folder, with their
  tables and row counts, *Create database…* (a CSV or Excel file from Files, `tinker_core::tabular` as on
  the desktop) and *Delete*. Attached spreadsheets get one for the turn (see Attached files).
  The model does the same with the desktop's tools: `database_exists` looks for a database it wants to
  change among the SQLite connector's files and in the shared folders (`tinker_core::databases`), and
  `convert_datafile_to_db` makes one from a stored CSV or Excel file, asking every time.
* **Themes the model designs** (`create_theme`): kept on the device and with the account (so the
  desktop and other devices have them too), applied at once, listed in Settings → Theme (swipe to
  delete, or to make one public so other people on the server can use it, which also lists the ones
  they made public); a logo is drawn in a corner of the stage, and *Corner
  picture* (`/art`) moves, sizes, fades or hides it, sets its distance from the edges, and takes the desktop's
  extra CSS (declarations only, such as `filter: grayscale(1);`), applied to the picture.
* **Presentations** (`create_presentation`): the model's PptxGenJS script runs in
  JavaScriptCore with the desktop's bundle (`Runtime/pptxgen.bundle.js`) and the deck is kept
  as a stored file. The stage's menu has *Export to PowerPoint* (`/export-to-powerpoint`) and
  *Export as a Web Page…* (`/export-answer`: the app or the answer as a standalone page).
* **The whole library** (Settings → Library): export everything as one SQLite file
  (`/export-all`), or add everything from such a file (`/import-local-db`; nothing is replaced). With the
  library on the device, `/import-all` replaces it with such a file, after asking.
* **Prompt test** (`/prompt-test`, administrators; the desktop's Model > Test…): one request under a system
  prompt sent whole and composed by the prompt clarifier, side by side; the report
  (`tinker_core::prompt_test`) takes the stage like `/stats`.
* **Offline**: the list of apps, their pictures and every app opened while online are kept in
  the app's caches; without the server the library shows them (marked *Offline*) and they run.
* **Problems** (Settings): error reports to the server (`/v1/errors`: the error, the app
  version and the system; off with the switch or `TENKTS_NO_ERROR_REPORTS`), and the *Debug
  log* (`/debug`): the engine's model requests, streamed events and errors, kept in memory.
* **Slash commands** (the desktop's, with its rules): the ☰ button at the left of the message
  box, or a bare `/` (or `\`, which Portuguese uses), opens the grouped menu: *Most useful*
  (My apps, Discover, New, Close, Files, Go online, Help) and *Working* first, then Setup,
  Library, Files & export, Diagnostics, General and Advanced; before a model is set up, only
  what works without one. On a wide stage it also opens a panel beside them with your latest files, apps
  and the gallery (`PanelMenu.swift`). More letters after `/` give the flat list of the names that start
  with them, in the desktop's order: Return runs the highlighted one, ↑/↓ move, Tab
  completes, Esc clears. A command picked from a list runs at once (from the ☰ menu, a
  request being written stays in the box); typed with words (`/theme Bloom`, `/coach off`,
  `/layout save Desk`, `/effort low`), it gets
  them. Each answers to its English name, its name in the interface language and a synonym of
  your own (`/synonyms`). Names and descriptions come from the desktop's locales
  (`Runtime/commands.json`, exported by `scripts/export-commands.py` on every build).
  `/help` lists them; they open the matching screen or act at once (`/settings`, `/theme`,
  `/status`, `/new`, `/close`, `/clear`, `/clear-all`, `/present`, `/rebuild`, `/close-window`,
  `/layout`, `/prompts-show`, `/ask-question`, `/my-apps`, `/discover`, `/app-make-public`, `/app-publish-to-web`, `/app-unpublish`,
  `/published`, `/send-app`, `/send-email`, `/inbox`, `/databases`, `/connectors`, `/security`, `/privacy-log`, `/allowed-domains`,
  `/classification-login`, `/prompt-test`, `/art`, `/import-all`, `/app-export-to-html` (also `/export-app`), `/app-versions`, `/app-delete`,
  `/rename`, `/app-duplicate`, `/app-undo`, `/app-redo`, `/soundfonts`, `/speech`,
  `/purge-deleted-apps`, `/citations`, `/files`, `/export-answer`, `/export-to-powerpoint`,
  `/export-to-pdf`, `/export-all`, `/import-local-db`, `/debug`, `/model-tools`, `/stats`,
  `/welcome`, `/go-offline`, `/go-online`, …). `/model-tools` switches tools off in the library's
  `model_tools_off` row, shared with the desktop. Inside a request, `/r` skips the library, `/w`
  opens the matching saved app in a window beside the app (`/w below 1` says where), `/ws` does
  so without keeping it, `/like-app <name>` builds with what a saved app has, and `/scholar` answers with the Scholar guide, whose sources
  (`set_citations`) are kept with the app for `/citations`. `/open-ui` answers with the OpenUI guide, which builds
  forms, trackers and dashboards in openui-lang (`render_openui`, experimental, as on the desktop): the program
  is kept in an ordinary app page and the renderer (`Runtime/openui_renderer.js`, built by `tools/openui`)
  draws it in the web view. Not on iOS: `/check-update`, `/quit`, `/export-as-widget`.
* **Menu bar** (`MenuBar.swift`; hold ⌘ to see the shortcuts, or on iPadOS 26 swipe down from the top):
  the desktop's bar (`ui/js/menu.js`, `docs/menus`) with its words: File (My apps, Gallery, Ask a question,
  Recent apps, Tinker login and logout, Settings ⌘,), Edit (Undo and Redo App Change: the app's versions),
  App, Share, Groups, View, Tools, Model and Help. Most items run the slash command of the same name, so
  each is there only for the roles and libraries the command is, and Tools, Model, Share and Groups are
  left out when nothing in them is.
* **Keyboard**: ⌘N new app, ⌥⌘N new window (iPad), ⌘O My apps, ⌘G Gallery, ⌘I import an app, ⌘E export
  apps, ⇧⌘A, ⇧⌘P and ⇧⌘E export the screen as a page, PDF or PowerPoint, ⌘L the message
  box, ⌘R rebuild, ⌥⌘R restart the app, ⌃⌘F full screen, ⌃Tab the next open app, ⌘. stop. In the message box Return sends, Shift+Return adds a line,
  and ↑/↓ step through earlier requests. In the choice sheet, 1–9 pick an app and N creates
  a new one.
* **Suggestions while typing** (`Suggestions.swift`, the desktop's `composer/suggest.js`): your saved apps
  (by title or by the request that made them; several of one name are one row, which asks which), public
  apps other people made that fit (asked of the server once typing pauses), and earlier requests, ranked
  as on the desktop (starts with what is typed, then every word starts a word, then contains it), with
  the typed words in bold. A tap opens an app or sends an earlier request again; on a keyboard ↑/↓ move
  through them, Return takes one and Tab puts it in the box to edit. After `/like-app ` they complete the
  name of a saved app.
* **Ask a question** (`Chat.swift`, the desktop's File > Ask a question): a small chat with the model
  about the app on screen, Tinker or anything else, answered in text under the Chat prompt and kept in
  the library. A cross on a question deletes it and its answer.
* **Model and settings** (account menu): provider, API key (kept in the keychain), address,
  model (typed, or picked from the provider's list) and effort, as `/model-login`, `/model` and
  `/effort` do on the desktop. A model login the server gives the account wins unless the
  person turns on *Use my own provider* (or types `/model-login`): anyone but a guest may use a
  provider and key of their own. Signing in to another server turns that off again (the key is kept),
  and a provider of one's own that needs a key this device lacks leaves requests to the server's model,
  as on the desktop. On the server's login only an administrator picks a model it
  leaves open, and the effort is the server's; guests build nothing new (the same roles as the
  desktop; a role the app does not know counts as a guest). Also *Reuse saved apps*,
  *Fix app errors automatically*, and *Pictures*: the largest web picture the model gets (10 to
  150 KB; a larger one fetched with `http_request` is scaled down to fit, `tinker_core::image_fit`)
  and *Leave app pictures out of the context* (`llm::stubs`), as the desktop's Settings > Assistant.
* **The stage**: type a request and send it; the button stops a request in progress. Suggestions come from your earlier
  requests and saved apps. A request first looks in the library like on the desktop: one
  strong match opens, several are offered to pick from (or *Create a new one*), and an
  unsure match is checked with the prompt clarifier when the server gives one. Otherwise the model builds the app, which is
  saved to the library; follow-ups refine it and save a new version. The hammer rebuilds the
  first request from scratch; the arrow restarts the app. Text answers show as Markdown
  (headings, lists, quotes, code), and beside an app as a caption that can be hidden or
  expanded. During a long turn a quiet offer lets you see the app while the model works. A page in the
  browser can be saved as an app with `/save-app`.
  My apps and the Gallery have a Sort menu, and My apps a Show filter (`LibrarySort.swift`).
* **Auto-fix**: when the app on screen reports an error, the model is asked to repair it once
  the errors stop (up to 3 times in a row); with it off, the errors go with the next message.
* **Statistics**: every request is recorded in the library like the desktop's, so `/stats`
  there counts the iPhone and iPad too.
* **Running an app**: in a `WKWebView` with the same runtime as the desktop. An app locked to
  the screen's height (made on a larger window) that turns out taller than the stage gets the
  height it needs and scrolls, so its bottom never ends up out of reach behind the message box
  (`Runtime/*` are copies of `src-tauri/src/widget_*.js|css`, refreshed by every build).
  The `window.tinker` bridge does what it does on the desktop, asking first where the desktop asks
  (*Allow once*, *Always allow <host>* for the web, or *Allow this session*; allowed hosts are kept on
  the server, as on the desktop):
  * `storage`: the same keys for every app, as on the desktop, kept on the server so they follow you
    between devices (a copy on the device answers offline);
  * `ask` (in your language) and `answer`;
  * `fetch` (asks per host), `browse` and `window.open(url)`: the page opens on the stage, over
    the app, with an address bar (back, forward, reload, *Open in Safari*, close), and the app
    is back when it closes; links tapped in an app open there too;
  * `window.open("", name)`: a blank window the app fills itself (a presenter view, a second
    display), found again by its name. It opens as a sheet; on an iPad *Open in a new window*
    moves it to a window of its own, for beside Tinker or another display. Popups show only
    blank pages, open nothing further, and close with the app (8 at most, as on the desktop);
  * `files`: save, list, info, read, open (Quick Look), export (the share sheet picks where), delete;
  * the camera and microphone, after you allow them.

  * `folder` (shared folders) and `connector("apps", …)` (the app library), as above.

  * `connector(id, …)` for the databases, email and plugins set up in `/connectors`, and the MCP servers.

  `readFile`, `writeFile`, `listDir` and `run` answer that they are not available on iPhone and iPad. The model gets the same tools as apps: web requests, opening pages,
  stored files, shared folders and the app library, asking you the same way; also `split_ui`,
  `create_theme` and `create_presentation`.

## The engine

The model clients, tool definitions, system prompt and agent loop are the desktop's
own, in the `tinker-core` crate, reached through `ffi/` (UniFFI). The first build
phase of the target, *Build Tinker core*, runs `scripts/build-ios-core.sh`, which:

* builds `tinker-ffi` for the platform and architectures being built
  (`ios/build/core/<platform>/libtinker_ffi.a`, git-ignored; Release builds use `--release`),
* regenerates the Swift bindings `Tinker/Generated/tinker_ffi.swift` and their C module in
  `TinkerCore/include/` (committed, rewritten only when they change),
* copies the widget runtime and PptxGenJS into `Tinker/Runtime/`, exports the desktop's themes
  there (`themes.json`, when `python3` is available), and copies the sample apps into `Tinker/Samples/`.

It needs Rust (`rustup`) and CMake (`brew install cmake`; whisper.cpp for speech recognition); missing iOS targets are added on the first build. Run it by
hand to build every slice and `ios/build/TinkerCore.xcframework`:
`scripts/build-ios-core.sh [--release]`.
A fresh checkout (no `target/`) builds from Xcode directly: the script gives the C code built
for this Mac (build scripts, `uniffi-bindgen`) `/usr/bin/cc` and the macOS SDK, which
Xcode's environment otherwise hides. Keep `target/` per checkout: a `CARGO_TARGET_DIR` shared
with another checkout breaks whisper.cpp's CMake configure (`add_subdirectory given source "tests"`).

The app uses the engine for everything the desktop decides the same way: the agent loop
(`Conversation`), the library lookup (`rankQuery`, `decideLookup`), saving (`cleanTitle`,
`saveAction`), the error text for the model (`errorContext`), the providers, the window
tiling (`Screen`), saved layouts (`LayoutShelf`), shared folders (`folderTool`), the app
library tools' definitions, custom themes (`checkTheme`, `customThemeTokens`), the page a
published app becomes (`publishBuildPage`, `publishSlug`), remote MCP servers (`mcpConnect`) and the debug
log (`debugEntries`). The
server calls (`rank`, `log_prompt`, `insert_app`, `update_app`, `insert_turn`, ...) are in
`API.swift`; the flow of one request is `StageSession.swift`.

## MIDI

Apps use `navigator.requestMIDIAccess`; the runtime's polyfill calls `midi_access`,
`midi_open`, `midi_close` and `midi_send` (`Bridge.swift`), and `Midi.swift` answers with
CoreMIDI: one client, an input port per opened source (Universal MIDI Packets, split into
messages and sysex put back together) and an output port with `MIDISend` timestamps from
`delay`. Access asks first; system exclusive asks again with its own prompt, and is
enforced here (sent and received). Each app's ports close when its page goes away.
Pairing Bluetooth MIDI devices is out of scope (CoreMIDI lists the ones already paired in
iOS or another app); networked MIDI is not switched on. Received messages carry no `t`.

## Building

Open `Tinker.xcodeproj` in Xcode, pick a team under *Signing & Capabilities* and run.
Plain `http://` servers are allowed (private networks, see `docs/SERVER.md`).

## Uploading to the App Store

`scripts/upload-ios.sh` archives the app (Release), signs it for the App Store and uploads it to
App Store Connect, where it shows in TestFlight once processed; `--no-upload` stops after making
`ios/build/upload/Tinker.ipa`. Raise `CURRENT_PROJECT_VERSION` in the project first (or run it
with `BUILD_NUMBER=11`): every upload needs a new build number. It signs in with the App Store
Connect API key in `.env.macos`, as `scripts/upload-macos.sh` does (`docs/MACOS_APPSTORE.md`).
`scripts/build-ios-testflight.sh` does both in one step: it raises the build number by one (or to the
number given), runs `scripts/upload-ios.sh`, and puts the old number back if that fails; commit
the new number afterwards.

Once, an iOS App Store provisioning profile made with this Mac's Apple Distribution certificate.
Xcode's automatic *iOS Team Store Provisioning Profile* does not do: it is for Apple's cloud
signing, which a key with Developer access may not use, and that key may not make profiles either,
so a team Admin makes it: developer.apple.com → Certificates, IDs & Profiles → Profiles → `+` →
*App Store Connect* (Distribution) → App ID `com.gepsoft.tinker` → the *Apple Distribution:
GEPSOFT,LDA* certificate that expires in November 2027 → name it `Tinker iOS App Store` →
Download, and double-click the file. Another name goes in `.env.macos` as `IOS_APPSTORE_PROFILE`.
A new certificate needs a new profile.

## UI tests

`scripts/ios-ui-tests.sh` runs them all the way CI does (`.github/workflows/ios.yml`): it
starts a `tenkts-server` on an empty folder and the stand-in model
(`TestSupport/stand_in_model.py`), creates the two test accounts and their apps
(`TestSupport/seed.py`, from `TestSupport/apps/`), and runs the tests on an iPad simulator
(or the one named: `scripts/ios-ui-tests.sh "iPhone 16"`). Add
`-only-testing:TinkerUITests/StageTests` to run one suite. A whole run on an iPhone
simulator can stop with "the app crashed" in the middle: the crash is in XCTest's own
logging hook, once the simulator throttles the app's log (XCTest's accessibility queries of
the web views log a great deal). Those tests pass when run again.

`TinkerUITests/StageTests.swift` goes through the main flows on a simulator, in whichever
layout the device has: sign in, open a saved app from a request (or pick it when several
match), refine it, build an app that throws and let auto-fix repair it, open the model
settings, and open a saved app from the library and refine it (full screen and the sheet on
a phone; on an iPad also landscape, the list beside the stage, and Focus).
`BridgeTests.swift` covers what apps and the model reach: storage, `ask`, `fetch` allowed
and refused, stored files and Quick Look, web pages on the stage, a popup, an unavailable call, and the model's own
web request waiting for approval (needs an app titled "Bridge check", whose buttons make
each call, and a stand-in model that calls `http_request` when asked to "fetch the models").
`SettingsTests.swift` covers the theme reaching apps, the welcome tour's samples, the
statistics report and the system prompt library (needs an app titled "Theme check" that shows
the accent it got, and a stand-in model that says "custom prompt in use" when the system prompt
contains "TEST-MARKER"). `CommandsTests.swift` covers the command list, commands with and without
words, `/help`, an unknown command, `/r`, `/w`, `/cw`, `/scholar` with `/citations`, and
`/app-delete` (needs a stand-in model that answers a request offered `set_citations` with a
page titled "Rome" citing "Ab Urbe Condita"). `LocalTests.swift` covers the library on the device: choosing it at
sign-in, building an app there, finding it after a restart, and going back to a server.
`SharingTests` covers the Share menu (making an app public needs a category, publishing a page and
taking it down, sending and the inbox) and the gallery's comments button; it needs the tester's
inbox to hold two apps from the sharer and a comment on "Shared Timer" (`seed.py apps` makes them).
`ConnectorsTests` adds an MCP server (the stand-in model also serves a small one at `/mcp`, token
`mcp-test`), lets the model use its tool after asking, and opens `/databases`.
`SoundFontTests` and `SpeechTests` cover the synthesizer in an app and the two cards.
`FilesTests`, `CreationsTests` (a designed theme, a presentation, a shared folder),
`AccountTests` (creating an account, the debug log) and `OfflineTests` (a kept app without the
server) cover this round's features; `WindowsTests` also saving and opening a layout and the
model opening a saved app beside the one on screen.
`CoachAndDesignTests.swift` covers the prompt coach (suggested, and asking before sending) and
design systems (picking one for new apps, the model writing one with "a design system like",
and the composer's question).
`WindowsTests.swift` covers windows: the model opening a second window that sends the
first a message, dragging the divider, the windows saved with the app and closing one, and
(iPad) *Open Beside* and the multitasking rail (needs a stand-in model that answers "two
windows" with a "Listener" app and a "Sender" window beside it).
`LibraryTests.swift` covers the library: pictures, sharing, versions and making one current,
renaming, deleting with Undo and restoring from Recently Deleted, and Discover (rating a
shared app and opening a copy). It also needs a second account on the server that has made
an app titled "Shared Timer" public. It needs a `tenkts-server`
with an account whose library has an app titled "Counter", and a model; any
OpenAI-compatible endpoint works, including a stand-in that answers `render_ui` calls.
Without the account it is skipped. For example:

```bash
TEST_RUNNER_TINKER_EMAIL=you@example.test TEST_RUNNER_TINKER_PASSWORD=… \
TEST_RUNNER_TINKER_SERVER=http://127.0.0.1:8787 TEST_RUNNER_TINKER_MODEL_URL=http://127.0.0.1:8799/v1 \
xcodebuild test -project ios/Tinker.xcodeproj -scheme Tinker -destination 'platform=iOS Simulator,name=iPad Pro (11-inch) (4th generation)'
```

The model settings for the run come from launch arguments, so the app's own settings are left alone.
