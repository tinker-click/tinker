// /citations: the sources the app on screen cites (saved by the model's set_citations), as an APA-style reference list.

import { call } from "../core/api.js";
import { L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { esc } from "../core/util.js";
import { front } from "../stage/tasks.js";
import { showOverlay } from "../overlays.js";

/** Words that make an author an organisation, whose name is kept as written. */
const ORG = /\b(organi[sz]ation|institute|institut|university|universit\w*|agency|association|society|council|department|ministry|office|foundation|bureau|cent(er|re)|commission|committee|group|press|inc|ltd|llc|corporation|company|news|times|bank|museum|library|government|service|project|team|wikipedia|staff)\b/i;

/** Lowercase particles that belong to the surname ("van Gogh", "de la Cruz"). */
const PARTICLES = new Set(["van", "von", "de", "da", "del", "della", "der", "den", "di", "du", "la", "le", "dos", "das", "ter", "ten", "bin", "al"]);

/** "Mary Beard" or "Beard, Mary" -> "Beard, M."; "Jean-Paul Sartre" -> "Sartre, J.-P."; organisations unchanged. */
export function personName(name) {
  const n = String(name).trim().replace(/\s+/g, " ");
  if (!n || ORG.test(n)) return n;
  let last, given;
  if (n.includes(",")) {
    [last, given] = n.split(/,\s*/, 2);
  } else {
    const parts = n.split(" ");
    const isWord = (p) => /^\p{Lu}/u.test(p) || PARTICLES.has(p.toLowerCase());
    if (parts.length < 2 || parts.length > 4 || !parts.every(isWord)) return n;
    let i = parts.length - 1;
    while (i > 1 && PARTICLES.has(parts[i - 1].toLowerCase())) i--;
    last = parts.slice(i).join(" ");
    given = parts.slice(0, i).join(" ");
  }
  const initials = (given || "")
    .split(" ")
    .filter(Boolean)
    .map((g) => g.split("-").filter(Boolean).map((h) => `${h[0].toUpperCase()}.`).join("-"))
    .join(" ");
  return initials ? `${last}, ${initials}` : last;
}

/** APA author list: "A", "A, & B", "A, B, & C", and for more than 20 the first 19, ". . .", the last. */
export function authorList(names) {
  const a = (names || []).map(personName).filter(Boolean);
  if (a.length <= 1) return a[0] || "";
  if (a.length > 20) return `${a.slice(0, 19).join(", ")}, . . . ${a.at(-1)}`;
  return `${a.slice(0, -1).join(", ")}, & ${a.at(-1)}`;
}

/** "2020" -> "2020", "2020-03" -> "2020, March", "2020-03-05" -> "2020, March 5"; anything else as given. */
export function publishedDate(s, lang = "en") {
  const m = /^(\d{4})(?:-(\d{2}))?(?:-(\d{2}))?$/.exec(String(s || "").trim());
  if (!m) return String(s || "").trim();
  const [, y, mo, d] = m;
  if (!mo) return y;
  const date = new Date(Date.UTC(+y, +mo - 1, +(d || 1)));
  const opts = d ? { month: "long", day: "numeric", timeZone: "UTC" } : { month: "long", timeZone: "UTC" };
  return `${y}, ${date.toLocaleDateString(lang, opts)}`;
}

/** "2024-03-05" -> "March 5, 2024" in the interface language; anything else as given. */
function fullDate(s, lang) {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(s || "").trim());
  if (!m) return String(s || "").trim();
  return new Date(Date.UTC(+m[1], +m[2] - 1, +m[3])).toLocaleDateString(lang, { dateStyle: "long", timeZone: "UTC" });
}

/** A sentence ends with one full stop: none is added after "?", "!" or ".". */
const stop = (s) => (/[.?!]$/.test(s) ? s : `${s}.`);

/**
 * One reference in APA 7 style: Author, A. (Year, Month Day). *Title*. Publisher. URL
 * Returns the plain text and the HTML (title in italics).
 */
export function formatReference(c, { lang = "en", nd = "n.d.", retrieved = (date, url) => `Retrieved ${date}, from ${url}` } = {}) {
  const parts = []; // [text, italic]
  const authors = authorList(c.authors);
  const date = `(${c.published ? publishedDate(c.published, lang) : nd}).`;
  // The title is in italics, its full stop is not.
  const title = String(c.title || "").trim();
  const titleStop = /[.?!]$/.test(title) ? "" : ".";
  if (authors) {
    parts.push([`${stop(authors)} ${date} `, false], [title, true], [titleStop, false]);
  } else {
    parts.push([title, true], [`${titleStop} ${date}`, false]);
  }
  const publisher = String(c.publisher || "").trim();
  const sameAsAuthor = c.authors?.length === 1 && publisher.toLowerCase() === String(c.authors[0]).trim().toLowerCase();
  if (publisher && !sameAsAuthor) parts.push([` ${stop(publisher)}`, false]);
  const url = String(c.url || "").trim();
  if (url) parts.push([` ${c.accessed ? retrieved(fullDate(c.accessed, lang), url) : url}`, false]);
  return {
    text: parts.map(([t]) => t).join(""),
    html: parts.map(([t, i]) => (i ? `<i>${esc(t)}</i>` : esc(t))).join(""),
  };
}

/** /citations: show the sources of the app on screen, with Copy and Close. */
export async function cmdCitations() {
  const t = front;
  if (!t.widget || !t.widgetId) return flash(L("msg.open_app_first"), true);
  let data;
  try { data = await call("app_citations", { task: t.id }); } catch (e) { return flash(e, true); }
  const list = data.citations || [];
  if (!list.length) return flash(L("cite.none"));
  const lang = window.i18n.lang();
  const opts = { lang, nd: L("cite.nd"), retrieved: (date, url) => L("cite.retrieved", { date, url }) };
  const refs = list.map((c) => ({ c, ...formatReference(c, opts) }));
  await showOverlay("citations", (card, close) => {
    card.classList.add("wide");
    card.innerHTML = `<div><h2></h2><p class="sub"></p></div>
      <ol class="cite-list"></ol>
      <div class="actions"><button type="button" class="copy">${L("common.copy")}</button><button type="button" class="primary done">${L("common.close")}</button></div>`;
    card.querySelector("h2").textContent = L("cite.heading");
    card.querySelector(".sub").textContent = data.title || "";
    card.querySelector(".cite-list").innerHTML = refs
      .map(({ c, html }) => {
        const about = [c.claim, c.locator].filter(Boolean).map(esc).join(" · ");
        const quote = c.quote ? `<blockquote>“${esc(c.quote)}”</blockquote>` : "";
        return `<li><span class="n">[${esc(String(c.id))}]</span><div class="body"><p class="ref">${html}</p>${about ? `<p class="about">${L("cite.supports", { claim: about })}</p>` : ""}${quote}</div></li>`;
      })
      .join("");
    const copy = card.querySelector(".copy");
    copy.addEventListener("click", async () => {
      const text = refs.map(({ c, text }) => `[${c.id}] ${text}`).join("\n");
      const html = `<ol>${refs.map(({ html }) => `<li>${html}</li>`).join("")}</ol>`;
      try {
        // Rich text keeps the titles in italics where it is pasted; plain text everywhere else.
        if (window.ClipboardItem) {
          await navigator.clipboard.write([
            new ClipboardItem({ "text/plain": new Blob([text], { type: "text/plain" }), "text/html": new Blob([html], { type: "text/html" }) }),
          ]);
        } else {
          await navigator.clipboard.writeText(text);
        }
        copy.textContent = L("common.copied");
      } catch {
        try {
          await navigator.clipboard.writeText(text);
          copy.textContent = L("common.copied");
        } catch {
          copy.textContent = L("common.copy_failed");
        }
      }
    });
    const done = card.querySelector(".done");
    done.addEventListener("click", () => close(null));
    done.focus();
    return { onEnter: () => close(null) };
  });
}
