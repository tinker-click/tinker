# Tinker.click 0.6.0

Version 0.6.0 adds design systems, a prompt coach that helps you write a better first request, real instruments for music apps, folders for your files and a way to send apps to other people. You can also build prompts from parts and watch the model work while it answers. Windows can be arranged into layouts that you draw yourself. Accounts now have three roles, and Tinker comes to Android.

## Design systems

- **Make your own.** Ask the model for a design system based on a website or a picture. It records the colors, the fonts for each role and a guide to sizes, spacing, components and tone. Design systems are saved with your account.
- **23 built in.** Tinker.click comes with design systems such as Studio White, Faceplate, Luminous Docs, Midnight Console and Primary Blocks. They are read-only. Saving one under a new name gives you your own copy to change.
- **Choose one for new apps.** From your second app on, a row above the message box suggests design systems until you pick one or choose **Skip it**. It never holds your request back. The design system you picked is used for every request.
- **Design systems card** (Tools > Design systems, or `/design-systems`). Lists all of them with their colors. You can edit, delete or select one, or add it to a single request.

## Prompt coach

- A short first request such as "timer" or "mood tracker" shows **Make this request better…** among the suggestions. It opens questions under the message box, and each answer adds a sentence to your request, which you can still edit.
- **Ask before sending** (in `/settings`, off by default) shows the questions as buttons when you send a short first request. The request goes once the questions are answered, or straight away with **Do it anyway**.
- The coach covers many kinds of app: games, planners, trackers, calculators, websites, forms, maps, music, recipes, budgets, workouts and more. It works in every interface language and does not call the model.
- `/coach on` or `/coach off` turns it on or off.

## Music apps play real instruments

- Generated apps can play notes with **tk.synth**, a General MIDI synthesizer that uses a SoundFont. A small font comes with the app.
- **SoundFonts** (Tools > SoundFonts, or `/soundfonts`) downloads larger fonts from their authors (SoniFont, GeneralUser GS, MuseScore General) and adds fonts from a link or a file (`.sf2`, `.sf3`, `.dls` or a zip). Open apps switch to the new font immediately.

## Files in folders

- Stored files can be kept in folders. You can create, rename, move and delete folders, and import whole folders from your computer by picking them or dragging them in.
- A zip file dropped on the message box or in `/files` is unpacked into a folder named after it.
- `/files` is now a file explorer with a folder tree, a path bar, a right-click menu, Icons, List and Details views, renaming in place, multiple selection and dragging to move.
- **Use** in the Files card attaches the file above the message box, as picking it from the composer menu does.
- The composer menu's files row has a **more…** link to the Files card.
- In the hamburger panel, **more…** under Files opens a folder browser in place. Folders open there, and clicking a file attaches it.

## Sharing

- A new **Share** menu, between App and View, has **Make public…**, **Publish to the web**, **Unpublish**, **My published apps…**, **Send to…** and **View Inbox**.
- **Send by email…** writes an email about the app on screen, with the address of its published page when it has one. If the library's server is set up to send mail, the server sends it in your name. Otherwise your email app opens.
- **Send to…** (`/send-app`) sends a copy of the app on screen to someone on the same server by email address, with an optional note.
- **Inbox** (`/inbox`) lists the apps sent to you, with their picture, sender, time and note. **Accept** copies an app into your library as a private app; **Decline** throws it away.
- **Make public** asks you to pick a gallery category, next to a preview of the app's gallery tile.
- **Comments.** Each app in Discover has a button that shows all its comments.

## Prompts

- **Built from parts.** The built-in prompts are now made of sections. Your own prompt is a list of parts: a built-in section as it is (it follows updates), a section with your changes, or your own text. Prompts saved as plain text are split into parts the first time they are opened.
- `/prompt-select-system` edits a prompt by its parts, adds new prompts, and shows the full prompt that is sent with its size. **Your prompts** shows the model each prompt uses.
- **OpenUI apps (experimental).** A new built-in prompt builds forms, trackers, dashboards and lists from ready-made components, and they appear while they stream. Write `/office` anywhere in a request to use it.
- `/scholar` always writes a new answer with sources instead of reopening a saved app.

## Windows and layouts

- **Layouts card** (View > Layouts, or `/layout`). Lists your saved layouts, which you can import, export or delete (with Undo). You can draw a new layout in the style of a tiling window manager: a **+** on any side of the square or of a window adds a window there. **Save current layout** saves the windows on screen, and **Use** opens the chosen layout. A new shelf starts with three examples: Single window, Two columns and Work.
- **A selected window.** One window is always selected. Apps you open or make go into it and replace what it showed, and the other windows stay where they are. Use `/w` to send an app to the next window instead.
- **Moving apps.** Dragging a window's grip onto another window moves its app there without changing the tiling. An app set aside can be dragged from the rail onto a window.
- The split arrows on a window's bar add an empty window to its right or below it. The **✕** closes the app in a window first and the empty window second.
- **Zoom.** Ctrl/Cmd **+** and **−** zoom the apps on the stage, and Ctrl/Cmd **0** resets the zoom. The zoom level is remembered.
- Layout files now end in `.tinker-layout`. Older `.tenkts-layout` files still open.

## Roles

- Accounts have one of three roles, besides administrator:
  - **Power user:** everything except the Model menu.
  - **User:** makes and changes apps, themes and design systems, shares apps and changes settings. There is no Tools menu, debug window or Model menu.
  - **Guest:** the gallery and their own copies of apps, which they can run, rename and delete. There is no message box.
- Items a role can't use are left out of the menus and the `/` menu, and their shortcuts do nothing. The server checks the role as well. `docs/permissions.html` lists what each role can do, menu by menu.

## Themes and art

- **Custom themes follow your account,** so every device signed in to it has them.
- **Public themes.** `/theme` shows the built-in themes, your own themes (each with **Make public** or **Unpublish**) and themes other people have made public.
- **Corner art** has separate horizontal and vertical distances, with a **Same both ways** option, and its card is smaller.

## Android and iOS

- **Tinker for Android.** The Android app now runs Tinker's own engine. It works in the same languages as iOS and has the iPad-style workspace on tablets and tabs on phones. It covers making apps with the model, the library and gallery, windows and layouts, slash commands, stored files, sharing, connectors, databases, design systems, SoundFonts, the prompt coach and the roles. A library can be kept on the device without a server. With a server, apps you have opened are still available offline.
- **iOS catches up with the desktop.** It now has the chatter box, the prompt coach, design systems, prompts built from parts, OpenUI apps, folders for stored files, attached documents, SoundFonts, connectors to remote MCP servers, `/databases`, the Share menu, public themes and comments in Discover.
- On iOS, music apps play even when the ringer switch is set to silent.

## Watching the model

- **Chatter box.** Click the spinner while the model is working to see its thinking, text and tool calls as they stream. It shows "Waiting for the model…" until the first output arrives and closes when the turn ends.
- When a turn ends or fails while you are in another app, a system notification shows the task's name.
- If a model sends nothing for 120 seconds, the turn stops with an error suggesting you try again or pick another model. Replies that keep streaming are never cut off.

## Fixes and smaller changes

- **Duplicate** (App menu, or `/app-duplicate`) copies the app on screen under a new name. Its layout, citations and picture come with it.
- File > Recent numbers its entries, and the number is the entry's shortcut.
- Full screen, Set aside and Close now sit in a small box beside the message box. The corner "Send feedback…" link is gone; use Help > Send feedback instead.
- View > My prompts is now called **Prompts**.
- Creating an account says you must be 16 or older and links the privacy notice. Settings links it too.
- **Send error reports** can be turned off in `/settings` and when you create an account. A library on your own computer never sends error reports.
- The theme's corner art stays behind the message box in small windows.
- OpenUI is now the default for forms, calculators, trackers and dashboards. HTML is still used for drawing, animation, timers and drag and drop.
- Claude's system prompt is cached across conversations, which makes requests cheaper.

- Apps you set aside are still there after a restart.
- Confirmation dialogs work again.
- Cards no longer leave event listeners behind that ran on the next card.
- The window no longer freezes while you type with a library on a server, or when the chatter box opens.
- The composer menu loads only the pictures it shows, without slowing the window, and its button lines up with the first line of the message box.
- The sample apps in the first-run tour can be opened before you sign in.
- A gallery app keeps room for its rating bar while it loads, so the page no longer jumps.
- A reviewer's stars in Discover are no longer replaced by the date.

## For server administrators

- Tinker.click can be built as a Flatpak for Linux (see `flatpak/` and `scripts/build-linux.sh`).
- A Microsoft Store build of the Windows installer: `build-installer.bat store`.
- With SMTP set up (`TENKTS_SERVER_SMTP_*`, `TENKTS_SERVER_MAIL_FROM`), the server sends **Send by email** messages at `POST /v1/mail/send`. Each account can send at most `TENKTS_SERVER_MAIL_DAILY_LIMIT` emails a day (see "Sending email" in `docs/SERVER.md`).
- The server checks each account's role on every request.
- The server keeps sent apps until they are accepted or declined, with at most 100 in each inbox. It also serves public themes at `GET /v1/public/themes`.
