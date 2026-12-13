// A group's chat (docs/GROUPS-DESIGN.md §4): the `messages` of the group's space on GUN,
// which only its members read and write (sealed with the group's key). The server lets
// members in and out (`POST /group` on the super node); this draws the messages and sends
// new ones through this account's data host. Who wrote what is the record's signer, named
// from the space's members (the server writes their account names there), never from
// anything inside a message.
//
// `mountChat(pane, opts)` fills an element and keeps it live until `signal` aborts. It
// needs only a data host's `space` and the strings, so the phones' web views can use it too.

import { L } from "../core/i18n.js";

const MAX_BYTES = 3500; // a member's record is at most 4 KB of JSON, sealed
const POLL = 1500; // ms between looks at the space while the card is open
const bytes = (s) => new TextEncoder().encode(s).length;

/** A language tag `Intl` knows, from the app's (`pt-informal` is `pt`, `de-formal` is `de`). */
function locale() {
  const l = window.i18n?.lang?.() || "en";
  return l.replace(/-(formal|informal)$/, "");
}

function dayLabel(ms) {
  const d = new Date(ms);
  const today = new Date();
  const start = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((start(today) - start(d)) / 86400000);
  if (days === 0) return L("gchat.today");
  if (days === 1) return L("gchat.yesterday");
  try {
    return d.toLocaleDateString(locale(), { weekday: "long", day: "numeric", month: "long", year: d.getFullYear() === today.getFullYear() ? undefined : "numeric" });
  } catch {
    return d.toDateString();
  }
}

function timeLabel(ms) {
  try {
    return new Date(ms).toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
  } catch {
    return new Date(ms).toTimeString().slice(0, 5);
  }
}

/**
 * Draw the chat in `pane` and keep it live.
 * - `open()`: resolves to `{space, me}`, the data host's space of the chat and this
 *   account's pub (throws when there is none).
 * - `owner`: the space's owner pub, `ownerName` their name.
 * - `signal`: stop when it aborts (the card closed).
 */
export function mountChat(pane, { open, owner, ownerName, signal }) {
  pane.classList.add("chat-live");
  pane.innerHTML = `<ol class="chat-log" aria-live="polite"></ol><p class="chat-state note"></p>
    <form class="chat-form"><textarea class="chat-input" rows="1" maxlength="2000" spellcheck="true"></textarea>
    <button type="submit" class="chat-send"></button></form>`;
  const log = pane.querySelector(".chat-log");
  const state = pane.querySelector(".chat-state");
  const form = pane.querySelector(".chat-form");
  const input = pane.querySelector(".chat-input");
  const send = pane.querySelector(".chat-send");
  input.placeholder = L("gchat.placeholder");
  input.setAttribute("aria-label", L("gchat.placeholder"));
  send.textContent = L("gchat.send");
  const say = (text) => {
    state.textContent = text;
    state.hidden = !text;
  };
  say(L("gchat.setting_up"));
  input.disabled = send.disabled = true;

  let sp = null;
  let me = null;
  let seq = null;
  let names = new Map(); // pub → name
  let shown = ""; // what is drawn, to draw again only when it changes
  let member = false;
  let lastRecords = []; // the messages last drawn, to draw again when the names come

  // Names come from the space's members, which the server writes. They load after the
  // messages, and change when someone joins: the messages are drawn again with them.
  const loadNames = () =>
    sp
      .members()
      .then((ms) => {
        names = new Map(ms.map((m) => [m.pub, m.name]));
        draw(lastRecords);
      })
      .catch(() => {});

  // The owner's own records say `owner` as their author (the data host's view), others their pub.
  const nameOf = (pub) => (pub === me ? L("gchat.you") : pub === owner || pub === "owner" ? ownerName : names.get(pub) || L("gchat.someone"));

  function draw(records) {
    lastRecords = records;
    const msgs = records
      .filter((r) => r.value && typeof r.value.t === "string")
      .sort((a, b) => a.at - b.at || String(a.key).localeCompare(String(b.key)));
    const key = msgs.map((m) => m.key + m.at).join("|") + "#" + [...names].join();
    if (key === shown) return;
    shown = key;
    const atEnd = log.scrollHeight - log.scrollTop - log.clientHeight < 40;
    const items = [];
    let day = "";
    let last = null;
    for (const m of msgs) {
      const d = dayLabel(m.at);
      if (d !== day) {
        day = d;
        last = null;
        const li = document.createElement("li");
        li.className = "chat-day";
        li.textContent = d;
        items.push(li);
      }
      const mine = m.author === me || m.mine;
      const li = document.createElement("li");
      li.className = "chat-msg" + (mine ? " mine" : "");
      // Several in a row from one person: their name once ("You" for yours).
      const sameAsLast = last && last.author === m.author && m.at - last.at < 5 * 60000;
      if (!sameAsLast) {
        const who = document.createElement("span");
        who.className = "chat-who";
        who.textContent = mine ? L("gchat.you") : nameOf(m.author);
        li.append(who);
      }
      const text = document.createElement("span");
      text.className = "chat-text";
      text.textContent = m.value.t;
      const at = document.createElement("time");
      at.className = "chat-at";
      at.dateTime = new Date(m.at).toISOString();
      at.textContent = timeLabel(m.at);
      li.append(text, at);
      items.push(li);
      last = m;
    }
    log.replaceChildren(...items);
    if (!msgs.length) say(member ? L("gchat.empty") : state.textContent);
    else if (member) say("");
    if (atEnd || !items.length) log.scrollTop = log.scrollHeight;
  }

  async function look() {
    if (!sp) {
      ({ space: sp, me } = await open());
      loadNames();
    }
    const page = await sp.list(seq == null ? {} : { since: seq });
    if (page.unchanged) return;
    seq = page.seq;
    member = page.role === "member" || page.role === "owner";
    input.disabled = send.disabled = !member;
    if (!member) say(L("gchat.joining"));
    draw(page.collections.messages?.records || []);
  }

  let timer = 0;
  let namesAt = 0;
  const tick = async () => {
    if (signal?.aborted) return;
    try {
      await look();
      // The members can change while the card is open (someone joins).
      if (Date.now() - namesAt > 30000 && sp) {
        namesAt = Date.now();
        loadNames();
      }
    } catch (e) {
      const text = String(e?.message ?? e);
      say(/does not keep shared data|not available in this copy/.test(text) ? L("gchat.unavailable") : /shares nothing yet|cannot be reached/.test(text) ? L("gchat.setting_up") : text);
    }
    if (!signal?.aborted) timer = setTimeout(tick, document.hidden ? POLL * 6 : POLL);
  };
  signal?.addEventListener("abort", () => clearTimeout(timer));
  tick();

  const grow = () => {
    input.style.height = "auto";
    input.style.height = Math.min(input.scrollHeight, 140) + "px";
  };
  input.addEventListener("input", grow);
  input.addEventListener("keydown", (e) => {
    // Enter sends; Shift+Enter is a new line. The card's own Enter and Escape do not see it.
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      e.stopPropagation();
      form.requestSubmit();
    }
  });
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const t = input.value.trim();
    if (!t || !sp || !member) return;
    if (bytes(JSON.stringify({ t })) > MAX_BYTES) return say(L("gchat.too_long"));
    send.disabled = true;
    try {
      await sp.op({ op: "add", collection: "messages", value: { t } });
      input.value = "";
      grow();
      say("");
      seq = null;
      await look();
      log.scrollTop = log.scrollHeight;
    } catch (err) {
      say(String(err?.message ?? err));
    } finally {
      send.disabled = !member;
      input.focus();
    }
  });
}
