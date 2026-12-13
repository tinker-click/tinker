// The plan and credit the server keeps for the person (View > My account, the out-of-credit card), and opening its
// billing page in the system browser, where they pay (docs/PAYMENTS-DESIGN.md). The app never sees a payment: the server
// adds the credit when Paddle says it went through, so it asks again whenever the window comes back to the front.
// Store builds, the library on this computer and servers that sell nothing say `payments: false`, and nothing here shows.

import { call, role, status } from "../core/api.js";
import { L, errText } from "../core/i18n.js";
import { esc } from "../core/util.js";
import { showOverlay } from "../overlays.js";
import { creditRows, group, usageRows } from "./account-rows.js";

let billing = { payments: false };
const listeners = new Set();

/** What the server last said; `payments` is false until it says it sells something. */
export const billingState = () => billing;

/** Call `fn` whenever what the server says changes (whether it sells anything, the credit, the plan). */
export const onBilling = (fn) => listeners.add(fn);

/** Stop calling `fn`. */
export const offBilling = (fn) => listeners.delete(fn);

/** Ask the server again. */
export async function refreshBilling() {
  let next;
  try {
    next = await call("billing_status");
  } catch {
    next = { payments: false };
  }
  // A guest does not use the model, so has no credit to buy.
  if (role() === "guest") next = { payments: false };
  const changed = JSON.stringify(next) !== JSON.stringify(billing);
  billing = next || { payments: false };
  if (changed) for (const fn of listeners) fn(billing);
  return billing;
}

// Asked again when the account or the library changes, when the window comes back (from the billing page, say), and
// every few minutes.
let watchedKey = null;
setInterval(() => {
  const key = [role(), status?.storage, status?.auth?.signed_in, status?.auth?.user?.email].join("|");
  if (key === watchedKey) return;
  watchedKey = key;
  refreshBilling();
}, 1000);
window.addEventListener("focus", () => refreshBilling());
setInterval(refreshBilling, 5 * 60 * 1000);

const planName = (b) => b.plans?.find((p) => p.key === b.plan)?.name || b.plan;

/** The plan, as a line: pay as you go, or which plan and when it renews or ends. */
export function planLine(b) {
  const s = b.subscription;
  if (!s || b.plan === "payg" || !["active", "trialing", "past_due", "paused"].includes(s.status)) return L("billing.payg");
  const when = (s.period_ends_at || "").split("T")[0];
  if (s.status === "active") return L(s.scheduled_change === "cancel" ? "billing.plan_ends" : "billing.plan_renews", { plan: planName(b), date: when });
  if (s.status === "trialing") return L("billing.plan_renews", { plan: planName(b), date: when });
  return L(s.status === "paused" ? "billing.plan_paused" : "billing.plan_past_due", { plan: planName(b) });
}

/** Open the billing page in the browser, saying so (or why not) in `note`. */
export async function openPage(note) {
  try {
    await call("open_billing");
    note.textContent = L("billing.opened");
    note.className = "note";
  } catch (e) {
    note.textContent = errText(e);
    note.className = "err";
  }
}

let offered = 0;

/** The out-of-credit card: the plan and credit with Add credit, and what the last seven days used, as View > My
 * account shows them. */
function outOfCreditCard() {
  let usage = undefined;
  return showOverlay("settings", (card, close, signal) => {
    card.className = "settings out-of-credit";
    let open = true;
    const render = () => {
      if (!open) return;
      card.innerHTML = `<div><h2>${esc(L("billing.out_heading"))}</h2><p class="sub lead">${esc(L("billing.out_sub"))}</p></div>
        ${group("acc-billing", L("account.group.credit"), creditRows(billing))}
        ${group("acc-usage", L("account.group.usage"), usageRows(usage, "week"), usage ? L("account.usage.note") : "")}
        <p class="note" aria-live="polite"></p>
        <div class="actions"><button type="button" class="cancel">${esc(L("common.close"))}</button></div>`;
      const note = card.querySelector(".note");
      const buy = card.querySelector("#acc-credit button");
      buy.addEventListener("click", () => openPage(note));
      card.querySelector(".cancel").addEventListener("click", () => close(null));
      buy.focus();
    };
    render();
    listeners.add(render);
    signal.addEventListener("abort", () => ((open = false), listeners.delete(render)));
    call("account_usage").then((u) => ((usage = u), render())).catch(() => ((usage = null), render()));
    return { onEnter: () => openPage(card.querySelector(".note")), onEscape: () => close(null) };
  });
}

/** A call was refused for want of credit: show the credit and the last week's usage, with Add credit, when the
 * server sells credit (at most once a minute). */
export async function offerCredit() {
  if (Date.now() - offered < 60000) return;
  await refreshBilling();
  if (!billing.payments) return;
  offered = Date.now();
  await outOfCreditCard();
}
