# Standalone export: a library app as an app of its own

Status: level 1 built (App > Add to Start menu…, `/export-as-app`; see
`app_launch.rs`, `app_shortcut.rs`, `desktop_widgets.rs`). Level 2 is design
only.

As built, level 1 differs from the plan below in two ways: no single-instance
plugin (it would stop a debug build or another `TENKTS_HOME` from running next
to the installed Tinker), so a running Tinker takes apps over a local port it
writes to `instance.json`; and closing the last app window quits Tinker when
its main window is hidden and no widgets are open. Not yet checked with the
Microsoft Store build, where the shortcut would point inside `WindowsApps`.

## The problem

**App > Export to desktop widget** puts an app in a window of its own, but the
window belongs to Tinker. Closing it removes it for good, it lives only as long
as Tinker runs, and it has no icon of its own in the Start menu or on the
taskbar. People expect "export as app" to give them something they can pin,
double-click and keep, like any other program.

## What we have to build on

- `desktop_widgets.rs` / `commands/desktop_widgets.rs`: a widget window loads
  `ui/desktop-widget.html`, which shows the app in the sandboxed `widget://`
  frame. The page answers `storage_get/set` itself (from `localStorage`,
  `tinker:<key>`) and sends every other `window.tinker` call to
  `desktop_widget_call`, which needs Tinker to be signed in and unlocked.
- `widgets::standalone(html)`: the app with the runtime CSS, the kit
  (`tk.*`), the OpenUI renderer and, for `tk.synth`, the built-in SoundFont
  inlined. `/export-answer` already writes this to a file.
- `tinker_core::publish`: embeds the pictures an app reads
  (`tinker.files.*`) into the page as a JSON block, and finds which ones it
  reads (`referenced_ids`, `reads_files`).
- `widget_runtime.js`: the whole `window.tinker` API, speaking `postMessage`
  to whatever hosts the frame. A new host only has to answer those messages.

## Two levels

They solve different problems and can ship one after the other.

### Level 1: an app shortcut (needs Tinker installed)

**Export as app** creates a Start-menu shortcut (and, if asked, a desktop
shortcut) named after the app, with the app's icon, that runs:

    Tinker.exe --app <app_id>

Tinker then starts in the tray, without the main window, and opens the app in
a widget-style window. The window has:

- its own AppUserModelID (`com.gepsoft.tinker.app.<app_id>`), set on the window
  and on the shortcut, so Windows groups it on the taskbar as its own program
  with its own icon and it can be pinned;
- no "close removes it": closing the window closes the app, and the shortcut
  stays. If no other Tinker window is open, Tinker stays in the tray as it does
  today, or quits (a setting; quitting is the default for app launches).

What it needs:

- **Single instance.** No single-instance plugin is in use today. Add
  `tauri-plugin-single-instance` so a second `Tinker.exe --app 7` hands its
  arguments to the running Tinker, which opens (or brings forward) that app's
  window.
- **Argument handling** in `lib.rs`, next to `--autostart`: `--app <id>` means
  "start hidden and open this app".
- **A shortcut writer** (Windows: `IShellLinkW` + `IPropertyStore` for the
  AppUserModelID, through the `windows` crate). The icon is rendered from the
  app's thumbnail, or its first emoji/letter on the theme colour, to an `.ico`
  under `%LOCALAPPDATA%\Tinker\apps\<app_id>.ico`.
- **Signed out or locked**: the window shows the note the widget shows today
  ("Open Tinker to see this app") with a button that opens the main window.

Everything the app can do in Tinker still works (asking the model, files,
folders, connectors, approvals), because Tinker is still the host. This is
most of what people mean by "a separate app", for little code.

### Level 2: a self-contained player (no Tinker needed)

For giving an app to someone who has no Tinker, or keeping one that does not
depend on an account.

**A new workspace member, `player/`**: a small Tauri app (WebView2, no store,
no model client, no speech, no MIDI) that shows exactly one app. It is built
and signed with Tinker and shipped inside Tinker's installer as
`tinker-player.exe`. Expected size: 3–6 MB.

**Export** writes a folder (and offers to zip it):

    <App name>\
      <App name>.exe     the signed player, renamed, unchanged
      app.tinker         the payload (see below)
      icon.ico

plus, optionally, Start-menu and desktop shortcuts to it.

The player exe is copied byte for byte. Appending the payload to the exe, or
changing its icon resource, would break its Authenticode signature, and every
export would show SmartScreen's "unknown publisher" warning. Kept unchanged,
every exported app shares the signature and SmartScreen reputation of one
signed binary. The window and taskbar icon come from `icon.ico` at run time
and from the shortcut.

**The payload** (`app.tinker`, a zip):

- `app.html`: `widgets::standalone(html)`, with pictures embedded as for
  publishing (`publish::embed`);
- `manifest.json`: title, app id, Tinker version, export date, window size, the
  theme tokens (light and dark), the hosts the app may fetch from, and an
  optional `storage.json` seed;
- `widget_runtime.js` is part of the player, not the payload, so a player
  update fixes every exported app that it runs.

**The player** serves `app.html` from its own `widget://` scheme with the same
CSP as `widgets.rs` (shared code: move the CSP and `inject_prelude` into
`tinker_core` or a small shared crate) and answers the runtime's messages:

| `window.tinker` | In the player |
| --- | --- |
| `storage` | `localStorage` in the player's own data folder, one per app (`%LOCALAPPDATA%\TinkerApps\<slug>-<id>`). Export can seed it with the widget's current data ("Include my data"). |
| theme | Light and dark tokens from the manifest, following the system setting. |
| `tk.synth` | Already handled by `standalone()`. |
| `files.list / info / read / url` | Read-only, from the embedded pictures. |
| `fetch` | Only to the hosts listed in the manifest, which the person confirmed when exporting. The first call to each host asks once in a native dialog. |
| camera, microphone | The browser API, after a native "Allow?" dialog. |
| `readFile`, `writeFile`, `folder.*`, `run`, `connectors`, `ask`, `midi`, speech, `invites`, `shared`, `peer` | Not available: "Not available in an exported app. Open it in Tinker for this." |

`ask` stays out: it would need an API key or a Tinker account inside a file
that is meant to be passed around. A later version could let the player sign
in to tinker.click, which would also bring back `shared`.

**Before exporting**, Tinker checks what the app calls (a scan of the HTML for
`tinker.` calls, like `publish::reads_files`) and tells the person what will
not work standalone, suggesting the level 1 shortcut instead when the app
depends on it.

## The export dialog

**App > Export as app…** (and `/export-as-app`):

- Name and icon (preview of the generated one).
- **Kind:** "Shortcut (opens with Tinker)" or "Standalone (works without
  Tinker)". The second is greyed out, with the reason, when the app uses
  something the player cannot do.
- Standalone only: "Include my data", the hosts it may reach, where to save,
  "Make a zip to share".
- Both: "Add to Start menu" (on), "Add to desktop" (off).

The existing **Export to desktop widget** stays as it is; the new item sits
next to it.

## Platforms and builds

- **Windows first.** WebView2 ships with Windows 11 and nearly all of
  Windows 10. The player checks for it and points to the installer if missing.
- **macOS later:** copy `Tinker Player.app` with `app.tinker` in
  `Contents/Resources`. That breaks the bundle's code signature, so the export
  would need ad-hoc signing and would meet Gatekeeper warnings. Not offered in
  the App Store build (`tauri.appstore.conf.json`), whose sandbox would not
  allow it anyway.
- **Linux later:** the player as an AppImage next to the payload.
- **Microsoft Store build:** level 1 shortcuts have to target the packaged
  app's AUMID instead of a path to `Tinker.exe`; level 2 needs the player
  outside the package. Both need checking against MSIX rules before turning
  on.

## Security

- The player has no session token, no library, no keys and no model. The app
  runs under the same CSP and sandbox as in Tinker.
- An exported app is code that people pass around, as an `/export-answer`
  HTML file already is. The difference is that it now opens with a signed exe,
  so the player must refuse everything not in the table above, and must never
  load a payload from anywhere other than next to itself.
- The hosts allow-list is fixed at export. The app cannot change it.

## Order of work

1. Level 1: single-instance plugin, `--app <id>`, AUMID per window, icon
   rendering, shortcut writer, menu item, dialog (kind: shortcut only),
   locales.
2. Shared CSP and prelude code between `src-tauri` and a new `player` crate.
3. The player: payload reading, the `widget://` scheme, the bridge in the
   table above, native dialogs.
4. Export of the standalone kind: the capability scan, the folder and zip,
   storage seeding, signing the player in the release pipeline
   (`RELEASE_PROCESS.md`), shipping it in the NSIS and MSI installers.
5. macOS and Linux players.

## Open questions

- Does the person mostly want level 1 (their own app, pinned, on their own
  computer) or level 2 (an app to give to others)? Level 1 alone may be
  enough for now.
- Should closing the last app window quit Tinker, or leave it in the tray?
- When the app is edited in Tinker later, should a level 2 export offer to
  update itself? (It would need the app id and a way to reach Tinker. Leave it
  out of the first version.)
