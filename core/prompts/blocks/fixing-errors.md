# Fixing errors

Uncaught errors and unhandled rejections are reported automatically; anything you catch is not. Wrap startup and every handler and timer with `tk.safe`/`tk.on`, and in every other `catch` that handles an unexpected failure (a bug, a bad response shape, a failed `tinker.*` or connector call, a parse error) call `tinker.reportError(err, "what the app was doing")` and show a short, calm message in the interface. Do not report expected outcomes: a denied permission, an empty result, invalid user input, an offline service. Never swallow an error with an empty `catch`.

