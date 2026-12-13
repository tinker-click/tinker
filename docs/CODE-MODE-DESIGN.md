# Design: code mode (`run_script`)

Status: proposal, nothing built. Date: 2026-11-24.

## 1. What it is

Today the model calls tools one at a time: call, wait for the result, read it,
call again. Every result goes into the conversation, whole, and every step is a
model call.

Code mode adds one tool, `run_script`. The model writes a short JavaScript
program that calls the other tools as functions, and Tinker runs it in QuickJS.
Only what the script returns (and what it logs) goes back to the model. Loops,
filters and joins over tool results happen in the script, not in the context.

It runs **beside** the current system, not in place of it: `run_script` is one
more tool in the list, turned on in `/model-tools`, and the model can still
call every tool directly. Nothing about requests without it changes.

## 2. Where it helps, and where it does not

It helps when a request makes many calls in a row or gets back far more than it
needs:

- several `sqlite_query` / `postgres_query` / `sqlserver_query` calls whose rows
  are joined or summed before an answer;
- `email_search`, then `email_read_message` for each hit, keeping a line from each;
- `vfile_list` or `folder_search`, then a `*_read` per file, looking for something;
- `apps_list` / `apps_versions` / `apps_diff` over many apps.

It does not help with showing an app. `render_ui` is one large output written
once; running it from a script saves nothing and loses the streaming preview.
Tools that show something or change something stay direct calls (§4).

## 3. The tool

```json
{
  "name": "run_script",
  "description": "Run a short JavaScript program that calls tools as functions … (generated, §5)",
  "input_schema": {
    "type": "object",
    "properties": {
      "code": { "type": "string", "description": "The body of an async function. Return what you want to see." },
      "purpose": { "type": "string", "description": "One line: what the script finds out." }
    },
    "required": ["code"]
  }
}
```

Inside the script:

- `tools.<name>(input)` calls a tool and resolves to its result: parsed JSON when
  the result is JSON, otherwise the text. A tool that fails throws an `Error`
  with the tool's message, so `try`/`catch` works.
- `console.log(...)` adds a line to the log the model gets back.
- `return value` ends the script; the value is sent as JSON.

What the model gets back:

```json
{ "result": …, "log": ["…"], "calls": 7, "ms": 412 }
```

An uncaught error returns `is_error` with the message, the line in the script,
the log so far and the calls made, so the model can fix the script and run it
again.

The engine is the one `create_presentation` already uses
([`src-tauri/src/tools/exec/pptx.rs`](../src-tauri/src/tools/exec/pptx.rs)):
`rquickjs`, a fresh `Runtime` per script, no files, network, timers or DOM.
A script reaches the outside only through `tools`.

## 4. Which tools a script can call

Only tools that are **offered to this request** (turned on, picked by the
prompt clarifier, connector complete, or granted earlier in the request) and on
the allow list:

| Callable from a script (first version) | Stays a direct call |
|---|---|
| `sqlite_schema`, `sqlite_query`, and the same for `postgres_` and `sqlserver_` | `render_ui`, `render_openui`, `split_ui`, `read_window` |
| `email_list_folders`, `email_list_messages`, `email_search`, `email_read_message` | `*_execute`, `email_send`, `email_mark` |
| `list_folders`, `folder_list`, `folder_search`, `folder_read` | `folder_write`, `folder_delete` |
| `vfile_list`, `vfile_info`, `vfile_read` | `vfile_save`, `vfile_open`, `vfile_export`, `vfile_delete` |
| `apps_list`, `apps_get`, `apps_versions`, `apps_diff` | `apps_save`, `apps_create`, `apps_restore`, `apps_open` |
| `database_exists`, `get_design_system` | `run_command`, `write_file`, `http_request`, `open_url` |
| | `request_tools`, `find_tools`, `run_script` itself |

Plugin connector tools are not callable at first. A later version can let a
plugin's manifest mark its tools as read-only.

The first version is read-only on purpose. Writing from a loop is where a
script can do the most damage in one call, and every tool that writes already
asks for approval or should be seen one call at a time. Opening the list up
(for example `*_execute` with its approval card) is a later decision, made with
numbers from §9.

`run_script` is offered only while at least one tool on the allow list is
offered. A tool granted during the request (`request_tools`, `find_tools`)
becomes callable from scripts at the next step, like it becomes callable
directly.

## 5. What the model is told

The tool's description is built per request from the tools a script may call
now: one line of TypeScript per tool, generated from its `input_schema`, with
the first sentence of its description:

```ts
// Run one read-only statement with placeholder params and get the rows as objects.
tools.sqlite_query(input: { sql: string; params?: any[]; database?: string }): Promise<{ rows: object[] }>
```

It is built when the request's tools are settled, so the system prompt and the
tools stay the same for the whole request and their cache holds. It changes
only when tools are granted, which already changes the tool list.

The system prompts get a short section, marked so it is sent only with the tool:

```markdown
## Scripts (`run_script`)
<!-- tools: run_script -->
```

It says when to reach for a script (many calls, large results, joining or
counting) and when not to (one call, anything that shows or changes something),
and to return only what the answer needs. In the automatic prompt mode, Jev
scores `run_script` like any other tool, from its name and its fixed first
sentence (not the generated lines).

## 6. Running a script inside the agent loop

The agent loop ([`core/src/agent.rs`](../core/src/agent.rs)) does not change.
`run_script` reaches it as an ordinary call to `Host::execute_tool`. The work is
in the desktop host, `TurnHost::execute_tool` in
[`src-tauri/src/agent/turn.rs`](../src-tauri/src/agent/turn.rs):

1. Check the script (size, at most 64 KB) and build the allowed set.
2. Start QuickJS on a blocking thread (`spawn_blocking`, as `pptx.rs` does).
   `tools.<name>` is a JavaScript function that sends `(name, input, reply)` over
   a channel to the host and returns a promise.
3. The host, still in `execute_tool`, waits on that channel. For each call it
   checks the name is allowed, then runs it through the **same** path as a
   direct call: the inner part of `TurnHost::execute_tool`, so approvals, the
   privacy scrub, `tools_called`, the debug `tool` event and the per-tool rules
   all apply unchanged. It sends the result back, and the script's promise
   settles.
4. When the script ends, the host turns its return value and log into the tool
   result.

QuickJS is synchronous and `execute_tool` is async and holds `&mut self`; the
channel is what joins them. The script thread never touches `TurnHost`, so
nothing new needs to be `Sync`. Calls inside one script run one after another:
`Promise.all` in a script is allowed, but its calls still reach the host in
order. That keeps approvals one at a time and the debug log readable.

Limits, all constants in `core` like the clarifier's:

| Limit | Value | Notes |
|---|---|---|
| Script size | 64 KB | |
| Memory | 64 MB | `Runtime::set_memory_limit` |
| Compute time | 10 s | Counted only while the script runs, not while a tool call or an approval card is waiting. The interrupt handler checks a budget that the host pauses during calls. |
| Whole script | 3 min | Wall clock, approvals included, so a script left waiting on a card does not hold the turn forever. |
| Tool calls | 100 | After that, each call throws. |
| Result | 32 000 characters | `result` and `log` together; anything over is cut and marked, so a script that returns everything costs no more than a big direct call. |

Stop (the request's stop button) ends the script: the interrupt handler also
checks the turn's cancel flag.

## 7. Approvals and privacy

A tool that asks for approval asks from a script too: the approval card is the
same one, with a line saying it was called from a script and the script's
`purpose`. The first version's tools need no approval on the desktop, so this
matters only once write tools are allowed (§4).

With the privacy guard on, every inner result is scrubbed as it is today,
before the script sees it. The script's final output is scrubbed again, since a
script can put pieces back together, and recorded as one `tool` entry for
`run_script`.

## 8. What is recorded

- `tools_called` lists `run_script` and every tool a script called, as if called
  directly, so `prompt_misses`, `tools_unused` and the clarifier's view of the
  conversation ("tools it already used") stay right.
- `tool_calls` (the count) counts direct calls only, so the steps saved show up.
- New `turns` column `scripts`: a JSON array, one object per `run_script` call:

  | Key | What it holds |
  |---|---|
  | `calls` | The tool names called, in order. |
  | `in_chars` | Characters the tools returned to the script, in all. |
  | `out_chars` | Characters returned to the model. |
  | `ms`, `compute_ms` | Wall time and compute time. |
  | `outcome` | `ok`, `error` (uncaught), `limit` (which one), `stopped`. |

  An empty array for a turn with no script, NULL for turns from before it (next
  library version).
- `/stats` sums it in `scripts`: turns with scripts, calls per script, tools
  called from scripts, outcomes, and `in_chars` against `out_chars`, which is
  the context the scripts kept out of the conversation.
- The `/debug` window gets a `script` event with the code, the log and the
  outcome, and the inner `tool` events nested under it.

## 9. Testing it against the current system

Model > Test… (`/prompt-test`) gets a third toggle, "Code mode", which sends the
same request twice, once with `run_script` offered and once without, everything
else the same. The report compares tokens, model calls, time and the answer.
A set of data-heavy requests over the example SQLite databases and a test
mailbox goes in [`eval/`](../eval) so the comparison can be run again after a
prompt change.

Code mode stays off by default until those numbers show it saves tokens and
steps on data requests without making answers worse.

## 10. Switches

- `/model-tools` gets a row "Run scripts (`run_script`)" in a group of its own,
  **off by default**, kept in `model_tools_off` like every other switch.
- The tools review card lists it like any other tool.
- `run_script` never shows in the list of tools a script can call.

## 11. Phases

1. **Desktop, read-only.** §3–§10 for `src-tauri`. The QuickJS runner and the
   TypeScript lines move into `core` (`core/src/script.rs`) behind a feature, so
   the next phase can use them; the channel bridge stays in the host.
2. **Mobile.** The engine in `ffi/src/conversation.rs` gets the same runner.
   QuickJS is an interpreter, so it needs no JIT and is allowed on iOS. The
   mobile apps add the switch to their Model tools screen.
3. **Writes, if §9 supports it.** Allow `*_execute`, `vfile_save`,
   `folder_write`, each with its approval card, and plugin tools a manifest
   marks as read-only.

## 12. Open questions

- Should a script's inner results be kept anywhere for the next step? (Proposed:
  no. If the model needs them again it runs the script again, or returns more.)
- Should `tool_calls` and the per-person billing of calls through the server
  treat a script as one call or many? If billing follows the model's tokens,
  scripts make data requests cheaper; that is the point, but it should be
  checked against `docs/PAYMENTS-DESIGN.md` and said there when built.
- Does Jev pick `run_script` well from one sentence, or does it need the
  allow-listed tools it covers in its description too?
