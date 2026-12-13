// View source on Android: what ViewSource.kt calls through window.viewSource (see viewsource.html).
// The code can be edited in place (setEditable); each change is told to ViewSourceNative.edited(dirty, lines),
// and text() gives the code as it now stands, for Save.

import { highlightHtml, keepCodePlain, paintCode, typeCode } from "./highlight.js";
import { md } from "./md.js";
import { makeFinder } from "./find.js";

const body = document.body;
const source = document.querySelector(".source");
const gutter = document.querySelector(".gutter");
const pre = document.querySelector(".code");
const panel = document.querySelector(".explanation");

// The code as given to setSource, to tell whether it has been changed.
let original = "";
let shownLines = -1;
// A final newline shows no line of its own.
const countLines = (text) => Math.max(1, text.split("\n").length - (text.endsWith("\n") ? 1 : 0));
function number(text) {
  const lines = countLines(text);
  if (lines !== shownLines) {
    shownLines = lines;
    gutter.textContent = Array.from({ length: lines }, (_, i) => i + 1).join("\n");
  }
  return lines;
}
// Line breaks typed or pasted can arrive as <br> or <div>; innerText reads those as newlines.
const codeText = () => (pre.querySelector("br, div") ? pre.innerText : pre.textContent);
let recheck = 0;
// Whether the code is colored with CSS highlights (setSource), and so colored again once typing pauses.
let painted = false;
let repaint = 0;
pre.addEventListener("input", () => {
  clearTimeout(recheck);
  clearTimeout(repaint);
  if (painted) repaint = setTimeout(() => paintCode(pre), 400);
  recheck = setTimeout(() => {
    const text = codeText();
    const lines = number(text);
    window.ViewSourceNative?.edited(text !== original, lines);
  }, 120);
});
// Find, at the top: typing searches; Search on the keyboard (or Find) goes to the next match, Previous (or
// Shift+Enter on a hardware keyboard) to the one before; edits to the code find again.
const finder = makeFinder(pre, source, () => gutter.offsetWidth, typeCode);
const form = document.querySelector(".find");
const q = form.querySelector("input");
const count = form.querySelector(".count");
let labels = { match: "{n} of {total}", none: "No matches", replaced: "{n} replaced" };
// After Replace all, "12 replaced" stays until the next search or step.
let note = "";
const tell = ({ at, count: n }) => {
  count.textContent = note || (!q.value ? "" : n ? labels.match.replace("{n}", at + 1).replace("{total}", n) : labels.none);
  count.classList.toggle("none", !note && !!q.value && !n);
};
let typing = 0;
const find = (dir) => {
  clearTimeout(typing);
  note = "";
  if (q.value && q.value === finder.state.query) return tell(finder.step(dir));
  // A new search starts at the first match going forward, at the last going back.
  const found = finder.search(q.value);
  tell(dir < 0 && found.count ? finder.step(-1) : found);
};
form.querySelector(".prev").addEventListener("click", () => find(-1));
q.addEventListener("input", () => {
  clearTimeout(typing);
  typing = setTimeout(() => ((note = ""), tell(finder.search(q.value))), 150);
});
q.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && e.shiftKey) {
    e.preventDefault();
    find(-1);
  }
});
form.addEventListener("submit", (e) => {
  e.preventDefault();
  find(1);
});
// Replace, below Find, when the code can be edited: Replace (or Done on the keyboard) puts the text in place of the
// current match and goes to the next; Replace all does every match. As typing does, so undo takes it back. A
// search not yet made is made first, so the first Replace shows what it would replace.
const replacing = document.querySelector(".replace");
const r = replacing.querySelector("input");
const searched = () => {
  clearTimeout(typing);
  if (q.value && q.value === finder.state.query) return true;
  find(1);
  return false;
};
replacing.addEventListener("submit", (e) => {
  e.preventDefault();
  if (!q.value) return q.focus();
  if (searched()) tell(finder.replace(r.value));
  r.focus();
});
replacing.querySelector(".all").addEventListener("click", () => {
  if (!q.value) return q.focus();
  searched();
  const { replaced } = finder.replaceAll(r.value);
  note = labels.replaced.replace("{n}", replaced);
  tell(finder.state);
  r.focus();
});

let refind = 0;
pre.addEventListener("input", () => {
  clearTimeout(refind);
  refind = setTimeout(() => finder.state.query && tell(finder.refresh()), 150);
});
// A hardware keyboard's Ctrl+F comes to the box.
document.addEventListener("keydown", (e) => {
  if (e.key.toLowerCase() === "f" && (e.ctrlKey || e.metaKey) && !e.altKey) {
    e.preventDefault();
    q.focus();
    q.select();
  }
});

// A hardware keyboard's Tab indents rather than leaving the code, as typing does (so undo takes it back).
pre.addEventListener("keydown", (e) => {
  if (e.key === "Tab" && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey) {
    e.preventDefault();
    typeCode("  ");
  }
});

// Scroll the code to line `from` and mark lines `from`..`to` for a moment.
let mark = null;
let unmark = 0;
function showLines(from, to = from) {
  const lh = parseFloat(getComputedStyle(pre).lineHeight) || 18;
  const top = pre.offsetTop + parseFloat(getComputedStyle(pre).paddingTop) + (from - 1) * lh;
  source.scrollTo({ top: Math.max(0, top - lh), behavior: "smooth" });
  mark?.remove();
  clearTimeout(unmark);
  mark = document.createElement("div");
  mark.className = "line-mark";
  Object.assign(mark.style, { top: `${top}px`, height: `${(Math.max(from, to) - from + 1) * lh}px`, width: `${source.scrollWidth}px` });
  source.append(mark);
  unmark = setTimeout(() => mark?.classList.add("fading"), 2000);
}

window.viewSource = {
  /** The theme's colors, as CSS colors: { bg, fg, muted, surface2, border, accent }. */
  setTheme(t) {
    const s = document.documentElement.style;
    for (const [k, v] of Object.entries({ "--bg": t.bg, "--fg": t.fg, "--muted": t.muted, "--surface-2": t.surface2, "--border": t.border, "--accent": t.accent })) if (v) s.setProperty(k, v);
  },

  /** The app's HTML: numbered, and colored unless it is very large. The colors are CSS highlights over plain
   *  text where the WebView has them, as thousands of colored spans would make each keystroke slow. */
  setSource(html) {
    original = html;
    number(html);
    pre.textContent = html;
    painted = html.length <= 2_000_000 && paintCode(pre);
    if (!painted && html.length <= 2_000_000) pre.innerHTML = highlightHtml(html);
  },

  /** Let the code be edited, as plain text (a paste brings no markup); `label` names it for TalkBack. */
  setEditable(on, label) {
    replacing.hidden = !on;
    if (!on) return pre.removeAttribute("contenteditable");
    pre.contentEditable = "plaintext-only";
    if (pre.contentEditable !== "plaintext-only") pre.contentEditable = "true";
    pre.spellcheck = false;
    pre.setAttribute("autocorrect", "off");
    pre.setAttribute("autocapitalize", "off");
    if (label) pre.setAttribute("aria-label", label);
    keepCodePlain(pre);
  },

  /** Find's and Replace's words: { placeholder, find, previous, match ("{n} of {total}"), none,
   *  replaceWith, replace, replaceAll, replaced ("{n} replaced") }. */
  setFindLabels(l) {
    labels = { ...labels, ...l };
    q.placeholder = l.placeholder || "";
    q.setAttribute("aria-label", l.placeholder || "");
    form.querySelector(".go").textContent = l.find || "Find";
    form.querySelector(".prev").textContent = l.previous || "Previous";
    r.placeholder = l.replaceWith || "";
    r.setAttribute("aria-label", l.replaceWith || "");
    replacing.querySelector(".rep").textContent = l.replace || "Replace";
    replacing.querySelector(".all").textContent = l.replaceAll || "Replace all";
    tell(finder.state);
  },

  /** The code as it now stands, edits and all. */
  text() {
    return codeText();
  },

  /** Show or hide the explanation beside the code (below it when narrow). */
  setExplaining(open) {
    body.classList.toggle("explaining", open);
    panel.hidden = !open;
  },

  /** The explanation: `state` is "thinking" (with `text` the word to show), "streaming", "done" or "failed" (`text` the error). */
  setExplanation(text, state) {
    if (state === "thinking" || state === "failed") {
      panel.className = `explanation ${state}`;
      panel.textContent = text;
      return;
    }
    // Kept at the bottom while it grows, unless the reader has scrolled up.
    const follow = panel.scrollHeight - panel.scrollTop - panel.clientHeight < 40;
    panel.className = state === "streaming" ? "explanation streaming" : "explanation";
    panel.innerHTML = md(text);
    // "Lines 12–40" (in any language): tapping it scrolls the code there and marks those lines.
    for (const b of panel.querySelectorAll("strong")) {
      const n = /(\d+)(?:\s*[–—-]\s*(\d+))?/.exec(b.textContent);
      if (!n) continue;
      b.classList.add("lines");
      b.setAttribute("role", "button");
      b.addEventListener("click", () => showLines(+n[1], +(n[2] || n[1])));
    }
    if (state === "streaming" && follow) panel.scrollTop = panel.scrollHeight;
  },
};
