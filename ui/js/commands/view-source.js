// The App menu's View source...: a card with the HTML of the app on screen, with Find at the top and Explain, Copy,
// Save and Close below.
// The code can be edited in place; Save, on once it differs, makes it a new version and the current one.
// Explain splits the card in two: the code on the left, the model's explanation of it on the right.

import { call, canCreateApps, canUseModel, listen } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { md } from "../core/util.js";
import { flash } from "../stage/layout.js";
import { front } from "../stage/tasks.js";
import { showOverlay } from "../overlays.js";
import { highlightHtml, keepCodePlain, paintCode, typeCode, unpaintCode } from "../core/highlight.js";
import { makeFinder } from "../core/find.js";
import { closeBrowser } from "../stage/browser.js";

const hasApp = () => !!(front.widget && front.widgetId);

export async function cmdViewSource() {
  const t = front;
  if (!hasApp()) return flash(L("msg.open_app_first"), true);
  let html;
  try {
    html = await call("current_app_source", { task: t.id });
  } catch (e) {
    return flash(errText(e), true);
  }
  await showOverlay("view-source", (card, close, signal) => {
    // Sized by the window alone (card-parts.css): no .wide, which caps a card's width.
    card.classList.add("view-source");
    card.innerHTML = `<div class="source-head"><div><h2></h2><p class="sub"></p></div>
        <div class="find actions" role="search"><input type="search" class="text find-q" spellcheck="false" autocomplete="off">
        <span class="find-count" aria-live="polite"></span><button type="button" class="find-prev"></button><button type="button" class="find-go"></button>
        <span class="replace" hidden><input type="text" class="text find-r" spellcheck="false" autocomplete="off">
        <button type="button" class="find-rep"></button><button type="button" class="find-all"></button></span></div></div>
      <div class="source-split">
        <div class="source" tabindex="0"><pre class="gutter" aria-hidden="true"></pre><pre class="code"></pre></div>
        <section class="explanation" tabindex="0" aria-live="polite" hidden></section>
      </div>
      <div class="actions"><button type="button" class="explain" aria-pressed="false"></button>
      <button type="button" class="copy"></button>
      <button type="button" class="save" disabled></button>
      <button type="button" class="primary done">${L("common.close")}<kbd>${L("help.k.esc")}</kbd></button></div>`;
    // A final newline shows no line of its own.
    const countLines = (text) => Math.max(1, text.split("\n").length - (text.endsWith("\n") ? 1 : 0));
    const sub = card.querySelector(".sub");
    const gutter = card.querySelector(".gutter");
    let shownLines = -1;
    const number = (text) => {
      const lines = countLines(text);
      if (lines === shownLines) return;
      shownLines = lines;
      sub.textContent = L("source.size", { n: lines });
      gutter.textContent = Array.from({ length: lines }, (_, i) => i + 1).join("\n");
    };
    card.querySelector("h2").textContent = L("source.title", { title: t.widgetTitle || "" });
    number(html);
    // Colored as CSS highlights over plain text where the engine has them: thousands of colored spans would
    // make each keystroke slow. Very large pages stay plain: coloring them would hold up the card.
    const source = card.querySelector(".source");
    const pre = card.querySelector(".code");
    pre.textContent = html;
    const painted = html.length <= 2_000_000 && paintCode(pre);
    if (painted) signal?.addEventListener("abort", unpaintCode);
    else if (html.length <= 2_000_000) pre.innerHTML = highlightHtml(html);

    // Find: the box and its buttons at the top. Enter (or Find) goes to the next match, Shift+Enter (or
    // Previous) to the one before; typing searches anew; Ctrl/Cmd+F comes back to the box; Escape in it
    // clears the search.
    const finder = makeFinder(pre, source, () => gutter.offsetWidth, typeCode);
    signal?.addEventListener("abort", () => finder.dispose());
    const q = card.querySelector(".find-q");
    const count = card.querySelector(".find-count");
    const go = card.querySelector(".find-go");
    const prev = card.querySelector(".find-prev");
    q.placeholder = L("source.find_placeholder");
    q.setAttribute("aria-label", L("source.find_placeholder"));
    go.textContent = L("source.find");
    prev.textContent = L("source.find_prev");
    // After Replace all, "12 replaced" stays until the next search or step.
    let note = "";
    const tell = ({ at, count: n }) => {
      count.textContent = note || (!q.value ? "" : n ? L("source.find_match", { n: at + 1, total: n }) : L("source.find_none"));
      count.classList.toggle("none", !note && !!q.value && !n);
    };
    const find = (dir = 1) => {
      note = "";
      if (!q.value) return tell(finder.search(""));
      if (q.value === finder.state.query) return tell(finder.step(dir));
      // A new search starts at the first match going forward, at the last going back.
      const found = finder.search(q.value);
      tell(dir < 0 && found.count ? finder.step(-1) : found);
    };
    let typing = 0;
    q.addEventListener("input", () => {
      clearTimeout(typing);
      typing = setTimeout(() => ((note = ""), tell(finder.search(q.value))), 150);
    });
    q.addEventListener("keydown", (e) => {
      // Enter alone reaches the card's onEnter below; Shift+Enter comes here.
      if (e.key === "Enter" && e.shiftKey) {
        e.preventDefault();
        clearTimeout(typing);
        find(-1);
      }
    });
    go.addEventListener("click", () => (clearTimeout(typing), find(1)));
    prev.addEventListener("click", () => (clearTimeout(typing), find(-1)));

    // Replace, beside Find, for those who may edit: Replace (or Enter in its box) puts the text in place of the
    // current match and goes to the next; Replace all does every match. As typing does, so undo takes it back.
    // A search not yet made is made first, so the first Replace shows what it would replace.
    const r = card.querySelector(".find-r");
    const rep = card.querySelector(".find-rep");
    const repAll = card.querySelector(".find-all");
    card.querySelector(".replace").hidden = !canCreateApps();
    r.placeholder = L("source.replace_placeholder");
    r.setAttribute("aria-label", L("source.replace_placeholder"));
    rep.textContent = L("source.replace");
    repAll.textContent = L("source.replace_all");
    const searched = () => {
      clearTimeout(typing);
      if (q.value && q.value === finder.state.query) return true;
      find(1);
      return false;
    };
    const replaceOne = () => {
      if (!q.value) return q.focus();
      if (searched()) tell(finder.replace(r.value));
      r.focus();
    };
    const replaceAll = () => {
      if (!q.value) return q.focus();
      searched();
      const { replaced } = finder.replaceAll(r.value);
      note = L("source.replaced", { n: replaced });
      tell(finder.state);
      r.focus();
    };
    rep.addEventListener("click", replaceOne);
    repAll.addEventListener("click", replaceAll);

    document.addEventListener(
      "keydown",
      (e) => {
        if (e.key.toLowerCase() === "f" && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey) {
          e.preventDefault();
          e.stopPropagation();
          q.focus();
          q.select();
        }
      },
      { capture: true, signal },
    );

    // Editing: plain text only, so a paste brings no markup; typed text takes the color around it.
    const editable = canCreateApps();
    if (editable) {
      pre.contentEditable = "plaintext-only";
      // An engine without plaintext-only leaves it unset: rich editing, read back as text below.
      if (pre.contentEditable !== "plaintext-only") pre.contentEditable = "true";
      pre.spellcheck = false;
      pre.setAttribute("autocorrect", "off");
      pre.setAttribute("autocapitalize", "off");
      pre.setAttribute("aria-label", L("source.code_label"));
      keepCodePlain(pre, signal);
    }
    // Line breaks can arrive as <br> or <div>; innerText reads those as newlines.
    const codeText = () => (pre.querySelector("br, div") ? pre.innerText : pre.textContent);
    const save = card.querySelector(".save");
    save.textContent = L("common.save");
    save.hidden = !editable;
    let dirty = false;
    let saving = false;
    let recheck = 0;
    let repaint = 0;
    pre.addEventListener("input", () => {
      clearTimeout(recheck);
      // Colored again once typing pauses (a large page takes a moment).
      clearTimeout(repaint);
      if (painted) repaint = setTimeout(() => !signal?.aborted && paintCode(pre), 400);
      recheck = setTimeout(() => {
        const text = codeText();
        dirty = text !== html;
        save.disabled = !dirty || saving;
        number(text);
        if (finder.state.query) tell(finder.refresh());
      }, 120);
    });
    // As typing does, so the editor's own undo takes it back.
    const insert = typeCode;
    const doSave = async () => {
      if (saving) return;
      if (t.busy) return flash(L("msg.still_working"), true);
      clearTimeout(recheck);
      const text = codeText();
      if (text === html) return void (save.disabled = true);
      saving = true;
      save.disabled = true;
      try {
        const opened = await call("save_current_app_source", { task: t.id, html: text });
        close();
        if (!opened) return;
        closeBrowser(t);
        t.firstPrompt = opened.prompt || opened.title;
        t.fresh = false;
      } catch (e) {
        saving = false;
        save.disabled = false;
        flash(errText(e), true);
      }
    };
    save.addEventListener("click", doSave);
    pre.addEventListener("keydown", (e) => {
      if (e.key === "Tab" && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.preventDefault();
        insert("  ");
      } else if (e.key.toLowerCase() === "s" && (e.ctrlKey || e.metaKey) && !e.altKey) {
        e.preventDefault();
        if (!save.disabled) doSave();
      }
    });

    const copy = card.querySelector(".copy");
    copy.textContent = L("common.copy");
    copy.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(codeText());
        copy.textContent = L("common.copied");
        setTimeout(() => (copy.textContent = L("common.copy")), 1500);
      } catch (e) {
        flash(errText(e), true);
      }
    });

    // Explain: asked once, then shown or hidden; a failure can be asked again.
    const explain = card.querySelector(".explain");
    const panel = card.querySelector(".explanation");
    let asked = null;
    // Scroll the code to line `from` and mark lines `from`..`to` for a moment.
    let mark = null;
    let unmark = 0;
    const showLines = (from, to = from) => {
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
    };
    // The explanation as Markdown; "Lines 12–40" (in any language) scrolls the code there and marks those lines.
    const render = (text, streaming) => {
      // Kept at the bottom while it grows, unless the reader has scrolled up.
      const follow = panel.scrollHeight - panel.scrollTop - panel.clientHeight < 40;
      panel.className = streaming ? "explanation streaming" : "explanation";
      panel.innerHTML = md(text);
      for (const b of panel.querySelectorAll("strong")) {
        const n = /(\d+)(?:\s*[–—-]\s*(\d+))?/.exec(b.textContent);
        if (!n) continue;
        const go = () => showLines(+n[1], +(n[2] || n[1]));
        b.classList.add("lines");
        b.setAttribute("role", "button");
        b.tabIndex = 0;
        b.addEventListener("click", go);
        b.addEventListener("keydown", (e) => e.key === "Enter" && (e.stopPropagation(), go()));
      }
      if (streaming && follow) panel.scrollTop = panel.scrollHeight;
    };
    const ask = async () => {
      panel.className = "explanation thinking";
      panel.textContent = L("source.explaining");
      // The text so far arrives as it is written; drawn at most every 50 ms, and never after the answer.
      const stream = crypto.randomUUID();
      let latest = null;
      let timer = 0;
      let finished = false;
      const stop = await listen("explain://text", (e) => {
        if (finished || e.payload?.id !== stream || !card.isConnected) return;
        latest = e.payload.text;
        timer ||= setTimeout(() => {
          timer = 0;
          if (!finished && latest) render(latest, true);
        }, 50);
      });
      try {
        const text = await call("explain_current_app", { task: t.id, language: window.i18n.lang(), stream });
        finished = true;
        if (card.isConnected) render(text, false);
      } catch (e) {
        finished = true;
        if (!card.isConnected) return;
        asked = null;
        panel.className = "explanation failed";
        panel.textContent = errText(e);
      } finally {
        stop();
      }
    };
    const setOpen = (open) => {
      card.classList.toggle("explaining", open);
      panel.hidden = !open;
      explain.setAttribute("aria-pressed", String(open));
      explain.textContent = L(open ? "source.hide_explanation" : "source.explain");
    };
    explain.hidden = !canUseModel();
    setOpen(false);
    explain.addEventListener("click", () => {
      const open = panel.hidden;
      setOpen(open);
      if (open && !asked) asked = ask();
    });

    const done = card.querySelector(".done");
    done.addEventListener("click", () => close());
    done.focus();
    const inCode = () => editable && pre.contains(document.activeElement);
    const inFind = () => document.activeElement === q;
    const inReplace = () => document.activeElement === r;
    return {
      // In the code Enter starts a new line, and Escape with unsaved edits leaves the code (or the replace
      // box) for Save rather than closing on them; a second Escape closes. In the find box Enter finds the
      // next match and Escape clears the search first; in the replace box Enter replaces.
      onEnter: () => (inFind() ? (clearTimeout(typing), find(1)) : inReplace() ? replaceOne() : inCode() ? insert("\n") : close()),
      onEscape: () => {
        if (inFind() && q.value) {
          clearTimeout(typing);
          q.value = "";
          tell(finder.search(""));
        } else if ((inCode() || inReplace()) && dirty) save.focus();
        else close();
      },
    };
  });
}
