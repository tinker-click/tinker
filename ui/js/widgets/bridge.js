// The bridge between sandboxed widgets and the backend.

import { call } from "../core/api.js";
import { L, rawErr } from "../core/i18n.js";
import { front, tasks } from "../stage/tasks.js";
import { thumbWaiters } from "../share.js";
import { snapshotWaiters } from "../commands/app-files.js";
import { peerReady, relayPeer, setAsking } from "./windows.js";
import { openBrowser } from "../stage/browser.js";
import { scheduleAutoFix } from "./autofix.js";
import { layoutSplit, selectWindow } from "./split.js";
import { report as reportError } from "../errors.js";
import { startTurn } from "../agent.js";
import { pushTheme } from "../theme-sync.js";
import { showLibraryApp } from "../commands/layouts.js";
import { handleShortcut } from "../composer/shortcuts.js";
import { draftCall } from "./shared-draft.js";
import { gunCall } from "../data/desktop.js";
import { midiCall, releaseMidi } from "./midi.js";

function storageGet(key) {
  try {
    const raw = localStorage.getItem("tinker:" + key);
    return raw == null ? null : JSON.parse(raw);
  } catch {
    return null;
  }
}

function storageSet(key, value) {
  try {
    if (value == null) localStorage.removeItem("tinker:" + key);
    else localStorage.setItem("tinker:" + key, JSON.stringify(value));
  } catch {
    throw new Error(L("storage.unavailable"));
  }
}

async function bridge(t, frame, method, args) {
  switch (method) {
    case "storage_get":
      return storageGet(args.key);
    case "storage_set":
      storageSet(args.key, args.value);
      return null;
    case "soundfont_current":
      return call("soundfont_current");
    case "speech_status":
      return call("speech_status");
    case "speech_offer":
      return call("speech_offer", { task: t.id });
    case "voices_status":
      return call("voices_status");
    case "voices_say":
      return call("voices_say", { voice: String(args.voice ?? ""), text: String(args.text ?? ""), speed: args.speed ?? null });
    case "speech_transcribe":
      return call("speech_transcribe", { pcm: String(args.pcm ?? ""), lang: args.lang ?? null, prompt: args.prompt ?? null });
    case "shared_list":
    case "shared_op":
      // The published page's shared data on GUN, as its owner; a draft while it has none.
      return sharedAnswer(await call("shared_call", { task: t.id, method, args }), method, args);
    case "ask":
      return call("widget_ask", { task: t.id, prompt: String(args.prompt ?? ""), system: args.system ?? null, language: window.i18n.lang() });
    case "answer": {
      // The user's reply to a question the widget asked: sent to the model as the next message.
      const text = String(args.text ?? "").trim();
      if (!text) throw new Error("Empty answer.");
      if (t.busy) throw new Error("Busy; try again in a moment.");
      t.autoFixes = 0;
      startTurn(t, text, { skipCache: true }); // not awaited: the turn replaces this widget
      return null;
    }
    case "browse": {
      const r = await call("widget_call", { task: t.id, method, args });
      await openBrowser(t, r.url);
      return r;
    }
    case "read_file":
    case "write_file":
    case "list_dir":
    case "http_request":
    case "run_command":
      return call("widget_call", { task: t.id, method, args });
    case "connector": {
      // tenkts.connector(id, tool, args): the host maps it onto the connector's tool.
      const tool = String(args.tool ?? "");
      const r = await call("widget_call", { task: t.id, method: tool, args: args.args ?? {} });
      // The connector has checked the app exists; showing it is the page's job.
      // With a window of 1 or more the host has already shown it there (agent://split).
      if (tool === "apps_open" && !((args.args?.window ?? 0) >= 1)) await showLibraryApp(t, r.id);
      return r;
    }
    case "midi_access":
    case "midi_open":
    case "midi_close":
    case "midi_send":
      return midiCall(t, frame, method, args);
    case "media_access":
    case "list_connectors":
    case "list_folders":
    case "folder_list":
    case "folder_search":
    case "folder_read":
    case "folder_write":
    case "folder_delete":
    case "vfile_save":
    case "vfile_list":
    case "vfile_info":
    case "vfile_read":
    case "vfile_open":
    case "vfile_export":
    case "vfile_delete":
    // Invite codes: an administrator on a server only (the host and the server both check).
    case "invites_list":
    case "invites_show":
    case "invites_create":
    case "invites_revoke":
    case "invites_revoke_code":
      return call("widget_call", { task: t.id, method, args });
    default:
      throw new Error(`Unknown method: ${method}`);
  }
}

/** The task and iframe a widget message came from. */
function widgetSource(win) {
  for (const t of tasks.values()) {
    const frame = [...t.frameWrap.querySelectorAll("iframe.widget")].find((f) => f.contentWindow === win);
    if (frame) return { t, frame };
  }
  return {};
}

// Frames trying an older version (the history's Try): they run with what the
// app has saved, read only. Nothing they do reaches the app, its data or the conversation.
const previews = new Map();

/** Watch a Try frame: `onError(message)` for each error it reports, and `bridge(method, args)`
 * to answer its calls in place of the read-only one (Publish's preview as a visitor).
 * Returns the end of the watch. */
/** `tinker.shared` once the backend said where the data is: on GUN, from this window's copy; else the draft. */
function sharedAnswer(r, method, args) {
  if (r?.gun) return gunCall(r, method, args);
  return draftCall(r, method, args);
}

// A desktop widget's (or Start-menu app's) `tinker.shared`: its page runs no data host,
// so this window answers for it (desktop_widget_call, `shared_via_main`).
// The global, not api.js's `listen`: this module loads while api.js is still loading (it imports signin.js, which leads here).
window.__TAURI__.event.listen("deskwidget://shared", async (e) => {
  const { id, app, method, args } = e.payload || {};
  let value = null;
  let error = null;
  try {
    value = (await sharedAnswer(await call("shared_call_app", { appId: app, method, args }), method, args)) ?? null;
  } catch (err) {
    error = String(err?.message ?? err);
  }
  call("desktop_widget_shared_done", { id, value, error }).catch(() => {});
});

export function watchPreview(frame, hooks) {
  previews.set(frame, hooks);
  return () => previews.delete(frame);
}

function previewBridge(method, args) {
  switch (method) {
    case "storage_get":
      return storageGet(args.key);
    case "storage_set":
      return null; // not kept: a version on trial leaves the saved data as it is
    case "soundfont_current":
    case "speech_status":
    case "voices_status":
      return call(method);
    default:
      throw new Error(L("ver.try.unavailable"));
  }
}

function previewMessage(e) {
  const entry = [...previews].find(([f]) => f.contentWindow === e.source);
  const m = e.data;
  if (!entry || !m || typeof m !== "object") return;
  const [frame, hooks] = entry;
  if (m.__tenkts === "error") return hooks.onError?.(m.message);
  if (m.__tenkts === "ready") return pushTheme(frame);
  if (m.__tenkts !== "call") return;
  const reply = (msg) => e.source?.postMessage({ __tenkts: "result", id: m.id, ...msg }, "*");
  Promise.resolve()
    .then(() => (hooks.bridge || previewBridge)(String(m.method), m.args || {}))
    .then((value) => reply({ ok: true, value }), (err) => reply({ ok: false, error: rawErr(err) }));
}

window.addEventListener("message", async (e) => {
  const { t, frame } = widgetSource(e.source);
  const m = e.data;
  if (!frame) return previews.size ? previewMessage(e) : undefined;
  if (!m || typeof m !== "object") return;
  if (m.__tenkts === "error") {
    if (frame !== t.widget && !t.extras.includes(frame)) return;
    t.widgetErrors.push((frame === t.widget ? "" : `[window ${t.extras.indexOf(frame) + 1}] `) + String(m.message).slice(0, 500));
    if (t.widgetErrors.length > 8) t.widgetErrors.shift();
    reportError(String(m.message), null, frame === t.widget ? "app" : "app window", "widget");
    scheduleAutoFix(t);
    return;
  }
  if (m.__tenkts === "captured") return thumbWaiters.get(m.id)?.(typeof m.data === "string" ? m.data : null);
  if (m.__tenkts === "snapshotted") return snapshotWaiters.get(m.id)?.(typeof m.html === "string" ? m.html : null);
  if (m.__tenkts === "ready") return (releaseMidi(frame), pushTheme(frame), peerReady(t, frame)); // a reloaded page starts without ports
  if (m.__tenkts === "peer") return relayPeer(t, frame, m.payload, m.to);
  if (m.__tenkts === "key") return t === front && handleShortcut(m.key);
  if (m.__tenkts === "pointer") return selectWindow(t, frame);
  if (m.__tenkts === "scrollbar") return ((frame.__scrollbar = !!m.on), layoutSplit(t));
  if (m.__tenkts !== "call") return;
  const reply = (msg) => e.source?.postMessage({ __tenkts: "result", id: m.id, ...msg }, "*");
  // A window waiting for the model (tenkts.ask) shows the busy ring.
  const asking = m.method === "ask";
  if (asking) setAsking(t, frame, +1);
  try {
    reply({ ok: true, value: await bridge(t, frame, String(m.method), m.args || {}) });
  } catch (err) {
    reply({ ok: false, error: rawErr(err) });
  } finally {
    if (asking) setAsking(t, frame, -1);
  }
});
