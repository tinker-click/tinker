# Writing a connector plugin

A connector plugin adds a service to TenKts (a ticket system, a CRM, an internal API) without rebuilding the app and without writing code. A plugin is a folder with one file, `connector.toml`. Every tool in it stands for one web request. Start with [`examples/connectors/tutorial`](../examples/connectors/tutorial/connector.toml): an annotated plugin that uses every feature and works as it is against a free practice API. A shorter, realistic one is [`examples/connectors/helpdesk`](../examples/connectors/helpdesk/connector.toml). This guide is for the desktop app: the iOS and Android apps have no plugins, and take MCP servers over HTTP by their address instead (`ios/README.md`, Connectors).

## Where plugins go

If the `TENKTS_HOME` environment variable is set, the user folder is `$TENKTS_HOME/connectors`. Each plugin is a folder `<connectors folder>/<any name>/connector.toml`. TenKts looks in two connectors folders, the machine-wide one first:

| | Windows | macOS | Linux |
|---|---|---|---|
| Machine-wide (IT deploys here, for every user) | `%ProgramData%\TenKts\connectors` | `/Library/Application Support/TenKts/connectors` | `/etc/tenkts/connectors` |
| One user | `%APPDATA%\Tinker\connectors` | `~/Library/Application Support/Tinker/connectors` | `~/.local/share/Tinker/connectors` |

- If the same `id` appears in both, the machine-wide plugin is used and the other is reported as a problem.
- A plugin can never use the id of a built-in connector (`email`, `sqlite`, `postgres`, `sqlserver`, `apps`).
- Plugins are read at startup and when the user presses **Rescan plugins** in `/connectors`. A folder that cannot be loaded is listed there with the reason; it never stops the others.
- Two icon buttons sit at the bottom left of the card of `/connectors`. **Rescan plugins** (circular arrows) reads the folders again and says how many plugins it found. **Open connectors folder** (an open folder) opens your user folder, creating it first if it is missing. The same screen prints that folder's path under its description.

## Approval

A plugin is **off until the user approves it**, even when IT deployed it. `/connectors` shows a card with who published it, the only hosts it can contact, its tools (and whether each one reads, changes or sends data), the settings it asks for, and the instructions it gives the assistant. TenKts remembers the SHA-256 of `connector.toml` that was approved. If the file changes, the plugin stops working until the user approves it again. Nothing can be set up or tested before approval. If every required setting has a default (or there are none), the connector is ready as soon as it is approved; otherwise the user fills in the settings next.

## What a plugin cannot do

- Contact any host that is not in `allowed_hosts`. The final address is checked after all settings are filled in, so a user cannot point it elsewhere. Only `https` is accepted (`http` for `localhost`, `127.0.0.1`, `[::1]`).
- Follow redirects, send credentials in the address (`user:pass@`), or run any program.
- Declare a `POST`/`PUT`/`PATCH`/`DELETE` tool as `read`.
- Put secrets in front of the assistant or the generated apps: password fields are encrypted in the library database and filled into requests inside TenKts; they are removed from error messages.

## The manifest

```toml
id = "helpdesk"            # 2–24 lowercase letters and digits, starts with a letter, no underscore
name = "Help desk"         # up to 40 characters
description = "…"          # up to 200
version = "1.0"            # optional
publisher = "Example IT"   # optional, shown on the approval card
guide = "…"                # what the assistant is told (up to 2000 characters)
allowed_hosts = ["helpdesk.example.com", "*.example.net"]
```

`guide` is added to the assistant's instructions while the connector is ready. Say what each tool is for, the order to use them in, and that data coming back is written by other people. Mention that apps should call the connector themselves with `tinker.connector("<id>", "<tool>", {...})`.

### Settings: `[[fields]]`

```toml
[[fields]]
key = "base_url"            # lowercase letters, digits, _
label = "Help desk address"
kind = "text"               # text (default), number, password, select, bool
required = true
default = "https://helpdesk.example.com"
placeholder = "…"
help = "…"
options = ["a", "b"]        # for select
```

`/connectors` draws the form from these. A `password` field is stored encrypted and cannot have a default.

### Tools: `[[tools]]`

```toml
[[tools]]
name = "create"              # the tool is called <id>_<name>: helpdesk_create
title = "Create a ticket"    # heading of the permission dialog
description = "Open a new ticket."
access = "change"            # read (default) | change | send
params = [
  { name = "subject", type = "string", required = true },
  { name = "priority", type = "integer", description = "1 to 4" },
  { name = "status", type = "string", enum = ["open", "closed"] },
  { name = "notify", type = "boolean" },
]
[tools.http]
method = "POST"              # GET (default) | POST | PUT | PATCH | DELETE
url = "{{base_url}}/api/tickets"
query = { notify = "{{args.notify}}" }
headers = { Authorization = "Bearer {{api_token}}" }   # api_token: a password field
body = { subject = "{{args.subject}}", priority = "{{args.priority}}" }
body_format = "json"         # json (default) | form
result_path = "ticket"       # optional: return only this part of the answer
```

**Access** decides how the user is asked: `read` once per session, `change` once per session, `send` every time, showing the arguments.

**Parameters** have a type (`string`, `integer`, `number`, `boolean`), an optional `enum` (strings only) and may be `required`. They become the tool's JSON schema for the assistant. Arguments that are not declared, or of the wrong type, are refused before any request is made.

**Placeholders** are `{{key}}` for a setting and `{{args.name}}` for an argument.

- Every placeholder is checked when the manifest loads, so a typo is reported as a problem, not at run time.
- In `url`, arguments are percent-encoded and must be `required` (an optional one would leave a hole). The url must start with `https://` (`http://` for the local addresses above) or with a setting such as `{{base_url}}`.
- In `query`, `headers` and a form body, an entry that uses an argument the caller did not give is left out.
- In a JSON body, a value that is exactly one `{{args.x}}` keeps the argument's type (`3` stays a number); anywhere else it is text. Nested tables and arrays work, and entries using missing arguments are left out.

**Result.** A JSON answer is returned as is (a non-object is wrapped as `{"result": …}`); `result_path` (`"data.items"`, numbers index arrays) picks a part. Other answers come back as `{"text": …}`, an empty one as `{"status": 204}`. A non-2xx answer is an error that gives the connector's name, the status and the first 300 characters of the body. Answers are limited to 2 MB, requests to 30 seconds.

### Connection test: `[test]`

Optional. A `GET` request (same keys as `[tools.http]`, no arguments) sent by "Save and test". Without it, saving only checks the required fields.

## Trying it

1. Put the folder in your user connectors folder (the **Open connectors folder** button in `/connectors` opens it) and press **Rescan plugins** there (or restart).
2. Review and approve it. If it still needs settings, press **Set up**, fill them in and **Save and test**.
3. Ask the assistant for something that needs it, or build an app with `tinker.connector("helpdesk", "list", {status: "open"})`.

If it does not appear, the problems list at the bottom of `/connectors` says which file and what is wrong.

## MCP servers

A connector can also be a [Model Context Protocol](https://modelcontextprotocol.io) server that TenKts runs as a program on the computer (stdio transport). The folder holds `mcp.toml` instead of `connector.toml`, in the same connectors folders. The tools are not written in the file: the server lists them itself once it has started. See [`examples/connectors/mcp-filesystem`](../examples/connectors/mcp-filesystem/mcp.toml); `mcp-git`, `mcp-memory` and `mcp-time` are beside it.

```toml
id = "files"                 # lowercase letters, digits, _ (at most 24); tools are named files_<tool>
name = "Files"
description = "Reads and writes files in one folder."
command = "npx"              # looked up on PATH (npx.cmd, uvx, node, python… also work on Windows)
args = ["-y", "@modelcontextprotocol/server-filesystem", "{{folder}}"]
guide = "Use it for files in the chosen folder."   # optional

[env]                        # optional; values may use {{key}}
API_TOKEN = "{{token}}"

[[fields]]                   # settings, as for any connector
key = "folder"
label = "Folder"
required = true
```

- It is **off until the user approves it**, and the card shows the exact command line, because a server is a program that runs with the user's own access. A changed file must be approved again. Nothing is started before approval.
- The server starts the first time a turn needs it (the first start may download it) and keeps running. It starts again if it stops or if its settings change. A server that cannot start is reported to the assistant and to **Test**, and tried again on a later turn after a minute. Servers are stopped when the files are removed or changed and a rescan happens; on exit they end when their input closes.
- A tool the server marks `readOnlyHint` counts as a read; every other tool counts as a change and is asked about once per session, with its arguments.
- Text results are given to the assistant (long ones are cut at 200 KB); images and audio are replaced by a note. A tool error comes back as an error.
- Not supported yet on the desktop: servers over HTTP. Nowhere: OAuth, resources, prompts and sampling.

## Plugins that run a program

Other kinds of plugin (a program of your own, not MCP) are not planned; wrap it as an MCP server.
