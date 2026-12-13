# Tinker.click 0.5.0

Tinker is now called **Tinker.click**. Version 0.5.0 lets you publish your apps as web pages, connect MCP servers, send pictures to the model, and it accepts more kinds of dropped files.

## Publish apps as web pages

- **Publish an app at its own address.** A published app is served at `tinker.click/<handle>/<name>`, so anyone can open it in a browser without Tinker.click.
- **Publish dialog.** You can set the title of the published page. Names are kept in lower case. The dialog closes after you unpublish.
- **Handles.** Each person publishes under their own handle. The first time you publish, a handle is suggested from your name (or from your email when no name is set).
- **Stored pictures.** Published pages can now show the pictures stored with the app.
- **Thumbnails.** The Publish card shows a thumbnail of the page.
- **My published apps.** A new card (View > My published apps, or `/published`) lists your pages. Each one opens in the browser, opens the app it was published from, or can be unpublished.
- **Unpublish** is in the App menu. It asks first, and when no page is named after the app it lets you choose which page to take down.

## Share menu

- The share button opens a menu with three choices: **Private**, **Public** (people signed in to the same server) and **Publish to the web**.
- Once an app is published, the menu shows the link to its page and an **Unpublish** link.

## MCP connectors

- A connector can now be a [Model Context Protocol](https://modelcontextprotocol.io) server that runs on your computer. Put an `mcp.toml` in a connectors folder; the server lists its own tools once it starts. See [CONNECTORS.md](CONNECTORS.md#mcp-servers).
- An MCP server stays off until you approve it, and the card shows the exact command it runs.
- Tools the server marks as read-only count as reads; every other tool is asked about once per session.
- Examples are in `examples/connectors`: filesystem, git, memory and time.
- The Connectors card is wider and shows Tinker connectors and MCP connectors in two columns.

## Pictures and files in messages

- **Pictures for the model.** Pictures attached to a message are sent to the model, scaled down to save tokens. You can view each one full size.
- Word documents (`.docx`) dropped on the message box are attached to the message.
- Plain-text and code files are attached the same way.
- Dragging an attachment into the message box adds its name to the text.
- **Convert to JPG.** HEIC files in the files list have a button that converts them to JPG.

## Composer menu

- The menu button next to the message box opens a panel with your newest files, your recent apps and the latest public apps. Clicking a file attaches it.
- My apps and Gallery have a "more…" link to the full lists.

## Menus

- The menus are reorganised. The File menu has **Recent apps**, a **Themes** submenu, a **Tools** submenu (task mode, theme, background art, files, folders, connectors, security and more) and a **Model** submenu (change model, effort, prompts, login and logout).
- **Rename.** App > Rename… opens a dialog with the current name and a **Suggest** button. `/rename New name` renames the app; `/rename` on its own lets the model pick a name.
- **Delete.** App > Delete removes the app from your library after asking. You can get it back with `/purge-deleted-apps`.
- Choosing a menu item closes the card that is open.

## Databases

- A new **Databases** card (View > Databases, or `/databases`) lists the databases made from CSV and Excel files, with their source file and tables.
- Each one can be built again from its file, relinked to a stored file when its source is unknown or missing, or deleted.

## Gallery

- A gallery app shows "by <author>" under the message box. Clicking the name shows that person's public apps, with a chip to clear the filter.

## Look and feel

- On macOS, shortcuts are shown with Mac symbols (⌘N, ⌃Tab, ⇧↩) in every language.
- Labels use sentence case and the ellipsis character (…).
- Accent buttons have more contrast (at least 4.5:1) in every theme.
- The wordmark is hidden to leave more room, and the window redraws less.
- Background art can sit closer to the edges (negative distances), and its dialog is more compact.
- When a turn starts, a "Press Esc to stop" hint flashes over the orb.
- Added more branding and badges.
- Translations are updated in all languages.

## Fixes

- The window no longer loses height each time it starts.
- Fixed an error that could stop the window from loading at start-up.

## For server administrators

- **tinker-tui** has a new **Handles** tab. Its overview now also shows who is using the system at the moment.
- **site-tui** is a new terminal screen for looking after the site.
- The desktop program is now `tinkerclick` (`cargo run --bin tinkerclick`).
