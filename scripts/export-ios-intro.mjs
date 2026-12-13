#!/usr/bin/env node
// Makes ios/Tinker/Runtime/intro.html (and copies the two fonts beside it): the desktop's intro
// (ui/js/intro.js, intro-orb.js, css/intro.css) as one page that a web view in the app plays, so the
// two cannot drift. The words come from ui/locales (every language, English where one is missing);
// the app tells the page which with `window.INTRO_LANG`, and the page answers through the
// `intro` message handler with "tour" or "skip".
// Run from the repository root after changing the intro:  node scripts/export-ios-intro.mjs
import fs from "node:fs";

const read = (p) => fs.readFileSync(p, "utf8");

const packs = {};
globalThis.i18n = { add: (code, _meta, strings) => (packs[code] = Object.assign(packs[code] || {}, strings)) };
for (const dir of fs.readdirSync("ui/locales")) {
  (0, eval)(read(`ui/locales/${dir}/messages.js`));
}
const WANTED = /^(intro\.|onboard\.skip$|onboard\.prompt\.cat-catch$)/;
const strings = {};
for (const [code, all] of Object.entries(packs)) {
  strings[code] = Object.fromEntries(Object.entries(all).filter(([k]) => WANTED.test(k)));
}

// The modules, as plain scripts: no imports, no exports.
const plain = (src) => src.replace(/^import .*;\n/gm, "").replace(/^export (async )?(function|const)/gm, "$1$2");
const orb = plain(read("ui/js/intro-orb.js"));
const intro = plain(read("ui/js/intro.js"));

const wordmark = read("ui/index.html").match(/<svg class="wordmark"[\s\S]*?<\/svg>/)[0];
const css = read("ui/css/intro.css").replace(/url\("\.\.\/fonts\//g, 'url("');

const shim = `
const L = (key, params) => {
  const lang = strings[window.INTRO_LANG] || {};
  const text = lang[key] ?? strings.en[key];
  if (text === undefined) return key;
  return params ? text.replace(/\\{(\\w+)\\}/g, (m, n) => (n in params ? String(params[n]) : m)) : text;
};
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const app = document.createElement("div"); // the desktop makes the screen underneath inert; here nothing is underneath
const overlay = app;
window.tkThemes = { reducedMotion: () => matchMedia("(prefers-reduced-motion: reduce)").matches };
`;

const html = `<!doctype html>
<!-- Made by scripts/export-ios-intro.mjs from the desktop's intro; do not edit. -->
<html>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<style>
html, body { margin: 0; height: 100%; background: #eee9e2; -webkit-user-select: none; user-select: none; -webkit-touch-callout: none; }
@media (prefers-color-scheme: dark) { html, body { background: #0e0e0f; } }
${css}
/* The phone's corners and home bar. */
.intro-skip { bottom: calc(16px + env(safe-area-inset-bottom)); right: max(var(--gutter), env(safe-area-inset-right)); }
</style>
</head>
<body>
<h1 id="title" hidden>${wordmark}</h1>
<script>
const strings = ${JSON.stringify(strings)};
${shim}
${orb}
${intro}
playIntro().then((pick) => window.webkit.messageHandlers.intro.postMessage(pick || "skip"));
</script>
</body>
</html>
`;

fs.writeFileSync("ios/Tinker/Runtime/intro.html", html);
for (const f of ["Anton-Regular.ttf", "Geist-wght.ttf"]) fs.copyFileSync(`ui/fonts/${f}`, `ios/Tinker/Runtime/${f}`);
console.log(`ios/Tinker/Runtime/intro.html: ${html.length} bytes, ${Object.keys(strings).length} languages`);
