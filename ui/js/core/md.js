// Escaping and a little Markdown, with nothing else of the app's: util.js passes them on to the app,
// and pages of their own load this file as it is (the Android app's View source, `android/viewsource`).

export const esc = (s) =>
  String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

function inline(s) {
  return s
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[^*])\*([^*\s][^*]*)\*/g, "$1<em>$2</em>");
}

/** Tiny, safe Markdown subset: paragraphs, line breaks, code, bold, italics. */
export function md(src) {
  const parts = String(src).split("```");
  return parts
    .map((part, i) => {
      if (i % 2) return `<pre><code>${esc(part.replace(/^[^\n]*\n/, ""))}</code></pre>`;
      return part
        .split(/\n{2,}/)
        .map((p) => (p.trim() ? `<p>${inline(esc(p.trim())).replace(/\n/g, "<br>")}</p>` : ""))
        .join("");
    })
    .join("");
}
