// A little Markdown for TextContent, built as DOM nodes (never as HTML):
// paragraphs, "-"/"*" and "1." lists, "#" headings, **bold**, *italic*,
// `code` and [links](url), which open in the browser view.

import { h } from "./dom.js";

const INLINE = /(\*\*[^*]+\*\*|\*[^*\s][^*]*\*|`[^`]+`|\[[^\]]+\]\([^)\s]+\))/g;

function inline(text) {
  return text.split(INLINE).map((part, i) => {
    if (i % 2 === 0) return part;
    if (part.startsWith("**")) return h("strong", {}, part.slice(2, -2));
    if (part.startsWith("`")) return h("code", { class: "tk-mono" }, part.slice(1, -1));
    if (part.startsWith("[")) {
      const [, label, url] = part.match(/^\[([^\]]+)\]\(([^)\s]+)\)$/);
      return h("a", { href: "#", onclick: (e) => (e.preventDefault(), window.tinker?.browse(url)) }, label);
    }
    return h("em", {}, part.slice(1, -1));
  });
}

export function markdown(src) {
  const out = [];
  let items = null;
  let para = [];
  const flushPara = () => {
    if (para.length) out.push(h("p", {}, inline(para.join(" "))));
    para = [];
  };
  const flushList = () => {
    if (items) out.push(h(items.ordered ? "ol" : "ul", {}, items.list.map((t) => h("li", {}, inline(t)))));
    items = null;
  };
  for (const raw of src.split("\n")) {
    const line = raw.trim();
    const bullet = line.match(/^([-*]|\d+\.)\s+(.*)$/);
    const heading = line.match(/^(#{1,4})\s+(.*)$/);
    if (!line) {
      flushPara();
      flushList();
    } else if (bullet) {
      flushPara();
      const ordered = /\d/.test(bullet[1]);
      if (items && items.ordered !== ordered) flushList();
      (items ||= { ordered, list: [] }).list.push(bullet[2]);
    } else if (heading) {
      flushPara();
      flushList();
      out.push(h(`h${Math.min(heading[1].length + 2, 6)}`, {}, inline(heading[2])));
    } else {
      flushList();
      para.push(line);
    }
  }
  flushPara();
  flushList();
  return out;
}
