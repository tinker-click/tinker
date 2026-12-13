// A desktop widget (desktop-widget.html): one library app in a small window of its own.
// The page asks for its key before the app's frame exists, so the app can never get it
// (see desktop_widgets.rs). It passes the app's calls on like the main window's bridge
// (widgets/bridge.js), and answers storage and the theme itself.

import { widgetSrc } from "./core/widget-src.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const hello = invoke("desktop_widget_hello");
const $ = (s) => document.querySelector(s);
let key = "";
let frame = null;
let theme = null;

// The same storage as apps in the main window (this page has the same origin).
function storageGet(k) {
  try {
    const raw = localStorage.getItem("tinker:" + k);
    return raw == null ? null : JSON.parse(raw);
  } catch {
    return null;
  }
}

function storageSet(k, value) {
  if (value == null) localStorage.removeItem("tinker:" + k);
  else localStorage.setItem("tinker:" + k, JSON.stringify(value));
}

function applyTheme(t) {
  if (!t || !t.tokens) return;
  theme = t;
  for (const [name, value] of Object.entries(t.tokens)) document.documentElement.style.setProperty(name, value);
  document.documentElement.style.colorScheme = t.dark ? "dark" : "light";
  const labels = t.labels || {};
  showPin();
  if (labels.open) $("#bar .open").title = labels.open;
  if (labels.remove) $("#bar .close").title = labels.remove;
  if (labels.show) $("#note button").textContent = labels.show;
  pushTheme();
}

// The pin: kept above the other windows. Its state comes with the key and is saved by the host.
let pinned = false;
function showPin() {
  const b = $("#bar .pin");
  const labels = theme?.labels || {};
  b.setAttribute("aria-pressed", String(pinned));
  b.title = (pinned ? labels.unpin : labels.pin) || (pinned ? "Stop keeping on top" : "Keep on top");
}

async function togglePin() {
  try {
    await invoke("desktop_widget_pin", { key, pinned: !pinned });
    pinned = !pinned;
  } catch (e) {
    console.error(e);
  }
  showPin();
}

function pushTheme() {
  if (frame && theme) frame.contentWindow?.postMessage({ __tenkts: "theme", dark: theme.dark, tokens: theme.tokens }, "*");
}

function note(text) {
  $("#note p").textContent = text;
  $("#note").hidden = false;
  document.body.classList.add("waiting");
}

async function load() {
  try {
    const r = await invoke("desktop_widget_load", { key });
    $("#note").hidden = true;
    document.body.classList.remove("waiting");
    $("#title").textContent = r.title;
    document.title = r.title;
    applyTheme(r.theme);
    frame?.remove();
    frame = document.createElement("iframe");
    frame.className = "widget";
    frame.setAttribute("sandbox", "allow-scripts allow-same-origin allow-forms allow-modals allow-downloads allow-pointer-lock");
    frame.setAttribute("allow", "clipboard-write; microphone; camera");
    frame.title = r.title;
    frame.src = widgetSrc(r.id);
    document.body.prepend(frame);
  } catch (e) {
    const why = String(e);
    const labels = theme?.labels || {};
    if (why === "signed_out" || why === "locked") {
      note(labels[why] || "Open Tinker to see this widget.");
      setTimeout(load, 3000);
    } else {
      note(why);
    }
  }
}

async function bridge(method, args) {
  switch (method) {
    case "storage_get":
      return storageGet(args.key);
    case "storage_set":
      storageSet(args.key, args.value);
      return null;
    default:
      return invoke("desktop_widget_call", { key, method, args, language: navigator.language });
  }
}

window.addEventListener("message", async (e) => {
  if (!frame || e.source !== frame.contentWindow) return;
  const m = e.data;
  if (!m || typeof m !== "object") return;
  if (m.__tenkts === "ready") {
    pushTheme();
    invoke("desktop_widget_call", { key, method: "midi_release", args: {}, language: null }).catch(() => {});
    e.source.postMessage({ __tenkts: "peer-state", role: "main", index: 0, count: 1, open: false }, "*");
    return;
  }
  if (m.__tenkts === "error") return console.error(String(m.message));
  if (m.__tenkts !== "call") return;
  const reply = (msg) => e.source?.postMessage({ __tenkts: "result", id: m.id, ...msg }, "*");
  try {
    reply({ ok: true, value: await bridge(String(m.method), m.args || {}) });
  } catch (err) {
    reply({ ok: false, error: String(err?.message ?? err) });
  }
});

$("#bar .pin").addEventListener("click", togglePin);
$("#bar .open").addEventListener("click", () => invoke("desktop_widget_open_in_app", { key }).catch(console.error));
$("#bar .close").addEventListener("click", () => invoke("desktop_widget_remove", { key }).catch(console.error));
$("#note button").addEventListener("click", () => invoke("desktop_widget_show_main").catch(console.error));

listen("deskwidget://theme", (e) => applyTheme(e.payload));
// What the MIDI devices send (the backend addresses this window only).
listen("midi://event", (e) => frame?.contentWindow?.postMessage({ __tenkts: "midi", ...e.payload?.msg }, "*"));

hello.then(
  (h) => {
    key = h.key;
    pinned = !!h.pinned;
    // An exported app's window has the system's title bar: no bar of the widget's own.
    document.body.classList.toggle("app-window", !!h.app_window);
    showPin();
    load();
  },
  () => note(theme?.labels?.failed || "This widget could not start."),
);
