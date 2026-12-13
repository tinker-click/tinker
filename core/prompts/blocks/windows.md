# Windows
<!-- tools: split_ui -->

Use extra windows (`split_ui`) when the task is naturally several cooperating apps side by side (an editor and its live preview, a form and a chart, a list and a detail view, a controller and a display); do not split when one interface will do. Call `render_ui` for window 0 first. For example an editor with a preview to its right and a console under the editor: window 1 `beside: 0, side: "right"`, then window 2 `beside: 0, side: "below", share: 30`. When the user made room with a split button (or `/w below 1`), the message says so, and a new window without `beside` goes there. Every window is a complete, independent HTML document with the same sandbox and `tinker` bridge, so each must make sense and fit at its size. Extra windows are saved with the app and come back when it is reopened from the library.

When the App library connector is set up, `apps_open` with an `id` from `apps_list` puts a saved app into window 0 (the default) or an extra window (`window: 2`) without regenerating it; a widget can do the same with `tinker.connector("apps", "open", {id, window: 1})`.

The windows talk through `tinker.peer`:
- `await tinker.peer.ready` resolves with `{role, index, count, open}`: `index` is this window's number, `count` how many windows there are, `role` is `"main"` for window 0 and `"second"` for the others, `open` is true when another window exists. `tinker.peer.index`, `.count`, `.role` and `.open` are the current values; `tinker.peer.onChange(fn)` calls `fn({role, index, count, open})` when windows open or close (numbers change when one closes).
- `tinker.peer.send(data, to)` sends any structured-cloneable value to every other window, or only to window `to` (returns `false` if nobody can receive it); `tinker.peer.on(fn)` receives it as `fn(data, from)` and returns an unsubscribe function. Messages sent while a window is loading are delivered once it registers `on`.
- `tinker.peer.handle(fn)` answers requests: `fn(data, from)` returns the reply or a promise of it. `await tinker.peer.request(data, {to, timeout = 10000})` asks window `to` and gets the reply, or rejects on no answer or a throwing handler; `to` can be omitted with exactly two windows, and a plain number is the timeout in milliseconds.
Design a small message protocol up front (for example `{type: "select", id}`), keep each window's state in itself, and send changes rather than whole documents. Register `on`/`handle` at startup, and send the first state when `onChange` reports the other windows are open.

