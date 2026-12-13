// /settings, /mode, /go-online, /go-offline, /auto-fix, /coach, /debug, /effort and /prompt-select-system.

import { call, canUseModel, setStatus, status } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { esc } from "../core/util.js";
import { multitask, setMultitask } from "../stage/tasks.js";
import { MAX_AUTO_FIXES } from "../widgets/autofix.js";
import { picker, showOverlay } from "../overlays.js";
import { applyLanguage, refreshStatus } from "../status.js";
import { editParts } from "./prompt-parts.js";
import { watchInbox } from "../inbox-watch.js";

export async function cmdMode(arg) {
  await refreshStatus();
  const a = arg.trim().toLowerCase();
  let on = a.startsWith("multi") || a === "on" ? true : a.startsWith("single") || a === "off" ? false : null;
  if (a && on === null) return flash(L("mode.usage"), true);
  if (on === null) {
    const v = await picker({
      heading: L("mode.heading"),
      currentValue: multitask() ? "multi" : "single",
      items: [
        { value: "single", label: L("mode.single"), detail: L("mode.single.detail") },
        { value: "multi", label: L("mode.multi"), detail: L("mode.multi.detail") },
      ],
    });
    if (!v) return;
    on = v === "multi";
  }
  if (on === multitask()) return flash(L(on ? "mode.already_multi" : "mode.already_single"));
  if (await setMultitask(on)) {
    flash(L(on ? "mode.multi_on" : "mode.single_on"));
  }
}

export const DEFAULT_SERVER_URL = "https://app.tinker.click";
/** The library is on a server other than the official one: a node of the person's own. */
export const onOwnNode = () => status?.storage === "api" && String(status.storage_location ?? "").replace(/\/+$/, "") !== DEFAULT_SERVER_URL;
/** What Tinker does with personal data (the tinker.click site's /privacy/ page). */
export const PRIVACY_NOTICE_URL = "https://tinker.click/privacy/";

/** /go-online (library on this computer only): the library moves to the server it was on before (or
 *  the default one) and the app starts again, signed out, so the person can sign in or create an account. */
export async function cmdGoOnline() {
  await refreshStatus();
  if (status.storage === "api") return flash(L("goonline.already"));
  if (!(await confirmRestart("goonline"))) return;
  try {
    await call("set_app_mode", { mode: "web", url: status.api_url || DEFAULT_SERVER_URL });
  } catch (e) {
    flash(errText(e), true);
  }
}

/** /go-offline (library on a server only): the library moves to this computer and the app starts again. */
export async function cmdGoOffline() {
  await refreshStatus();
  if (status.storage !== "api") return flash(L("gooffline.already"));
  if (!(await confirmRestart("gooffline"))) return;
  try {
    await call("set_app_mode", { mode: "local", url: "" });
  } catch (e) {
    flash(errText(e), true);
  }
}

/** Ask before /go-online or /go-offline restarts the app. Cancel is the default: Enter and Esc never confirm. */
function confirmRestart(prefix) {
  return showOverlay("confirm", (card, close) => {
    card.innerHTML = `<div class="clear-warning" role="alertdialog" aria-labelledby="warn-title">
        <div class="warn-icon" aria-hidden="true">⚠</div>
        <h2 id="warn-title"></h2><p class="sub"></p></div>
      <div class="actions"><button type="button" class="primary" id="warn-cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="danger" id="warn-yes"></button></div>`;
    card.querySelector("#warn-title").textContent = L(prefix + ".confirm.title");
    card.querySelector(".sub").textContent = L(prefix + ".confirm.body");
    card.querySelector("#warn-yes").textContent = L("restart.confirm.yes");
    card.querySelector("#warn-cancel").addEventListener("click", () => close(false));
    card.querySelector("#warn-yes").addEventListener("click", () => close(true));
    card.querySelector("#warn-cancel").focus();
    return { onEnter: () => close(false), onEscape: () => close(false) };
  }).then((v) => v === true);
}

export async function cmdAutoFix(arg) {
  await refreshStatus();
  const a = arg.trim().toLowerCase();
  const on = a === "on" ? true : a === "off" ? false : a ? null : !status.auto_fix;
  if (on === null) return flash(L("autofix.usage"), true);
  setStatus(await call("set_auto_fix", { enabled: on }));
  flash(on ? L("autofix.on", { max: MAX_AUTO_FIXES }) : L("autofix.off"));
}

/** /coach: the ✎ suggestion with questions for a short first request (see composer/coach.js). */
export async function cmdCoach(arg) {
  await refreshStatus();
  const a = arg.trim().toLowerCase();
  const on = a === "on" ? true : a === "off" ? false : a ? null : !status.coach;
  if (on === null) return flash(L("coach.usage"), true);
  setStatus(await call("set_coach", { enabled: on }));
  flash(L(on ? "coach.on" : "coach.off"));
}

export async function cmdDebug() {
  await call("open_debug");
}

export async function cmdEffort(arg) {
  await refreshStatus();
  const levels = ["low", "medium", "high", "xhigh", "max"];
  const value =
    arg ||
    (await picker({
      heading: L("effort.heading"),
      sub: L("effort.sub"),
      currentValue: status.effort,
      items: levels.map((l) => ({ value: l, label: L("effort." + l) })),
    }));
  if (!value) return;
  setStatus(await call("set_effort", { effort: value }));
  flash(L("effort.set", { value: L("effort." + value) === "effort." + value ? value : L("effort." + value) }));
}

/**
 * /prompt-select-system: the prompt library. Pick the default (sent with every
 * request), add a prompt, edit one (its parts: the prompt is put together
 * from them), copy, rename or delete one. Editing closes the list and brings it back afterwards.
 */
export async function cmdPromptSelect() {
  let lib = await call("list_system_prompts");
  for (;;) {
    const action = await showOverlay("system", (card, close) => {
      card.classList.add("prompt-lib");
      card.innerHTML = `<div><h2>${L("prompts.heading")}</h2><p class="sub">${L("prompts.sub")}</p></div>
        <ul class="lib-list prompt-list"></ul>
        <p class="err" hidden></p>
        <div class="actions">
          <button type="button" class="new-prompt">${L("prompts.new")}</button>
          <button type="button" class="primary done">${L("common.done")}</button>
        </div>`;
      const list = card.querySelector(".prompt-list");
      const err = card.querySelector(".err");
      const run = async (cmd, args) => {
        try {
          lib = await call(cmd, args);
          err.hidden = true;
          render();
        } catch (e) {
          err.textContent = errText(e);
          err.hidden = false;
        }
      };
      // Automatic: the prompt clarifier composes each request's prompt from the parts and tools it
      // needs. It sits first in the list, and while it is on no prompt below is the default.
      const autoRow = () => {
        const li = document.createElement("li");
        li.className = "auto-prompt";
        li.innerHTML = `<span class="body"><span class="t"></span><span class="p"></span></span>
          <button type="button" class="open use">${L(lib.auto ? "prompts.is_default" : "prompts.use")}</button>`;
        li.querySelector(".t").textContent = L("prompts.auto") + (lib.auto ? ` · ${L("prompts.default")}` : "");
        li.querySelector(".p").textContent = L("prompts.auto.desc");
        const use = li.querySelector(".use");
        use.disabled = lib.auto;
        use.addEventListener("click", () => run("set_prompt_mode", { auto: true }));
        return li;
      };
      // With the automatic prompt only: show the parts it picked for each request, to change them first.
      const reviewRow = () => {
        const li = document.createElement("li");
        li.className = "review-parts";
        li.innerHTML = `<input type="checkbox" role="switch" class="switch"${lib.review_parts ? " checked" : ""}>
          <span class="body"><span class="t"></span><span class="p"></span></span>`;
        li.querySelector(".t").textContent = L("psys.review");
        li.querySelector(".p").textContent = L("psys.review.desc");
        const sw = li.querySelector(".switch");
        sw.setAttribute("aria-label", L("psys.review"));
        sw.addEventListener("change", () => run("set_prompt_parts_review", { review: sw.checked }));
        return li;
      };
      const render = () => {
        list.replaceChildren(
          autoRow(),
          ...(lib.auto ? [reviewRow()] : []),
          ...lib.prompts.map((p) => {
            const isDefault = p.default && !lib.auto;
            const li = document.createElement("li");
            li.innerHTML = `<span class="body"><span class="t"></span><span class="p"></span></span>
              <button type="button" class="open use">${L(isDefault ? "prompts.is_default" : "prompts.use")}</button>
              <button type="button" class="open edit">${L("prompts.edit")}</button>
              <button type="button" class="open copy">${L("prompts.copy")}</button>
              ${p.builtin ? "" : `<button type="button" class="open rename">${L("prompts.rename")}</button>
              <button type="button" class="del">${L("common.delete")}</button>`}`;
            li.querySelector(".t").textContent = p.name + (isDefault ? ` · ${L("prompts.default")}` : "");
            li.querySelector(".p").textContent = [
              L(p.builtin ? (p.edited ? "prompts.builtin_edited" : "prompts.builtin") : "prompts.own"),
              L("system.chars", { n: p.chars.toLocaleString(window.i18n.lang()) }),
            ].join(" · ");
            const use = li.querySelector(".use");
            use.disabled = isDefault;
            // Picking a prompt leaves the automatic mode.
            use.addEventListener("click", async () => {
              if (lib.auto) await run("set_prompt_mode", { auto: false });
              if (!lib.auto) run("set_default_system_prompt", { id: p.id });
            });
            li.querySelector(".edit").addEventListener("click", () => close({ edit: p.id }));
            li.querySelector(".copy").addEventListener("click", () =>
              askName(li, L("prompts.copy_of", { name: p.name }), (name) => run("copy_system_prompt", { id: p.id, name })));
            li.querySelector(".rename")?.addEventListener("click", () =>
              askName(li, p.name, (name) => name !== p.name && run("rename_system_prompt", { id: p.id, name })));
            const del = li.querySelector(".del");
            del?.addEventListener("click", () => {
              if (!del.classList.contains("armed")) {
                del.classList.add("armed");
                del.textContent = L("common.confirm");
                return;
              }
              run("delete_system_prompt", { id: p.id });
            });
            return li;
          }),
        );
      };
      /** Turn a row into a name field; Enter calls `done` with the name, Esc puts the list back. */
      const askName = (li, initial, done) => {
        li.innerHTML = `<input class="text" type="text" spellcheck="false" aria-label="${esc(L("prompts.name"))}">
          <button type="button" class="open ok">${L("common.save")}</button>
          <button type="button" class="open no">${L("common.cancel")}</button>`;
        const input = li.querySelector("input");
        input.value = initial;
        const ok = () => (input.value.trim() ? done(input.value.trim()) : render());
        li.querySelector(".ok").addEventListener("click", ok);
        li.querySelector(".no").addEventListener("click", render);
        input.addEventListener("keydown", (e) => {
          if (e.key === "Enter") (e.preventDefault(), ok());
        });
        input.focus();
        input.select();
      };
      // A new prompt: name it in a row at the top, then it opens in its editor to pick its parts.
      card.querySelector(".new-prompt").addEventListener("click", () => {
        render();
        const li = document.createElement("li");
        list.prepend(li);
        list.scrollTop = 0;
        askName(li, L("prompts.new_name"), async (name) => {
          try {
            const made = await call("create_system_prompt", { name });
            close({ edit: made.created });
          } catch (e) {
            err.textContent = errText(e);
            err.hidden = false;
          }
        });
      });
      render();
      card.querySelector(".done").addEventListener("click", () => close(null));
      card.querySelector(".done").focus();
      // No onEnter: Enter clicks the focused button. Esc in a name field puts the list back.
      return { onEscape: () => (list.querySelector("input") ? render() : close(null)) };
    });
    if (action?.edit) await editParts(action.edit);
    else return;
    lib = await call("list_system_prompts");
  }
}

export async function cmdSettings() {
  await refreshStatus();
  let s = await call("get_settings");
  let prompts = await call("list_system_prompts");
  let runAtStartup = await call("get_run_at_startup").catch(() => false);
  await showOverlay("settings", (card, close) => {
    card.classList.add("settings");
    const render = () => {
      card.innerHTML = `<div><h2>${L("settings.heading")}</h2></div>
        <div class="set-cols"><div class="set-col">
        <section class="set-group"><h3>${L("settings.group.general")}</h3><div class="set-box">
          <div class="setting-row"><span><strong>${L("settings.language")}</strong>
            <span class="desc">${L("settings.language.desc")}</span></span>
            <select id="opt-lang"><option value="">${L("settings.language.auto")}</option>${window.i18n.languages().sort((a, b) => a.name.localeCompare(b.name)).map((l) =>
              `<option value="${l.code}">${esc(l.name)}</option>`).join("")}</select>
          </div>
          <div class="setting-row"><span><strong>${L("settings.appearance")}</strong>
            <span class="desc">${L("settings.appearance.desc")}</span></span>
            <select id="opt-mode">${window.tkThemes.modes().map((m) =>
              `<option value="${m}">${L("settings.mode." + m)}</option>`).join("")}</select>
          </div>
          <div class="setting-row"><span><strong>${L("settings.motion")}</strong>
            <span class="desc">${L("settings.motion.desc")}</span></span>
            <select id="opt-motion">${window.tkThemes.motions().map((m) =>
              `<option value="${m}">${L("settings.motion." + m)}</option>`).join("")}</select>
          </div>
          <label class="toggle"><input type="checkbox" id="opt-startup">
            <span><strong>${L("settings.startup")}</strong>
            <span class="desc">${L("settings.startup.desc")}</span></span>
          </label>
          <div class="setting-row"><span><strong>${L("settings.columns")}</strong>
            <span class="desc">${L("settings.columns.desc")}</span></span>
            <input type="number" id="opt-cols" min="1" max="20" step="1">
          </div>
          <div class="setting-row"${status.storage === "api" && !status.offline ? "" : " hidden"}><span><strong>${L("settings.inbox_check")}</strong>
            <span class="desc">${L("settings.inbox_check.desc")}</span></span>
            <input type="number" id="opt-inbox-check" min="3" max="1440" step="1">
          </div>
        </div></section>
        </div><div class="set-col">
        <section class="set-group" id="opt-assistant"><h3>${L("settings.group.assistant")}</h3><div class="set-box">
          <label class="toggle"><input type="checkbox" id="opt-citations">
            <span><strong>${L("settings.citations")}</strong>
            <span class="desc">${L("settings.citations.desc")}</span></span>
          </label>
          <label class="toggle"><input type="checkbox" id="opt-coach-ask">
            <span><strong>${L("settings.coach_ask")}</strong>
            <span class="desc">${L("settings.coach_ask.desc")}</span></span>
          </label>
          <label class="toggle"><input type="checkbox" id="opt-coach-clarifier">
            <span><strong>${L("settings.coach_clarifier")}</strong>
            <span class="desc">${L("settings.coach_clarifier.desc")}</span></span>
          </label>
          <label class="toggle"><input type="checkbox" id="opt-stub-images">
            <span><strong>${L("settings.stub_images")}</strong>
            <span class="desc">${L("settings.stub_images.desc")}</span></span>
          </label>
          <div class="setting-row"><span><strong>${L("settings.web_image_kb")}</strong>
            <span class="desc">${L("settings.web_image_kb.desc")}</span></span>
            <input type="number" id="opt-web-image-kb" min="10" max="150" step="5">
          </div>
        </div></section>
        </div></div>
        <div class="actions"><button type="button" class="primary" id="opt-close">${L("common.done")}</button></div>`;
      const modeSel = card.querySelector("#opt-mode");
      modeSel.value = window.tkThemes.mode();
      modeSel.addEventListener("change", () => window.tkThemes.setMode(modeSel.value));
      const motionSel = card.querySelector("#opt-motion");
      motionSel.value = window.tkThemes.motion();
      motionSel.addEventListener("change", () => window.tkThemes.setMotion(motionSel.value));
      const langSel = card.querySelector("#opt-lang");
      langSel.value = status.language || "";
      langSel.addEventListener("change", async () => {
        try {
          setStatus(await call("set_language", { language: langSel.value || null }));
          applyLanguage();
          s = await call("get_settings");
        } catch (e) {
          flash(e, true);
        }
        render(); // the card is rebuilt in the new language
      });
      // Run at startup: kept by the system (the login items), not in Tinker's settings.
      const startup = card.querySelector("#opt-startup");
      startup.checked = runAtStartup;
      startup.addEventListener("change", async () => {
        try {
          runAtStartup = await call("set_run_at_startup", { enabled: startup.checked });
        } catch (e) {
          flash(e, true);
        }
        startup.checked = runAtStartup;
      });
      // Always add citations: makes Scholar the default prompt, or Compact when off (see /prompt-select-system).
      const citations = card.querySelector("#opt-citations");
      const scholarIsDefault = () => prompts.prompts.some((p) => p.default && p.id === "scholar");
      citations.checked = scholarIsDefault();
      citations.addEventListener("change", async () => {
        try {
          prompts = await call("set_default_system_prompt", { id: citations.checked ? "scholar" : "compact" });
        } catch (e) {
          flash(e, true);
        }
        citations.checked = scholarIsDefault();
      });
      // The coach asks before sending (buttons above the box) instead of suggesting while typing (composer/coach.js).
      const coachAsk = card.querySelector("#opt-coach-ask");
      coachAsk.checked = !!status.coach_ask;
      coachAsk.addEventListener("change", async () => {
        try {
          setStatus(await call("set_coach_ask", { enabled: coachAsk.checked }));
        } catch (e) {
          flash(e, true);
          coachAsk.checked = !!status.coach_ask;
        }
      });
      // The coach asks the prompt clarifier which questions fit (src-tauri commands/coach.rs); off by default.
      const coachClarifier = card.querySelector("#opt-coach-clarifier");
      coachClarifier.checked = !!status.coach_clarifier;
      coachClarifier.addEventListener("change", async () => {
        try {
          setStatus(await call("set_coach_clarifier", { enabled: coachClarifier.checked }));
        } catch (e) {
          flash(e, true);
          coachClarifier.checked = !!status.coach_clarifier;
        }
      });
      // Pictures in an app's code go to the model as placeholders (core llm/stubs.rs).
      const stubImages = card.querySelector("#opt-stub-images");
      stubImages.checked = !!status.stub_app_images;
      stubImages.addEventListener("change", async () => {
        try {
          setStatus(await call("set_stub_app_images", { enabled: stubImages.checked }));
        } catch (e) {
          flash(e, true);
          stubImages.checked = !!status.stub_app_images;
        }
      });
      // Largest web picture in the model's context, in KB: 10 to 150 (the backend holds to that too).
      const webImage = card.querySelector("#opt-web-image-kb");
      webImage.value = status.web_image_kb;
      webImage.addEventListener("change", async () => {
        const n = Math.min(150, Math.max(10, Math.round(Number(webImage.value)) || status.web_image_kb));
        try {
          setStatus(await call("set_web_image_kb", { kb: n }));
        } catch (e) {
          flash(e, true);
        }
        webImage.value = status.web_image_kb;
      });
      const cols = card.querySelector("#opt-cols");
      cols.value = s.window_columns;
      cols.addEventListener("change", async () => {
        const n = Math.min(20, Math.max(1, Math.round(Number(cols.value)) || s.window_columns));
        s = await call("set_window_columns", { columns: n });
        cols.value = s.window_columns;
      });
      // Minutes between inbox checks: never fewer than 3 (the backend holds to that too).
      const inboxCheck = card.querySelector("#opt-inbox-check");
      inboxCheck.value = status.inbox_check_minutes;
      inboxCheck.addEventListener("change", async () => {
        const n = Math.min(1440, Math.max(3, Math.round(Number(inboxCheck.value)) || status.inbox_check_minutes));
        try {
          setStatus(await call("set_inbox_check_minutes", { minutes: n }));
          watchInbox();
        } catch (e) {
          flash(e, true);
        }
        inboxCheck.value = status.inbox_check_minutes;
      });
      card.querySelector("#opt-close").addEventListener("click", () => close(null));
      // A guest has no model: citations and the coach are about asking it.
      if (!canUseModel()) card.querySelector("#opt-assistant").hidden = true;
      langSel.focus();
    };
    render();
    return {
      onEnter: () => close(null),
      onEscape: () => close(null),
    };
  });
}
