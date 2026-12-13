// The current theme: pushed to running widgets and described to the model.

import { call } from "./core/api.js";
import { L } from "./core/i18n.js";

/** Host CSS variable -> the widget token it feeds. */
const THEME_TOKENS = [
  ["--bg", "--tk-bg"],
  ["--surface", "--tk-surface"],
  ["--surface-2", "--tk-surface-2"],
  ["--fg", "--tk-fg"],
  ["--muted", "--tk-muted"],
  ["--border", "--tk-border"],
  ["--accent", "--tk-accent"],
  ["--accent-fg", "--tk-accent-fg"],
  ["--danger", "--tk-danger"],
];

/** The composer's corner radius, border width and shadow: the shape of the current theme. */
function themeShape() {
  const el = document.querySelector("#composer");
  if (!el) return {};
  const s = getComputedStyle(el);
  return { radius: s.borderTopLeftRadius, width: s.borderTopWidth, shadow: s.boxShadow };
}

/** The tokens in force right now, as pushed to running widgets. */
export function themeTokens() {
  const cs = getComputedStyle(document.documentElement);
  const tokens = {};
  for (const [src, tk] of THEME_TOKENS) tokens[tk] = cs.getPropertyValue(src).trim();
  const dark = window.tkThemes.isDark();
  const box = themeShape();
  tokens["--tk-success"] = dark ? "#4ade80" : "#15803d";
  tokens["--tk-font"] = cs.getPropertyValue("--font").trim();
  tokens["--tk-font-display"] = cs.getPropertyValue("--serif").trim();
  tokens["--tk-mono"] = cs.getPropertyValue("--mono").trim();
  tokens["--tk-radius"] = box.radius || "12px";
  tokens["--tk-border-width"] = box.width || "1px";
  tokens["--tk-shadow"] = box.shadow && box.shadow !== "none" ? box.shadow : "none";
  return { dark, tokens };
}

export function pushTheme(target) {
  const msg = { __tenkts: "theme", ...themeTokens() };
  const frames = target ? [target] : document.querySelectorAll("iframe.widget");
  for (const f of frames) f.contentWindow?.postMessage(msg, "*");
  if (!target) pushDesktop();
}

/** The theme and the words desktop widgets show (desktop-widget.html), and the tray menu's. Needs the token. */
export function pushDesktop() {
  const labels = {
    open: L("deskwidget.open"),
    remove: L("deskwidget.remove"),
    pin: L("deskwidget.pin"),
    unpin: L("deskwidget.unpin"),
    show: L("deskwidget.show"),
    signed_out: L("deskwidget.signed_out"),
    locked: L("deskwidget.locked"),
    failed: L("deskwidget.failed"),
  };
  call("desktop_widget_theme", { theme: { ...themeTokens(), labels } }).catch(() => {});
  call("set_tray_labels", { show: L("tray.show"), quit: L("tray.quit") }).catch(() => {});
}

window.tkThemes.onChange(() => pushTheme());
window.i18n.onChange(() => pushDesktop());

/** Describe the current theme (both appearances, shape and type) for the model's system prompt. */
export function themeBrief() {
  const TOKENS = THEME_TOKENS;
  const root = document.documentElement;
  const read = () => {
    const cs = getComputedStyle(root);
    return TOKENS.map(([src, tk]) => `${tk}: ${cs.getPropertyValue(src).trim()};`).join(" ");
  };
  const original = window.tkThemes.mode();
  let light, dark;
  try {
    // Forcing a mode rewrites the media rules synchronously; nothing paints in between.
    window.tkThemes.setMode("light", true);
    light = read();
    window.tkThemes.setMode("dark", true);
    dark = read();
  } finally {
    window.tkThemes.setMode(original, true);
  }
  const cs = getComputedStyle(root);
  const box = themeShape();
  const theme = window.tkThemes.list().find((x) => x.id === window.tkThemes.current());
  const dark_now = window.tkThemes.isDark();
  return [
    `Theme: ${theme?.name || "Default"}${theme?.about ? ` (${theme.about})` : ""}. The user's appearance is currently ${dark_now ? "dark" : "light"}.`,
    `Light: ${light}`,
    `Dark: ${dark}`,
    `Text font (--tk-font): ${cs.getPropertyValue("--font").trim()}`,
    `Display font for titles and headings (--tk-font-display): ${cs.getPropertyValue("--serif").trim()}`,
    `Mono font (--tk-mono): ${cs.getPropertyValue("--mono").trim()}`,
    `Shape: corner radius ${box.radius || "12px"} on inputs, cards and buttons (--tk-radius), border width ${box.width || "1px"} in --tk-border, shadow ${box.shadow && box.shadow !== "none" ? box.shadow : "none (flat)"}.`,
  ].join("\n");
}
