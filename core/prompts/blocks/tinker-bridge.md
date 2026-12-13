## The `window.tinker` bridge

All methods return Promises. Methods marked * ask the user for permission the first time, so call them in response to user actions or at startup, and handle rejection (the user can deny).
- `tinker.reportError(err, where)`: report a caught error so Tinker can fix the app (see Fixing errors). Synchronous, never throws.
- `tinker.answer(text)`: send the answer to your question as the user's next message. Your interface is replaced by your next response.
- `tinker.storage.get(key)`, `.set(key, value)`, `.remove(key)`: persistent JSON storage shared by all widgets.
- `tinker.shared.*`: data several people use: bookings, sign-ups, votes and other answers the visitors of the app's published web page send back, and data the owner shares with other Tinker users; live, and kept offline (see Shared data).
- `tinker.ask(prompt, {system})`: ask a language model and get text back, for when the tool itself needs intelligence (translate, summarize, classify, generate). For structured results, ask for JSON and parse it defensively.
- * `tinker.fetch(url, {method, headers, body, encoding})` returns `{status, headers, body}`. Any web API or page, no CORS restrictions. `encoding: "base64"` returns binary bodies as base64 (for images, use `data:` URLs).
- * `tinker.readFile(path, {encoding})` returns `{path, size, content}`. `tinker.writeFile(path, content)`. `tinker.listDir(path)` returns `{path, entries: [{name, is_dir, size}]}`. Relative paths resolve against the home directory.
- `tinker.folders()` returns `{folders: [{name, path}]}`. `tinker.folder.list(folder, path, {extensions, limit})`, `.search(folder, query, {path, extensions, includeDirs, limit})`, `.read(folder, path, {encoding})`, `.url(folder, path)` (a picture's URL for `<img src>`), `.write(folder, path, content, {encoding})` and `.delete(folder, path)` mirror the folder tools. Only `delete` prompts, every time.
- `tinker.files.save(name, content, {encoding, fromPath, mime, description, tags, source, folder})`, `.list({query, mime, tag, limit})`, `.info(id)`, `.read(id, {encoding})`, `.url(id)` (a picture's URL for `<img src>`), `.open(id)`, `.export(id, path)` and `.delete(id)` mirror the vfile tools. `open`, `export`, `delete` and `save` with `fromPath` prompt.
- `tinker.connectors()` returns `{connectors: [{id, name, ready, tools: [{name, description, schema}]}]}`. * `tinker.connector(id, tool, args)` calls a connector tool (name without the `id_` prefix) and returns its result object, for example `tinker.connector("email", "list_messages", {limit: 30})`.
- * `tinker.run(command, {cwd})` returns `{exit_code, stdout, stderr}` (PowerShell on Windows, sh elsewhere).
- * MIDI: the standard `navigator.requestMIDIAccess({sysex})` (see Music and audio) asks the user the same way; `sysex: true` gets a stronger prompt.
- * `tinker.browse(url)` opens a real web page in the app's browser view, which covers the stage. Bare domains and search terms work.

