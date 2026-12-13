# Tinker.click 0.9.3

Version 0.9.3 brings **My account**: credit, usage and all your data in one card, with Add credit bought in the app store on iOS and Android. Each request now gets **exactly the tools it needs**, and you can review the tools and prompt parts before the model is asked; when something was left out, the model can ask for it. On Windows, **Add to Start menu** makes a library app a program of its own. Several apps export as one zip and import back, and a prompt on an open app always saves a new version of it. iOS gets the desktop's menu bar and suggestions while typing. On the server, new accounts need an invite code, the clarifier's key stays on the server, and Tinker runs in containers.

## My account

- **View > My account** (`/my-account`), last in the View menu: who is signed in, the plan and credit with **Add credit**, this month's model usage by model and the months before.
- **Your data:** download all your data (a ZIP of the library and everything the server keeps about you, secrets left out), the privacy log and notice, and deleting all apps, all files or the whole account. **Send error reports** moves here from Settings.
- **Running out of credit opens a card** with the credit, Add credit and the last seven days' usage by model. It opens at most once a minute, and only when the server sells credit. The error line points to My account.
- **File > Plan and credit** leaves the menu; My account takes its place.
- **On iOS and Android too,** with Add credit as an in-app purchase (App Store, Google Play) that the server checks with Apple or Google and credits once. A refund takes it back.
- **Settings is shorter:** General and Assistant. Its Privacy and Library sections were already in My account.

## Tools for each request

- **One tool shows the app:** every request is offered `render_ui` or `render_openui`, never both. The prompt clarifier picks it, or it follows from `/open-ui`, the app on screen or the prompt mode.
- **The model can ask for tools left out.** When the clarifier leaves out tools a request could have had, the model can ask for them by name (`request_tools`) or by purpose (`find_tools`). A tool added is ready from the next step, and the system prompt stays as it was, so it stays cached. `run_command` is never added without your yes on the approval card.
- **Review the tools before each request** (a toggle at the top of **Model tools**, off by default): the tools picked are shown on, those left out off, and each can be switched for that request, `render_ui` too, or the request stopped.
- **Review the prompt parts before each request** (in `/prompt-select-system`, automatic mode, off by default): the parts the clarifier picked and those it left out, each switchable for that request.
- **Both review cards say why:** under each row, the clarifier's chance that the request needs it and what was decided ("Clarifier: 82% · Needed"), or why it was settled without asking ("Already used in this conversation", "Always included").
- **A conversation keeps the tools it was offered,** so the prompt stays cached from one request to the next instead of being sent again in full.
- **Better tool choices:** the clarifier is told that apps are shown with `render_ui` or `render_openui`, never as files (a "scientific calculator" no longer picks `write_file`), and talk about the assistant or its prompt no longer brings in unrelated tools.
- **No shared folder, no folder tools** or the prompt's section about them.
- **A selected design system wins** over the window theme and the `--tk-*` tokens, and the model uses the one already in the prompt.
- **The coach asks the prompt clarifier only when turned on:** **Settings > Ask the prompt clarifier**, off by default.

## Apps

- **App > Add to Start menu…** (`/export-as-app`, Windows): a library app as a program of its own, from the Start menu or the desktop, with its own icon and its own place on the taskbar. A running Tinker opens it, and closing the last app window quits Tinker when nothing else is open. It takes the place of Export to desktop widget on Windows.
- **Export several apps as one zip.** The Export apps card has a checkbox per app, Select all and Export selected. One app still saves as an HTML file. **App > Import apps…** (`/import-apps`) adds every app in such a zip to the library. Export app takes Ctrl+E.
- **A prompt on an open app always saves a new version of it,** whatever title the model gives it, so Undo always finds the earlier one. The app keeps its name until you rename it; only `/app-duplicate` makes a new app from one.
- **Follow-ups to an open app never look in My apps.** They improve that app instead of offering "Pick a saved app" or opening another one. Only a conversation's first request looks in the library.
- **Desktop widgets and Start-menu apps** read and write shared data.

## Publishing

- **A library on a server publishes to that server,** which serves the pages on its own site and keeps their shared data. Only a library on this computer uses the gallery server with the web account.

## iOS and Android

Besides the work above:

- **iOS gets the desktop's menu bar:** File, Edit, App, Share, Groups, View, Tools, Model and Help, with new shortcuts: ⌘O My apps, ⌘G Gallery, ⌘I import, ⌘E export, ⇧⌘A/⇧⌘P/⇧⌘E export the screen as a page, PDF or PowerPoint.
- **iOS suggests while you type,** as the desktop does: saved apps, public apps that fit, and earlier requests, with ↑/↓, Return and Tab.
- **An administrator manages invite codes** from the iPhone, iPad and Android apps.
- **The iOS app is called Tinker.click** on the home screen, and uses Apple's recommended symbols for More, Edit, Close app and Settings.
- **The server's model comes back by itself.** The app asked the server for your model only once, as it opened or when you signed in, and took a failed request (no network yet, the server restarting) for "no model": Settings then showed only Provider and API key, with no way back to the server's model until the app was reopened. Now it asks again before a request gives up for lack of a model, each time you come back to the app, and when you open Settings.
- **"Confirm your email address first."** Until a new account's address is confirmed, the app says so in Settings and when you send a request, as the desktop does, instead of asking for an API key.
- **A model picked from Available models sticks (iOS).** Coming back from the list no longer resets the model field, so Done saves it, and the list shows no empty ticked row.

## Desktop

- **macOS:** icons with an Apple counterpart show the SF Symbol, and Settings moves from File to the app menu.
- **The message box:** Up arrow recalls history only from an empty box, and keeps going back once a prompt is recalled.
- **The Local provider** defaults to LM Studio's `http://localhost:1234/v1`.
- **My account's** Your data note sits under its box, so the boxes line up.

## For server administrators

- **New accounts need an invite code,** but the first account and those an administrator makes.
- **Manage invite codes from the Tinker app:** server routes under `/v1/admin/invites` (list, show, create, revoke), the `invites_*` model tools offered only to an administrator, and `tinker.invites` for apps. Every change asks first and is audited without the codes.
- **App > Export gallery…** (administrators): every public app in the gallery saved as one zip.
- **The clarifier's key stays on the server.** The apps' clarifier calls go through `POST /v1/clarifier/v1/systemone`, which adds the login's key and model, so released apps work unchanged and never see it. Per-person limits (120 a minute, 3000 a day), usage counts kept 90 days, and a key TypeSafe refuses pauses its login for 10 minutes. `tinker-cli clarifier-logins usage`, `limits` and `set-limit`, and the limits on tinker-tui's Settings tab. **Rotate every clarifier key once this is deployed.** See `docs/CLARIFIER-PROXY-DESIGN.md`.
- **Turn off the Tinker badge on published pages** with `tinker-cli capabilities off badge` or tinker-tui's Settings tab. See `docs/PAGE-BADGE-DESIGN.md`.
- **New account routes:** `GET /v1/account/usage` (with the last week), `GET /v1/account/data`, `GET /v1/account/library` and `DELETE /v1/account`, which takes the email typed again and refuses the only administrator and a plan that still renews. Payment and usage records are kept.
- **Deployment in containers:** `deploy/containers/` holds the compose file, the tenkts-server and gun-node images, nginx with Cloudflare's real IPs, Litestream backups and example env files. `TENKTS_SERVER_TRUSTED_PROXIES` trusts `X-Forwarded-For` from other hosts, and gun-node listens on `TINKER_GUN_HOST` and `TINKER_GUN_CONTROL_HOST`. See `docs/DEPLOYMENT-CONTAINERS.md`.
- **Publishing on any server:** a server publishes its libraries' pages on its own site (`TENKTS_SERVER_SITE_URL`). Before, any server but app.tinker.click was refused.

## For people who build Tinker

- **Turns record the tools offered, called, granted and asked for** (`tools_offered`, `tools_called`, `tools_granted`, `tool_requests`; library version 29). `/debug` shows each decision and `/stats` sums them up.
- **Designs:** code mode (a `run_script` tool beside direct tool calls), exporting a library app as an app of its own (`docs/STANDALONE-EXPORT-DESIGN.md`), credit on the phones (`docs/MOBILE-CREDIT-DESIGN.md`), the clarifier proxy and the page badge.
- **`docs/floorplan.html`** draws the repository as a building: a room per part of the code, sized by its lines, with doors where parts call each other and a tour of one request through the system.
- **iOS:** build 14 (0.9.3) for TestFlight.
