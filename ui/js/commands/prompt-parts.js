// Editing a system prompt (opened from /prompt-select-system). A prompt is never edited as a whole:
// it is put together on every request from its parts, in order. Each part is a block as it is, a
// block with your own text, or text of your own. Move, edit, add or remove parts, or bring an edited
// block back to the built-in one, then save. Blocks used as they are follow the built-in ones when
// the app updates (see core/src/blocks.rs). The prompt as sent is shown read-only. Markers such as
// <now/> are filled in on every request (core/src/markers.rs); a part of your own lists them.

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { esc } from "../core/util.js";
import { flash } from "../stage/layout.js";
import { showOverlay } from "../overlays.js";

const kchars = (n) => (n / 1000).toFixed(1) + "k";

/** The heading a part starts with: { title, level }, or none for text before any heading. */
function heading(text) {
  const m = /^(#{1,6})[ \t]+(.*)$/m.exec(text);
  return m && m.index === 0 ? { title: m[2].trim(), level: m[1].length } : { title: null, level: 0 };
}

export async function editParts(id) {
  let pp = await call("get_prompt_parts", { id });
  await showOverlay("parts", (card, close) => {
    card.classList.add("wide");
    const blockText = (b) => pp.blocks.find((x) => x.id === b)?.text ?? "";
    // The parts being edited: { block, text }; a block's part is edited when its text is not the block's.
    let parts = pp.parts.map((p) => ({ block: p.block, text: p.text }));
    let dirty = false;
    // The part open in the editor (its index), or none for the list.
    let open = null;

    const edited = (p) => p.block != null && p.text !== blockText(p.block);
    const label = (title) => title ?? L("parts.intro");
    const composed = () => parts.map((p) => p.text).join("");
    const change = (next) => {
      parts = next;
      dirty = true;
      render();
    };

    const save = async () => {
      try {
        // A block used as it is is saved as the block alone, so it keeps following the built-in one.
        const out = parts.map((p) => (p.block != null && !edited(p) ? { block: p.block } : { block: p.block ?? undefined, text: p.text }));
        pp = await call("set_prompt_parts", { id: pp.id, parts: out });
        close(null);
        flash(L("system.saved"));
      } catch (e) {
        showErr(e);
      }
    };
    const cancel = async () => {
      if (open != null) return ((open = null), render());
      if (!dirty || (await confirm(L("system.discard")))) close(null);
    };
    const showErr = (e) => {
      const err = card.querySelector(".err");
      err.textContent = errText(e);
      err.hidden = false;
    };

    const render = () => (open == null ? renderList() : renderPart(open));

    /** The parts, the blocks to add, and the prompt as sent. */
    const renderList = () => {
      card.innerHTML = `<div><h2></h2><p class="sub">${L("parts.sub")}</p></div>
        <div class="actions parts-add">
          <select class="text block" aria-label="${esc(L("parts.block"))}"></select>
          <button type="button" class="add">${L("parts.add")}</button>
          <button type="button" class="new">${L("parts.new")}</button>
        </div>
        <ul class="lib-list part-list"></ul>
        <details class="env"><summary>${L("parts.preview")} · <span class="size"></span></summary>
          <pre class="detail"></pre>
          <div class="actions"><button type="button" class="copy">${L("common.copy")}</button></div>
        </details>
        <p class="err" hidden></p>
        <div class="actions">
          <button type="button" class="cancel">${L("common.cancel")}</button>
          <button type="button" class="primary save">${L("common.save")}</button>
        </div>`;
      const total = composed().length;
      card.querySelector("h2").textContent = `${L("system.heading")} · ${pp.name}${pp.default ? ` (${L("prompts.default")})` : ""}`;
      card.querySelector("h2").title = L("system.chars", { n: total.toLocaleString(window.i18n.lang()) });
      const list = card.querySelector(".part-list");
      list.replaceChildren(
        ...parts.map((p, i) => {
          const { title, level } = heading(p.text);
          const li = document.createElement("li");
          li.innerHTML = `<span class="body"><span class="t"></span><span class="p"></span></span>
            <button type="button" class="open up" aria-label="${esc(L("parts.up"))}" title="${esc(L("parts.up"))}">↑</button>
            <button type="button" class="open down" aria-label="${esc(L("parts.down"))}" title="${esc(L("parts.down"))}">↓</button>
            <button type="button" class="open edit">${L("parts.edit")}</button>
            ${edited(p) ? `<button type="button" class="open reset">${L("parts.reset")}</button>` : ""}
            <button type="button" class="del">${L("parts.remove")}</button>`;
          li.style.paddingLeft = `${Math.max(0, level - 1) * 16 + 10}px`;
          li.querySelector(".t").textContent = label(title);
          li.querySelector(".p").textContent = [
            p.block ?? L("parts.own"),
            edited(p) ? L("parts.edited") : "",
            kchars(p.text.length) + " " + L("patterns.chars"),
          ].filter(Boolean).join(" · ");
          const up = li.querySelector(".up");
          const down = li.querySelector(".down");
          up.disabled = i === 0;
          down.disabled = i === parts.length - 1;
          const swap = (j) => {
            const next = parts.slice();
            [next[i], next[j]] = [next[j], next[i]];
            change(next);
          };
          up.addEventListener("click", () => swap(i - 1));
          down.addEventListener("click", () => swap(i + 1));
          li.querySelector(".edit").addEventListener("click", () => ((open = i), render()));
          li.querySelector(".reset")?.addEventListener("click", () =>
            change(parts.map((x, j) => (j === i ? { block: x.block, text: blockText(x.block) } : x))));
          li.querySelector(".del").addEventListener("click", () => change(parts.filter((_, j) => j !== i)));
          return li;
        }),
      );

      // Blocks the prompt does not have yet come first.
      const pick = card.querySelector(".block");
      const used = new Set(parts.map((p) => p.block));
      const option = (b) => {
        const o = document.createElement("option");
        o.value = b.id;
        o.textContent = `${label(b.title)} · ${b.id}${b.used_by.length ? ` (${b.used_by.join(", ")})` : ""}`;
        return o;
      };
      pick.replaceChildren(
        ...pp.blocks.filter((b) => !used.has(b.id)).map(option),
        ...pp.blocks.filter((b) => used.has(b.id)).map(option),
      );
      card.querySelector(".add").addEventListener("click", () => {
        if (!pick.value) return;
        change([...parts, { block: pick.value, text: blockText(pick.value) }]);
        list.lastElementChild?.scrollIntoView({ block: "nearest" });
      });
      // Text of your own starts as an empty section, opened in the editor.
      card.querySelector(".new").addEventListener("click", () => {
        parts = [...parts, { block: null, text: `# ${L("parts.new_title")}\n\n` }];
        dirty = true;
        open = parts.length - 1;
        render();
      });

      const preview = `${composed().trimEnd()}\n\n${pp.environment}`;
      card.querySelector(".env pre").textContent = preview;
      // Tokens are estimated (about 4 characters each): counting them exactly needs the provider.
      const size = card.querySelector(".env .size");
      const n = (x) => x.toLocaleString(window.i18n.lang());
      size.textContent = L("parts.size", { chars: n(preview.length), tokens: n(Math.round(preview.length / 4)) });
      size.title = L("parts.tokens_note");
      const copy = card.querySelector(".copy");
      copy.addEventListener("click", async () => {
        try {
          await navigator.clipboard.writeText(preview);
          copy.textContent = L("common.copied");
        } catch {
          copy.textContent = L("common.copy_failed");
        }
      });
      card.querySelector(".cancel").addEventListener("click", cancel);
      card.querySelector(".save").addEventListener("click", save);
      card.querySelector(".save").focus();
    };

    /** The markers a part may hold, each with what it stands for and its value now (or that each
     *  request sets it); clicking one types it where the cursor is in `box`. */
    const markerList = (box) => {
      const list = document.createElement("details");
      list.className = "env markers";
      list.open = true;
      list.innerHTML = `<summary>${L("markers.heading")}</summary><p>${L("markers.sub")}</p><ul></ul>`;
      list.querySelector("ul").replaceChildren(
        ...pp.markers.map(({ name, value }) => {
          const tag = `<${name}/>`;
          const li = document.createElement("li");
          li.innerHTML = `<button type="button"></button><span><span class="d"></span> <span class="v"></span></span>`;
          li.querySelector("button").textContent = tag;
          li.querySelector("button").title = L("markers.insert");
          li.querySelector(".d").textContent = L(`markers.${name}`);
          li.querySelector(".v").textContent = value != null ? L("markers.value", { value }) : L("markers.per_request");
          li.querySelector("button").addEventListener("click", () => {
            box.setRangeText(tag, box.selectionStart, box.selectionEnd, "end");
            box.dispatchEvent(new Event("input"));
            box.focus();
          });
          return li;
        }),
      );
      return list;
    };

    /** One part's text. Done keeps it in the list (saved with the prompt); Cancel leaves it as it was.
     *  Text of your own also lists the markers it may hold. */
    const renderPart = (i) => {
      const p = parts[i];
      card.innerHTML = `<div><h2></h2><p class="sub"></p></div>
        <textarea class="prompt-edit" spellcheck="false" aria-label="${esc(L("parts.edit"))}"></textarea>
        <p class="err" hidden></p>
        <div class="actions">
          ${p.block != null ? `<button type="button" class="reset">${L("parts.reset")}</button>` : ""}
          <button type="button" class="cancel">${L("common.cancel")}</button>
          <button type="button" class="primary done">${L("parts.done")}</button>
        </div>`;
      const box = card.querySelector(".prompt-edit");
      const sub = card.querySelector(".sub");
      const reset = card.querySelector(".reset");
      box.value = p.text;
      if (p.block == null && pp.markers?.length) {
        box.classList.add("short");
        box.after(markerList(box));
      }
      const refresh = () => {
        card.querySelector("h2").textContent = L("parts.editing", { title: label(heading(box.value).title) });
        sub.textContent = [
          p.block ?? L("parts.own"),
          p.block != null && box.value !== blockText(p.block) ? L("parts.edited") : "",
          L("system.chars", { n: box.value.length.toLocaleString(window.i18n.lang()) }),
        ].filter(Boolean).join(" · ");
        if (reset) reset.disabled = box.value === blockText(p.block);
      };
      const done = () => {
        if (box.value !== p.text) {
          parts = parts.map((x, j) => (j === i ? { block: x.block, text: box.value } : x));
          dirty = true;
        }
        open = null;
        render();
      };
      box.addEventListener("input", refresh);
      box.addEventListener("keydown", (e) => {
        if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") (e.preventDefault(), done());
      });
      reset?.addEventListener("click", () => {
        box.value = blockText(p.block);
        refresh();
        box.focus();
      });
      card.querySelector(".cancel").addEventListener("click", cancel);
      card.querySelector(".done").addEventListener("click", done);
      refresh();
      box.focus();
      box.setSelectionRange(box.value.length, box.value.length);
    };

    render();
    // No onEnter: Enter types a newline in a part, or clicks the focused button.
    return { onEscape: cancel };
  });
}
