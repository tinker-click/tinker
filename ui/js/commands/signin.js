// Signing in to a TenKts server (/tinker-login, /tinker-logout).

import { call, setStatus, status } from "../core/api.js";
import { input, overlay, passwordField, wireEyes } from "../core/dom.js";
import { errText, L, rawErr } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { esc } from "../core/util.js";
import { dismissOverlay, showOverlay } from "../overlays.js";
import { clearAttachments } from "../composer/attachments.js";
import { closeCoach } from "../composer/coach.js";
import { closeCmdMenu } from "../composer/menu.js";
import { cmdClearAll } from "./conversation.js";
import { applyLanguage, refreshStatus } from "../status.js";
import { DEFAULT_SERVER_URL, PRIVACY_NOTICE_URL } from "./settings.js";
import { cmdListApps } from "./my-apps.js";
import { cmdDiscover } from "./discover.js";
import { avatarInner, pictureFromFile, saveAvatar } from "../core/avatar.js";

let signingIn = null;

/**
 * With the library on a server, nothing works until someone has signed in. One dialog at a time.
 * Resolves to true when someone signed in just now.
 */
export function signInIfNeeded() {
  signingIn ??= doSignIn().finally(() => (signingIn = null));
  return signingIn;
}

/** The server's address, for the dialogs ("tenkts.example.com"). */
function serverHost() {
  try {
    return new URL(status?.storage_location || "").host;
  } catch {
    return "";
  }
}

/** The top of every sign-in dialog: where you are signing in to (a button: it opens the node picker), a heading and a line of help. */
const signinHead = (heading, sub, host = serverHost()) =>
  `<div class="head"><button type="button" class="pill" id="pw-host" aria-label="${esc(L("accessing.change"))}">${esc(host || "Tinker.click")}</button><h2>${heading}</h2>${sub ? `<p class="sub">${sub}</p>` : ""}</div>`;

async function doSignIn() {
  await refreshStatus().catch(() => {});
  let draft = takeDraft(); // typed before a restart onto another server: read once, even when no sign-in is needed
  if (!status?.auth?.required || status.auth.signed_in) return false;
  // Straight to the email and password card: back from it just shows it again.
  for (;;) {
    const res = await passwordScreen(draft?.register === true, { draft });
    draft = null;
    if (res?.status) {
      setStatus(res.status);
      applyLanguage();
      return true;
    }
  }
}

/**
 * After signing in (or starting signed in), a guest (who cannot build apps) starts
 * from their apps, or from the gallery when they have none yet.
 */
export async function showStartCard() {
  if (status?.role !== "guest") return;
  try {
    const apps = await call("list_app_briefs", { limit: 1 });
    await (apps.length ? cmdListApps() : cmdDiscover());
  } catch (e) {
    flash(errText(e), true);
  }
}

const SAGE_URL = "https://sage.is/router/";
const SAGE_NODE = "Sage.is AI-UI account";
const OFFICIAL_NODE = "Official Tinker Node";
const PRIVATE_NODE = "Private Node";
const DRAFT_KEY = "tinker:signin-draft";
const DRAFT_MS = 5 * 60 * 1000; // the restart takes seconds: an older draft is a leftover

/** The node types: the name (also the picker's radio value), the key of its label (none: the name is the label) and the key of our hint. */
const NODES = [
  [OFFICIAL_NODE, "node.official", "accessing.hint.official"],
  [SAGE_NODE, null, "accessing.hint.sage"],
  [PRIVATE_NODE, "node.private", "accessing.hint.private"],
];
const nodeLabel = (name) => {
  const key = NODES.find(([n]) => n === name)?.[1];
  return key ? L(key) : name;
};
const trimUrl = (url) => String(url ?? "").trim().replace(/\/+$/, "");

/** The node type a server address belongs to: the official server, the Sage.is one, else a private node. */
const nodeFor = (url) => (url === DEFAULT_SERVER_URL ? OFFICIAL_NODE : url === trimUrl(SAGE_URL) || url.startsWith(SAGE_URL) ? SAGE_NODE : PRIVATE_NODE);

/**
 * Keep the name and email typed on a card while the app restarts onto another server (`set_app_mode`).
 * They go to localStorage, because sessionStorage dies with the process. The password is never kept:
 * localStorage is a plain file on disk.
 */
function keepDraft({ register, name, email, invite = "" }) {
  try {
    localStorage.setItem(DRAFT_KEY, JSON.stringify({ register, name, email, invite, at: Date.now() }));
  } catch {
    /* storage unavailable: the card comes back empty */
  }
}

/** Whether a draft is waiting: the boot opens the sign-in card for it instead of the onboarding. */
export function hasDraft() {
  try {
    return !!localStorage.getItem(DRAFT_KEY);
  } catch {
    return false;
  }
}

/** The draft `keepDraft` left, once: it is removed as it is read. Null when there is none, it is old, or it looks odd. */
function takeDraft() {
  try {
    const raw = localStorage.getItem(DRAFT_KEY);
    localStorage.removeItem(DRAFT_KEY);
    const d = JSON.parse(raw);
    const age = Date.now() - d?.at;
    if (typeof d?.name !== "string" || typeof d.email !== "string" || !(age >= 0 && age < DRAFT_MS)) return null;
    return { register: d.register === true, name: d.name, email: d.email, invite: typeof d.invite === "string" ? d.invite : "" };
  } catch {
    return null;
  }
}

const isCustomNode = (v) => v === PRIVATE_NODE || v === SAGE_NODE;

/** The browser sign-ins, in the order they are offered. */
const PROVIDERS = [
  ["google", "Google"],
  ["github", "GitHub"],
  ["apple", "Apple"],
];

// Drawn in the text colour, so they follow the theme.
const PROVIDER_ICONS = {
  google: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M12.48 10.92v3.28h7.84c-.24 1.84-.853 3.187-1.787 4.133-1.147 1.147-2.933 2.4-6.053 2.4-4.827 0-8.6-3.893-8.6-8.72s3.773-8.72 8.6-8.72c2.6 0 4.507 1.027 5.907 2.347l2.307-2.307C18.747 1.44 16.133 0 12.48 0 5.867 0 .307 5.387.307 12s5.56 12 12.173 12c3.573 0 6.267-1.173 8.373-3.36 2.16-2.16 2.84-5.213 2.84-7.667 0-.76-.053-1.467-.173-2.053H12.48z"/></svg>`,
  github: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M12 .5C5.65.5.5 5.65.5 12c0 5.08 3.29 9.38 7.86 10.9.58.1.79-.25.79-.56v-2c-3.2.7-3.87-1.37-3.87-1.37-.52-1.33-1.28-1.69-1.28-1.69-1.04-.71.08-.7.08-.7 1.15.08 1.76 1.18 1.76 1.18 1.03 1.76 2.7 1.25 3.36.96.1-.75.4-1.25.73-1.54-2.56-.29-5.25-1.28-5.25-5.7 0-1.26.45-2.29 1.18-3.1-.12-.29-.51-1.46.11-3.05 0 0 .97-.31 3.17 1.18a11 11 0 0 1 5.77 0c2.2-1.49 3.17-1.18 3.17-1.18.62 1.59.23 2.76.11 3.05.74.81 1.18 1.84 1.18 3.1 0 4.43-2.7 5.4-5.27 5.69.41.36.78 1.06.78 2.14v3.17c0 .31.21.67.8.56A11.5 11.5 0 0 0 23.5 12C23.5 5.65 18.35.5 12 .5Z"/></svg>`,
  apple: `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M12.152 6.896c-.948 0-2.415-1.078-3.96-1.04-2.04.027-3.91 1.183-4.961 3.014-2.117 3.675-.546 9.103 1.519 12.09 1.013 1.454 2.208 3.09 3.792 3.039 1.52-.065 2.09-.987 3.935-.987 1.831 0 2.35.987 3.96.948 1.637-.026 2.676-1.48 3.676-2.948 1.156-1.688 1.636-3.325 1.662-3.415-.039-.013-3.182-1.221-3.22-4.857-.026-3.04 2.48-4.494 2.597-4.559-1.429-2.09-3.623-2.324-4.39-2.376-2-.156-3.675 1.09-4.61 1.09zM15.53 3.83c.843-1.012 1.4-2.427 1.245-3.83-1.207.052-2.662.805-3.532 1.818-.78.896-1.454 2.338-1.273 3.714 1.338.104 2.715-.688 3.559-1.701"/></svg>`,
};

/** How the server lets people sign in, or null when that cannot be told (then every way is offered). */
const offeredProviders = () => call("signin_providers").catch(() => null);

/** Whether the server refused the invite code (its English reason, before translation), not something else. */
const isInviteError = (e) => /\binvite code\b/i.test(rawErr(e));

/**
 * After an account was made with an invite code: say what it gave. The server ignores the code when the
 * sign-in found an account that already existed, so this goes by the role it ended up with.
 */
function welcomed(res, invite) {
  const role = res?.status?.role ?? res?.status?.auth?.user?.role;
  if (invite && role === "power-user") flash(L("register.invite_welcome"));
  return res;
}

/**
 * Signing in in the browser with `provider`: the provider's page opens there, and a card waits with the code
 * that page shows too. Resolves with { status }, { error }, or null when cancelled.
 */
async function browserSignIn(provider, host, invite = "") {
  let begun;
  try {
    begun = await call("auth_begin", { provider, invite });
  } catch (e) {
    return { error: errText(e) };
  }
  let timer;
  const outcome = await showOverlay("signin", (card, close) => {
    card.className = "signin";
    card.innerHTML = `${signinHead(L("signin.waiting"), L("signin.waiting_sub"), host)}
      <div class="signin-code"><span class="dot"></span><span>${esc(begun.code)}</span></div>
      <div class="actions"><button type="button" id="si-cancel">${L("signin.cancel")}</button></div>`;
    card.querySelector("#pw-host").disabled = true;
    card.querySelector("#si-cancel").addEventListener("click", () => close({ cancelled: true }));
    card.querySelector("#si-cancel").focus();
    let busy = false;
    timer = setInterval(async () => {
      if (busy) return;
      busy = true;
      try {
        const s = await call("auth_poll");
        if (s) close({ status: s });
      } catch (e) {
        // A proxy's rate limit: keep waiting, the next ask gets through.
        if (!/ answered 429\b/.test(rawErr(e))) close({ error: errText(e), inviteRefused: isInviteError(e) });
      } finally {
        busy = false;
      }
    }, 1500);
    return { onEscape: () => close({ cancelled: true }) };
  });
  clearInterval(timer);
  if (!outcome || outcome.cancelled) {
    await call("auth_cancel").catch(() => {});
    return null;
  }
  return outcome;
}

/**
 * The log-in card, or (register) the create-your-account card: the node at the top, the browser sign-ins
 * (Google, GitHub, Apple), then the email; Continue reveals the password (and for a new account the name).
 * Resolves with { status } or { email } once signed in, or null for "back".
 */
async function passwordScreen(register, { host, send, draft } = {}) {
  // The language: the email that confirms the address is written in it.
  send ??= (v, register) => call("auth_password", { ...v, register, language: window.i18n.lang() }).then((status) => ({ status }));
  // All three are always shown; one the server has not turned on is greyed out, with the reason on hover.
  const offered = await offeredProviders();
  const off = (p) => !!offered && !offered.includes(p);
  let error = "";
  let email = draft?.email ?? ""; // a draft: typed before a restart onto another server
  let name = draft?.name ?? "";
  let invite = draft?.invite ?? ""; // the code on the create card: kept across a browser sign-in and a retry
  let inviteRefused = false; // the last try failed over the code: the cursor goes to its box
  let picture = null; // the picture picked on the create card (a data: URL), sent once the account is made
  // The account is made: its picture goes up now, before the corner asks for it. A refusal leaves the letters.
  const withPicture = async (res) => {
    if (register && picture && (res?.status || res?.email !== undefined)) {
      await saveAvatar(picture).catch((e) => flash(L("avatar.failed", { reason: errText(e) }), true));
    }
    return res;
  };
  for (;;) {
    const res = await showOverlay("signin", (card, close) => {
      card.className = register ? "signin two-col register" : "signin two-col";
      // One picker of node types, opened by the node row's link and the head pill. A custom pick, or any pick other
      // than this server, folds out the address and "Use this server": that applies /app-mode under the hood and
      // restarts onto this card, with the typed name and email kept.
      const current = trimUrl(status?.storage === "api" ? status.storage_location : DEFAULT_SERVER_URL);
      let picked = nodeFor(current);
      let typed = picked === OFFICIAL_NODE ? "" : current; // the custom address, set aside while Official fixes the box
      card.innerHTML = `${signinHead(L(register ? "register.create_heading" : "signin.login_heading"), "", host)}
        <div class="cols"><div class="fields">
        ${register ? `<label>${L("register.invite")}<input class="text" id="pw-invite" type="text" placeholder="${esc(L("register.invite"))}" autocomplete="off" spellcheck="false"></label>` : ""}
        <label class="node-row">${L("register.node")}<button type="button" class="node-pick" id="pw-node" title="${esc(L("accessing.change"))}">${esc(nodeLabel(picked))}</button></label>
        <div class="access-menu" id="pw-node-menu" role="radiogroup" aria-labelledby="pw-node-menu-head" hidden><p class="sub" id="pw-node-menu-head">${esc(L("accessing.choose"))}</p>
        ${NODES.map(([n, key, hint]) => `<label class="toggle"><input type="radio" name="pw-pick" value="${esc(n)}"><span><strong>${esc(key ? L(key) : n)}</strong><span class="desc">${esc(L(hint))}</span></span></label>`).join("")}</div>
        <div class="actions stack pills">${PROVIDERS.map(([p, label]) => `<button type="button" data-provider="${p}"${off(p) ? ` aria-disabled="true" title="${esc(L("signin.provider_off", { provider: label }))}"` : ""}>${PROVIDER_ICONS[p]}<span>${esc(L("signin.with", { provider: label }))}</span></button>`).join("")}</div>
        <div class="or"><span>${L("signin.or")}</span></div>
        <label>${L("register.email")}<input class="text" id="pw-email" type="email" placeholder="${esc(L("register.email"))}" autocomplete="${register ? "email" : "username"}" spellcheck="false"></label>
        <div class="fields" id="pw-step2" hidden>
        ${register ? `<label>${L("register.name")}<input class="text" id="pw-name" type="text" autocomplete="name" spellcheck="false"></label>
        <div class="avatar-pick"><span class="avatar" id="pw-avatar"></span><div><div class="avatar-buttons">
        <button type="button" class="link" id="pw-avatar-pick"></button><button type="button" class="link" id="pw-avatar-clear" hidden>${esc(L("avatar.remove"))}</button></div>
        <p class="note">${esc(L("avatar.note"))}</p></div><input type="file" id="pw-avatar-file" accept="image/png,image/jpeg,image/webp,image/gif,image/heic"></div>` : ""}
        <label>${L("register.password")}${passwordField(`<input class="text" id="pw-pass" type="password" autocomplete="${register ? "new-password" : "current-password"}">`)}</label>
        ${register ? "" : `<div class="forgot"><button type="button" class="link" id="pw-forgot">${L("signin.forgot")}</button></div>
        <p class="note" id="pw-forgot-sent" hidden></p>`}
        ${register ? `<label>${L("register.again")}${passwordField(`<input class="text" id="pw-again" type="password" autocomplete="new-password">`)}</label>
        <p class="note">${L("register.note")}</p>
        <label class="toggle"><input type="checkbox" id="pw-reports">
          <span><strong>${L("settings.error_reports")}</strong>
          <span class="desc">${L("register.error_reports.desc")}</span></span>
        </label>
        <p class="note">${L("register.age")} <a href="${PRIVACY_NOTICE_URL}" id="pw-privacy">${L("register.privacy")}</a></p>` : ""}
        </div>
        <p class="err" id="pw-err"></p>
        <div class="actions pills"><button type="button" id="pw-back">${L("signin.back_email")}</button>
        <button type="button" class="primary" id="pw-go">${L("signin.continue")}</button></div>
        <p class="foot center ask">${esc(L(register ? "signin.have_account" : "signin.no_account"))} <button type="button" class="link strong" id="pw-switch">${esc(L(register ? "signin.login_link" : "signin.create_link"))}</button></p>
        <div class="actions stack pills offline"><button type="button" id="pw-offline">${L("signin.run_offline")}</button></div>
        </div>
        <hr class="vdivider"><div class="fields"><div class="node-url-group" id="pw-node-url-group"><label><span id="pw-node-url-label">${L("register.node_url")}: </span><input class="text" id="pw-node-url" type="url" placeholder="https://app.tinker.click" autocomplete="off" spellcheck="false" disabled></label><a class="node-help" href="https://tinker.click/redirects/custom_node_help">${esc(L("register.node_help"))}</a></div>
        <p class="note">${esc(L("accessing.restart"))}</p>
        <div class="actions"><button type="button" class="primary" id="pw-node-use">${esc(L("accessing.use"))}</button></div></div></div>`;
      wireEyes(card);
      const q = (id) => card.querySelector(id);
      const show = (msg) => {
        q("#pw-err").textContent = msg;
        q("#pw-err").hidden = !msg;
      };
      show(error);
      q("#pw-email").value = email;
      if (register) {
        q("#pw-name").value = name;
        q("#pw-invite").value = invite;
        // The picture, or the letters of the name as it is typed: what the corner will show.
        const drawPicture = () => {
          q("#pw-avatar").innerHTML = avatarInner(picture, q("#pw-name").value, q("#pw-email").value);
          q("#pw-avatar-pick").textContent = L(picture ? "avatar.change" : "avatar.add");
          q("#pw-avatar-clear").hidden = !picture;
        };
        drawPicture();
        q("#pw-name").addEventListener("input", drawPicture);
        q("#pw-avatar-pick").addEventListener("click", () => q("#pw-avatar-file").click());
        q("#pw-avatar-clear").addEventListener("click", () => ((picture = null), drawPicture()));
        q("#pw-avatar-file").addEventListener("change", async (e) => {
          const file = e.currentTarget.files?.[0];
          e.currentTarget.value = "";
          if (!file) return;
          try {
            picture = await pictureFromFile(file);
            show("");
          } catch (err) {
            show(errText(err));
          }
          drawPicture();
        });
        // The same setting as in /settings, saved at once: it holds whether or not the account gets made.
        const reports = q("#pw-reports");
        reports.checked = status?.error_reports !== false;
        reports.addEventListener("change", () =>
          call("set_error_reports", { enabled: reports.checked }).then(setStatus).catch((e) => {
            reports.checked = !reports.checked;
            show(errText(e));
          }));
      }
      // Two steps: the email first; Continue reveals the password (and the name, for a new account).
      // A retry starts at the second step with the email kept.
      let step = email ? 2 : 1;
      const syncStep = () => {
        q("#pw-step2").hidden = step !== 2;
        q("#pw-forgot-sent")?.setAttribute("hidden", "");
        q("#pw-back").hidden = step !== 2; // step 1 has nothing to go back to: Continue spans the card
        q("#pw-email").disabled = step === 2;
        q("#pw-go").textContent = L(step === 2 ? (register ? "register.go" : "signin.go") : "signin.continue");
        (step === 1 ? q("#pw-email") : register && !q("#pw-name").value ? q("#pw-name") : q("#pw-pass")).focus();
      };
      syncStep();
      if (register && inviteRefused) {
        q("#pw-invite").focus();
        q("#pw-invite").select();
      }
      const go = () => {
        if (step === 1) {
          const mail = q("#pw-email").value.trim();
          if (!/^\S+@\S+\.\S+$/.test(mail)) return show(L("signin.email_invalid"));
          email = mail;
          step = 2;
          show("");
          syncStep();
          return;
        }
        const v = { email: q("#pw-email").value.trim(), password: q("#pw-pass").value, name: register ? q("#pw-name").value.trim() : "", invite: register ? q("#pw-invite").value.trim() : "" };
        if (!v.email || !v.password) return show(L("register.missing"));
        if (register && !v.name) return q("#pw-name").focus(), show(L("err.needs_name"));
        if (register && v.password !== q("#pw-again").value) return show(L("register.mismatch"));
        close(v);
      };
      // The picker: one radio per node type. The right column holds the address; "Use this server" applies it.
      const menu = q("#pw-node-menu");
      const urlBox = q("#pw-node-url");
      const radios = [...menu.querySelectorAll("input[name=pw-pick]")];
      const row = q("#pw-node").parentElement;
      const doors = [q("#pw-node"), q("#pw-host")];
      const toggleMenu = (open = menu.hidden) => {
        menu.hidden = !open;
        for (const d of doors) d.setAttribute("aria-expanded", String(open));
        if (open) radios.find((r) => r.checked)?.focus();
      };
      // The Sage.is label, placeholder and prefill are upstream's. Official fixes the box to its own address;
      // what was typed for a custom node waits in `typed`.
      const syncNode = () => {
        const custom = isCustomNode(picked);
        const sage = picked === SAGE_NODE;
        if (!urlBox.disabled) typed = urlBox.value;
        q("#pw-node").textContent = nodeLabel(picked);
        for (const r of radios) r.checked = r.value === picked;
        urlBox.disabled = !custom;
        q("#pw-node-url-group").classList.toggle("no-help", sage);
        q("#pw-node-url-label").textContent = sage ? "Sage.is AI-UI instance" : L("register.node_url");
        urlBox.placeholder = sage ? SAGE_URL : "https://app.tinker.click";
        urlBox.value = custom ? typed : DEFAULT_SERVER_URL;
        if (sage && !urlBox.value.trim()) urlBox.value = SAGE_URL;
        else if (!sage && urlBox.value === SAGE_URL) urlBox.value = "";
      };
      const pick = (node) => {
        picked = node;
        syncNode();
        // Folded out for a custom node, or for any pick other than this server (so switching back to Official has its button).
        card.classList.toggle("expanded", isCustomNode(node) || current !== DEFAULT_SERVER_URL);
        show("");
        toggleMenu(false);
        (isCustomNode(node) ? urlBox : q("#pw-node")).focus();
      };
      const applyAccess = async () => {
        const use = q("#pw-node-use");
        const url = trimUrl(urlBox.value);
        if (use.disabled) return;
        if (!url) return show(L("register.node_url_missing"));
        if (url === current) return card.classList.remove("expanded");
        use.disabled = true;
        keepDraft({ register, name: register ? q("#pw-name").value.trim() : "", email: q("#pw-email").value.trim(), invite: register ? q("#pw-invite").value.trim() : "" });
        try {
          await call("set_app_mode", { mode: "web", url });
          return new Promise(() => {}); // the app is restarting
        } catch (e) {
          takeDraft(); // no restart after all: a stale draft must not surface later
          show(errText(e));
          use.disabled = false;
        }
      };
      syncNode();
      toggleMenu(false);
      for (const d of doors) d.addEventListener("click", () => toggleMenu());
      menu.addEventListener("click", (e) => {
        const r = e.target.closest("input");
        if (r) pick(r.value);
      });
      // Arrows move the focus without picking, so the keyboard can reach all four before it chooses one.
      menu.addEventListener("keydown", (e) => {
        const dir = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key];
        if (!dir) return;
        e.preventDefault();
        radios[(radios.indexOf(document.activeElement) + dir + radios.length) % radios.length].focus();
      });
      // A click anywhere else, on the dimmed backdrop too, puts the picker away. The listener drops itself once the card is gone.
      const away = (e) => {
        if (!menu.isConnected) return overlay.removeEventListener("mousedown", away);
        if (!menu.hidden && ![menu, row, q("#pw-host")].some((el) => el.contains(e.target))) toggleMenu(false);
      };
      overlay.addEventListener("mousedown", away);
      for (const a of card.querySelectorAll("#pw-privacy, .node-help"))
        a.addEventListener("click", (e) => {
          e.preventDefault();
          call("open_link", { url: e.currentTarget.href }).catch((err) => flash(err, true));
        });
      // What was typed is kept for when the card comes back after the browser sign-in.
      for (const b of card.querySelectorAll("[data-provider]:not([aria-disabled])"))
        b.addEventListener("click", () => close({ provider: b.dataset.provider, email: q("#pw-email").value.trim(), name: register ? q("#pw-name").value.trim() : "", invite: register ? q("#pw-invite").value.trim() : "" }));
      q("#pw-node-use").addEventListener("click", applyAccess);
      q("#pw-go").addEventListener("click", go);
      const back = () => {
        if (step === 2) {
          step = 1;
          show("");
          syncStep();
        } else close({ back: true });
      };
      q("#pw-back").addEventListener("click", back);
      // Forgot password: the server mails the address a link to set a new one. It answers the same whether or
      // not there is an account, so the note says "if".
      q("#pw-forgot")?.addEventListener("click", async (e) => {
        const btn = e.currentTarget;
        if (btn.disabled) return;
        btn.disabled = true;
        show("");
        const sent = q("#pw-forgot-sent");
        sent.hidden = true;
        try {
          await call("forgot_password", { email, language: window.i18n.lang() });
          sent.textContent = L("signin.forgot_sent", { email });
          sent.hidden = false;
        } catch (err) {
          show(errText(err));
        } finally {
          btn.disabled = false;
        }
      });
      q("#pw-switch").addEventListener("click", () => close({ switch: true }));
      q("#pw-offline").addEventListener("click", () => close({ offline: true }));
      const access = q(".cols > .fields:last-child");
      return {
        // The overlay takes Enter from the browser: a focused button, link or radio gets its press here. In the address
        // column Enter applies; in the form it submits, so it never switches a server.
        onEnter: () => {
          const on = document.activeElement;
          if (card.contains(on) && on.matches("button, a, input[type=radio]")) return on.click();
          return access.contains(on) ? applyAccess() : go();
        },
        onEscape: () => (!menu.hidden ? (toggleMenu(false), q("#pw-node").focus()) : step === 2 ? back() : close({ back: true })),
      };
    });
    if (!res || res.back) return null;
    if (res.switch) return passwordScreen(!register, { host, send });
    if (res.offline) {
      // Keep the library on this computer for good: saved, then the app starts again.
      try {
        await call("set_app_mode", { mode: "local", url: "" });
        return new Promise(() => {}); // the app is restarting
      } catch (e) {
        error = errText(e);
        continue;
      }
    }
    ({ email, name } = { email: res.email, name: res.name });
    invite = res.invite ?? "";
    inviteRefused = false;
    if (res.provider) {
      // Signing in in the browser; the card comes back after it (failed or cancelled) at the email step.
      email = "";
      const out = await browserSignIn(res.provider, host, invite);
      if (out?.status) return welcomed(await withPicture({ status: out.status }), invite);
      error = out?.error || "";
      inviteRefused = !!out?.inviteRefused;
      continue;
    }
    try {
      return welcomed(await withPicture(await send({ email: res.email, password: res.password, name: res.name, invite }, register)), invite);
    } catch (e) {
      // Login shows one generic line (no fishing for real addresses); register keeps the reason.
      error = register ? errText(e) : L("signin.failed_generic");
      inviteRefused = register && isInviteError(e);
    }
  }
}

/** The create-your-account card (with a link to log in), or with `register` false the log-in card,
 *  for the public gallery server, from the first-run tour. The library stays here.
 *  Resolves with { email } once signed in (empty when the browser sign-in did not say), else null. */
export async function webSignIn(register = true) {
  // The server `gallery_api` (src-tauri/src/commands/public.rs) talks to: the library's own, else the public one.
  const host = status?.storage === "api" ? serverHost() : new URL(DEFAULT_SERVER_URL).host;
  const res = await passwordScreen(register, {
    host,
    send: async (v, register) => ({ email: await call("web_auth_password", { ...v, register, language: window.i18n.lang() }) }),
  });
  if (!res) return null;
  if (res.status) setStatus(res.status);
  const email = res.email ?? res.status?.auth?.user?.email ?? "";
  flash(email ? L("onboard.web_signed_in", { user: email }) : L("signin.done"));
  await refreshStatus().catch(() => {});
  return { email };
}

export async function cmdSignIn() {
  await refreshStatus();
  // The library on this computer: Login is the log-in card for a web account (its node link switches servers).
  if (!status.auth.required) return webSignIn(false);
  if (status.auth.signed_in) return flash(L("signin.already", { user: status.auth.user?.email || "" }));
  if (await signInIfNeeded()) showStartCard();
}

export async function cmdSignOut() {
  await refreshStatus();
  if (!status.auth.required) return flash(L("signin.local"));
  if (!status.auth.signed_in) return flash(L("signout.not_signed_in"));
  await endSession(() => call("sign_out"), L("signout.done"));
}

/** Leave the session `end` ends (signing out, deleting the account; it gives the new status), then say `done`
 * and ask who signs in next. */
export async function endSession(end, done) {
  // Nothing of this person stays on screen for the next one. Before `end`: ending the conversations needs the session.
  await dismissOverlay();
  closeCoach();
  closeCmdMenu();
  clearAttachments();
  input.value = "";
  input.dispatchEvent(new Event("input"));
  await cmdClearAll().catch(() => {});
  setStatus(await end());
  flash(done);
  if (await signInIfNeeded()) showStartCard();
}
