// The Tauri bridge (`invoke`, `listen`), the session token, the last status, and `call`.

import { rawErr } from "./i18n.js";
import { signInIfNeeded } from "../commands/signin.js";

export const { invoke, convertFileSrc } = window.__TAURI__.core;

export const { listen } = window.__TAURI__.event;

// The dialog plugin replaces `window.confirm` with a call to its `confirm` command, which
// it no longer has (2.8: only `message`), so every confirm() failed. Ask with `message`
// instead (`dialog:allow-confirm` allows it). Async: callers await it.
window.confirm = async (message) =>
  (await invoke("plugin:dialog|message", { message: String(message), buttons: "OkCancel" })) === "Ok";

let token = "";

/** Set `token` (other modules cannot assign an imported binding). */
export function setToken(value) {
  token = value;
  return value;
}

export let status = null;

// Kept on a function, which exists before this module runs: a module in an import cycle may
// call `onStatus` while it loads, before a `const` here would be set.
function statusWatchers() {
  return (statusWatchers.list ??= []);
}

/** Set `status` (other modules cannot assign an imported binding), and tell those watching it. */
export function setStatus(value) {
  status = value;
  for (const fn of statusWatchers()) fn(value);
  return value;
}

/** Run `fn` each time `status` is set (signing in or out, switching server, a setting saved). */
export function onStatus(fn) {
  statusWatchers().push(fn);
}

/** What the role on the library's server lets the person do (see `Role` in the store). */
export const role = () => status?.role ?? "administrator";
export const canCreateApps = () => role() !== "guest";
export const canUseModel = () => role() !== "guest";
/** Ask a question: the role allows it and the server has it on (`tinker-cli capabilities`). */
export const canChat = () => canUseModel() && status?.chat !== false;
/** The Tools menu (but themes, art and design systems) and the debug window. */
export const canUseTools = () => ["administrator", "power-user"].includes(role());
/** The Model menu's system prompts, the model's tools and prompt tests. */
export const canChangeModel = () => role() === "administrator";
export const isAdmin = () => role() === "administrator";
/** The official Tinker.click provider is the one in use, not one of their own. */
const onOfficialLogin = () => status?.official_login && !status.own_login;
/** /model: not while the official Tinker.click provider sets the model; only an administrator picks one it leaves open. */
export const canPickModel = () =>
  canUseModel() && !status?.model_from_server && (canChangeModel() || !onOfficialLogin());
/** /effort: only with their own Anthropic login (not the official Tinker.click provider). */
export const canPickEffort = () => canUseModel() && status?.provider === "anthropic" && !onOfficialLogin();

/** A command whose argument is raw bytes (`body`); the token and the rest go in `headers`. */
export const callBytes = (cmd, body, headers = {}) =>
  invoke(cmd, body, { headers: { "x-token": token, ...headers } });

/** `call` for work in the background: a session that ended fails it, instead of asking to sign in. */
export const callQuietly = (cmd, args = {}) => invoke(cmd, { token, ...args });

export const call = async (cmd, args = {}) => {
  try {
    return await invoke(cmd, { token, ...args });
  } catch (e) {
    // The server ended the session (or it was revoked): sign in again, then retry once.
    if (rawErr(e) !== "signed_out") throw e;
    // Nobody has signed in yet (the first-run tour): nothing asks for a password, whatever
    // the person does. The action just says it needs an account (see Create account).
    if (status?.auth?.required && !status.auth.signed_in) throw e;
    await signInIfNeeded();
    return invoke(cmd, { token, ...args });
  }
};
