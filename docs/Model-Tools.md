# Model Tools

Every tool the model can call, grouped by what it works on. The core tools are
defined in [`core/src/tools.rs`](../core/src/tools.rs); connector tools are only
offered while their connector is saved, enabled and complete (see
[CONNECTORS.md](CONNECTORS.md)). A host that cannot run a tool leaves it out.

## Turning tools off, and how the system prompt is built

Every request that asks the model is offered exactly one of the two tools that
show an app, `render_ui` (an HTML page) or `render_openui` (an app from
OpenUI's components): never both, never neither (`tools::SHOW_APP`). In the
automatic prompt mode the prompt clarifier picks which (below); otherwise it is
`render_openui` with the OpenUI prompt (chosen, asked for with `/open-ui`, or
an OpenUI app on screen) and `render_ui` with every other prompt.

`/model-tools` lists the tools below with a switch each, the two that show an
app together at the top (in "Showing the app"). A tool that is off is
not offered to the model (`render_ui` cannot be turned off; with
`render_openui` off, every request gets `render_ui`). `run_command` is
off until the person turns it on, shows a warning in red, and is not turned on
by its group's switch (turning the group off still turns it off). Switches
saved before it became off by default get it turned off once; the `meta` row
`model_tools_defaulted` records that, so turning it back on sticks. The switches are
kept per person in their library, as a JSON array in the `meta` row
`model_tools_off`: with a library on a server they follow the person to every
device that signs in, and a local library keeps its own. Older servers need no
update for this.

The first row of `/model-tools`, "Review the tools before each request", is off
by default. When it is on, every request that asks the model (not `/stats`, and
not a saved app reopened from the library) stops once the prompt clarifier has
picked its tools and shows a card: the tools it picked, switched on, above the
ones it left out, switched off (tools turned off in `/model-tools` are not
listed). The two tools that show an app come first, together, with exactly one
of them on: turning one on turns the other off. Under each tool is what the
prompt clarifier said of it: its chance that the request needs the tool, when
it was asked, and what was decided ("Clarifier: 82% · Needed", "Already used in
this conversation", "No answer from the clarifier"). In the manual mode a
tool's chance is that of its likeliest tool section, and a tool no section is
about is always included (`clarify::tools_said`); in the automatic mode it is
Jev's answer about the tool itself (`Composed::tools_said`). The codes behind
these lines are `clarify::Said::note`. Every other tool can be turned on or off for that request only; Continue (Enter, Escape or a click outside) asks the model with the tools
that are on, and Stop ends the request. In the manual mode the prompt's tool
sections follow the tools kept; in the automatic mode the prompt keeps the
parts the clarifier picked, so a tool turned back on comes without a part it
left out, except OpenUI's guide, which follows `render_openui` when the review
swaps the tool that shows the app (`compose::reshown`). The engine holds to one
tool that shows the app whatever the review answers
(`tools::one_to_show_reviewed`). The toggle is kept in the library, in the `meta` row
`model_tools_review` (`1` when on), and the `/debug` window shows each answer
(the `tools_review` event). The iPhone, iPad and Android apps have the same
toggle at the top of their Model tools screen and read the same row, so it
follows the person: their engine ([`ffi/src/conversation.rs`](../ffi/src/conversation.rs))
asks the app through `TurnListener::review_tools` when `TurnRequest::review_tools`
is set, with what the clarifier said of each tool (`ClarifierSaid`; the parts
review has it on each `PromptPartChoice`), and the app shows the tools in a sheet (iOS) or a dialog (Android). Their Model tools screen and review show the two tools that show an app together at the top, as
the desktop does; they list `render_openui` among the tools they send, and the engine offers it only
while it is there (not turned off).

A system prompt is general instructions plus sections that are only for some
tools or some screens ([`core/src/guide.rs`](../core/src/guide.rs)). A section
is a heading and what follows it, up to the next heading of the same or a
higher level, marked by a comment line right under its heading:

```markdown
## Email (`email`)
<!-- tools: email_* -->
```

- `tools`: the section is kept only while one of these tools is offered (turned
  on, its connector set up). A trailing `*` matches a prefix.
- `mode: auto`: the section is only for the automatic prompt mode. Manual
  mode leaves it out, so it sends what it sent before these sections existed.
  The domain sections (Games, Charts and dashboards, Calculators and
  converters, Music and audio, Web, news and video) are marked this way.
- `screen: windows`: the section is kept only while more than one window is on
  screen.

A heading without a comment follows the section it is in; the text before the
first heading is always kept, and the comments never reach the model. Each
person can change the comments (or remove them, to always send a section) in
their own copy of a prompt in `/prompt-select-system`. Comments with `when:`
words, from prompts saved when sections were picked by the words of the
request, are still removed from what is sent, and the words are ignored.

In manual mode, the default, every request gets the chosen prompt whole (only
the comments are removed), except the sections marked `mode: auto`; the prompt
clarifier may rule out tool sections the request does not need (see
`docs/SERVER.md`, "Prompt clarifier").

The automatic prompt mode is off by default: the first row of
`/prompt-select-system` turns it on. The prompt clarifier, TypeSafe's
Jev, then composes each request's whole prompt
([`core/src/compose.rs`](../core/src/compose.rs)), with no prompt picked first
(no Chat, Scholar or OpenUI routing): from the parts of every prompt but Chat,
whichever is the default (Compact's, or Multiple windows' with several windows,
plus what the others have under other headings, such as the citations and
OpenUI guides, `compose::pool_of`), and every tool, `set_citations` and
`render_openui` included. Jev is asked, for each part (its title and first paragraph) and each
tool (its name and description), whether the request needs
it, and, in one Choice (`shown_with`), whether the app is shown with
`render_ui` or `render_openui`: the one it does not pick is not offered, and
OpenUI's guide goes with `render_openui`. That choice is settled without Jev
when OpenUI is asked for with `/open-ui` or an OpenUI app is on screen
(`render_openui`), or when the conversation already made an app that is not an
OpenUI one (`render_ui`, so its follow-ups keep their kind); without an answer
it is `render_ui`. Jev sees the conversation's earlier requests and the tools it already used;
a part or tool it gives under 0.3 is left out, so an answer in words can get no tools but the one that shows the app.
The text before the first heading is always sent, and so are the tools the
conversation already called, those asked for with `/scholar` or `/open-ui` (or
`render_openui` with an OpenUI app on screen), and the parts about them; a
part marked `tools` needs one of its tools offered (the OpenUI guide needs
`render_openui`), and a part inside a part that is left out goes with it.
Without an answer (no clarifier, too slow, failing) the request gets what
manual mode sends and every tool, but Scholar's and OpenUI's unless that is the
prompt in use. `/stats` is always sent whole. The mode is kept per person in
their library (the `meta` row `prompt_mode`, `auto` or `manual`), so it follows
them like the tool switches; the `/debug` window shows, for each turn, every
part and tool with Jev's chance, whether it was sent and why (the `compose`
event).

While the automatic mode is in use, `/prompt-select-system` shows a second
toggle under its row, "Review the prompt parts before each request", off by
default. When it is on, every request stops once the prompt clarifier has
composed its prompt (and after the tools card, when that review is on too,
since some parts follow the tools) and shows a second card: the parts with a
heading it picked, switched on, above the ones it left out, switched off, each
named after the parts around it ("Games › Scores"), with what the prompt
clarifier said of it, as on the tools card (`Composed::parts_said`): its
chance, or why it was decided without asking ("Always included", "Only with
more than one window", "Inside a part that is left out"). Each can be turned on or
off for that request only; a part inside one that is off is left out with it,
and the text before the first heading is always sent. Continue sends the parts
that are on (`compose::with_parts`), and Stop ends the request. The toggle is
kept in the library, in the `meta` row `prompt_parts_review` (`1` when on),
shared with the iPhone, iPad and Android apps (their System prompts screen,
`TurnRequest::review_parts`, `TurnListener::review_parts`); the `/debug`
window shows each answer (the `parts_review` event). In the manual mode it
does nothing.

Model > Test… (`/prompt-test`, administrators only) compares the two modes
on one request: pick a system prompt and write the request (↑ and ↓ go
through earlier ones). The request is sent twice, at the same time or (with
the toggle off) one after the other, manual first, with the prompt sent whole as the manual mode would (tool sections trimmed by the
prompt clarifier) and composed by it as the automatic mode would, each built
as for a first request with this app's model, tools, connectors and design
system, and one model call each
([`src-tauri/src/commands/prompt_test.rs`](../src-tauri/src/commands/prompt_test.rs)).
The report takes the stage like `/stats` (not an app, never saved): the
prompts' size, tokens and times, both apps, what each side kept (the prompt
clarifier's score for every part and tool on the automatic side), and both
prompts in full.

Every turn that calls the model records which prompt it got, in the `turns`
table of the library (local, or on the server when the app uses one):
`system_prompt` (its id in the library: `compact`, `scholar`, `p-…`),
`prompt_sections` (a JSON array of the marked sections it kept; in the automatic mode, every part Jev kept) and
`prompt_hash` (the first 16 hex digits of the SHA-256 of the prompt's whole
text, so edited copies can be told apart). Turns from before this, and apps
reopened from the library, leave them empty. `/stats` sums them up in
`by_system_prompt`.

Two more columns show how well the prompt was picked. `prompt_misses` lists the
marked sections that were left out although the model called one of their
tools in that turn: the request needed them and the prompt missed it.
`tools_unused` is set only on the first turn of a conversation: the tools that
were offered and not called, to see which tools requests rarely need. `/stats`
counts misses per prompt (`by_system_prompt[].misses`) and unused tools in
`first_turn_tools`, and the `/debug` window shows both at the end of every turn
(a turn with a miss is marked in red).

## Asking for more tools

The prompt clarifier can leave out a tool a request turns out to need. When a
request was given fewer tools than it could have had (some were left out but
are on in `/model-tools`), it is also offered two tools to ask for more
([`core/src/grants.rs`](../core/src/grants.rs)):

| Tool | Description |
|---|---|
| `request_tools` | Ask for tools by their exact names (`names`, with a `reason`). A tool left out of the request is added; one turned off in `/model-tools`, one already offered or an unknown name is not, and the result says which. |
| `find_tools` | Ask whether there is a tool for a `purpose`. The prompt clarifier gets every request of the conversation so far (the latest 40, each cut to 300 characters), this one, the purpose and the tools left out, and is asked whether the purpose follows from what the person asked for (refused under 0.5) and which tools serve it (0.3 or more, at most four). Without an answer (no clarifier, too slow, failing) nothing is added. |

`run_command` is never given automatically: `find_tools` never offers it to the
clarifier, and asked for by name it shows the approval card ("Give the model a
tool") and is added only if the person allows it; each command it runs still
asks as usual. The iPhone, iPad and Android apps cannot run it, so there it is
never added. The tool that shows an app is never added either: a request always
has exactly one.

A tool added can be called from the model's next step: the agent loop
(`agent::Host::granted_tools`) adds it to the tools of the following model
calls. The system prompt stays as it was (so its cache holds); the result of the
call carries the sections of the prompt about the tools added that the request
was not sent, without their comments. Each decision goes to the `/debug` window
(the `tool_request` event).

Each turn records them in the library, as it records the tools offered and
called (`tools_offered`, `tools_called`, where both asking tools appear like any
other). The `turns` column `tools_granted` holds the tools added, in order
(they are in `tools_offered` too), and `tool_requests` holds every call asking
for tools, in order, as a JSON array of objects:

| Key | What it holds |
|---|---|
| `tool` | `request_tools` or `find_tools` (`by`: `name` or `purpose`). |
| `names`, `reason` | `request_tools`: the names asked for and why. |
| `purpose`, `candidates` | `find_tools`: the purpose, and the tools left out that the prompt clarifier was asked about. |
| `outcome` | `granted` (something was added), `refused` (nothing could be added, or the clarifier said the purpose does not follow from the requests), `none` (no tool to add, no tool for the purpose, or no answer) or `invalid` (no names or no purpose given). |
| `why` | Why, in words. |
| `granted` | The tools this call added. |
| `decisions` | `request_tools`: for each name, whether it was added and why (`already offered`, `turned off in /model-tools`, `unknown`, `the user said no`, `the user said yes`, `left out of this request`). |
| `reasonable`, `scores`, `ms` | `find_tools`: the clarifier's chance that the purpose is reasonable, its chance for each candidate, and how long it took. |

Both columns are empty arrays for a turn that asked for no tools, and NULL for
turns from before them (library version 29).

`/stats` sums them up in `tool_requests`: `turns_recorded` (turns since the
columns exist), `turns_with_requests`, `calls`, the calls `by_tool` and
`by_outcome`, how often each tool was added (`granted`), the names asked for and
not given, each with how often for each reason (`asked_but_not_given`), the
prompt clarifier's average time for `find_tools` (`avg_clarifier_ms`), and the
latest ten calls (`recent`; in an administrator's report of the whole server
their `purpose` and `reason`, the model's words about a request, are left out). The mobile engine returns the same
in `TurnStats::tools_granted` and `TurnStats::tool_requests` (that one as JSON
text); like `tools_offered` and `tools_called`, the iPhone, iPad and Android
apps do not save them yet. Both tools are switches of their own in
`/model-tools` ("Asking for more tools"); the mobile apps offer them whenever
something was left out.

## Interface

| Tool | Description |
|---|---|
| `render_ui` | Show a complete, self-contained HTML app to the user (window 0), replacing what is on screen. |
| `split_ui` | Open, replace, move, resize or close the extra windows (1, 2, 3 …) tiled beside the app. |
| `read_window` | Read the HTML document and title a window (0, 1, 2 …) shows now, to change, connect or merge a window the model did not write in this conversation. On the desktop and Android, not yet on iOS. |
| `create_theme` | Create a custom theme (palette, fonts, radius, logo) for the whole window and switch to it. |
| `create_design_system` | Write a design system (colors, fonts and a Markdown guide) from a website or picture and keep it in the library (Tools > Design systems). |
| `get_design_system` | Read one of the user's design systems (or list them), to build an app that follows it. |
| `render_openui` | Show an app written in openui-lang, built from ready-made components ([`core/src/openui.rs`](../core/src/openui.rs)). Offered in place of `render_ui`, never with it: with the OpenUI prompt, or when the prompt clarifier picks it in the automatic mode. |
| `read_reference_app` | Read more of a saved app named with `/like-app`, when the request showed only the start of its page. Only offered with `/like-app`. |
| `set_citations` | Save the sources the on-screen interface cites. Only offered with the Scholar prompt. |

## Export and documents

| Tool | Description |
|---|---|
| `export_pdf` | Print the app on screen (window 0) to a PDF, kept as a stored file. |
| `export_png` | Take a PNG picture of the app on screen (window 0), kept as a stored file. |
| `create_presentation` | Build a PowerPoint (.pptx) from PptxGenJS code, kept as a stored file. Only when a .pptx is explicitly asked for. |

## Computer files

| Tool | Description |
|---|---|
| `read_file` | Read a file from the user's computer (utf8 or base64). Requires approval. |
| `write_file` | Create or overwrite a text file, creating parent directories. Requires approval. |
| `list_dir` | List a directory's entries (name, is_dir, size). Requires approval. |

## Shared folders

| Tool | Description |
|---|---|
| `list_folders` | List the shared folders (pictures, documents, …) and their real paths. |
| `folder_list` | List the entries directly inside a shared folder or subfolder. |
| `folder_search` | Search a shared folder recursively by name and/or extension. |
| `folder_read` | Read a file from a shared folder (max 20 MB, utf8 or base64). |
| `folder_write` | Add a new file to a shared folder; never overwrites. |
| `folder_delete` | Delete one file from a shared folder. Always requires approval. |

## Stored files (virtual files)

| Tool | Description |
|---|---|
| `vfile_save` | Save content, or import a file from the computer, into the app's database with metadata. |
| `vfile_list` | List or search stored files (newest first), metadata only. |
| `vfile_info` | Metadata of one stored file (name, mime, size, sha256, tags, dates, …). |
| `vfile_read` | Read a stored file's content (max 20 MB, utf8 or base64). |
| `vfile_open` | Open a stored file in the system's default app via a read-only temporary copy. Requires approval. |
| `vfile_export` | Copy a stored file to a real path on the computer; never overwrites. Requires approval. |
| `vfile_delete` | Permanently delete a stored file. Always requires approval. |

## Databases

| Tool | Description |
|---|---|
| `database_exists` | Check that an existing SQLite database can be found (connector files and shared folders) before changing it. |
| `convert_datafile_to_db` | Turn a stored CSV or Excel file into a new SQLite database added to the SQLite connector. Requires approval. |

## Web and system

| Tool | Description |
|---|---|
| `http_request` | Make an HTTP request from the user's machine (no CORS limits). Requires approval per host. |
| `open_url` | Open a real web page (or a search) in the app's built-in browser view. Requires approval. |
| `run_command` | Run a shell command (PowerShell on Windows, sh elsewhere). Requires approval. |

## Connector: App library (`apps`)

Defined in [`core/src/library_tools.rs`](../core/src/library_tools.rs). Every change is saved as a new version; nothing is deleted. On the desktop none of the tools ask for approval; on iOS and Android, every change asks, and an app reading the library asks once per session.

| Tool | Description |
|---|---|
| `apps_list` | List the apps in the library, most recently changed first, optionally filtered by text. |
| `apps_get` | Get one app's title, request chain and complete HTML (optionally an older version). |
| `apps_versions` | List an app's saved versions, newest first. |
| `apps_diff` | Show what one version changed compared with the one before it. |
| `apps_open` | Show a library app on screen, in window 0 or an extra window. |
| `apps_save` | Replace an app's HTML with an edited page, keeping the old state as a version. |
| `apps_create` | Add a new app to the library from a complete HTML document. |
| `apps_restore` | Make an older version current again (saved as a new version). |

## Connector: Email (`email`)

Defined in [`src-tauri/src/connectors/email/mod.rs`](../src-tauri/src/connectors/email/mod.rs).

| Tool | Description |
|---|---|
| `email_list_folders` | List the mailbox folders (INBOX, Sent, …). |
| `email_list_messages` | List message summaries, newest first, without marking them read. |
| `email_search` | Search a folder; all given criteria must match. |
| `email_read_message` | Read one message: headers, text and cleaned HTML body, attachment list. |
| `email_mark` | Mark a message read/unread and/or flagged/unflagged. |
| `email_send` | Send a plain-text email from the user's address. Always asks to confirm. |

## Connectors: SQL databases (`sqlite`, `postgres`, `sqlserver`)

Each SQL connector offers the same three tools (shared definitions in
[`src-tauri/src/connectors/sql.rs`](../src-tauri/src/connectors/sql.rs)). SQLite
tools also take a `database` argument to pick the database file. SQL Server
tools take a `connection` argument to pick one of the configured connections by
name; each connection has its own server, database and sign-in (the main one
is the form's own fields, the others are set up under "Other connections").

| Tool | Description |
|---|---|
| `sqlite_schema`, `postgres_schema`, `sqlserver_schema` | List the tables and views with their columns (name, type, nullable, primary key). |
| `sqlite_query`, `postgres_query`, `sqlserver_query` | Run one read-only statement with placeholder `params` and get the rows as objects. |
| `sqlite_execute`, `postgres_execute`, `sqlserver_execute` | Run one statement that changes data or structure; returns rows affected. |

## Connectors: plugins

Plugin connectors found at startup add their own tools, named
`<plugin id>_<tool name>`, with the descriptions from their manifest (see
[`src-tauri/src/connectors/plugin`](../src-tauri/src/connectors/plugin)).
