// Uncaught errors of the host page go to the Rust side, which sends them to the app server.

import { call } from "./core/api.js";

// Browser noise that is not a bug in the app.
const IGNORED = /ResizeObserver loop/;

export function report(message, stack, context, kind = "ui") {
  message = String(message || "");
  if (!message || IGNORED.test(message)) return;
  // Reporting must never raise another error.
  call("report_error", { kind, message, stack: stack ? String(stack) : null, context }).catch(() => {});
}

window.addEventListener("error", (e) => {
  const at = e.filename ? `${e.filename}:${e.lineno}:${e.colno}` : "";
  report(e.message, e.error && e.error.stack, at);
});

window.addEventListener("unhandledrejection", (e) => {
  const r = e.reason;
  report(r && r.message ? r.message : r, r && r.stack, "unhandled promise rejection");
});
