# Tinker.click 0.9.1

Version 0.9.1 is a smaller release that tidies up 0.9.0. The message box always answers with an app, `/stats` is open to everyone, and the last English strings are translated. **Update now** works from fixed download names, the Mac gets an App Store build, and Android and iOS close their remaining gaps with the desktop. Server administrators can see which version and system each person runs.

## Asking for things

- **The message box always answers with an app.** A request such as writing meeting minutes could be routed to a plain chat answer, which then said you had used File > Ask a question. Now only **File > Ask a question** chats, on the desktop and the mobile apps.
- **`/stats` for everyone with a model** (every role but guests), on the desktop, Android and iOS. It reports your own requests, and is no longer a Tools menu command. An administrator on a server gets the whole server's numbers, with how many people made requests and were active lately, but never anyone's prompts or app titles.
- **The strings that were still in English are translated:** the Esc and Enter hints on dialog buttons, the desktop widget's start error, and 49 error messages (layouts, PDF export, sharing, zip files and drops, prompts, databases and ratings). Portuguese (Brazil) gets its word for "Usual".

## Updating

- **Update now opens the download page when the update isn't uploaded yet.** Before, the card flashed an error and relabelled its button, so pressing it looked like nothing happened.
- **Releases are published under fixed names** (`Tinker-click.exe`, `Tinker-click.dmg`, `tinker-click.deb` and so on), so the downloads page never needs new links and **Update now** always gets the newest file.
- **The macOS disk image** has a new background in the site's design.

## The Mac App Store

- **A Mac App Store build of the desktop app.** It is sandboxed, so:
  - the App Store updates it: there is no update card;
  - it starts at login the way the App Store expects;
  - it has no `run_command`, and doesn't start local MCP servers.

## iOS and Android

- **iOS:** the model gets `database_exists` and `convert_datafile_to_db`, so it checks for a shared database before changing one, and can make a database from a stored CSV or Excel file (asking every time, as the desktop does). It also gets `read_window`.
- **Android:**
  - Also gets `database_exists` and `convert_datafile_to_db`.
  - **Use my own provider** for anyone but a guest, as on iOS: `/model-login`, `/model-logout`, `/model` and `/effort`. Running out of the server's credit is explained in the app's language.
  - **The keyboard no longer squashes the message box** under its suggestions. On a short screen the wordmark and the welcome tour step aside.
  - **On narrow phones** the message box's buttons go under the text.
  - **The intro's first scenes** are no longer blank.
  - Targets Android 16 (API 36), for Google Play.

## The web version

Tinker in a browser, for showing and internal use, is getting ready for `demo.tinker.click`:

- **It uses a Tinker node's model,** through the node's model login, so every call is the node's to meter and charge. It has no provider key of its own.
- **People can sign in with their accounts on the node** (`TENKTS_WEB_ACCOUNTS=node`): each browser's library and model come from there, and the gallery is the node's. Opening a public app copies it into your library on the node.
- **It loads only the language in use,** not all twelve: a page load drops from about 140 requests to about 60.
- **OpenCode Go** gets the conversation's session id, which it requires.
- **Safer on a shared domain:** the session cookie is `__Host-` over https, so a published page on tinker.click can't plant one, `TENKTS_WEB_APP_HOST` serves generated apps from a domain of their own, and sign-in is limited to 30 attempts a minute from one address. See `docs/WEB-DESIGN.md`.

## For server administrators

- **The Users tab shows each person's app version and operating system.** The apps send them with their requests, and the server keeps them per session. The Enter detail view lists every device, and `tinker-cli users list` returns them as `clients`.
- **The Users tab lists accounts by name,** ignoring case, with unnamed accounts last.
- **The server stops within 5 seconds** of being told to, instead of hanging until systemd kills it after 90 seconds (the web version's event stream kept connections open).
- **The server pages** take the Tinker Click look: flat paper cards, and ink buttons that turn blue.

## For people who build Tinker

- **A whole release in one document,** `docs/RELEASE_PROCESS.md`: build and sign, upload, announce.
- **`sign-update.py`** copies each installer into `dist/updates/` under its fixed name, signs the ones the updater installs and points `latest.json` at them. `build-macos.sh dmg` and `build-linux.sh` run it as their last step. A file already in `dist/updates/` is signed in place.
- **`build-installer.bat` signs with SSL.com eSigner** when `ES_USERNAME`, `ES_PASSWORD` and `ES_TOTP_SECRET` are set (`ES_CREDENTIAL_ID` only for an account with several certificates), then signs for self-update. It builds only the NSIS setup by default; `msi` builds the MSI and `all` both.
- **The Mac App Store build:** `scripts/build-macos.sh appstore [--upload]`, and `scripts/upload-macos.sh` uploads to App Store Connect with an API key from `.env.macos`. The build checks the provisioning profile is for its bundle. See `docs/MACOS_APPSTORE.md`.
- **Android uploads to Google Play** with `./gradlew publishReleaseBundle` (Gradle Play Publisher, internal testing), using a git-ignored service account key.
- **The database search moved into `tinker-core`,** shared by the desktop, iOS and Android.
- **New design:** payments, with Paddle checkout in the browser and credit added from its webhooks (not built yet).
