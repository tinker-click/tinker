// Model > Test… (/prompt-test, administrators): one request under a system prompt sent whole and composed by the
// prompt clarifier, side by side (src-tauri/src/commands/prompt_test.rs). The report takes the stage like /stats.

import { call, status } from "../core/api.js";
import { L } from "../core/i18n.js";
import { esc } from "../core/util.js";
import { showOverlay } from "../overlays.js";
import { clearStage, flash } from "../stage/layout.js";
import { front } from "../stage/tasks.js";
import { closeBrowser } from "../stage/browser.js";
import { startTurn } from "../agent.js";
import { refreshStatus } from "../status.js";
import { sg } from "../composer/suggest.js";

/** Whether the two prompts go to the model at the same time, as last chosen on this computer (at the same time at first). */
const PARALLEL_KEY = "ptest.parallel";
const parallelChosen = () => {
  try {
    return localStorage.getItem(PARALLEL_KEY) !== "0";
  } catch {
    return true;
  }
};

export async function cmdPromptTest() {
  const { prompts } = await call("list_system_prompts");
  const picked = await showOverlay("prompt-test", (card, close) => {
    card.className = "wide-form prompt-test";
    const options = prompts
      .map((p) => `<option value="${esc(p.id)}"${p.default ? " selected" : ""}>${esc(p.name)}</option>`)
      .join("");
    card.innerHTML = `<div><h2>${esc(L("ptest.heading"))}</h2><p class="sub">${esc(L("ptest.desc"))}</p></div>
      <div class="conn-fields">
        <label>${esc(L("ptest.prompt"))}<select class="pt-prompt">${options}</select></label>
        <label>${esc(L("ptest.request"))}<textarea class="pt-text" rows="3" spellcheck="false" placeholder="${esc(L("ptest.placeholder"))}"></textarea>
          <span class="note">${esc(L("ptest.history"))}</span></label>
        <label class="toggle"><input type="checkbox" class="pt-parallel"${parallelChosen() ? " checked" : ""}>
          <span><strong>${esc(L("ptest.parallel"))}</strong><span class="desc">${esc(L("ptest.parallel.desc"))}</span></span></label>
      </div>
      <p class="err" aria-live="polite"></p>
      <div class="actions">
        <button type="button" class="pt-cancel">${L("common.cancel")}</button>
        <button type="button" class="primary pt-run">${esc(L("ptest.run"))}</button>
      </div>`;
    const box = card.querySelector(".pt-text");
    const err = card.querySelector(".err");
    // ↑ and ↓ go through the earlier requests, as in the message box: -1 is what was typed.
    let hist = -1;
    let draft = "";
    box.addEventListener("keydown", (e) => {
      if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
      const before = box.value.slice(0, box.selectionStart);
      const after = box.value.slice(box.selectionEnd);
      if ((e.key === "ArrowUp" && before.includes("\n")) || (e.key === "ArrowDown" && after.includes("\n"))) return;
      const next = hist + (e.key === "ArrowUp" ? 1 : -1);
      if (next < -1 || next >= sg.prompts.length) return;
      e.preventDefault();
      if (hist === -1) draft = box.value;
      hist = next;
      box.value = hist === -1 ? draft : sg.prompts[hist];
      box.setSelectionRange(box.value.length, box.value.length);
    });
    box.addEventListener("input", () => {
      hist = -1;
      err.textContent = "";
    });
    const run = () => {
      const text = box.value.trim();
      if (!text) {
        err.textContent = L("ptest.empty");
        return box.focus();
      }
      const parallel = card.querySelector(".pt-parallel").checked;
      try {
        localStorage.setItem(PARALLEL_KEY, parallel ? "1" : "0");
      } catch {}
      close({ prompt: card.querySelector(".pt-prompt").value, text, parallel });
    };
    card.querySelector(".pt-cancel").addEventListener("click", () => close(null));
    card.querySelector(".pt-run").addEventListener("click", run);
    box.focus();
    return { onEnter: run };
  });
  if (!picked) return;
  // As /stats: a fresh stage, and a report that is not an app (never saved, nothing to publish).
  const t = front;
  if (t.busy) return flash(L("msg.still_working"), true);
  await refreshStatus();
  if (!status.ready) return flash(L("msg.connect_first"), true);
  closeBrowser(t);
  await call("new_conversation", { task: t.id });
  clearStage(t);
  t.fresh = true;
  await startTurn(t, picked.text, { stats: true, promptTest: { prompt: picked.prompt, parallel: picked.parallel } });
}
