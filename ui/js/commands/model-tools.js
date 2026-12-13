// /model-tools: the tools the model can call, grouped by what they work on (see docs/Model-Tools.md).

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { esc } from "../core/util.js";
import { current, showOverlay } from "../overlays.js";
import { flash } from "../stage/layout.js";
import { taskLabel, tasks } from "../stage/tasks.js";

/** The tools that show an app: every request is offered one of them, never both (the prompt clarifier picks). */
const SHOW_APP = ["render_ui", "render_openui"];

/** Each group's tools. A row with several names is the same tool for each SQL connector. */
const GROUPS = [
  // The two tools that show an app, first: each request gets exactly one of them.
  ["show", SHOW_APP],
  // Offered only when a request was given fewer tools than it could have: the model asks for more.
  ["asking", ["request_tools", "find_tools"]],
  ["interface", ["split_ui", "read_window", "create_theme", "create_design_system", "get_design_system", "set_citations"]],
  ["export", ["export_pdf", "export_png", "create_presentation"]],
  ["computer", ["read_file", "write_file", "list_dir"]],
  ["folders", ["list_folders", "folder_list", "folder_search", "folder_read", "folder_write", "folder_delete"]],
  ["vfiles", ["vfile_save", "vfile_list", "vfile_info", "vfile_read", "vfile_open", "vfile_export", "vfile_delete"]],
  ["databases", ["database_exists", "convert_datafile_to_db"]],
  ["web", ["http_request", "open_url", "run_command"]],
  ["apps", ["apps_list", "apps_get", "apps_versions", "apps_diff", "apps_open", "apps_save", "apps_create", "apps_restore"]],
  ["email", ["email_list_folders", "email_list_messages", "email_search", "email_read_message", "email_mark", "email_send"]],
  ["sql", ["schema", "query", "execute"].map((verb) => ["sqlite", "postgres", "sqlserver"].map((db) => `${db}_${verb}`))],
];

/** Tools off by default and shown with a warning: the group switch can turn them off but never on. */
const DANGEROUS = new Set(["run_command"]);

/**
 * A single list, group by group, with a switch in front of each tool and one on each group that turns
 * all of its tools on or off (half-way when only some are on). Every change is saved at once: a tool
 * that is off is not offered to the model, and the system prompt leaves out its sections.
 */
export async function cmdModelTools() {
  let state = await call("get_model_tools");
  const row = (names) => {
    const all = [names].flat();
    const codes = all.map((n) => `<code>${esc(n)}</code>`).join("<br>");
    const on = !all.every((n) => state.off.includes(n));
    const locked = all.includes(state.always_on) ? " disabled" : "";
    const danger = DANGEROUS.has(all[0]);
    const warning = danger ? `<span class="desc danger">${esc(L("mtools." + all[0] + ".warning"))}</span>` : "";
    return `<li><input type="checkbox" role="switch" class="switch${danger ? " solo" : ""}"${on ? " checked" : ""}${locked}
      data-tools="${esc(all.join(" "))}" aria-label="${esc(all.join(", "))}">
      <span><span class="names">${codes}</span><span class="desc">${esc(L("mtools." + all[0]))}</span>${warning}</span></li>`;
  };
  // Tools this build cannot run (the Mac App Store's: no shell commands) are not listed.
  const unavailable = new Set(state.unavailable || []);
  const groups = GROUPS.map(([id, all]) => [id, all.filter((t) => ![t].flat().some((n) => unavailable.has(n)))])
    .filter(([, tools]) => tools.length).map(([id, tools]) => {
    const title = esc(L("mtools.g." + id));
    return `<section><h3><input type="checkbox" role="switch" class="switch group" checked aria-label="${title}">${title}</h3>
      <ul>${tools.map(row).join("")}</ul></section>`;
  }).join("");
  await showOverlay("model-tools", (card, close) => {
    card.className = "model-tools-card";
    const review = `<section class="review"><ul><li><input type="checkbox" role="switch" class="switch"${state.review ? " checked" : ""}
      aria-label="${esc(L("mtools.review"))}"><span><span class="names">${esc(L("mtools.review"))}</span>
      <span class="desc">${esc(L("mtools.review.desc"))}</span></span></li></ul></section>`;
    card.innerHTML = `<h2></h2><div class="model-tools"><p class="desc note">${esc(L("mtools.prompt_note"))}</p>${review}${groups}
      <p class="desc note">${esc(L("mtools.connectors_note"))}</p></div>
      <div class="actions"><button type="button" class="primary">${L("common.close")}</button></div>`;
    card.querySelector("h2").textContent = L("mtools.heading");
    const reviewSwitch = card.querySelector(".review .switch");
    reviewSwitch.addEventListener("change", async () => {
      try {
        state = await call("set_model_tools_review", { review: reviewSwitch.checked });
      } catch (e) {
        flash(errText(e), true);
      }
      reviewSwitch.checked = !!state.review;
    });
    const all = [...card.querySelectorAll(".model-tools section:not(.review) li .switch")];
    // Tools this screen does not list (plugin connectors) keep their state.
    const listed = new Set(all.flatMap((t) => t.dataset.tools.split(" ")));
    const save = async () => {
      const off = state.off.filter((n) => !listed.has(n));
      for (const t of all) if (!t.checked) off.push(...t.dataset.tools.split(" "));
      try {
        state = await call("set_model_tools", { off });
      } catch (e) {
        flash(errText(e), true);
      }
    };
    for (const section of card.querySelectorAll(".model-tools section:not(.review)")) {
      const group = section.querySelector(".switch.group");
      // A dangerous tool is left out of the group's state, and turning the group on leaves it as it is.
      const tools = [...section.querySelectorAll("li .switch:not(.solo)")];
      const solo = [...section.querySelectorAll("li .switch.solo")];
      const sync = () => {
        const on = tools.filter((t) => t.checked).length;
        group.checked = on === tools.length;
        group.indeterminate = on > 0 && on < tools.length;
      };
      sync();
      group.addEventListener("change", () => {
        tools.forEach((t) => (t.checked = t.disabled || group.checked));
        if (!group.checked) solo.forEach((t) => (t.checked = false));
        sync();
      });
      section.addEventListener("change", (e) => {
        if (e.target !== group) sync();
        save();
      });
    }
    const btn = card.querySelector(".actions button");
    btn.addEventListener("click", () => close(null));
    btn.focus();
    return { onEnter: () => close(null) };
  });
}

/** The review cards waiting or open: request id → task id. */
const reviews = new Map();

/** A tool's description, or nothing for a tool this screen has no words for (a plugin connector's). */
const describe = (name) => {
  const text = L("mtools." + name);
  return text === "mtools." + name ? "" : text;
};

/**
 * What the prompt clarifier said of a tool or a part, for the review cards: its chance that the request needs it, when
 * it was asked, and what was decided ("Clarifier: 82% · Needed"); nothing when the backend sent nothing.
 */
const saidText = (said) => {
  if (!said) return "";
  const key = "said." + said.note;
  const note = L(key) === key ? "" : L(key);
  if (said.p == null) return note;
  const p = `${L("said.clarifier")}: ${Math.round(said.p * 100)}%`;
  return note ? `${p} · ${note}` : p;
};

/** The line under a review row with what the prompt clarifier said, or nothing. */
const saidLine = (said) => {
  const text = saidText(said);
  return text ? `<span class="desc said">${esc(text)}</span>` : "";
};

/**
 * With the review toggle on, after a request: the tools the prompt clarifier picked (on) above the ones it left out
 * (off), each with its switch and what the clarifier said of it. Continue (Enter, Escape or a click outside) asks the model with the tools that are on;
 * Stop ends the request. Only this request changes: the switches of /model-tools stay as they are.
 */
export async function showToolReview(t, { id, task, selected = [], unselected = [], said = {} }) {
  // The tools that show an app come first, together: exactly one of them is on, so turning one on turns the other off.
  const shows = SHOW_APP.filter((n) => selected.includes(n) || unselected.includes(n));
  const shown = shows.find((n) => selected.includes(n)) ?? shows[0];
  selected = selected.filter((n) => !SHOW_APP.includes(n));
  unselected = unselected.filter((n) => !SHOW_APP.includes(n));
  const row = (name, on) => `<li><input type="checkbox" role="switch" class="switch"${on ? " checked" : ""}
    data-tool="${esc(name)}" aria-label="${esc(name)}">
    <span><span class="names"><code>${esc(name)}</code></span>${describe(name) ? `<span class="desc">${esc(describe(name))}</span>` : ""}${saidLine(said[name])}</span></li>`;
  const list = (names, on) =>
    names.length ? `<ul>${names.map((n) => row(n, on)).join("")}</ul>` : `<p class="desc note">${esc(L("mtools.review.none"))}</p>`;
  let picked = shown ? [shown, ...selected] : selected;
  const result = await showOverlay(
    "tool-review",
    (card, close) => {
      card.className = "model-tools-card";
      card.innerHTML = `<div><span class="pill"></span><h2></h2></div>
        <div class="model-tools"><p class="desc note">${esc(L("mtools.review.note"))}</p>
        ${shows.length ? `<section class="shows"><h3>${esc(L("mtools.review.shows"))}</h3><ul>${shows.map((n) => row(n, n === shown)).join("")}</ul></section>` : ""}
        <section><h3>${esc(L("mtools.review.selected"))}</h3>${list(selected, true)}</section>
        <section><h3>${esc(L("mtools.review.unselected"))}</h3>${list(unselected, false)}</section></div>
        <div class="actions"><button type="button" data-a="stop">${esc(L("mtools.review.stop"))}</button>
        <button type="button" class="primary" data-a="go">${esc(L("mtools.review.go"))}<kbd>${L("help.k.enter")}</kbd></button></div>`;
      card.querySelector("h2").textContent = L("mtools.review.heading");
      const pill = card.querySelector(".pill");
      const owner = tasks.get(task);
      pill.textContent = owner && tasks.size > 1 ? taskLabel(owner) : "";
      pill.hidden = !pill.textContent;
      const switches = [...card.querySelectorAll(".switch")];
      const read = () => (picked = switches.filter((s) => s.checked).map((s) => s.dataset.tool));
      const pair = [...card.querySelectorAll(".shows .switch")];
      for (const s of pair) {
        s.addEventListener("change", () => {
          const other = pair.find((o) => o !== s);
          // Never both and never neither: the other one takes the opposite state (with no other, this one stays on).
          if (other) other.checked = !s.checked;
          else s.checked = true;
        });
      }
      card.querySelector(".model-tools").addEventListener("change", read);
      card.querySelector('[data-a="go"]').addEventListener("click", () => close("go"));
      card.querySelector('[data-a="stop"]').addEventListener("click", () => close("stop"));
      card.querySelector('[data-a="go"]').focus();
      return { onEnter: () => close("go"), onEscape: () => close("go") };
    },
    { id, skip: () => !reviews.has(id) }
  );
  if (!reviews.delete(id)) return; // the request stopped while the card was up, or before it showed
  if (result === "stop") call("cancel", { task }).catch(() => {});
  else call("resolve_tool_review", { id, on: picked }).catch((e) => flash(errText(e), true, t));
}

/**
 * With the /prompt-select-system review on (automatic prompt only), after a request: the parts of the prompt the
 * prompt clarifier picked (on) above the ones it left out (off), each with its switch and what the clarifier said of
 * it; a part inside another is named after it. Continue (Enter, Escape or a click outside) sends the parts that are on; Stop ends the request. Only this
 * request changes.
 */
export async function showPartReview(t, { id, task, parts = [] }) {
  // Each part's name with the parts around it ("Games › Scores"), from the levels of the headings before it.
  const path = [];
  const named = parts.map((p) => {
    while (path.length && path[path.length - 1].level >= p.level) path.pop();
    const name = [...path.map((o) => o.title), p.title].join(" › ");
    path.push(p);
    return { ...p, name };
  });
  const row = (p) => `<li><input type="checkbox" role="switch" class="switch"${p.selected ? " checked" : ""}
    data-index="${p.index}" aria-label="${esc(p.name)}"><span><span class="names">${esc(p.name)}</span>${saidLine(p.said)}</span></li>`;
  const list = (items) =>
    items.length ? `<ul>${items.map(row).join("")}</ul>` : `<p class="desc note">${esc(L("mtools.review.none"))}</p>`;
  let picked = named.filter((p) => p.selected).map((p) => p.index);
  const result = await showOverlay(
    "part-review",
    (card, close) => {
      card.className = "model-tools-card";
      card.innerHTML = `<div><span class="pill"></span><h2></h2></div>
        <div class="model-tools"><p class="desc note">${esc(L("psys.review.note"))}</p>
        <section><h3>${esc(L("mtools.review.selected"))}</h3>${list(named.filter((p) => p.selected))}</section>
        <section><h3>${esc(L("mtools.review.unselected"))}</h3>${list(named.filter((p) => !p.selected))}</section></div>
        <div class="actions"><button type="button" data-a="stop">${esc(L("mtools.review.stop"))}</button>
        <button type="button" class="primary" data-a="go">${esc(L("mtools.review.go"))}<kbd>${L("help.k.enter")}</kbd></button></div>`;
      card.querySelector("h2").textContent = L("psys.review.heading");
      const pill = card.querySelector(".pill");
      const owner = tasks.get(task);
      pill.textContent = owner && tasks.size > 1 ? taskLabel(owner) : "";
      pill.hidden = !pill.textContent;
      const switches = [...card.querySelectorAll(".switch")];
      card.querySelector(".model-tools").addEventListener("change", () => {
        picked = switches.filter((s) => s.checked).map((s) => Number(s.dataset.index));
      });
      card.querySelector('[data-a="go"]').addEventListener("click", () => close("go"));
      card.querySelector('[data-a="stop"]').addEventListener("click", () => close("stop"));
      card.querySelector('[data-a="go"]').focus();
      return { onEnter: () => close("go"), onEscape: () => close("go") };
    },
    { id, skip: () => !reviews.has(id) }
  );
  if (!reviews.delete(id)) return; // the request stopped while the card was up, or before it showed
  if (result === "stop") call("cancel", { task }).catch(() => {});
  else call("resolve_part_review", { id, on: picked }).catch((e) => flash(errText(e), true, t));
}

/** Note the review before its card is queued, so a request that stops first never shows it. */
export function expectToolReview(p) {
  reviews.set(p.id, p.task);
}

/** The request stopped (Stop, an error): its review card goes. */
export function closeToolReview(t) {
  for (const [id, task] of reviews) {
    if (task !== t.id) continue;
    reviews.delete(id);
    if (["tool-review", "part-review"].includes(current?.kind) && current.id === id) current.close(null);
  }
}
