# Tinker.click 0.7.0

Version 0.7.0 lets published pages collect answers from their visitors and puts apps on your desktop as widgets. You can ask questions in a chat card, build a new app from a saved one with `/like-app`, and drop spreadsheets straight into a request. A new prompt clarifier makes vague requests clearer and sends the model only what a request needs. Tinker.click also has a new look, and iOS and Android catch up with the desktop.

## Answers from visitors (experimental)

- **Published pages can collect answers.** A published app can take bookings, sign-ups, votes and the like from the people who visit it. Ask the model for one and it sets this up. Each slot can be claimed only once, so nothing is booked twice.
- **Your answers, in your app.** The owner sees every answer, and who sent it, in the original app.
- **Publish dialog.** It lists what the page collects and lets you set an access code. You can also choose what happens to the answers when you publish another app under the same name, and whether to delete them when you unpublish.
- **After unpublishing,** answers are kept for 30 days unless you delete them. Before you publish, the app works with a local draft.

## Desktop widgets

- **App > Export to desktop widget** puts the app on screen in a small window of its own. It follows the theme and asks for the same approvals as in the main window.
- A bar appears when you hover over a widget. It moves the widget, pins it on top, opens it in Tinker or removes it. Widgets reopen where you left them at the next start.
- **Tray icon.** Tinker now has a tray icon with Show and Quit. Closing the main window while widgets are open hides it to the tray.
- **Run at startup** (in Settings) starts Tinker when you sign in. If you have widgets, it starts in the tray and shows only them.

## Ask a question

- **File > Ask a question,** or the speech-bubble icon beside the message box, opens a chat card for questions about the app on screen, Tinker or anything else. Questions are on the left, and the one you picked and its answer are on the right.
- Answers are text only and come from a new **Chat** system prompt, which you can edit in Model > System prompt.
- The chat is saved in your library, up to the last 100 questions, so it is still there after you quit and follows you to every device on the same server. **New chat** empties it.

## Building on what you have

- **`/like-app`.** Add it to a request with the name of a saved app, as in "a countdown for my workouts /like-app pomodoro", to build a new app with what that one has. Part of the name is enough, or use quotes for several words. Suggestions list your apps, and **Tab** completes the name. If several apps fit, Tinker asks which you meant. Use it more than once to name several apps.
- **Spreadsheets in a request.** CSV and Excel files you drop on the message box are stored with your files and attached above it, with no dialog asking to create a database. When you send the request, the model can query all the attached spreadsheets as one database, without asking for approval. These databases are removed after 7 days.
- **This app's prompts.** A document button beside the message box lists the prompts that made the app on screen, to copy or use again.

## Sharing prompts

- **Make public** has a new switch under the preview to make the app's prompts public too. It is off by default. Apps that are already public keep showing their prompts.
- A copy opened from the gallery keeps its owner's public prompts, credited to them, ahead of your own.

## Prompt clarifier

- **Clearer requests.** When a server has the clarifier set up, it helps the prompt coach. A short first request that could mean several things, such as "a tracker", gets "What do you mean?" first and then the questions for that kind of app.
- **The right prompt and tools.** The clarifier picks the prompt for a conversation's first request: Scholar when an answer needs sources, OpenUI for a simple form or list, Chat for a question answered in words, and otherwise your usual prompt. On each request it also leaves out tools the request clearly won't need.
- **Automatic prompt.** A new option, the first row of `/prompt-select-system`, off by default. The clarifier composes each request's prompt from only the parts and tools it needs, the same way whichever prompt is your default. Picking a prompt in the list turns it off.
- **Checking saved apps.** When it is unclear whether a saved app fits a new request, the clarifier decides from the apps' titles and requests, and the main model is never asked. The **Checking saved apps** section of the model card is gone. Without an answer, one uncertain match is offered as a choice.
- **Model > Test…** (`/prompt-test`, administrators only) sends one request under both the manual and the automatic prompt and compares their sizes, tokens, times and apps. It also shows the score for every part and tool.
- `/debug` shows each clarifier query and every routing, tool, prompt and coach decision, with the reason.
- If the clarifier is off, slow or failing, the coach's own rules and your prompt work as before. With the automatic prompt on, a request that gets no answer goes with the usual built-in prompt.

## Prompts and windows

- **Markers in prompts.** Parts of a prompt can hold markers such as `<now/>` and `<window_count/>`, which each request replaces with the current value. Date, time, weekday, timezone, language, theme, model, OS, shell, home folder, folders and tools work too. The New part editor lists them with their values now.
- **Multiple windows.** A new built-in prompt, **Multiple windows**, is used in place of Compact when more than one window is on screen. The model can read what any window shows with a new tool, so it can change or merge a window it did not write.
- The Layouts card now numbers windows from 0, as the tools do.
- **`/office` is now `/open-ui`.**
- The "when" word patterns on prompt parts and their **Matching patterns** screens are gone. The clarifier replaces them.

## A new look

- **New logo and icons.** The title bar has the tinker.click wordmark, and the window, tray and installer icons have the strand mark on a white tile.
- **Tinker.click theme.** Warm cream paper, near-black ink and an electric blue accent, with the thinking orb in the corner. It is first in every theme list and is the default if you have not picked a theme.

## Library and inbox

- **Sort and filter.** My Apps sorts by recently used, most used, newest or name, and can show all apps, only yours or only downloaded ones. The Gallery sorts by recently updated, top rated, most rated or name, and can filter by the built-in or public design system an app was last changed with (others show as None). Each choice is remembered.
- **Inbox notifications.** Tinker checks the inbox at startup and then every few minutes (Settings > General > Check the inbox every, 10 minutes by default). A new app gets a system notification while you are in another app, or a message above the message box while you are in Tinker.
- **New gallery categories:** Science, Exploration and Art.
- **Delete all my files** (Settings > Library > Files) shows how many files and folders you have stored and deletes them after a clear warning.
- The Published card can open the page in the browser.
- **Long lists load as you go.** Discover, My Apps and your stored files now show a page at a time and load more as you scroll, with search, filters and sort done on the server. Pictures load only when they come into view, in Discover, My Apps, the inbox and the Icons view of your files. In a large folder, Select All and Shift-click cover the files loaded so far.
- **Lighter on the network.** The message box menu, suggestions and inbox checks ask only for what they show. Themes fetch a logo only when you use the theme, and design systems fetch a guide only when you read one. On Android and iOS, the app list downloads only the apps that changed.
- **Pages with visitors stay light.** A published page that collects answers now downloads only what changed, not all its answers each time someone sends one.

## Android and iOS

- **Android catches up with the desktop.** It now has Ask a question, Send by email, Zoom, Duplicate, selected windows, the Sort and Show menus, Delete all my files, Reduce motion, inbox notifications, this app's prompts, attached spreadsheets, answers from visitors for owners, zip files unpacked into your files and a notification when a request ends in the background. The hamburger opens its panel and the commands together, as on the desktop.
- **iOS catches up too.** It now has Ask a question, sharing prompts when making an app public, answers from visitors, and Save current and Import in the Layouts sheet. A library on the device no longer sends error reports.
- **Both** have the prompt clarifier, the automatic prompt, prompt markers, the Tinker.click theme and `/open-ui`.
- **Update reminders.** When the server announces a newer version, both apps offer Download, Later (for a week) and Skip this version, or Download and Not now when your version is below the minimum.

## Fixes and smaller changes

- **Reduce motion** (Settings > General): System, On or Off. It stops animations, transitions and background blur, for slower computers. The thinking orb is drawn once, standing still.
- **See the app during a long turn.** Every 15 seconds while the app on screen is veiled, a quiet pill offers to continue working and let you see it. Clicking it lifts the veil for the rest of the turn.
- View > **Show the app full screen** replaces Present app, right under Toggle full screen.
- **Reuse saved apps** is no longer a setting: a new request always looks in the library first.
- `/delay` is gone. Saved apps open at once.
- `/effort` appears only when you use your own Anthropic login. While the official Tinker.click provider names a model, `/model` is left out too.
- App > **Export app…** replaces Save as and Export answer.
- The Design systems card shows the one new apps use at the top, or says that they don't use one.
- **Public design systems.** On a server, your own design systems have **Make public** and **Unpublish**, and a list in the Design systems card switches to the ones other people made public. Using one gives you your own copy, which you can change and share. This works on the desktop, iOS and Android.
- **Built-in design systems are read-only.** They can't be changed or shared. **Copy…** asks for a new name, which nothing in your list may have, and gives you your own copy to change and share.
- Menus are tidier: Themes sits above Settings, the App menu's exports are in one order, and Tools > Task mode is last. The Set aside button is now only an icon.
- The prompt coach's row comes first in the suggestions, so a long history no longer pushes it out of sight.

- When the model's provider is too busy to take a request, Tinker now says so in plain words and suggests how long to wait before trying again.
- Generated apps fail less often: Tinker now accepts the most common slips they make when calling the widget kit.
- A page that needs its answers while the model is still working now waits instead of showing an error.
- Signing out clears the whole screen first, so nothing of the last person stays there.
- The `/stats` report can no longer be published, since it is never saved.
- On Android, a zoomed app no longer grows without end.

## For server administrators

- **`server-install.sh`** installs the whole Tinker server, as a clone of an existing one or as a new instance. **`server-prep.sh`** gets a new machine ready: it installs the packages, signs in to GitHub, clones the repository, waits for first-boot updates, repairs an interrupted `dpkg` and offers swap before the system upgrade. `SERVER-SETUP.md` is a complete guide for an agent to rebuild the server.
- **Prompt clarifier.** It uses TypeSafe's Jev. A server can have several Jev logins, each with its own TypeSafe account, and each person has one: `tinker-cli clarifier-logins`, or the Class. Models tab in `tinker-tui`. The keys are sealed on the server, and the apps hold them in memory only (see "Prompt clarifier" in `docs/SERVER.md`).
- **Capabilities.** A new Settings tab in `tinker-tui` (or `tinker-cli capabilities`) turns ratings and Ask a question on or off for everyone, with no restart. `TENKTS_SERVER_RATINGS=off` now only sets the first value. Ask a question is hidden in the desktop app only (see "Capabilities" in `docs/SERVER.md`).
- **Largest file people may add** is now set only on the server, with `tinker-cli upload-limit` or `u` in `tinker-tui`. It needs no restart and wins over `TENKTS_SERVER_MAX_UPLOAD_MB`. A local library has only the 25 MB limit every file has.
- The server stores answers from visitors, with rate limits and access codes. Takedowns and deleting an account remove them.
- **New password accounts must confirm their address before they get a model login or a Jev login.** With email set up, registering mails a link. Without it, run `tinker-cli users verify <email>`. Existing accounts are not affected (see "Email and password" in `docs/SERVER.md`).
- **Limits on checking passwords.** 30 attempts a minute from one address, and as many at once as the machine has CPUs.
- **Exports hold only their owner's rows.** They used to be a copy of the whole database with the others' rows deleted, which left words from other people's prompts and titles, and their plugin approvals, in the file. Anyone you gave an export to from an earlier version may have those; ask them to delete it.
- **Access codes are harder to guess, and pages harder to block.** One address may try 30 different wrong codes on a page in an hour, and wrong codes no longer use up the page's limits. One address also has its own share of a page's reads and writes.
- **Merging a library file can no longer freeze the server.** The file is read before anyone else has to wait, a file with views is refused, and a merge stops after 2 minutes of adding. Deleting all your apps no longer rebuilds everyone's search index.
- **Guests' files are limited whatever the app says they are:** the largest file you set, and images, text and Excel files only.
- **A server with many people.** The public apps, themes and design systems are kept in memory and read with one query at most once a minute, instead of going through every account on each request. Changes made through the server show at once. Changes from `tinker-cli`, such as disabling an account, can take up to a minute. Reading shared page data is now limited too: 120 reads a minute per visitor and 6000 per page.
- **The first start takes longer on a large database,** because it reads every stored picture once to keep a fingerprint of it (schema version 24). Older apps keep working: the server still answers them with whole lists.
- Windows installers are signed with SSL.com eSigner in the release workflow.
