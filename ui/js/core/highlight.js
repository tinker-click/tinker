// Code coloring for the View source card: an app's HTML, with the CSS in its <style> and the JS in its <script>.
// A small tokenizer, not a parser: it colors tags, attributes, strings, comments, keywords and numbers, and leaves
// anything it does not recognise plain. The result is HTML of <span class="hl-…"> around escaped text; paintCode
// puts the same colors on code that can be edited, as CSS highlights (`::highlight(hl-…)`), leaving it plain text.
// iOS inlines this file in a classic script with "export function" made "function", so it imports nothing and its
// names must not hide the page's globals (hence CSS_RULES, not CSS).

const escapeHtml = (s) => s.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
const span = (cls, text) => `<span class="hl-${cls}">${escapeHtml(text)}</span>`;

/** Run `re` (global, with named groups) over `src`: each match goes through `paint`, the text between stays plain. */
function scan(src, re, paint) {
  let out = "";
  let at = 0;
  re.lastIndex = 0;
  for (let m; (m = re.exec(src)); ) {
    if (!m[0]) { re.lastIndex++; continue; }
    out += escapeHtml(src.slice(at, m.index)) + paint(m);
    at = re.lastIndex;
  }
  return out + escapeHtml(src.slice(at));
}

const JS_KEYWORDS = "async await break case catch class const continue debugger default delete do else export extends finally for from function get if import in instanceof let new of return set static super switch throw try typeof var void while with yield";
const JS_LITERALS = "true false null undefined this NaN Infinity";
const JS = new RegExp(
  [
    String.raw`(?<comment>\/\/[^\n]*|\/\*[\s\S]*?\*\/)`,
    String.raw`(?<string>"(?:\\[\s\S]|[^"\\\n])*"|'(?:\\[\s\S]|[^'\\\n])*'|` + "`(?:\\\\[\\s\\S]|[^`\\\\])*`)",
    String.raw`(?<number>\b(?:0[xX][\da-fA-F_]+|\d[\d_]*(?:\.\d+)?(?:[eE][+-]?\d+)?)n?\b)`,
    String.raw`(?<keyword>\b(?:${JS_KEYWORDS.replaceAll(" ", "|")})\b)`,
    String.raw`(?<literal>\b(?:${JS_LITERALS.replaceAll(" ", "|")})\b)`,
    String.raw`(?<fn>\b[A-Za-z_$][\w$]*(?=\s*\())`,
  ].join("|"),
  "g"
);

export function highlightJs(src) {
  return scan(src, JS, (m) => span(Object.keys(m.groups).find((k) => m.groups[k] !== undefined), m[0]));
}

// CSS: a declaration is a name, a colon and a value ending at ; or } (a selector such as a:hover ends at { instead).
const CSS_RULES = /(?<comment>\/\*[\s\S]*?\*\/)|(?<string>"(?:\\[\s\S]|[^"\\\n])*"|'(?:\\[\s\S]|[^'\\\n])*')|(?<at>@[\w-]+)|(?<decl>(?<prop>--?[\w-]+|[a-zA-Z][\w-]*)(?<colon>\s*:)(?<value>[^;{}]*)(?=[;}]))/g;
const CSS_VALUE = /(?<string>"(?:\\[\s\S]|[^"\\\n])*"|'(?:\\[\s\S]|[^'\\\n])*')|(?<number>#[\da-fA-F]{3,8}\b|-?\b\d*\.?\d+(?:%|[a-zA-Z]+)?)|(?<keyword>!important)|(?<fn>\b[\w-]+(?=\())/g;

export function highlightCss(src) {
  return scan(src, CSS_RULES, (m) => {
    const g = m.groups;
    if (g.comment) return span("comment", g.comment);
    if (g.string) return span("string", g.string);
    if (g.at) return span("keyword", g.at);
    const value = scan(g.value, CSS_VALUE, (v) => span(Object.keys(v.groups).find((k) => v.groups[k] !== undefined), v[0]));
    return span("attr", g.prop) + escapeHtml(g.colon) + value;
  });
}

// HTML: comments, doctypes, tags with their attributes, and the raw text of <script> and <style>.
const HTML = /(?<comment><!--[\s\S]*?-->)|(?<doctype><![^>]*>)|(?<tag><\/?[A-Za-z][\w:.-]*(?:\s+[^\s"'>\/=]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+))?)*\s*\/?>)/g;
const ATTRS = /(?<name>[^\s"'>\/=]+)(?:(?<eq>\s*=\s*)(?<value>"[^"]*"|'[^']*'|[^\s>]+))?/g;

function paintTag(tag) {
  const head = /^<\/?[A-Za-z][\w:.-]*/.exec(tag)[0];
  const tail = /\s*\/?>$/.exec(tag)[0];
  const attrs = tag.slice(head.length, tag.length - tail.length);
  const lt = head[1] === "/" ? "</" : "<";
  return span("punct", lt) + span("tag", head.slice(lt.length)) +
    scan(attrs, ATTRS, (m) => span("attr", m.groups.name) + (m.groups.eq ? escapeHtml(m.groups.eq) + span("string", m.groups.value) : "")) +
    span("punct", tail);
}

export function highlightHtml(src) {
  let out = "";
  let at = 0;
  HTML.lastIndex = 0;
  for (let m; (m = HTML.exec(src)); ) {
    out += escapeHtml(src.slice(at, m.index));
    at = HTML.lastIndex;
    if (m.groups.comment) { out += span("comment", m[0]); continue; }
    if (m.groups.doctype) { out += span("meta", m[0]); continue; }
    out += paintTag(m[0]);
    // The body of <script> and <style> is code of its own, up to the closing tag.
    const raw = /^<(script|style)\b/i.exec(m[0]);
    if (!raw || m[0].endsWith("/>")) continue;
    const end = src.slice(at).search(new RegExp(`</${raw[1]}\\s*>`, "i"));
    const body = end < 0 ? src.slice(at) : src.slice(at, at + end);
    const type = (/\btype\s*=\s*["']?([^"'\s>]+)/i.exec(m[0]) || [])[1] || "";
    const isJs = raw[1].toLowerCase() === "script" && (!type || /javascript|module|babel|jsx/i.test(type));
    out += raw[1].toLowerCase() === "style" ? highlightCss(body) : isJs ? highlightJs(body) : escapeHtml(body);
    at += body.length;
    HTML.lastIndex = at;
  }
  return out + escapeHtml(src.slice(at));
}

// The kinds highlightHtml marks, each a CSS highlight named hl-<kind> when paintCode is used.
const KINDS = ["tag", "attr", "string", "number", "literal", "keyword", "fn", "comment", "meta", "punct"];

/** Color the code in `pre` (plain text, perhaps being edited) with CSS highlights rather than spans: thousands of spans
 *  make every keystroke in an editable `pre` slow, while highlights leave its DOM alone. Call it again after edits;
 *  it reads the text afresh. Gives false where CSS highlights are missing (then use highlightHtml's spans). */
export function paintCode(pre) {
  if (typeof Highlight !== "function" || typeof StaticRange !== "function" || !globalThis.CSS?.highlights) return false;
  // Where each offset of the text is: the text nodes in order (an edit can leave several), with their starts.
  const nodes = [];
  let text = "";
  const walk = document.createTreeWalker(pre, NodeFilter.SHOW_TEXT);
  for (let n = walk.nextNode(); n; n = walk.nextNode()) {
    nodes.push([n, text.length]);
    text += n.data;
  }
  // The colors as runs of the text: highlightHtml's spans, read back. The HTML parser would drop a carriage
  // return and shift every offset after it, so each goes in as a space (same length, same colors).
  const t = document.createElement("template");
  t.innerHTML = highlightHtml(text.replace(/\r/g, " "));
  const byKind = new Map(KINDS.map((k) => [k, new Highlight()]));
  let at = 0;
  let k = 0;
  const where = (i) => {
    while (k + 1 < nodes.length && nodes[k + 1][1] <= i) k++;
    return [nodes[k][0], i - nodes[k][1]];
  };
  const read = document.createTreeWalker(t.content, NodeFilter.SHOW_TEXT);
  for (let n = read.nextNode(); n; n = read.nextNode()) {
    const start = at;
    at += n.data.length;
    const kind = n.parentNode.className?.slice?.(3);
    const h = kind && byKind.get(kind);
    if (!h || !nodes.length) continue;
    const [sc, so] = where(start);
    // An end at a node's end is that node's, not the start of the next.
    let e = k;
    while (e + 1 < nodes.length && nodes[e + 1][1] < at) e++;
    h.add(new StaticRange({ startContainer: sc, startOffset: so, endContainer: nodes[e][0], endOffset: at - nodes[e][1] }));
  }
  for (const [kind, h] of byKind) CSS.highlights.set(`hl-${kind}`, h);
  return true;
}

/** Take paintCode's colors off the page (the code is closed). */
export function unpaintCode() {
  if (!globalThis.CSS?.highlights) return;
  for (const kind of KINDS) CSS.highlights.delete(`hl-${kind}`);
}

/** Text into the code being edited, in place of the selection, as typing does (the editor's undo takes it back).
 *  As escaped HTML: insertText makes each line break a <br>, which splits the code into many nodes. */
export function typeCode(text) {
  if (!text) return document.execCommand("delete");
  if (htmlTypesText === undefined) htmlTypesText = probeHtmlTyping();
  return htmlTypesText ? document.execCommand("insertHTML", false, escapeHtml(text)) : document.execCommand("insertText", false, text);
}

// Whether insertHTML, in plain-text editing, puts escaped text in as that text, line breaks and all (Chromium
// does); where not, typeCode falls back to insertText. Tried once, on an element of its own, off screen.
let htmlTypesText;
function probeHtmlTyping() {
  const focused = document.activeElement;
  const saved = [...Array(getSelection().rangeCount)].map((_, i) => getSelection().getRangeAt(i));
  const el = document.createElement("pre");
  el.contentEditable = "plaintext-only";
  el.style.cssText = "position:fixed;left:-9999px;top:0;opacity:0";
  document.body.append(el);
  let ok = false;
  try {
    el.focus({ preventScroll: true });
    document.execCommand("insertHTML", false, "a&lt;\nb");
    ok = el.textContent === "a<\nb" && !el.querySelector("br, div");
  } catch {
    ok = false;
  }
  el.remove();
  focused?.focus?.({ preventScroll: true });
  const sel = getSelection();
  sel.removeAllRanges();
  for (const r of saved) sel.addRange(r);
  return ok;
}

/** Keep an editable `pre` one plain text node: Enter and a paste go in through typeCode rather than as <br>s,
 *  which would slow editing and confuse the colors. `signal` (optional) takes the listener off. */
export function keepCodePlain(pre, signal) {
  // Once per element: twice would put each line break in twice.
  if (pre.dataset.keptPlain) return;
  pre.dataset.keptPlain = "1";
  signal?.addEventListener("abort", () => delete pre.dataset.keptPlain);
  pre.addEventListener("beforeinput", (e) => {
    let text = null;
    if (e.inputType === "insertParagraph" || e.inputType === "insertLineBreak") text = "\n";
    else if (e.inputType === "insertFromPaste") text = e.dataTransfer?.getData("text/plain") ?? null;
    if (text === null) return;
    e.preventDefault();
    typeCode(text.replace(/\r\n?/g, "\n"));
  }, signal ? { signal } : undefined);
}
