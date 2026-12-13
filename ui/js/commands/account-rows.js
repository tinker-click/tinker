// The rows that View > My account and the out-of-credit card share: the plan and credit with Add credit, and what
// the person used of the model (`account_usage`, from `server/src/account.rs`).

import { status } from "../core/api.js";
import { L } from "../core/i18n.js";
import { esc } from "../core/util.js";
import { planLine } from "./billing.js";

const num = (n) => Number(n || 0).toLocaleString();

/** One row of a group: a title, a line under it, and an optional button. */
export const row = (id, title, desc, button, cls = "ghost") => `<div class="setting-row"${id ? ` id="${id}"` : ""}><span><strong>${esc(title)}</strong>
  <span class="desc">${esc(desc)}</span></span>${button ? `<button type="button" class="${cls}">${esc(button)}</button>` : ""}</div>`;

/** A titled group of rows, with an optional note under the title, or under the rows with `below` (so the box lines up
 * with the one beside it). */
export const group = (id, title, rows, note = "", below = false) => {
  const p = note ? `<p class="desc">${esc(note)}</p>` : "";
  return `<section class="set-group" id="${id}"><h3>${esc(title)}</h3>
  ${below ? "" : p}<div class="set-box">${rows.join("")}</div>${below ? p : ""}</section>`;
};

/** The plan, and the credit with its Add credit button (`#acc-credit button`). */
export function creditRows(b) {
  const parts = b.plan_credit && b.plan_credit !== "$0.00" ? L("billing.credit_parts", { plan: b.plan_credit, bought: b.bought_credit }) : "";
  return [
    row("acc-plan", L("billing.plan"), planLine(b)),
    row("acc-credit", `${L("billing.credit")}: ${b.balance || "—"}`, parts, L("account.add_credit"), "primary"),
  ];
}

/** "2026-11" as the month's name in the app's language. */
function monthName(ym) {
  const [y, m] = ym.split("-").map(Number);
  try {
    return new Date(Date.UTC(y, m - 1, 1)).toLocaleDateString(status?.language || undefined, { month: "long", year: "numeric", timeZone: "UTC" });
  } catch {
    return ym;
  }
}

/** The usage rows: `undefined` while asked, `null` when nothing is counted. `period` is "month" (this month by model,
 * then the months before) or "week" (the last seven days by model; this month's from a server too old to say). */
export function usageRows(usage, period = "month") {
  const api = status?.storage === "api";
  const label = L(period === "week" ? "account.usage.week" : "account.usage.month");
  if (usage === undefined) return [row("acc-usage-wait", label, L("account.loading"))];
  if (!usage) return [row("acc-usage-none", label, L(api ? "account.usage.none_server" : "account.usage.none_local"))];
  const part = (period === "week" && usage.week) || usage;
  const title = part === usage ? L("account.usage.month") : label;
  const rows = [row("acc-usage-total", `${title}: ${part.cost}`, L("count.calls", { n: part.calls }))];
  for (const m of part.models) {
    rows.push(row("", m.model, `${L("count.calls", { n: m.calls })} · ${L("account.usage.tokens", { input: num(m.input), output: num(m.output) })} · ${m.cost}`));
  }
  if (period === "month") {
    const earlier = usage.months.slice(usage.months[0]?.month === new Date().toISOString().slice(0, 7) ? 1 : 0, 6);
    if (earlier.length) {
      rows.push(row("acc-usage-months", L("account.usage.earlier"), earlier.map((m) => `${monthName(m.month)}: ${m.cost}`).join(" · ")));
    }
  }
  return rows;
}
