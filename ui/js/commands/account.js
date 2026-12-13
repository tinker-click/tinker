// /model-login, /model, /status, /model-logout, /classification-login and /classification-logout.

import { call, canPickEffort, setStatus, status } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { flash, setCaption } from "../stage/layout.js";
import { esc } from "../core/util.js";
import { front } from "../stage/tasks.js";
import { formCard, infoCard, picker } from "../overlays.js";
import { languageName, refreshStatus } from "../status.js";
import { onOwnNode } from "./settings.js";

const ANTHROPIC_MODELS = [
  { id: "claude-opus-5-5", name: "Claude Opus 5.5" },
  { id: "claude-sonnet-5-5", name: "Claude Sonnet 5.5" },
  { id: "claude-haiku-4-5", name: "Claude Haiku 4.5" },
  { id: "claude-fable-5-1", name: "Claude Fable 5.1" },
];

const keyHint = (id) =>
  ({
    anthropic: "sk-ant-…",
    openai: "sk-…",
    "opencode-go": L("login.key.opencode"),
    mistral: L("login.key.mistral"),
    openrouter: "sk-or-…",
    custom: L("login.key.optional"),
    local: L("login.key.local"),
  })[id] || L("login.key.optional");

/** /model-login. `sub` replaces the line under the heading (the first-run tour explains why a model is needed). */
export async function cmdLogin(_arg, { sub } = {}) {
  await refreshStatus();
  const own = onOwnNode(); // The server's model login is the node's default model on a node of their own.
  // The model login the server gives: picking it forgets the provider set up here.
  const serverItem = !status.official_login
    ? []
    : own
      ? [{ value: "official", label: L("login.server"), detail: status.server_model || L("login.server.detail") }]
      : [{ value: "official", label: L("login.official"), detail: L("login.official.detail") }];
  const id = await picker({
    heading: L("login.heading"),
    // A node that sends no model login looks like any other card without this: say what it takes.
    // The server's model waits only for the address: say so before the providers to set up instead.
    sub: [sub || L("login.sub"), status.unconfirmed ? L("err.unconfirmed") : own && !status.official_login ? L("login.server.none") : ""].filter(Boolean).join(" "),
    currentValue: status.official_login && !status.own_login ? "official" : status.provider,
    items: [
      // On a node of their own, the node's default model comes first.
      ...(own ? serverItem : []),
      ...status.providers.map((p) => ({
        value: p.id,
        label: p.label,
        detail: p.custom ? L("login.custom") : !p.needs_key ? L("login.no_key") : p.logged_in ? L("login.key_stored") : L("login.api_key"),
      })),
      { value: "custom:new", label: L("login.add_custom"), detail: L("login.add_custom.detail") },
      ...(own ? [] : serverItem),
    ],
  });
  if (!id) return;
  if (id === "official") {
    if (!status.own_login) return flash(L(own ? "login.server.already" : "login.official.already"));
    setStatus(await call("use_official_login"));
    return flash(L(own ? "login.server.done" : "login.official.done"));
  }
  const isNew = id === "custom:new";
  const p = isNew
    ? { id, label: L("login.new_custom"), custom: true, needs_key: false, logged_in: false, base_url: "", default_base_url: "", max_steps: status.default_max_steps }
    : status.providers.find((x) => x.id === id);
  const fields = [];
  if (p.custom) {
    fields.push({ name: "name", label: L("common.name"), type: "text", value: isNew ? "" : p.label, placeholder: L("login.name.placeholder") });
  }
  if (id !== "local") {
    fields.push({
      name: "apiKey",
      label: L("login.api_key"),
      type: "password",
      placeholder: p.logged_in && !isNew ? L("login.key.keep") : keyHint(id),
    });
  }
  fields.push({
    name: "baseUrl",
    label: L("login.base_url"),
    type: "url",
    value: p.base_url,
    placeholder: p.default_base_url || "https://example.com/v1",
  });
  fields.push({
    name: "maxSteps",
    label: L("login.max_steps"),
    type: "number",
    value: String(p.max_steps),
    placeholder: String(status.default_max_steps),
  });
  const note =
    id === "local"
      ? L("login.note.local")
      : L("login.note.keychain");
  const values = await formCard({ heading: p.label, sub: L("login.form.sub"), note, fields, submitLabel: L("login.connect") });
  if (!values) return;
  setStatus(await call("login", { provider: id, apiKey: values.apiKey || null, baseUrl: values.baseUrl ?? null, name: values.name || null, maxSteps: Math.max(0, parseInt(values.maxSteps, 10) || 0) }));
  flash(L("login.connected", { name: p.custom ? values.name || p.label : p.label }));
  if (!status.model) await cmdModel("");
}

/** What the classification card starts with: TypeSafe's Jev. Every field can be changed, for any provider with the same API. */
const JEV = { name: "TypeSafe's Jev", endpoint: "https://api.typesafe.ai", model: "jev-latest" };

/** /classification-login: the prompt clarifier on this computer. A login that fails comes back to the card, as typed. */
export async function cmdClarifierLogin() {
  await refreshStatus();
  const stored = !!status.own_clarifier;
  let v = { apiKey: "", ...(status.own_clarifier || JEV) };
  for (;;) {
    const values = await formCard({
      heading: L("clarifier.heading"),
      sub: L("clarifier.sub"),
      note: L("clarifier.note"),
      fields: [
        { name: "name", label: L("common.name"), type: "text", value: v.name },
        { name: "apiKey", label: L("login.api_key"), type: "password", value: v.apiKey, placeholder: stored ? L("login.key.keep") : "" },
        { name: "endpoint", label: L("login.base_url"), type: "url", value: v.endpoint, placeholder: JEV.endpoint },
        { name: "model", label: L("status.model"), type: "text", value: v.model, placeholder: JEV.model },
      ],
      submitLabel: L("login.connect"),
    });
    if (!values) return;
    v = values;
    setCaption(front, { activity: L("clarifier.checking") });
    let next;
    try {
      next = await call("clarifier_login", { name: v.name, apiKey: v.apiKey || null, endpoint: v.endpoint, model: v.model });
    } catch (e) {
      // The caption goes first: clearing it also clears what is flashed.
      setCaption(front);
      flash(e, true);
      continue;
    }
    setCaption(front);
    setStatus(next);
    return flash(L("login.connected", { name: v.name }));
  }
}

/** /classification-logout: forget it, key and all; the server's applies again, if there is one. */
export async function cmdClarifierLogout() {
  await refreshStatus();
  if (!status.own_clarifier) return flash(L("logout.not_logged_in"));
  const label = status.own_clarifier.name;
  setStatus(await call("clarifier_logout"));
  flash(L("logout.done", { label }));
}

export async function cmdModel(arg) {
  await refreshStatus();
  if (!status.provider) return flash(L("model.login_first"), true);
  if (arg) {
    setStatus(await call("set_model", { model: arg }));
    return flash(L("model.set", { model: arg }));
  }
  setCaption(front, { activity: L("activity.loading_models") });
  let models = [];
  let error = "";
  try {
    models = await call("list_models");
  } catch (e) {
    error = errText(e);
  }
  setCaption(front);
  if (status.provider === "anthropic" && !models.length) models = ANTHROPIC_MODELS;
  const id = await picker({
    heading: L("model.heading"),
    sub: error ? L("model.list_failed", { error }) : status.provider_label,
    currentValue: status.model,
    filter: true,
    allowCustom: true,
    customHint: L("model.use_id"),
    items: models.map((m) => ({ value: m.id, label: m.name || m.id, detail: m.name && m.name !== m.id ? m.id : "" })),
  });
  if (!id) return;
  // Cancelled: the model is still set, its context window stays as it was.
  const contextWindow = await askContextWindow(id);
  setStatus(await call("set_model", { model: id, contextWindow }));
  flash(L("model.set", { model: id }));
}

/** A context window as typed: tokens ("200000", "200k", "1.5m"); empty or "auto" is 0 (the usual one); null when it is not one. */
export function parseTokens(typed) {
  const v = String(typed || "").trim().toLowerCase().replace(/[\s,_]/g, "");
  if (!v || v === "auto" || v === "0") return 0;
  const m = /^(\d+(?:\.\d+)?)([km]?)$/.exec(v);
  if (!m) return null;
  const n = Math.round(parseFloat(m[1]) * (m[2] === "k" ? 1e3 : m[2] === "m" ? 1e6 : 1));
  return n >= 8192 && n <= 10_000_000 ? n : null;
}

/** How many tokens `model` reads at once (0: the app's usual figure for it); null when cancelled. */
async function askContextWindow(model) {
  let cw = { set: 0, usual: 0 };
  try {
    cw = await call("model_context_window", { model });
  } catch {
    // Without it the card still works, only without the usual figure.
  }
  let value = cw.set ? String(cw.set) : "";
  for (;;) {
    const values = await formCard({
      heading: L("model.window.heading"),
      sub: L("model.window.sub", { model }),
      note: L("model.window.note"),
      fields: [
        {
          name: "tokens",
          label: L("model.window.tokens"),
          type: "text",
          value,
          placeholder: cw.usual ? L("model.window.usual", { usual: cw.usual.toLocaleString() }) : "",
        },
      ],
    });
    if (!values) return null;
    const n = parseTokens(values.tokens);
    if (n !== null) return n;
    value = values.tokens;
    flash(L("model.window.invalid"), true);
  }
}

export async function cmdStatus() {
  await refreshStatus();
  const row = (k, v) => `<dt>${esc(k)}</dt><dd>${esc(v || "—")}</dd>`;
  const section = (title, rows) => `<section><h3>${esc(title)}</h3><dl>${rows.join("")}</dl></section>`;
  const api = status.storage === "api";
  const user = status.auth?.user;
  await infoCard(
    L("status.heading"),
    `<div class="status">${[
      section(L("status.section.model"), [
        row(L("status.provider"), status.provider_label),
        row(L("status.model"), status.model),
        row(L("status.base_url"), status.base_url),
        row(L("status.signed_in"), status.provider ? L(status.logged_in ? "common.yes" : "common.no") : "—"),
        ...(canPickEffort() ? [row(L("status.effort"), status.effort)] : []),
        row(L("status.classification"), status.clarifier_model),
      ]),
      section(L("status.section.library"), [
        row(L("status.library"), L(api ? "meta.storage.api" : "meta.storage.local")),
        row(L("status.location"), status.storage_location),
        ...(api
          ? [
              row(L("status.account"), user && [user.name, user.email].filter(Boolean).join(" · ")),
              row(L("status.role"), user && L("role." + status.role)),
            ]
          : []),
      ]),
      section(L("status.section.app"), [
        row(L("status.version"), status.version),
        row(L("status.language"), languageName(status.language)),
        row(L("status.settings"), status.config_path),
      ]),
    ].join("")}</div>`,
    "status-card"
  );
}

export async function cmdLogout() {
  await refreshStatus();
  if (!status.provider) return flash(L("logout.not_logged_in"));
  const label = status.provider_label;
  setStatus(await call("logout"));
  flash(L("logout.done", { label }));
}
