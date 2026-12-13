// Checking the inbox on the library's server for apps people sent you, every few minutes
// (Settings > Check the inbox every, never fewer than 3): a system notification when they
// arrive while you are in another app, a message above the message box when you are in this one.
// The apps already told about are kept per computer, so each one is told about once.
// While apps wait in the inbox (neither accepted nor declined), a small dot with their count sits on the top-right
// of the person's picture in the bottom-left corner (core/avatar.js); it opens the inbox. An empty inbox shows nothing.
// Invitations to groups and requests to join yours count too, and are told about the same way.

import { callQuietly, onStatus, status } from "./core/api.js";
import { L } from "./core/i18n.js";
import { flash } from "./stage/layout.js";
import { cmdInbox } from "./commands/inbox.js";
import { groupInbox, onGroupsChanged } from "./commands/groups.js";

const KEY = "inbox.told"; // ids of the apps in the inbox already told about
const MIN_MINUTES = 3;

let timer = 0;
let watching = false; // the app has started the checks
let had = false; // whether there was an inbox at the last check

function load(key) {
  try {
    return new Set(JSON.parse(localStorage.getItem(key) || "[]"));
  } catch {
    return new Set();
  }
}

function save(key, ids) {
  try {
    localStorage.setItem(key, JSON.stringify(ids));
  } catch {}
}

const told = () => load(KEY);
const remember = (ids) => save(KEY, ids);

const dot = document.createElement("button");
dot.type = "button";
dot.id = "inbox-dot";
dot.hidden = true;
dot.addEventListener("click", () => cmdInbox());
document.body.append(dot); // beside the corner's circle, not in it: the circle clips what it holds

/** Show the dot for the apps waiting in the inbox, or hide it. */
function syncDot(items) {
  const n = hasInbox() ? items.length : 0;
  dot.hidden = !n;
  if (!n) return;
  dot.textContent = n > 99 ? "99+" : String(n);
  const label = L("count.inbox_all", { n });
  dot.title = label;
  dot.setAttribute("aria-label", label);
}

/** View Inbox closed: count again what is left after accepting and declining. */
export const recountInbox = () => check();

/** Only a server has other people to send you apps, and only once you are signed in there. */
const hasInbox = () => status?.storage === "api" && !status.offline && !(status.auth?.required && !status.auth.signed_in);

/** "Share > View Inbox", as the menu says it (without the Alt-letter marks). */
const whereToOpen = () => [L("filemenu.share"), L("filemenu.inbox")].map((t) => t.replaceAll("&", "")).join(" > ");

async function check() {
  if (!hasInbox()) return syncDot([]);
  let apps;
  try {
    apps = await callQuietly("inbox_list", { pictures: false });
  } catch {
    return; // offline or signed out: try again next time
  }
  const groups = await groupInbox();
  // One list of what waits, each with an id of its own kind and what to say about it alone.
  const where = whereToOpen();
  const items = [
    ...apps.map((i) => ({ id: i.id, say: () => L("inbox.notify.one", { name: i.from_name || i.from_email, title: i.title, where }) })),
    ...groups.invitations.map((i) => ({ id: `gi${i.id}`, say: () => L("ginbox.notify.invite", { name: i.from_name || i.from_email, group: i.group_name, where }) })),
    ...groups.requests.map((r) => ({ id: `gr${r.id}`, say: () => L("ginbox.notify.request", { name: r.from_name || r.from_email, group: r.group_name, where }) })),
  ];
  const known = told();
  const fresh = items.filter((i) => !known.has(i.id));
  remember(items.map((i) => i.id)); // what has left the inbox is forgotten
  syncDot(items);
  if (!fresh.length) return;
  const body = fresh.length === 1 ? fresh[0].say() : L("count.inbox_all", { n: fresh.length });
  const shown = await callQuietly("notify_inbox", { title: L("inbox.heading"), body }).catch(() => false);
  if (!shown) flash(body);
}

/**
 * Check now, then every `status.inbox_check_minutes`; again from the start when that setting changes,
 * and when the inbox comes or goes (signing in or out, switching server), so the dot is right at once.
 */
onGroupsChanged(() => check());

export function watchInbox() {
  // Registered here, not when this module loads: it loads inside api.js's own imports, before that module is ready.
  if (!watching) onStatus(() => hasInbox() !== had && watchInbox());
  watching = true;
  had = hasInbox();
  clearTimeout(timer);
  const minutes = Math.max(MIN_MINUTES, status?.inbox_check_minutes || 10);
  const tick = async () => {
    await check();
    timer = setTimeout(tick, minutes * 60000);
  };
  timer = setTimeout(tick, 0);
}
