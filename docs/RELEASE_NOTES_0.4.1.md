# Tinker 0.4.1

Tinker 0.4.1 adds menus to the desktop app, reworks how prompts are built, and brings a new iOS version. It also adds terminal tools for evaluating models and running the server.

## Desktop app

- **Menus and shortcuts.** New File (Settings, Exit), Edit, View and Help menus, with keyboard shortcuts and Alt+letter access. Items that need an open app are enabled only while one is open.
- **Undo and redo for apps.** `/app-undo` and `/app-redo` are new, and `/export-app` was renamed.
- **Send feedback.** There is a **Send feedback** item in the Help menu.
- **Settings.** The Settings card is wider and laid out in two columns.
- **Themes.** Each theme in the theme card shows a paint swatch.
- **Turn timing.** Each turn shows how long it took, and `/prompts-show` shows what each prompt cost.
- **Fewer prompts.** Tinker no longer asks before the model reads or saves apps in the App library.
- **Dropped files.** Spreadsheets and CSV files dropped on the message box offer to become a database.
- **Commands.** `/model-commands` was renamed `/model-tools` and now works.

## Prompts

- **Per-request prompt.** The system prompt is built for each request. The PowerPoint section is sent only when a PowerPoint is requested.
- **Optional automatic prompt.** The automatic prompt can be switched off. Domain sections and a patterns card were added, and domain sections stay out of the manual prompt mode.
- **Prompt misses.** Prompt section misses and a first turn's unused tools are recorded.
- **Thinking blocks.** If a model rejects a thinking block's signature, Tinker retries without the thinking blocks.
- **run_command.** `run_command` is now off by default, and the setting shows a warning in red.

## iOS (new version, 0.4.1)

- **Command menu.** The command menu is sorted and runs commands as the desktop does. Slash commands work in the message box, including `/r`, `/w`, `/ws` and `/scholar` in requests. The command list is refreshed from the desktop's slash commands.
- **Message box.** The message box has a menu button, as on the desktop. It sits just under the wordmark, with "Make something new today…" in the empty box.
- **Empty stage.** The app opens with only the message box. The phone's empty stage centres the message box under the wordmark.
- **iPad.** My apps and the Gallery open over the stage, as on the desktop. There is a **Close app** button beside **New app** in the stage bar.
- **Wordmark.** The wordmark is navy on light themes and cream on dark ones.
- **App Store prep.** Plain HTTP is allowed only on the local network and in web content.
- **Build.** Xcode finds Homebrew's rustup cargo when it builds the core.

## Tools for evaluating and running the server

- **tinker.eval** times models side by side and writes an HTML report. A terminal version asks for API keys when it runs.
- **tinker-tui** is a terminal UI to manage the server over ssh. It has a reworked model logins tab, and administrators can download database exports.
- **Backups.** `backups export` makes a copy of the database in `/tmp`.
- **Admin script.** `run-tui-admin.sh` runs tinker-tui as yourself and the database as `tenkts`, and no longer asks for a password sudo does not need.
- **New releases.** The server announces new desktop releases without restarting.
- **SQLite tuning.** Every SQLite connection uses `synchronous NORMAL`, a bounded WAL and a bigger cache.
- **Model tool docs.** The model tool documentation was added.
