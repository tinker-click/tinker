// The SQL Server connector's settings form: a table of its connections and, beside it, one edit
// space for the connection being edited, with its own Test, Save and Cancel. Each change is saved
// on its own (one connection, or a removal), so the card only has Close. Each connection has its
// own sign-in and its own privacy (what the AI model sees of its data).
//
// How the rows are stored (see core/src/connectors/sqlserver.rs): the first row is the main
// connection, in the connector's own fields; the others are `connections` (a JSON list, no
// passwords; their privacy is in each one), whose passwords are sealed in `connection_passwords`
// (a JSON object by connection id).

import { call } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { esc } from "../core/util.js";
import { wireEyes } from "../core/dom.js";
import { showOverlay } from "../overlays.js";
import { fieldHtml } from "./connectors.js";

// Each connection's settings, its privacy among them (what the AI model sees of its data).
const PRIVACY_KEYS = ["privacy", "privacy_protect", "privacy_allow"];
const CONN_KEYS = ["name", "host", "port", "database", "auth", "user", "password", "encryption", "trust_certificate", ...PRIVACY_KEYS];
const STORED_KEYS = new Set([...CONN_KEYS, "connections", "connection_passwords"]);

// Lucide pencil, plug-zap and trash-2: the table's row buttons (on macOS, SF Symbols).
const svg = (d, sf) => `<svg data-sf="${sf}" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${d}</svg>`;
const ICON = {
  edit: svg('<path d="M21.17 6.81a1 1 0 0 0-3.99-3.99L3.84 16.17a2 2 0 0 0-.5.83l-1.32 4.35a.5.5 0 0 0 .62.62l4.35-1.32a2 2 0 0 0 .83-.5z"/><path d="m15 5 4 4"/>', "pencil"),
  test: svg('<path d="M6.3 20.3a2.4 2.4 0 0 0 3.4 0L12 18l-6-6-2.3 2.3a2.4 2.4 0 0 0 0 3.4Z"/><path d="m2 22 3-3"/><path d="M7.5 13.5 10 11"/><path d="M10.5 16.5 13 14"/><path d="m18 3-4 4h6l-4 4"/>', "powerplug"),
  remove: svg('<path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/><line x1="10" x2="10" y1="11" y2="17"/><line x1="14" x2="14" y1="11" y2="17"/>', "trash"),
};

const connName = (x) => String(x.name || x.database || "").trim();
const newId = () => (crypto.randomUUID?.() || String(Date.now() + Math.random())).replace(/[^a-z0-9]/gi, "").slice(0, 8);
const blank = () => ({ id: newId(), auth: "sql", encryption: "on", trust_certificate: false, privacy: "off", pw: "", has: false });
const same = (a, b) => CONN_KEYS.every((k) => k === "password" || String(a[k] ?? "") === String(b[k] ?? ""));

export function sqlServerForm(c) {
  return showOverlay("connector", (card, close) => {
    let latest = null; // the connector list after the last change that was saved
    const fieldOf = (k) => c.fields.find((f) => f.key === k);

    // The saved connections. Each row: its settings, and `has` (a password is stored for it).
    let rows = [];
    // The other connections' passwords are one sealed value: when this computer can't open it,
    // a new password for one of them starts it again (the others are then to be entered again).
    let othersUnreadable = false;
    {
      // `unreadable`: a password is stored for it that this computer can't open (it was
      // sealed on another computer, with that computer's vault key).
      const mainField = fieldOf("password");
      const main = { id: "main", has: !!mainField?.has_value, unreadable: !!mainField?.unreadable };
      for (const k of CONN_KEYS) {
        if (k === "password") continue;
        const f = fieldOf(k);
        if (!f) continue; // a field this version of the connector does not have
        const v = f.value || f.default;
        if (k === "trust_certificate") main[k] = v === "true";
        else if (v !== "") main[k] = v;
      }
      if (c.configured && (main.host || main.database)) rows.push(main);
      let others = [];
      try {
        others = JSON.parse(fieldOf("connections")?.value || "[]");
      } catch {
        others = [];
      }
      const stored = !!fieldOf("connection_passwords")?.has_value;
      othersUnreadable = !!fieldOf("connection_passwords")?.unreadable;
      for (const x of Array.isArray(others) ? others : []) {
        rows.push({ ...x, id: String(x.id || x.name || x.database || newId()), has: stored, unreadable: othersUnreadable });
      }
    }

    // The edit space: a copy of row `sel` (or, when `sel` is rows.length, a new connection) with
    // `pw`, a password typed for it.
    let sel = 0;
    let draft = rows.length ? { ...rows[0], pw: "" } : blank();
    let removing = -1; // the row whose Remove is waiting for a yes
    const tested = {}; // row id -> { busy } or { ok, text } of its last test
    const isNew = () => sel >= rows.length;
    // The edit space holds something not saved: a typed field of a new connection, or any change.
    const dirty = () =>
      isNew() ? ["name", "host", "port", "database", "user"].some((k) => draft[k]) || !!draft.pw : !same(draft, rows[sel]) || !!draft.pw;

    // One row per connection: its name, with server and database under it; its status; and
    // Edit, Test and Remove. A row waiting for a yes on Remove asks across the whole row.
    const tableHtml = () => {
      const list = isNew() ? [...rows, null] : rows;
      return `<div class="db-section conn-section">
        <div class="db-head"><strong>${L("conn.sql.heading")}</strong><span class="db-count">${rows.length}</span></div>
        <table class="conn-table">
          <colgroup><col><col class="c-status"><col class="c-btns"></colgroup>
          <thead><tr><th>${L("conn.sql.col.name")}</th><th>${L("conn.sql.col.status")}</th><th><span class="sr-only">${L("conn.sql.col.actions")}</span></th></tr></thead>
          <tbody>${list.length ? list.map((x, i) => rowHtml(x, i)).join("") : `<tr><td colspan="3" class="empty">${L("conn.sql.none")}</td></tr>`}</tbody>
        </table>
        <div class="db-add"><button type="button" class="tbl-btn add" id="cx-add">${L("conn.sql.add")}</button></div>
      </div>`;
    };
    const details = (x) => {
      const server = `${x.host || ""}${x.port && String(x.port) !== "1433" ? "," + x.port : ""}`;
      const user = x.auth === "windows" ? L("conn.sql.windows") : x.user || "";
      return [server, x.database, user].filter(Boolean).join(" · ");
    };
    const rowHtml = (x, i) => {
      if (!x) {
        return `<tr class="selected new"><td colspan="3"><div class="conn-cell">
          <span class="conn-title"><strong>${esc(connName(draft) || L("conn.sql.unnamed"))}</strong><span class="conn-tag">${L("conn.sql.not_saved")}</span></span>
          <span class="conn-sub">${esc(details(draft))}</span></div></td></tr>`;
      }
      const name = connName(x) || L("conn.sql.unnamed");
      if (i === removing) {
        return `<tr class="conn-confirm" role="alert"><td colspan="3"><div class="conn-ask">
          <span>${esc(L("conn.sql.remove_confirm", { name }))}</span>
          <span class="conn-btns"><button type="button" class="tbl-btn" data-conn-keep>${L("common.cancel")}</button>
            <button type="button" class="tbl-btn danger-fill" data-conn-yes="${i}">${ICON.remove}${L("conn.remove")}</button></span></div></td></tr>`;
      }
      const t = tested[x.id];
      const status = !t ? `<span class="conn-badge">${L("conn.sql.untested")}</span>`
        : t.busy ? `<span class="conn-badge busy">${L("conn.sql.testing")}</span>`
        : `<span class="conn-badge ${t.ok ? "ok" : "err"}" data-tip="${esc(t.text)}">${t.ok ? L("conn.sql.ok") : L("conn.sql.failed")}</span>`;
      const sub = details(x);
      return `<tr class="${i === sel ? "selected" : ""}" data-row="${i}">
        <td><div class="conn-cell" title="${esc(sub ? `${name}\n${sub}` : name)}">
          <span class="conn-title"><strong>${esc(name)}</strong>${i === 0 ? `<span class="conn-tag">${L("conn.sql.main")}</span>` : ""}${x.unreadable ? `<span class="conn-tag warn" data-tip="${esc(L("conn.sql.pw_elsewhere"))}">${L("conn.sql.pw_elsewhere_tag")}</span>` : ""}</span>
          <span class="conn-sub">${esc(sub)}</span></div></td>
        <td>${status}</td>
        <td><div class="conn-btns">
          <button type="button" class="tbl-btn icon" data-conn-edit="${i}" aria-label="${esc(L("conn.sql.edit", { name }))}" data-tip="${esc(L("common.edit"))}" ${i === sel ? 'aria-pressed="true"' : ""}>${ICON.edit}</button>
          <button type="button" class="tbl-btn icon" data-conn-test="${i}" aria-label="${esc(L("conn.sql.test", { name }))}" data-tip="${esc(L("conn.sql.test_btn"))}" ${t?.busy ? "disabled" : ""}>${ICON.test}</button>
          <button type="button" class="tbl-btn icon danger" data-conn-del="${i}" aria-label="${esc(L("conn.sql.remove", { name }))}" data-tip="${esc(L("conn.remove"))}">${ICON.remove}</button>
        </div></td></tr>`;
    };
    const editorHtml = () => {
      const fields = c.fields.filter((f) => CONN_KEYS.includes(f.key)).map((f) => ({
        ...f,
        value: f.key === "password" ? "" : f.key === "trust_certificate" ? String(!!draft[f.key]) : draft[f.key] == null ? "" : String(draft[f.key]),
        has_value: f.key === "password" && !!draft.has,
        unreadable: f.key === "password" && !!draft.unreadable && !draft.pw,
        placeholder: f.key === "name" ? L("conn.sql.name_ph") : f.placeholder,
        help: f.key === "name" ? L("conn.sql.name_help") : f.help,
      }));
      const title = isNew() ? L("conn.sql.new_heading") : L("conn.sql.edit_heading", { name: connName(rows[sel]) || L("conn.sql.unnamed") });
      const sign = fields.filter((f) => !PRIVACY_KEYS.includes(f.key));
      const privacy = fields.filter((f) => PRIVACY_KEYS.includes(f.key));
      // The privacy block has the mode's label as its title; the mode's own field then needs none.
      const mode = privacy.find((f) => f.key === "privacy");
      const privacyHtml = !privacy.length ? "" : `<div class="conn-privacy">
          ${mode ? `<h3 class="conn-privacy-title" id="cx-privacy-title">${esc(mode.label)}</h3>` : ""}
          <div class="conn-editor-grid">${privacy.map((f) => fieldHtml(f === mode ? { ...f, label: "" } : f, "cx")).join("")}</div>
        </div>`;
      return `<div class="conn-editor">
        <strong>${esc(title)}</strong>
        <div class="conn-editor-grid">${sign.map((f) => fieldHtml(f, "cx")).join("")}</div>
        ${draft.unreadable ? `<div class="conn-warn" role="note">
          <span>${esc(L("conn.sql.pw_elsewhere"))}${sel > 0 && !isNew() && rows.filter((x, i) => i > 0 && x.unreadable).length > 1 ? " " + esc(L("conn.sql.pw_elsewhere_others")) : ""}</span>
          <button type="button" class="tbl-btn" id="cx-security">${L("conn.sql.open_security")}</button>
        </div>` : ""}
        ${privacyHtml}
        <p class="note" id="cx-msg" aria-live="polite"></p>
        <div class="conn-editor-btns actions">
          <button type="button" id="cx-test">${L("conn.sql.test_btn")}</button>
          <span class="grow"></span>
          <button type="button" id="cx-cancel">${L("common.cancel")}</button>
          <button type="button" class="primary" id="cx-save">${L("common.save")}</button>
        </div>
      </div>`;
    };
    // Settings that are the connector's, not a connection's (none today): saved as they change.
    const otherFields = c.fields.filter((f) => !STORED_KEYS.has(f.key));

    card.className = "wide-form db-form sql-form";
    card.innerHTML = `<div><h2>${esc(c.name)}</h2><p class="sub">${esc(c.description)}</p></div>
      <div class="conn-fields sql-cols">
        <div class="sql-col sql-list">${tableHtml()}
          ${otherFields.length ? `<div class="conn-shared">${otherFields.map((f) => fieldHtml(f)).join("")}</div>` : ""}</div>
        <div class="sql-col sql-edit">${editorHtml()}</div>
      </div>
      <p class="note" id="cf-msg" aria-live="polite"></p>
      <div class="actions"><button type="button" class="primary" id="cf-close">${L("common.close")}</button></div>`;

    const say = (where, text, cls = "") => {
      const el = card.querySelector(where === "edit" ? "#cx-msg" : "#cf-msg");
      if (!el) return;
      el.textContent = text;
      el.className = cls === "err" ? "err" : cls === "ok" ? "note conn-ok" : "note";
    };

    // The connector's values with `list` as its connections; `passwords` are changes to the
    // other connections' passwords (id -> password, null to forget, { to_main } to move it).
    const values = (list, passwords = {}) => {
      const out = {};
      const main = list[0] || {};
      for (const k of CONN_KEYS) {
        if (k === "password") out[k] = main.pw || "";
        else if (k === "trust_certificate") out[k] = String(!!main[k]);
        else out[k] = main[k] == null ? "" : String(main[k]).trim();
      }
      const strip = ({ pw, has, ...x }) => x;
      out.connections = list.length > 1 ? JSON.stringify(list.slice(1).map(strip)) : "";
      const pws = { ...passwords };
      for (const x of list.slice(1)) if (x.pw) pws[x.id] = x.pw;
      if (othersUnreadable && Object.keys(pws).length) pws.__reset = true;
      out.connection_passwords = Object.keys(pws).length ? JSON.stringify(pws) : "";
      for (const f of otherFields) {
        const el = card.querySelector(`#cf-${f.key}`);
        if (el) out[f.key] = f.kind === "bool" ? String(el.checked) : el.value.trim();
      }
      return out;
    };
    const save = async (list, passwords) => {
      const enabled = c.configured ? c.enabled : true;
      latest = await call("save_connector", { id: c.id, values: values(list, passwords), enabled });
      c.configured = true;
      c.enabled = enabled;
      const reset = othersUnreadable && JSON.parse(values(list, passwords).connection_passwords || "{}").__reset;
      rows = list.map(({ pw, ...x }, i) => {
        // A new password replaces one that couldn't be opened; a reset forgets the rest.
        if (pw) return { ...x, has: true, unreadable: false };
        if (reset && i > 0) return { ...x, has: false, unreadable: false };
        return { ...x, has: !!x.has };
      });
      if (reset) othersUnreadable = false;
    };
    // The rows with the edit space put in.
    const withDraft = () => {
      const list = rows.map((x) => ({ ...x }));
      if (isNew()) list.push({ ...draft });
      else list[sel] = { ...draft };
      return list;
    };
    const checkDraft = () => {
      if (!draft.host || !draft.database) return [L("conn.sql.needs"), !draft.host ? "#cx-host" : "#cx-database"];
      const name = connName(draft).toLowerCase();
      if (rows.some((x, i) => i !== sel && connName(x).toLowerCase() === name)) return [L("conn.sql.taken", { name: connName(draft) }), "#cx-name"];
      return null;
    };

    const redrawTable = (focus) => {
      card.querySelector(".conn-section").outerHTML = tableHtml();
      wireTable();
      if (focus) card.querySelector(focus)?.focus();
    };
    const redrawEditor = (focus) => {
      card.querySelector(".conn-editor").outerHTML = editorHtml();
      wireEditor();
      if (focus) card.querySelector(focus)?.focus();
    };
    // Put row `i` (rows.length: a new connection) in the edit space, unless it holds changes.
    const open = (i, focus = "#cx-host") => {
      if (i !== sel && dirty()) {
        say("edit", L("conn.sql.unsaved", { name: connName(draft) || L("conn.sql.unnamed") }), "err");
        card.querySelector(".conn-editor")?.scrollIntoView({ block: "nearest" });
        card.querySelector("#cx-save")?.focus();
        return;
      }
      sel = i;
      draft = i < rows.length ? { ...rows[i], pw: "" } : blank();
      removing = -1;
      say("main", "");
      redrawTable();
      redrawEditor(focus);
      card.querySelector(".conn-editor")?.scrollIntoView({ block: "nearest" });
    };

    function wireEditor() {
      const ed = card.querySelector(".conn-editor");
      wireEyes(ed);
      // The privacy mode is named by the block's title, not a label of its own.
      ed.querySelector("#cx-privacy")?.setAttribute("aria-labelledby", "cx-privacy-title");
      const btn = (id) => ed.querySelector(id);
      // A vault password lets every computer open what the others save: /security sets it.
      btn("#cx-security")?.addEventListener("click", async () => {
        close(latest);
        const { cmdSecurity } = await import("./security.js");
        cmdSecurity();
      });
      const update = (e) => {
        const el = e.target;
        const k = el.id?.replace(/^cx-/, "");
        if (!CONN_KEYS.includes(k)) return;
        const v = el.type === "checkbox" ? el.checked : k === "password" ? el.value : el.value.trim();
        if (k === "password") draft.pw = v;
        else if (k === "port") {
          if (v === "") delete draft.port;
          else draft.port = /^\d+$/.test(v) ? Number(v) : v;
        } else if (v === "" && k !== "trust_certificate") delete draft[k];
        else draft[k] = v;
        say("edit", "");
        if (isNew()) {
          const cell = card.querySelector(".conn-table tr.new strong");
          if (cell) cell.textContent = connName(draft) || L("conn.sql.unnamed");
        }
      };
      ed.addEventListener("input", update);
      ed.addEventListener("change", update);
      // Enter in a field saves this connection, not anything else.
      ed.addEventListener("keydown", (e) => {
        if (e.key !== "Enter" || e.target.tagName === "BUTTON" || e.target.closest(".icon-btn")) return;
        e.preventDefault();
        e.stopPropagation();
        btn("#cx-save").click();
      });
      const busy = (on) => ed.querySelectorAll(".conn-editor-btns button").forEach((b) => (b.disabled = on));
      btn("#cx-cancel").addEventListener("click", () => {
        say("edit", "");
        if (isNew() && rows.length) {
          sel = 0;
          draft = { ...rows[0], pw: "" };
          redrawTable();
        } else {
          draft = isNew() ? blank() : { ...rows[sel], pw: "" };
        }
        redrawEditor("#cx-host");
      });
      btn("#cx-save").addEventListener("click", async () => {
        const bad = checkDraft();
        if (bad) {
          say("edit", bad[0], "err");
          ed.querySelector(bad[1])?.focus();
          return;
        }
        busy(true);
        try {
          const id = draft.id;
          await save(withDraft());
          delete tested[id];
          sel = rows.findIndex((x) => x.id === id);
          draft = { ...rows[sel], pw: "" };
          redrawTable();
          redrawEditor();
          say("edit", L("conn.sql.saved", { name: connName(draft) }), "ok");
          card.querySelector("#cx-save")?.focus();
        } catch (e) {
          say("edit", errText(e), "err");
          busy(false);
        }
      });
      // Test what is in the edit space, saved or not.
      btn("#cx-test").addEventListener("click", async () => {
        const bad = checkDraft();
        if (bad) {
          say("edit", bad[0], "err");
          ed.querySelector(bad[1])?.focus();
          return;
        }
        busy(true);
        say("edit", L("conn.sql.testing_name", { name: connName(draft) }));
        try {
          const text = await call("test_connector", { id: c.id, connection: connName(draft), values: values(withDraft()) });
          say("edit", text, "ok");
        } catch (e) {
          say("edit", errText(e), "err");
        }
        busy(false);
      });
    }

    const cancelRemove = () => {
      const i = removing;
      removing = -1;
      redrawTable(`[data-conn-del="${i}"]`);
    };
    function wireTable() {
      const section = card.querySelector(".conn-section");
      section.querySelectorAll("[data-conn-edit]").forEach((b) => b.addEventListener("click", () => open(Number(b.dataset.connEdit))));
      section.querySelector("#cx-add").addEventListener("click", () => open(rows.length));
      // Double-clicking a row edits it, like its Edit button (not on its buttons).
      section.querySelector("tbody").addEventListener("dblclick", (e) => {
        const tr = e.target.closest("tr[data-row]");
        if (!tr || e.target.closest("button")) return;
        window.getSelection?.()?.removeAllRanges(); // a double-click also selects a word
        open(Number(tr.dataset.row));
      });
      section.querySelectorAll("[data-conn-del]").forEach((b) =>
        b.addEventListener("click", () => {
          removing = Number(b.dataset.connDel);
          say("main", "");
          redrawTable("[data-conn-keep]");
        }));
      section.querySelector("[data-conn-keep]")?.addEventListener("click", cancelRemove);
      // Remove is saved at once. The last one forgets the connector; when the main one goes,
      // the next takes its place, and its stored password moves along with it.
      section.querySelector("[data-conn-yes]")?.addEventListener("click", async () => {
        const i = removing;
        const gone = rows[i];
        const next = rows.filter((_, j) => j !== i).map((x) => ({ ...x }));
        const passwords = {};
        // Where they can't be opened, a removed connection's password stays in the sealed value
        // (unused); a password moving to the main connection can't be moved and is left out.
        if (i > 0 && gone.has && !othersUnreadable) passwords[gone.id] = null;
        if (i === 0 && next.length && next[0].has) {
          if (othersUnreadable) next[0].unreadable = true;
          else passwords[next[0].id] = { to_main: true };
        }
        try {
          if (next.length) await save(next, passwords);
          else {
            latest = await call("clear_connector", { id: c.id });
            c.configured = false;
            rows = [];
          }
        } catch (e) {
          removing = -1;
          redrawTable();
          say("main", errText(e), "err");
          return;
        }
        delete tested[gone.id];
        removing = -1;
        const editingGone = sel === i;
        if (editingGone) {
          sel = rows.length ? Math.min(i, rows.length - 1) : 0;
          draft = rows.length ? { ...rows[sel], pw: "" } : blank();
          redrawEditor();
        } else if (sel > i) sel -= 1;
        redrawTable(rows.length ? `[data-conn-del="${Math.min(i, rows.length - 1)}"]` : "#cx-add");
        say("main", L("conn.sql.removed", { name: connName(gone) }), "ok");
      });
      // Test what is saved for that row.
      section.querySelectorAll("[data-conn-test]").forEach((b) =>
        b.addEventListener("click", async () => {
          const x = rows[Number(b.dataset.connTest)];
          tested[x.id] = { busy: true };
          redrawTable();
          try {
            tested[x.id] = { ok: true, text: await call("test_connector", { id: c.id, connection: connName(x) }) };
            say("main", `${connName(x)}: ${tested[x.id].text}`, "ok");
          } catch (e) {
            tested[x.id] = { ok: false, text: errText(e) };
            say("main", `${connName(x)}: ${errText(e)}`, "err");
          }
          redrawTable(`[data-conn-test="${rows.indexOf(x)}"]`);
        }));
    }

    // The connector's own settings are saved as soon as they change.
    card.querySelector(".conn-shared")?.addEventListener("change", async () => {
      if (!rows.length) {
        say("main", L("conn.sql.first"), "err");
        return;
      }
      try {
        await save(rows);
        say("main", L("conn.sql.settings_saved"), "ok");
      } catch (e) {
        say("main", errText(e), "err");
      }
    });

    wireTable();
    wireEditor();
    card.querySelector("#cf-close").addEventListener("click", () => close(latest));
    card.querySelector(rows.length ? "[data-conn-edit]" : "#cx-host")?.focus();
    // Escape first takes back a Remove waiting for a yes, then closes the card.
    return { onEscape: () => (removing >= 0 ? cancelRemove() : close(latest)) };
  });
}
