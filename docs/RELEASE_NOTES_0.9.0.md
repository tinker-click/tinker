# Tinker.click 0.9.0

Version 0.9.0 is about getting started and signing in. A new animated intro shows what Tinker does on the first start. The log-in and create-your-account cards are redesigned, with Google, GitHub and Apple sign-in, a way to reset a forgotten password, and invite codes. Database connectors can keep personal data away from the model, and long conversations now fit the model's context window. Android and iOS catch up with the desktop, and you can add speech models of your own.

## Getting started

- **A new intro on the first start.** A full-screen animation in the style of the tinker.click site shows what the app does: ask, get a tool, any tool, change it by asking, share it. It ends with a choice: **Show me around** (the tour) or **Skip for now**. Skip intro or Esc jumps to that choice, and with reduced motion only that screen shows. `/welcome` plays it again.
- People with an account or using offline mode don't see it on start-up. After a skip, the chips come back on the next start until there is an account.
- **The tutorial's bubbles** are larger, point at what they describe, and their text has the same weight as the chips.

## Signing in

- **New log-in and create-your-account cards.** The node link is at the top, then Continue with Google, GitHub and Apple (greyed out when the server doesn't offer them), then your email and Continue, the link to the other card, and Run offline. Browser sign-in also works from the first-run tour.
- **Sign in with Apple,** on the desktop, iOS and Android, when the server offers it.
- **Forgot password?** on the email card. The server mails a link that's good for one hour, to a page where you set a new password. Setting it signs out the account's other sessions and confirms the address.
- **Signing in with Google, GitHub or Apple to an address that has a password account takes that account over,** because the provider has verified the address. The password is removed and the account's sessions end.
- **Confirming your email:** where the app used to wait for confirmation, it now shows a card with **Verified!** and **Resend email**. Verified! asks for the model login again, and Resend email mails a new link (at most every two minutes). The app no longer checks with the server every minute.
- When a model is held back until the address is confirmed, the app says to open the mailed link instead of telling you to set up a model.
- **The confirmation email is written in the app's 12 languages,** following the language of the app's interface. So are the pages its link opens, the password reset page, and the end of a Google, GitHub or Apple sign-in.
- **Those server pages** now look like the app's sign-in card, with dark mode.
- **Invite codes:** the create-your-account card has an Invite code box at the top. A code makes the new account a power user with model credit (100 USD by default) and a confirmed address, even on a server that doesn't take open sign-ups. It works with password and browser sign-ups.
- **The create-your-account card** is 10% wider, and its error-reports choice just says "Help us squash the bugs in Tinker.click." (`/settings` keeps the full explanation).
- **The node picker** offers one **Private Node** in place of Full and App-only.
- **A browser sign-in that takes longer than about 15 seconds** no longer runs into "too many requests". The app keeps waiting through it, and explains busy or unreachable servers plainly.
- **Running out of model credit** gives a clean message, and no error report.

## Database privacy

- **Each database connector (SQLite, PostgreSQL, SQL Server) has a Privacy setting,** off by default:
  - **Pseudonymize:** personal columns reach the model as placeholders that turn back into the real values on your computer. Postcodes and birth dates are generalized, and notes are withheld.
  - **Private:** the model gets a summary of each column, never rows, and only counts over groups of at least 5.
- **While privacy is on and the model is elsewhere,** your request, tool results, app questions, Ask a question, name suggestions, the prompt clarifier and coach, and prompt tests are scrubbed of personal data. Apps and replies on screen show the real values.
- **`/privacy-log`** shows what was sent to the model while privacy was on, with the placeholders marked, for 30 days. It can show the real values on screen, and can be cleared.
- The model can't get around it with `run_command` on a protected database.

## The model's context

- **Long conversations fit the model's context window.** Older steps are shortened, then the oldest exchanges dropped, instead of the request failing with "error sending request". `/model` asks for the context window of a provider of your own; with the server's model login, the server sets it.
- **Pictures the model fetches from the web are shrunk** to a size set in `/settings` (75 KB by default, 10 to 150 KB). Large ones are no longer corrupted.
- **Leave app pictures out of the context** (`/settings`, off by default) sends the pictures inside an app's code to the model as short placeholders, so large apps use far less context.

## Speech

- **Add your own speech models from a link or a file.** Under each column of the Speech card, a link field and "Add a file…" add a model:
  - **Listening:** a whisper.cpp `.bin`. Its header is checked, and it also says whether the model is English-only.
  - **Speaking:** a Piper voice, either sherpa-onnx's `vits-piper-….tar.bz2` or a plain `.onnx` with its `.onnx.json` (as on Hugging Face). The plain `.onnx` is converted on your computer, and espeak-ng's data is fetched once if no voice brought it.
  - Added models learn their size as they download, and can be removed along with their files.
- **On iOS and Android,** the Speech screens get "Add from a link…" and "Add from a file…" for Whisper models, plus a Remove button. Piper voices stay desktop-only.

## Working with apps

- **The model's reply floats over an open app** as a one-line note above the message box, instead of appearing under it. It fades after 8 seconds: hovering pauses it and a click pins it. A question stays until you dismiss it. Faded replies collect in a badge on the menu button, which opens the earlier replies.
- **Follow-ups to an open app** no longer show the "made something like this before" list.
- **New slash commands** for the menu items that had none: `/ask-question`, `/export-as-widget`, `/app-make-public`, `/app-publish-to-web`, `/app-unpublish` and `/allowed-domains`. The menu now runs them, so a command and its menu item are available at the same times. When typed, they say why they can't run.
- **Approvals:** allowing for the session also answers the prompts already waiting, so an app that sends several queries at once no longer leaves you a stack of dialogs.
- **Steps per request:** each model login sets its own limit, 30 by default.
- **Make public has a Description box,** filled in with the app's first request. The gallery shows and searches it.
- **Apps made from the one on screen keep its first request,** so the gallery and My apps no longer describe them by the last follow-up. Apps already saved that way are repaired.
- **Open files…** at the bottom of the menu's unfolded Files list opens the file manager.
- **The Status card** names the classification model in use.

## Security

- **Each app runs from its own origin,** so apps can't reach each other's pages or the main window.
- **The camera and microphone** are only granted right after Tinker's own dialog allowed them.
- **SQL Server queries are read-only:** writes and second statements are refused, and every read is rolled back.
- **Every account's model calls go through the server,** so no app is handed the model's API key.

## Windows and the desktop

- **The window bar** is at 30% opacity until you point at it, the selected window included. Buttons are kept out of the top-right corner to leave room for the window handle.
- **You can rename windows,** and the open app's title appears in the main title.
- **On Windows,** web and email links now open in the browser. Long sign-in addresses used to open a folder window instead.
- **The Windows installer** has a new look.

## iOS and Android

- **iOS and Android catch up with the desktop:** database, email and plugin connectors, database privacy and `/privacy-log`, the vault (`/security`), Create database, `/prompt-test`, `/import-all`, `/art`, `/app-export-to-html`, and a context window setting per model. iOS also gets MCP servers' tools in `/model-tools`, the intro, and every new string translated.
- **Android also gets** the shrinking of web pictures, Leave app pictures out of the context, and the Invite code box.
- **The iOS and Android apps** are only told about their own new versions, no longer about the desktop's.
- **Android catches up with the desktop and iOS:**
  - **First start:** the intro, the How it works tutorial, and formal or informal address.
  - **Commands:** `/like-app`, `/rename`, `/app-undo`, `/app-redo`, `/classification-login` and `/classification-logout`, `/save-app` on a web page, and Ctrl+Tab between open apps.
  - **Windows:** parked apps keep running, you can drag apps and windows onto windows, and the set-aside arrow is on each window. The phone's Back button stops an app.
  - **Sharing:** Publish answers, access code and keep or delete, deleting an Ask question, the design system filter, public theme logos, and built-in corner art.
  - **Settings:** Classification, Allowed domains and steps per request. Allowing for the session also answers waiting prompts.

## For server administrators

- **Sign in with Apple:** set `TENKTS_SERVER_APPLE_CLIENT_ID`, `_TEAM_ID`, `_KEY_ID` and `_PRIVATE_KEY` (or `_PRIVATE_KEY_FILE`). The server signs a short-lived client secret with the team's `.p8` key. See `docs/SERVER.md`.
- **Google, GitHub and Apple can be set in the database,** with `tinker-cli signin` or the Settings tab of tinker-tui. Settings there override `TENKTS_SERVER_*`, secrets are sealed, and no restart is needed.
- **SMTP from tinker-tui:** an Email (SMTP) row on the Settings tab sets the host, security, port, user, password, From address and daily limit, sends a test message (t) and clears them (x). It uses the new `tinker-cli mail show`, `set`, `clear` and `test`. Settings there override `TENKTS_SERVER_SMTP_*` and need no restart.
- **Email verification can be turned off** with a `verification` capability (Settings tab, `tinker-cli capabilities`). When it's off, password accounts get their model and clarifier logins at once, and registering confirms the address.
- **The Users tab** marks unconfirmed accounts as unverified, and `v` verifies one (`tinker-cli users verify`).
- **New endpoints:** `/v1/auth/forgot`, `/v1/auth/reset` and `/v1/auth/reset-password` for password resets, and `POST /v1/auth/resend-confirmation`. A forgot-password request gets the same answer whether or not the address has an account. Servers without email say so.
- `/v1/model-login` answers 204 with `x-tinker-unconfirmed` when the address is not confirmed yet. Older apps ignore the header.
- **Charging for the model:** every account's calls go through `/v1/llm`, which keeps the provider key, records each call's tokens and charges prepaid credit at the model's price. A model without a price is free. The new Billing tab and `tinker-cli billing` set prices and credit, and `billing credit-all` (A on the tab) adds credit to every account at once. The Model tab shows a login's price and changes it (p).
- **The Prompts tab** (P, `tinker-cli billing recent`) shows the last 30 model calls through the server, and `b` on a call blocks the person who made it.
- **Invite codes:** the Invites tab and `tinker-cli invites` make batches of codes saved to a text file, show who used which, and withdraw them. A batch can be made for an account (`--user`), for that person to pass on. See `docs/SERVER.md`.
- **New accounts' role** is set on the Settings tab (`tinker-cli default-role`). It overrides `TENKTS_SERVER_DEFAULT_ROLE` and needs no restart. Open sign-up defaults to the user role, and the server warns when it hands out Tools or Model access.
- **New model logins have a 1,000,000-token context window** unless `--context-window` says otherwise. The TUI asks for it after a model is chosen.
- **A release for each app:** `tinker-cli release set` and `clear` take `--platform desktop|ios|android`, and `/v1/health` reports `releases` for all three. The TUI asks which app on v and V.
- **The Users tab** shows the number of apps and turns per user.
- **A verified-user role:** the server reports an account at least a week old as a verified user. For now it has a user's rights. Apps treat a role they don't know as a guest. The permissions matrix and the menus per role (`docs/menus`) include it.
- **nginx:** the sign-in poll has its own rate limit, and the server pages' own security policy wins.
- **site-tui** watches tinker-subscribe and tinker-pages instead of PHP-FPM.

## For people who build Tinker

- **Linux builds need ALSA** (`libasound2-dev`), because MIDI uses it. CI, the release workflow and the build docs now install it. The `.deb` depends on `libasound2`.
- **The Flatpak:**
  - Gets PulseAudio for sound and `/dev/snd` for MIDI.
  - Uses the LLVM SDK extension for libclang.
  - Clears the SDK's default C/C++ flags for the Rust build.
  - Bundles libayatana-appindicator for the tray icon.
  - `build-linux.sh` builds with Flathub's flatpak-builder, and works on WSL.
- **The patched `whisper-rs-sys` reads `CARGO_MANIFEST_DIR` at run time,** so removing a worktree no longer breaks builds in the main checkout. It also links clang's runtime for newer Xcode.
- **The connectors, database privacy and the vault moved into `tinker-core`** (feature `connectors`), and picture fitting too (feature `images`), shared by the desktop and the mobile apps.
- **Every test that writes files gets a folder of its own,** which fixes random privacy test failures on Windows.
- `server-dev-install.sh` makes a plain-HTTP dev install on an internal network.
- Anton and Geist are bundled in `ui/fonts` (SIL Open Font License), because the app's security policy rules out Google Fonts.
- **New docs:** the 1.0 release plan and its to-do list (`docs/RELEASE_PLAN_1.0.md`), and a design for TinkerOS, a minimal Linux image that only runs Tinker.click, with its launch ceremony page (`ui/brand`). Also designs for invite codes, account limits and image creation (the last two not built yet), the external JavaScript libraries apps load (`docs/CDN-LIBRARIES.md`), menus per role (`docs/menus`), and four new chapters in the Tinker Book.
