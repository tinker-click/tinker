# Tinker for Android

A Kotlin / Jetpack Compose app (`com.gepsoft.tinker`, Android 8.0+, phones and tablets)
that signs in to a `tenkts-server` and lists and runs the apps in your library, over the
same engine as the iOS app (`../ffi`, through UniFFI). It is being brought up to the iOS
app in `../ios`: see `MIGRATION.md` for the plan and how far it has got. Describe a tool and
the model makes it (or a saved app that fits opens), as on iOS, with windows beside the app and
saved layouts, shared folders, slash commands, a browser on the stage and the welcome tour;
the Share menu, connectors (MCP servers), design systems, the prompt coach, system prompts as
parts, files in folders, attachments, SoundFonts, speech (dictation and the system's voices) and
Ask a question, as iOS has them. Answers from visitors work for the page's owner (`SharedData.kt`).
The desktop's own connectors are here too, as on iOS (`tinker_core::connectors` through the engine):
SQLite, Postgres and SQL Server, email (IMAP and SMTP) and an organization's plugins (`connector.toml`),
with their settings kept in the library and their secrets sealed by the vault (`/security`, in the
desktop's format, so a library with a password opens on every device), each database's privacy
(placeholders or only structure for what goes to a model elsewhere, `/privacy-log`), Create database in
`/databases` (and the model's `database_exists` and `convert_datafile_to_db`), `/prompt-test`, `/import-all` for a library on the device and the corner picture's distance
and CSS (`/art`). Paths in the SQLite connector's settings start in Tinker's own folder in the device's
storage (`Android/data/com.gepsoft.tinker/files`). What a phone cannot do stays on the desktop: running
programs, MCP servers started as programs, desktop widgets.

* **Layout**: on a wide screen (600dp and up: tablets, unfolded) the stage fills the
  window, with *My apps*, *Gallery* and the account on its bar's left and *New app* and
  *Close app* on its right; My apps opens over the stage, and opening another app parks the
  one on the stage in a rail on the left (tap to bring it back, hold to close it). On a
  phone there are three tabs, Library, Discover and New, and an app opens on a page of its own.
* **Full screen**: the button on the stage's bar, `/present` or F11 show the app alone, without
  the bars, the message box or the system bars (Back, Esc or the corner's button leave).
  A page's own `requestFullscreen()` works too.

* **Sign in**: server address, then email and password (or *Create an account*), or
  Google / GitHub / Apple when the server offers them (the browser opens; check that the code matches and confirm).
  The session token is kept in `EncryptedSharedPreferences` (Keystore-backed).
* **Your picture** (`Avatar.kt`): picked on the create-account form or in My account (the system photo
  picker; cut to a 256×256 square, JPEG), kept on the server (`/v1/account/avatar`). Without one, the first
  two letters of your name in the wordmark's Anton, ink and blue. It sits in a circle in the bottom-left
  corner: at the left end of the tabs on a phone, at the foot of the rail or the stage on a wide screen;
  tap it for My account. The library on the device has no picture and no name, so none shows there.
* **Library**: your apps, newest first, with search and pull to refresh. On a phone the app
  opens on a page of its own and Back returns to the list. The Sort and Show menus are remembered.
* **Running an app**: in a `WebView` with the same runtime as the desktop. The Gradle task
  `copyRuntime` copies `src-tauri/src/widget_runtime.{js,css}` and `widget_kit.{js,css}`
  into `app/src/main/assets/runtime/` on every build (git-ignored), so unlike iOS there
  is no copy to keep in sync. The `window.tinker` bridge is the iOS app's: storage,
  `ask`, `fetch` and `browse` (after the user allows them), stored files, shared folders,
  the camera and microphone, MIDI and speech (below), the app library, and messages between windows. There is
  no shell or file system beyond the shared folders, as on iOS.
* **MIDI**: apps use `navigator.requestMIDIAccess`; the runtime's polyfill calls `midi_*`
  on the bridge (`docs/midi-protocol.md`) and `Midi.kt` answers with `android.media.midi`
  (USB and virtual devices, hot-plug; each window's ports close with it; system exclusive only
  after the stronger question). `MidiMessages.kt` is the part without Android (validation,
  cutting raw buffers into messages) with JVM tests in `app/src/test`. Bluetooth LE MIDI
  devices need pairing through Android's own settings and `openBluetoothDevice`: not in v1.
  `delay` becomes the `timestamp` of `MidiInputPort.send`; many drivers ignore it.
* **Speech**: apps listen through the page's `SpeechRecognition` and `speech_*` on the bridge
  (`Speech.kt`, `docs/speech-protocol.md`). They speak through `speechSynthesis`, which Android's WebView
  lacks: the runtime installs it, and `Speaker.kt` answers `tts_*` with `android.speech.tts.TextToSpeech`.
* **Languages**: English, German, Spanish, French (and Canadian French), Dutch and
  Portuguese (Brazil and Portugal), as on iOS, following Settings → Apps → Tinker →
  Language (Android 13 and later) or the device's language. The text is iOS's
  (`ios/Tinker/Localizable.xcstrings`) plus what only Android says
  (`strings-android.json`); the Gradle task `copyStrings` makes the app's tables from
  both on every build (`Strings.kt`).

## Building

1. Install Android Studio (it brings the JDK and Gradle) and, on first launch, the
   Android SDK (API 35 platform + platform-tools). Create an emulator or enable USB
   debugging on a phone.
2. *Open* the `android/` folder in Android Studio. It syncs Gradle and creates
   `local.properties`; if it offers to create the Gradle wrapper, accept.
3. Run the `app` configuration.

The build also compiles the engine with `cargo-ndk` and generates its bindings; set
that up once as `MIGRATION.md` (Setting up a machine) says.

Speech recognition (Whisper, `whisper.cpp` through the `speech` feature of the engine) is built by
cmake: install it with the SDK Manager (SDK Tools > CMake, which brings ninja; Gradle puts it on the
`PATH`) or have `cmake` and `ninja` on the `PATH`. On Windows, Gradle also finds the ninja of a Visual
Studio with its CMake tools. It sets `CMAKE_GENERATOR=Ninja` for the Android build only, because the
bindings step builds `whisper.cpp` for the build machine and Android's cmake settings must stay out of
that. `cmake/android-abi.toolchain.cmake` hands cmake the NDK
toolchain for the ABI cargo is building (cmake's `ANDROID_ABI` is not otherwise set), and Gradle copies
the NDK's `libc++_shared.so` next to `libtinker_ffi.so`. Building from Windows relies on the patched
`whisper-rs-sys` in `vendor/` (`vendor/README.md`). No speech model is in the app: `/speech`
(Settings > Speech recognition) downloads one on demand into the app's `no_backup/speech` folder,
or adds a whisper.cpp `.bin` of your own from a link or a file.

Plain `http://` servers are allowed (private networks, see `docs/SERVER.md`). From the
emulator, the host computer is `http://10.0.2.2:<port>`, not `localhost`.

## Release

Release builds are shrunk and obfuscated by R8 (`app/proguard-rules.pro` keeps what
JNA, the engine's bindings and the web views reach by name); the APK is about 27 MB
(both ABIs, with Whisper).

They are signed with the upload key named in `android/keystore.properties`
(git-ignored). Without it they are signed with the debug key, which installs for
testing but which Google Play refuses. To make the upload key once (keep the file and
the passwords somewhere safe; Play cannot replace a lost upload key without a request):

```powershell
& "C:\Program Files\Android\Android Studio\jbr\bin\keytool.exe" -genkeypair -v -keystore tinker-upload.jks -alias tinker -keyalg RSA -keysize 4096 -validity 10000
```

(`keytool` comes with Java; Android Studio's own is in its `jbr/bin`, as above on Windows,
or `/Applications/Android Studio.app/Contents/jbr/Contents/Home/bin` on a Mac.)

Then, next to `settings.gradle.kts`, `keystore.properties`, with the key file's path
(relative to `android/`, or absolute with forward slashes):

```
storeFile=C:/Users/you/Documents/tinker-upload.jks
storePassword=…
keyAlias=tinker
keyPassword=…
```

`./gradlew bundleRelease` makes the bundle for Play
(`app/build/outputs/bundle/release/app-release.aab`), `./gradlew assembleRelease` an
APK. The listing's icon is `play/icon-512.png` (`scripts/export-android-assets.py` makes
it from the iOS icon).

### Uploading to Google Play

`./gradlew publishReleaseBundle` builds the bundle, uploads it and rolls it out to
internal testing, through [Gradle Play Publisher](https://github.com/Triple-T/gradle-play-publisher)
(3.x; 4.x needs AGP 9). It sets the version code itself, one above the highest on Play, so
`versionCode` in `app/build.gradle.kts` needs raising only for bundles uploaded by hand.
`./gradlew promoteReleaseArtifact --from-track internal --promote-track production` moves the
release on (the service account then needs the permission to release to production).

It signs in as a Google Cloud service account, with its JSON key in
`android/play-service-account.json` (git-ignored; anyone with it can publish the app).
Without the file the plugin's tasks are turned off. To set one up once:

1. In Google Cloud Console, in any project, enable the **Google Play Android Developer API**,
   create a service account (no roles needed), and on its **Keys** tab add a JSON key.
2. In Play Console, **Users and permissions → Invite new users**, with the service
   account's email; under **App permissions** add Tinker with *View app information* and
   *Release to testing tracks*.

A new service account can be refused ("The caller does not have permission") for up to a
day; saving a small change to the store listing is said to hurry it along.
`./gradlew :app:processReleaseVersionCodes` checks the key without uploading anything (it
only asks Play for its version codes).

## Layout

| File | iOS counterpart |
|---|---|
| `Api.kt` | `API.swift` |
| `AppModel.kt` | `AppModel.swift` |
| `SecureStore.kt` | `Keychain.swift` |
| `LoginScreen.kt` | `LoginView.swift` |
| `MainScreen.kt` | `MainView.swift` (with the stage's bar, the rail and the overlay) |
| `Workbench.kt` | `Workbench.swift` |
| `LibraryScreen.kt` | the phone's list, the account menu, an app on a page of its own |
| `LibraryApi.kt`, `LibraryActions.kt` | `LibraryAPI.swift`, `LibraryActions.swift` |
| `LibraryViews.kt` | `LibraryViews.swift` (pictures, the app's menu, versions, Recently Deleted, Discover) |
| `LibraryOverlay.kt` | `LibraryOverlay.swift` (My apps and the Gallery over the stage) |
| `Local.kt`, `Offline.kt` | `Local.swift`, `Offline.swift` |
| `WidgetWebView.kt` | `WidgetWebView.swift` (and app pictures, `Thumbnail`) |
| `Bridge.kt` | `Bridge.swift`, `LibraryTools.swift` (what `window.tinker` reaches) |
| `Approvals.kt`, `Permissions.kt` | the approval sheet in `Bridge.swift`; Android's camera and microphone permissions |
| `Files.kt` | stored files and meta entries in `Bridge.swift` |
| `Themes.kt` | `Themes.swift` |
| `StageSession.kt` | `StageSession.swift` (a conversation with the model through the engine, the windows, `tinker.peer`) |
| `Windows.kt` | `Windows.swift`, `Layouts.swift` (tiled windows, the phone's tabs, saved layouts) |
| `Stage.kt` | `StageView.swift`, `MarkdownView.swift` (the stage, the message box, the answer) |
| `ModelConfig.kt` | `ModelConfig.swift` |
| `Settings.kt` | `ModelSettingsView.swift`, `Prompts.swift`, `SharedFoldersView` |
| `Commands.kt`, `CommandViews.kt` | `SlashCommands.swift`, `CommandViews.swift` (and the library as one file) |
| `Folders.kt` | `SharedFolders.swift` and the engine's `folders.rs` (over Android's document trees) |
| `Presentation.kt` | `Creations.swift`'s `create_presentation` |
| `Browser.kt` | `Browser.swift` (the page over the stage, popups) |
| `FilesView.kt` | `FilesView.swift` (stored files, in folders) |
| `Attachments.kt` | `Attachments.swift` (documents and pictures attached to the message box: Photos, Files, Paste Picture) |
| `SoundFonts.kt` | `SoundFonts.swift` (`tk.synth`'s fonts; served through the web view's request interception, not a URL scheme) |
| `Speech.kt`, `SpeechDownload.kt` | `Speech.swift` (the `/speech` models: catalog, resumable download, `speech_status` / `speech_transcribe`) |
| `Diagnostics.kt` | `Diagnostics.swift` (error reports, the debug log) |
| `Midi.kt`, `MidiMessages.kt` | `Midi.swift` (`navigator.requestMIDIAccess`) |
| `Welcome.kt` | `Welcome.swift` |
| `Strings.kt` | `String(localized:)` and the string catalog |
| `Chat.kt` | `Chat.swift` (Ask a question) |
| `AppPrompts.kt` | this app's prompts, in `CommandViews.swift` |
| `ComposerMenus.kt` | `PanelMenu.swift` and the command menu (the ☰ button's two menus) |
| `FullScreen.kt` | a page's own `requestFullscreen()` |
| `Motion.kt` | Settings > Reduce motion |
| `Notifications.kt` | a request that ends while Tinker is in the background; `InboxWatch` (`InboxWatch.swift`: the inbox checked, its count on the message box) |
| `SharedData.kt` | `SharedData.swift` (`tinker.shared`) |
| `Speaker.kt` | none: iOS's web view has `speechSynthesis` |
| `Tabular.kt` | CSV and Excel files attached to a request (`Attachments.swift` and the engine on iOS) |
| `Update.kt` | `Update.swift` |
| `DesignSystems.kt` | `DesignSystems.swift` (/design-systems, the model's design-system tools, the composer's question) |
| `Coach.kt` | `Coach.swift` (the prompt coach) |
| `Chatter.kt` | `Chatter.swift` (what the model is saying, under its activity) |
| `CornerArt.kt` | `CornerArt` and `CornerArtSettings` in `Themes.swift` |
| `Prompts.kt` | `Prompts.swift` (system prompts as parts, the automatic prompt) |
| `EarlierRequests.kt` | `/prompts-show` in `CommandViews.swift` (requests with their follow-ups and what each took) |
| `Feedback.kt` | `Feedback.swift` |
| `Sharing.kt`, `SharingApi.kt` | `Sharing.swift`, `SharingAPI.swift` (the Share menu: public, a web page, send, inbox, published) |
| `GalleryComments.kt` | `GalleryComments.swift` |
| `ThemeSharing.kt` | public themes in `Themes.swift` |
| `Connectors.kt` | `Connectors.swift` (MCP servers, /connectors) |
| `DataConnectors.kt` | `DataConnectors.swift` (databases, email and plugins in /connectors; data privacy, /privacy-log) |
| `Security.kt` | `Security.swift` (the vault, /security) |
| `Databases.kt` | `Databases.swift` (/databases, Create database) |
| `Intro.kt` | the desktop's `ui/js/intro.js`, run from the copied files in a web view (`intro-shell/` stands in for what it imports from the desktop) |
| `Tutorial.kt` | `Tutorial.swift` (How it works) |
| `LiveWebs.kt` | `LiveWebs.swift` (parked apps keep running, off screen) |
| `Classification.kt` | `/classification-login` and Allowed domains, both cards on the desktop |
