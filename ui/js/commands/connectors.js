// /connectors: the list, plugin approval cards and each connector's settings form.

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { esc } from "../core/util.js";
import { passwordField, wireEyes } from "../core/dom.js";
import { showOverlay } from "../overlays.js";
import { sqlServerForm } from "./connector-sqlserver.js";

// Lucide refresh-cw and folder-open, the heading's two icon buttons.
const RELOAD_ICON = `<svg data-sf="arrow.clockwise" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/></svg>`;
const FOLDER_ICON = `<svg data-sf="folder" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"/></svg>`;

/** /connectors: services the assistant and its apps can use (email, ...). */
export async function cmdConnectors() {
  // Where the user's plugins go, shown once so nobody has to hunt for it (a build without the command shows no path).
  let [list, problems, folder] = await Promise.all([
    call("get_connectors"),
    call("get_connector_problems"),
    call("connectors_folder", { open: false }).catch(() => ""),
  ]);
  const stateOf = (c) =>
    c.plugin && !c.plugin.approved
      ? [L(c.plugin.changed ? "conn.state.changed" : "conn.state.needs_approval"), "warn"]
      : !c.configured ? [L("conn.state.not_set_up"), ""] : !c.enabled ? [L("conn.state.off"), ""] : c.ready ? [L("conn.state.ready"), "ok"] : [L("conn.state.incomplete"), "warn"];
  const origin = (c) =>
    c.plugin ? ` <span class="desc">· ${L(c.plugin.source === "machine" ? "conn.origin.machine" : "conn.origin.user")}${c.plugin.publisher ? `, ${esc(c.plugin.publisher)}` : ""}</span>` : "";
  // A connector plugin that starts a program is an MCP server; the rest are Tinker's own and plugins that call a web service.
  const isMcp = (c) => !!c.plugin?.command;
  const row = (c) => {
    const [label, cls] = stateOf(c);
    const pending = c.plugin && !c.plugin.approved;
    return `<li><span><strong>${esc(c.name)}</strong> <span class="conn-state ${cls}">${label}</span>${origin(c)}<br><span class="desc">${esc(c.description)}</span></span>
      <span class="conn-btns">${c.configured && !pending ? `<button type="button" class="ghost" data-toggle="${esc(c.id)}">${L(c.enabled ? "conn.turn_off" : "conn.turn_on")}</button>` : ""}
      ${pending
        ? `<button type="button" class="ghost" data-review="${esc(c.id)}">${L("conn.review")}</button>`
        : `<button type="button" class="ghost" data-conf="${esc(c.id)}">${L(c.configured ? "common.edit" : "conn.set_up")}</button>`}</span></li>`;
  };
  const column = (title, items, none) =>
    `<div class="set-col"><div class="set-group"><h3>${L(title)}</h3>
      <ul class="host-list conn-list">${items.length ? items.map(row).join("") : `<li class="empty">${L(none)}</li>`}</ul></div></div>`;
  for (;;) {
    const pick = await showOverlay("settings", (card, close) => {
      card.classList.add("conn-wide");
      const render = () => {
        card.innerHTML = `<div><h2>${L("conn.heading")}</h2></div>
          <p class="desc">${L("conn.desc")}</p>
          ${folder ? `<p class="desc conn-where">${L("conn.folder.where")} <code>${esc(folder)}</code></p>` : ""}
          <div class="set-cols">
            ${column("conn.col.tinker", list.filter((c) => !isMcp(c)), "conn.col.tinker_none")}
            ${column("conn.col.mcp", list.filter(isMcp), "conn.col.mcp_none")}
          </div>
          ${problems.length ? `<p class="desc">${L("conn.problems")}</p>
            <ul class="host-list conn-list">${problems.map((p) => `<li><span class="desc"><code>${esc(p.path)}</code><br>${esc(p.error)}</span></li>`).join("")}</ul>` : ""}
          <div class="actions"><span class="icon-btns" style="margin-right:auto">
              <button type="button" class="icon-btn" id="cn-rescan" aria-label="${esc(L("conn.rescan"))}" data-tip="${esc(L("conn.rescan.title"))}">${RELOAD_ICON}</button>
              <button type="button" class="icon-btn" id="cn-folder" aria-label="${esc(L("conn.folder"))}" data-tip="${esc(L("conn.folder.title"))}">${FOLDER_ICON}</button>
            </span><button type="button" class="primary" id="cn-close">${L("common.done")}</button></div>`;
        card.querySelectorAll("[data-review]").forEach((b) => b.addEventListener("click", () => close("review:" + b.dataset.review)));
        card.querySelector("#cn-rescan").addEventListener("click", async () => {
          try {
            list = await call("rescan_connectors");
            problems = await call("get_connector_problems"); // after the rescan: it sets the problems
            flash(L("conn.rescanned", { n: list.filter((c) => c.plugin).length }));
          } catch (e) {
            flash(errText(e), true);
          }
          render();
          card.querySelector("#cn-rescan").focus(); // render() puts the focus on Done; keep it on the button just used
        });
        card.querySelector("#cn-folder").addEventListener("click", () =>
          call("connectors_folder", { open: true }).catch((e) => flash(errText(e), true)));
        card.querySelectorAll("[data-toggle]").forEach((b) =>
          b.addEventListener("click", async () => {
            const c = list.find((x) => x.id === b.dataset.toggle);
            try {
              list = await call("set_connector_enabled", { id: c.id, enabled: !c.enabled });
            } catch (e) {
              flash(errText(e), true);
            }
            render();
          }));
        card.querySelectorAll("[data-conf]").forEach((b) => b.addEventListener("click", () => close(b.dataset.conf)));
        card.querySelector("#cn-close").addEventListener("click", () => close(null));
        card.querySelector("#cn-close").focus();
      };
      render();
      return { onEnter: () => close(null) };
    });
    if (!pick) return;
    if (pick.startsWith("review:")) {
      const updated = await pluginCard(list.find((c) => c.id === pick.slice(7)));
      if (updated) list = updated;
      continue;
    }
    const updated = await connectorForm(list.find((c) => c.id === pick));
    if (updated) list = updated;
  }
}

/** Approval card of a connector plugin: what it can reach and do, before it may be set up. */
function pluginCard(c) {
  const p = c.plugin;
  const access = { read: L("conn.access.read"), change: L("conn.access.change"), send: L("conn.access.send") };
  return showOverlay("connector", (card, close) => {
    card.className = "wide-form";
    card.innerHTML = `<div><h2>${esc(c.name)}</h2><p class="sub">${esc(c.description)}</p></div>
      <p class="desc">${p.changed ? `<strong>${L("conn.plugin.changed")}</strong> ` : ""}${L("conn.plugin.added_by", { publisher: p.publisher ? esc(p.publisher) : L("conn.plugin.someone") })} ${L(p.source === "machine" ? "conn.plugin.machine" : "conn.plugin.user")}</p>
      ${p.command
        ? `<p><strong>${L("conn.plugin.runs")}</strong><br><code>${esc(p.command)}</code></p>
      <p><strong>${L("conn.plugin.tools")}</strong> ${L("conn.plugin.tools_later")}</p>`
        : `<p><strong>${L("conn.plugin.contact")}</strong><br>${p.hosts.map((h) => `<code>${esc(h)}</code>`).join(", ")}</p>
      <p><strong>${L("conn.plugin.tools")}</strong> ${L("conn.plugin.tools_note")}</p>`}
      <ul class="host-list conn-list">${c.tools.map((t) => `<li><span><strong>${esc(t.title)}</strong> <span class="desc">${esc(t.name)}</span></span><span class="conn-state ${t.access === "read" ? "" : "warn"}">${access[t.access]}</span></li>`).join("")}</ul>
      <p><strong>${L("conn.plugin.asks")}</strong><br>${c.fields.map((f) => esc(f.label) + (f.kind === "password" ? ` (${L("conn.plugin.encrypted")})` : "")).join(", ") || L("conn.plugin.none")}</p>
      <details><summary>${L("conn.plugin.tells")}</summary><p class="desc">${esc(p.guide)}</p></details>
      <p class="desc">${p.version ? `${L("conn.plugin.version", { version: esc(p.version) })} ` : ""}${L("conn.plugin.file")} <code>${esc(p.path)}</code><br>${L("conn.plugin.fingerprint")} <code>${esc(p.hash.slice(0, 16))}</code></p>
      <p class="note" id="pc-msg" aria-live="polite"></p>
      <div class="actions"><button type="button" id="pc-cancel">${L("conn.plugin.not_now")}</button><button type="button" class="primary" id="pc-ok">${L("conn.plugin.approve")}</button></div>`;
    card.querySelector("#pc-cancel").addEventListener("click", () => close(null));
    card.querySelector("#pc-ok").addEventListener("click", async () => {
      try {
        close(await call("approve_connector_plugin", { id: c.id, hash: p.hash }));
      } catch (e) {
        const m = card.querySelector("#pc-msg");
        m.textContent = errText(e);
        m.className = "err";
      }
    });
    card.querySelector("#pc-cancel").focus();
    return { onEscape: () => close(null) };
  });
}

// Lucide database, the icon of each row in the SQLite connector's list.
const DB_ICON = `<svg data-sf="cylinder.split.1x2" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><ellipse cx="12" cy="5" rx="9" ry="3"/><path d="M3 5v14a9 3 0 0 0 18 0V5"/><path d="M3 12a9 3 0 0 0 18 0"/></svg>`;

/** One field of a connector form, as declared (`prefix` keeps the ids of two forms apart). */
export function fieldHtml(f, prefix = "cf") {
  const id = `${prefix}-${f.key}`;
  const help = f.help ? `<span class="desc">${esc(f.help)}</span>` : "";
  if (f.kind === "bool") {
    const on = (f.value || f.default) === "true";
    return `<label class="toggle"><input type="checkbox" id="${id}" ${on ? "checked" : ""}><span><strong>${esc(f.label)}</strong>${help}</span></label>`;
  }
  let control;
  if (f.kind === "select") {
    const cur = f.value || f.default;
    control = `<select id="${id}" class="text">${f.options.map((o) => `<option value="${esc(o)}" ${o === cur ? "selected" : ""}>${esc(o)}</option>`).join("")}</select>`;
  } else if (f.kind === "password") {
    const ph = f.unreadable ? L("conn.pw.unreadable") : f.has_value ? L("conn.pw.saved") : f.placeholder;
    control = passwordField(`<input id="${id}" class="text" type="password" autocomplete="new-password" spellcheck="false" placeholder="${esc(ph)}">`);
  } else {
    control = `<input id="${id}" class="text" type="${f.kind === "number" ? "number" : "text"}" spellcheck="false" autocomplete="off"
      value="${esc(f.value || f.default)}" placeholder="${esc(f.placeholder)}">`;
  }
  return `<label>${esc(f.label)}${f.required ? " *" : ""}${control}${help}</label>`;
}

/** The settings form of one connector, built from the fields it declares. */
function connectorForm(c) {
  // SQL Server has a form of its own: a table of connections and one edit space.
  if (c.id === "sqlserver") return sqlServerForm(c);
  return showOverlay("connector", (card, close) => {
    let latest = null; // connector list after the last successful save
    // SQLite: its `paths` field (files separated by semicolons) is shown as a list of databases.
    const dbMode = c.id === "sqlite";
    const listed = new Set(dbMode ? ["paths"] : []);
    let dbs = dbMode
      ? (c.fields.find((f) => f.key === "paths")?.value || "").split(";").map((p) => p.trim()).filter(Boolean)
      : [];
    const dbName = (p) => p.split(/[\\/]/).pop() || p;
    let confirming = -1; // the row whose Delete is waiting for a yes
    const dbHtml = () => `<div class="db-section">
        <div class="db-head"><strong>${L("conn.db.heading")}</strong><span class="db-count">${dbs.length}</span></div>
        <ul class="host-list db-list">${dbs.length
          ? dbs.map((p, i) => {
              const name = dbName(p);
              if (i === confirming) {
                return `<li class="db-confirm" role="alert"><span class="db-icon">${DB_ICON}</span>
                  <span class="db-item">${esc(L("conn.db.delete_confirm", { name }))}</span>
                  <span class="db-confirm-btns"><button type="button" class="ghost" data-db-keep>${L("common.cancel")}</button>
                    <button type="button" class="ghost danger" data-db-yes="${i}">${L("common.delete")}</button></span></li>`;
              }
              const dir = p.slice(0, p.length - name.length).replace(/([^:\\/])[\\/]$/, "$1");
              return `<li><span class="db-icon">${DB_ICON}</span>
                <span class="db-item"><strong>${esc(name)}</strong>
                  ${dir ? `<span class="desc">${esc(dir)}</span>` : ""}</span>
                <button type="button" class="ghost" data-db-del="${i}" aria-label="${esc(L("conn.db.delete", { name }))}" data-tip="${esc(L("conn.db.delete.title"))}">${L("common.delete")}</button></li>`;
            }).join("")
          : `<li class="empty">${L("conn.db.none")}</li>`}</ul>
        <div class="db-add">
          <input id="cf-db-new" class="text" type="text" spellcheck="false" autocomplete="off" placeholder="~/data/app.db">
          <button type="button" id="cf-db-browse">${L("conn.db.browse")}</button>
          <button type="button" id="cf-db-add">${L("conn.db.add")}</button>
        </div>
        <span class="desc">${L("conn.db.note")}</span>
      </div>`;
    card.className = dbMode ? "wide-form db-form" : "wide-form";
    card.innerHTML = `<div><h2>${esc(c.name)}</h2><p class="sub">${esc(c.description)}</p></div>
      <div class="conn-fields">${dbMode ? dbHtml() : ""}${c.fields.filter((f) => !listed.has(f.key)).map((f) => fieldHtml(f)).join("")}</div>
      <p class="note" id="cf-msg" aria-live="polite"></p>
      <div class="actions">
        ${c.configured ? '<button type="button" class="ghost danger" id="cf-remove" style="margin-right:auto">' + L("conn.remove") + '</button>' : ""}
        <button type="button" id="cf-cancel">${L("common.cancel")}</button>
        <button type="button" id="cf-test">${L("conn.save_test")}</button>
        <button type="button" class="primary" id="cf-save">${L("common.save")}</button>
      </div>`;
    wireEyes(card);
    const msg = card.querySelector("#cf-msg");
    const buttons = [...card.querySelectorAll(".actions button")];
    const say = (text, cls = "") => {
      msg.textContent = text;
      msg.className = cls === "err" ? "err" : cls === "ok" ? "note conn-ok" : "note";
    };
    const values = () =>
      Object.fromEntries(c.fields.map((f) => {
        if (f.key === "paths" && dbMode) return [f.key, dbs.join("; ")];
        const el = card.querySelector(`#cf-${f.key}`);
        return [f.key, f.kind === "bool" ? String(el.checked) : f.kind === "password" ? el.value : el.value.trim()];
      }));
    const save = async () => {
      // A path typed in the add box but not added yet is saved too.
      const typed = card.querySelector("#cf-db-new")?.value.trim();
      if (typed && !dbs.some((d) => d.toLowerCase() === typed.toLowerCase())) dbs.push(typed);
      latest = await call("save_connector", { id: c.id, values: values(), enabled: c.configured ? c.enabled : true });
    };
    const busy = (on) => buttons.forEach((b) => (b.disabled = on));
    card.querySelector("#cf-save").addEventListener("click", async () => {
      busy(true);
      try {
        await save();
        close(latest);
      } catch (e) {
        say(errText(e), "err");
        busy(false);
      }
    });
    card.querySelector("#cf-test").addEventListener("click", async () => {
      busy(true);
      say(L("conn.saving"));
      try {
        await save();
        say(await call("test_connector", { id: c.id }), "ok");
      } catch (e) {
        say(errText(e), "err");
      }
      busy(false);
    });
    card.querySelector("#cf-cancel").addEventListener("click", () => close(latest));
    card.querySelector("#cf-remove")?.addEventListener("click", async () => {
      if (!(await confirm(L("conn.remove_confirm", { name: c.name })))) return;
      try {
        close(await call("clear_connector", { id: c.id }));
      } catch (e) {
        say(errText(e), "err");
      }
    });
    // Switching the security mode moves a standard port along with it
    // (465 for ssl, 587 for starttls; 993 and 143 for IMAP).
    const standard = { smtp: { ssl: "465", starttls: "587" }, imap: { ssl: "993", starttls: "143" } };
    for (const proto of ["smtp", "imap"]) {
      const sec = card.querySelector(`#cf-${proto}_security`);
      const port = card.querySelector(`#cf-${proto}_port`);
      sec?.addEventListener("change", () => {
        const std = Object.values(standard[proto]);
        if (port && standard[proto][sec.value] && (!port.value || std.includes(port.value))) {
          port.value = standard[proto][sec.value];
        }
      });
    }
    // The database list: Delete takes a file off the list (the file itself stays), Add/Browse put one on it.
    const redraw = (focus) => {
      card.querySelector(".db-section").outerHTML = dbHtml();
      wireDbs();
      card.querySelector(focus)?.focus();
    };
    const cancelDelete = () => {
      const i = confirming;
      confirming = -1;
      redraw(`[data-db-del="${i}"]`);
    };
    const wireDbs = () => {
      const section = card.querySelector(".db-section");
      const input = section.querySelector("#cf-db-new");
      const add = (raw) => {
        const p = raw.trim();
        if (!p) return;
        if (dbs.some((d) => d.toLowerCase() === p.toLowerCase())) {
          say(L("conn.db.already"), "err");
          return;
        }
        dbs.push(p);
        say("");
        redraw("#cf-db-new");
      };
      // Delete asks in the row itself: the row turns into "Delete x? Cancel / Delete".
      section.querySelectorAll("[data-db-del]").forEach((b) =>
        b.addEventListener("click", () => {
          confirming = Number(b.dataset.dbDel);
          say("");
          redraw("[data-db-keep]");
        }));
      section.querySelector("[data-db-keep]")?.addEventListener("click", cancelDelete);
      section.querySelector("[data-db-yes]")?.addEventListener("click", () => {
        const i = confirming;
        dbs.splice(i, 1);
        confirming = -1;
        redraw(dbs.length ? `[data-db-del="${Math.min(i, dbs.length - 1)}"]` : "#cf-db-new");
      });
      section.querySelector("#cf-db-add").addEventListener("click", () => add(input.value));
      input.addEventListener("keydown", (e) => {
        if (e.key !== "Enter") return;
        e.preventDefault();
        e.stopPropagation(); // Enter adds the file, it does not submit the form
        add(input.value);
      });
      section.querySelector("#cf-db-browse").addEventListener("click", async () => {
        try {
          const picked = await call("pick_database_file");
          if (picked) add(picked);
        } catch (e) {
          say(errText(e), "err");
        }
      });
    };
    if (dbMode) wireDbs();
    card.querySelector(".conn-fields input, .conn-fields select")?.focus();
    // Escape first takes back a Delete that is waiting for a yes, then closes the form.
    return { onEscape: () => (confirming >= 0 ? cancelDelete() : close(latest)) };
  });
}
