# Tinker.click 0.9.2

Version 0.9.2 brings **groups**: people on the same server make one, chat in it and share apps into its gallery. Shared data now lives on GUN, so an app's data can be shared with other Tinker users and works offline. Published pages keep their pictures apart from the page, and **Preview as a visitor** shows a page as the web will see it. Pictures can go to the model from the phones, large photos and camera raw files are stored instead of refused, and every app gets **View source** with **Explain**. The privacy log is easier to read and search, SQL Server takes several connections, and Mistral joins the providers. On the server, several processes can share one database, and a round of security fixes closes gaps in sign-in, billing and storage.

## Groups

- **The Groups menu:** My groups, Open a group, New group, Join a group, Share this app with a group, Invitations and requests, and Blocked people, each also a slash command. Strings in all 12 languages.
- **Invite people by address.** An invitation waits for an account with that confirmed address. Someone without an account gets an email in the inviter's name, in their language, saying how to download Tinker and which address and server to sign up with.
- **Ask to join** by the group's name and the owner's address. The answer is the same whether the group exists or not. Owners accept, refuse or block. Blocking is silent and also drops apps sent with **Send to**.
- **A chat for each group,** that only members read and write, sealed from the first message. Every sender is named, with "You" above your own messages.
- **A gallery for each group.** Members share apps from their library into it. The gallery reads each app from its owner's library, so it is always current, and leaving takes away what was shared with you.
- **The Inbox** shows invitations and requests to join above the apps. Its count covers them all.
- **On Android and iOS too:** a Groups tab (a Groups window on tablets) with the list, a group's page, its chat and gallery, and the forms.

## Shared data

- **An app's shared data lives on GUN,** with a Tinker super node on the server that keeps it available. Changes from anyone show up live, and writes made offline are sent later. Pages that kept their data on the server move to GUN on their own. Nobody has to open their app for it.
- **Share its data too.** **Send to…** can share an app's data, so the copy the other person accepts reads and writes the same data as yours.
- **Share > Who has its data…** (`/app-people`) lists who an app's data is shared with. The owner sets what each person may do (change, or only look) or stops sharing. Someone taken out reads nothing written after they left.
- **One key pair per account,** kept on the server, so a laptop and a phone sign as the same owner.
- **Share > Make this app interactive** (`/app-make-interactive`) asks Tinker to add shared data to an app. An app without it now shows why on its Publish card, with the same button. "(Experimental)" is gone from the card.
- **The Publish card explains how to change the rules:** ask Tinker in the message box, then publish again.
- **On Android and iOS too.** iOS keeps its copy of the shared data between starts, as Android does.

## Publishing

- **Preview as a visitor** in the Publish dialog, on the desktop and iOS. It builds the page exactly as Publish would send it and runs it the way the site does: saved data starts empty, and only the page's pictures can be seen. Under it, a list of what the app asked for that a page cannot give, and the errors it reported.
- **Pictures are sent once and kept apart from the page.** Before, a page carried its pictures inside its HTML: slow to load and sent again on every republish. Now each picture is uploaded once and listed by its hash. The page loads at once and the pictures follow.
- **Publish finds the pictures an app uses,** whether its code names them, finds them by file name, or picks them while it runs, and ticks them for you. A picture shown from a shared folder or the web goes along too.
- **HEIC photos publish** as web-sized JPEGs.
- **Apps get `tinker.files.url` and `tinker.folder.url`** for `<img src>`, so a picture is read once and works on a published page.

## Pictures

- **Pictures go to the model from Android and iOS.** The paperclip offers Photos, Files and Paste Picture. Each picture becomes a chip with a thumbnail and is sent upright and sized to fit, as on the desktop.
- **A picture dropped on the message box** is stored with your files and attached as a chip, without asking for a name.
- **Attached pictures are named to the model,** so it no longer looks for them on disk.
- **A large picture is shrunk to fit** the upload limit instead of being refused. A camera raw photo (CR2, CR3, NEF, ARW, DNG…) is stored as the full-size JPEG inside it, turned upright. On every platform.
- **HEIC, HEIF, AVIF, BMP, TIFF and ICO pictures are stored as JPEG,** since not every browser shows them.
- **The fire shows while pictures are processed,** with "Processing image..." under it. On the phones it also shows while the model works, as on the desktop.

## Apps

- **App > View source…** shows the app's code formatted, colored and numbered, with Copy. **Explain** streams in a walk through the code beside it, and its "Lines N-M" scroll the code there. On the desktop, Android and iOS.
- **App > Lock and Edit** (`/app-lock`, `/app-edit`). A locked app stays as it is, errors and all: it is not changed, fixed or deleted until you choose **Edit** again. The menu checks the one in force, and My apps shows a lock beside locked apps.
- **Versions: Try an older version before making it current.** The old version runs on its own, beside the errors it reports and the changes going back would leave out. Restore rows say "Went back to vN".
- **A request is always able to show an app.** A request taken for an answer in words (an email, minutes, a story) could get a page's code shown as text. Now the page is shown.
- **File > Current theme** lists the built-in themes and your own. Other people's public themes appear only while one is in force.
- **My published apps** opens much faster with a library on the server.

## Asking for things

- **Mistral** is a new provider in `/model-login`.
- **Inception (Mercury) is no longer offered.**
- **When the model is very busy,** the server tries again once before anything is sent or charged. If it still fails, the app says so plainly instead of showing "503 The backend is temporarily overloaded".
- **On a private node,** the node's default model is used after switching to it. A provider you picked for another node no longer wins. `/model-login` lists "Default node model" first.

## Privacy

- **View > Privacy log** opens it from the menu.
- **Each entry shows the request it came from** and lists every placeholder once, most frequent first, with its real value when shown. Picking one marks its places in the text.
- **A filter keeps only the entries that hid something,** and lines that hid nothing fold away.
- **The prompt clarifier's questions are logged** when it runs elsewhere, and JSON in an entry is colored.
- **Search** finds entries by what was sent, by the real value behind a placeholder, or by kind, model and tool.
- **Digits inside a decimal number are no longer mistaken** for a tax or card number. Before, a long total could be partly replaced, sending the model a broken number.
- **iOS:** `/w` no longer sends the request to a clarifier elsewhere unscrubbed.

## Databases and connectors

- **SQL Server takes several connections,** to different servers and databases, each with its own sign-in and its own privacy setting. Existing setups keep working as the main connection.
- **Connector settings are kept in memory for 30 seconds.** With the library on a server, a dashboard running many queries at once could be refused and then said its connector was "not set up". A failed read now says why.

## Getting started

- **The intro's last screen offers Create new account and Log in** on the desktop, beside Show me around and Skip for now (now last).
- **No glimpse of the main screen before the intro** on a computer that hasn't seen it.

## iOS and Android

Besides the work above:

- **The inbox count on the message box,** counting apps, group invitations and requests to join. A tap opens the inbox.
- **iOS:** a notification when a request ends with Tinker in the background, **Settings > Reduce motion**, and `/app-make-interactive` typed in the message box.
- **Signing in to another server** forgets a provider picked for the last one (its key is kept).

## Fixes

- **The desktop could start to a blank screen** when a module loaded out of order.
- **After signing in as someone else,** shared data was still signed as the first account.
- **Group gallery: Take out** works again on the desktop.
- **The Inbox badge** counts every app not yet accepted or declined, and updates at once on sign-in.

## For server administrators

- **Payments through Paddle.** A server can sell credit packs and subscriptions through its own billing page, with plan credit reset each period, plan changes, Paddle's customer portal, refunds and chargebacks. In the app, **File > Plan and credit…** appears only when the server sells credit. `paddle-sync.py` reads the Paddle account and sets the server up, and the installer asks for it as its last step. Model logins can have prices of their own. See `docs/PADDLE-SETUP.md`.
- **Several server processes can share one database.** Credit held by model calls, sign-ins under way, password attempts and background jobs are kept in the database instead of in each process's memory. See `docs/DEPLOYMENT-SCALING.md` and `docs/SERVER.md`.
- **Install from prebuilt binaries** with `server/deploy/push.sh`: nothing is compiled on the server, and `update.sh` backs up the database first and puts the old binaries back if the new ones don't answer. It also updates the GUN super node. See `docs/SERVER-INSTALL-PREBUILT.md`.
- **nginx passes a published page's pictures to tinker-pages.** A server installed before 0.9.2 needs one step by hand, described in `docs/SERVER-INSTALL-PREBUILT.md`, "Updates that need a step by hand".
- **Security:**
  - A model call holds all it may cost, so calls side by side can't spend past the credit. On a server with prices, a model without one is refused.
  - Billing credits only what Paddle says was paid for, and a downgrade can't give back credit that was already spent.
  - The billing page's forms carry a key of the session, so a published page can't post them.
  - Only the page the sign-in provider sent the person to can confirm a sign-in.
  - An account whose address was never confirmed is not handed to the address's owner when they sign in with a provider. It is deleted, and they start with their own.
  - Until its address is confirmed, an account can't send email or apps or make, invite to or ask to join groups.
  - Starting sign-ins is limited per address and on the whole server.
  - A new account needs a name, and its address never stands in for one.
  - A library has a size limit (`TENKTS_SERVER_MAX_LIBRARY_MB`, 2048), and a merged file is written straight to disk.
- **The console:**
  - The Overview lists the three newest accounts.
  - The Handles tab lists public themes, and one can be unpublished (`tinker-cli themes`).
  - `tinker-site-tui` and the TUI launchers are installed on the server.
- **Group chats retry soon after a failure** and log why it failed.
- **A Paddle webhook could freeze the server** when it reported an error. Errors are now kept by a thread of their own.
- **HTTPS with nginx and certbot** in `docs/SERVER.md` (the unused Caddyfile is gone). The installer no longer turns on OCSP stapling, which Let's Encrypt ended.

## For people who build Tinker

- **Designs:** groups (`docs/GROUPS-DESIGN.md`), shared data on GUN, payments, keeping deployment costs down and scaling out, a server database beside SQLite (Postgres or MariaDB), and apps loading local library copies first.
- **The super node** (`gun-node/`) has storage quotas and a weekly compaction, and CI runs its tests.
- **iOS** builds the core from Xcode on a cold `target/`, and `scripts/upload-ios.sh` uploads to App Store Connect.
- **Clippy and rustfmt are clean** on Rust 1.99, with the crates keeping their 1.80 minimum.
