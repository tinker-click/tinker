// The host page's fixed elements.

import { L } from "./i18n.js";

export const $ = (id) => document.getElementById(id);

export const app = $("app");

export const title = $("title");

export const stage = $("stage");

export const tasksEl = $("tasks");

export const rail = $("rail");

export const railList = $("rail-list");

export const dock = $("dock");

export const caption = $("caption");

export const form = $("composer");

export const input = $("input");

export const send = $("send");

export const slash = $("slash");

export const suggestEl = $("suggest");




export const pauseBtn = $("pause");
export const askChatBtn = $("askchat");
export const appPromptsBtn = $("appprompts");
export const closeAppBtn = $("closeapp");

export const presentBtn = $("present");

export const shareBtn = $("share");

export const shareMenu = $("sharemenu");

export const rateBar = $("rate");

export const unpresentBtn = $("unpresent");

export const overlay = $("overlay");

export const browserEl = $("browser");

export const thinker = $("thinker");

export const remark = $("remark");

export const peekBtn = $("peek");

export const browserView = $("browser-view");

export const browserUrl = $("browser-url");

export const card = $("card");

// Lucide eye and eye-off. The button shows the action on offer: the eye while the text is hidden.
const EYE = `<svg data-sf="eye" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0"/><circle cx="12" cy="12" r="3"/></svg>`;
const EYE_OFF = `<svg data-sf="eye.slash" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10.733 5.076a10.744 10.744 0 0 1 11.205 6.575 1 1 0 0 1 0 .696 10.747 10.747 0 0 1-1.444 2.49"/><path d="M14.084 14.158a3 3 0 0 1-4.242-4.242"/><path d="M17.479 17.499a10.75 10.75 0 0 1-15.417-5.151 1 1 0 0 1 0-.696 10.75 10.75 0 0 1 4.446-5.143"/><path d="m2 2 20 20"/></svg>`;

/**
 * A password input with a show/hide eye at its right edge. `inputHtml` is the whole
 * `<input type="password" ...>`; the input stays the same element, so every `.value`
 * read and Enter-to-submit keeps working. After the markup is in the page, call `wireEyes`.
 */
export function passwordField(inputHtml) {
  const label = L("common.show_password").replace(/&/g, "&amp;").replace(/"/g, "&quot;");
  return `<span class="pw-wrap">${inputHtml}<button type="button" class="eye icon-btn" aria-pressed="false" aria-label="${label}">${EYE}</button></span>`;
}

const wired = new WeakSet();

/** Make every `.eye` under `root` work: one click shows the typed text, the next hides it again. */
export function wireEyes(root) {
  for (const eye of root.querySelectorAll(".eye")) {
    const field = eye.closest(".pw-wrap")?.querySelector("input");
    if (!field || wired.has(eye)) continue;
    wired.add(eye);
    eye.addEventListener("click", () => {
      const show = field.type === "password";
      field.type = show ? "text" : "password";
      eye.innerHTML = show ? EYE_OFF : EYE;
      eye.setAttribute("aria-pressed", String(show));
      eye.setAttribute("aria-label", L(show ? "common.hide_password" : "common.show_password"));
      // The type switch can drop the caret: put it back at the end.
      field.focus();
      field.setSelectionRange(field.value.length, field.value.length);
    });
  }
}
