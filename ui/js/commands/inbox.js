// /send-app (Share > Send to…): send a copy of the app on screen to someone on the same server.
// /send-email (Share > Send by email…): write an email about it; the server sends it, or the system's email app.
// /app-people (Share > Who has its data…): the people the app's shared data is shared with; change or end it.
// /inbox (Share > View Inbox): the apps people sent you. Each one joins your library only when you accept it;
// declining throws it away. Above them, invitations to groups and requests to join yours (see groups.js).

import { call, status } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { ago } from "../core/util.js";
import { flash } from "../stage/layout.js";
import { front } from "../stage/tasks.js";
import { showOverlay } from "../overlays.js";
import { openCached } from "./app-files.js";
import { tileHue } from "./discover.js";
import { recountInbox } from "../inbox-watch.js";
import { membersOf, ownerPub, setRole, shareWith, unshare } from "../data/desktop.js";
import { groupInbox, groupInboxRows, openGroup } from "./groups.js";

const hasApp = () => !!(front.widget && front.widgetId);
const looksLikeEmail = (s) => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(s);

/** The card: the address, an optional note, Cancel and Send. It stays open on a refusal, with the server's reason. */
export const cmdSendApp = () => sendApp();

async function sendApp({ share = false } = {}) {
  const t = front;
  if (!hasApp()) return flash(L("msg.open_app_first"), true);
  const title = t.widgetTitle || "";
  // An app that keeps shared data (a tinker-shared block) can send it along, on GUN.
  const app = status?.storage === "api" ? await call("gun_current_app", { task: t.id }).catch(() => null) : null;
  // Its own data only: a copy someone shared with you (`space` names their key) is theirs to share.
  const mine = !app?.space || app.space.startsWith((await ownerPub().catch(() => "")) + "/");
  const canShare = !!(app?.uid && app.shared?.collections && mine);
  const to = await showOverlay("send-app", (card, close) => {
    card.classList.add("send-app");
    card.innerHTML = `<div><h2></h2><p class="sub"></p></div>
      <label class="send-field"><span></span><input class="send-to" type="email" maxlength="200" autocomplete="email" spellcheck="false" /></label>
      <label class="send-field"><span></span><textarea class="send-note" rows="3" maxlength="500" spellcheck="true"></textarea></label>
      <label class="send-share" hidden><input type="checkbox" class="send-share-box" /> <span></span></label>
      <p class="send-share-note sub" hidden></p>
      <p class="send-error" role="alert" hidden></p>
      <div class="actions"><button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="primary yes">${L("send.send")}<kbd>${L("help.k.enter")}</kbd></button></div>`;
    card.querySelector("h2").textContent = L("send.heading", { title });
    card.querySelector(".sub").textContent = L("send.sub");
    const [toLabel, noteLabel] = card.querySelectorAll(".send-field > span");
    toLabel.textContent = L("send.to");
    noteLabel.textContent = L("send.note");
    const input = card.querySelector(".send-to");
    const note = card.querySelector(".send-note");
    input.placeholder = L("send.to_placeholder");
    note.placeholder = L("send.note_placeholder");
    const shareRow = card.querySelector(".send-share");
    const shareBox = card.querySelector(".send-share-box");
    const shareNote = card.querySelector(".send-share-note");
    shareRow.querySelector("span").textContent = L("send.share_data");
    shareNote.textContent = L("send.share_data_note");
    shareRow.hidden = shareNote.hidden = !canShare;
    shareBox.checked = canShare && share;
    const error = card.querySelector(".send-error");
    const yes = card.querySelector(".yes");
    let busy = false;
    const sync = () => (yes.disabled = busy || !looksLikeEmail(input.value.trim()));
    input.addEventListener("input", () => ((error.hidden = true), sync()));
    sync();
    const go = async () => {
      if (yes.disabled) return;
      busy = true;
      sync();
      error.hidden = true;
      const address = input.value.trim();
      try {
        // Sharing the data: they become a member of the app's space first, so the copy
        // they accept can read and write it (docs/GUN-SHARED-DATA-DESIGN.md).
        let gun = null;
        if (canShare && shareBox.checked) {
          const person = await shareWith({ uid: app.uid, email: address, collections: app.shared.collections }).catch((e) => {
            throw /Nobody with that address/.test(String(e?.message ?? e)) ? new Error(L("send.share_data_none")) : e;
          });
          gun = `${person.owner}/${app.uid}`;
        }
        await call("send_current_app", { task: t.id, to: address, note: note.value, gun });
        close(address);
      } catch (e) {
        error.textContent = errText(e);
        error.hidden = false;
        busy = false;
        sync();
        input.focus();
      }
    };
    yes.addEventListener("click", go);
    card.querySelector(".cancel").addEventListener("click", () => close(null));
    input.focus();
    // Enter sends, from the note too; Shift+Enter makes a new line there.
    return { onEnter: go, onEscape: () => close(null) };
  });
  if (to) flash(L("send.sent", { title, to }));
}

/** First click arms the button, the second does it. */
function confirmable(btn, label, action) {
  let timer = 0;
  btn.addEventListener("click", async () => {
    if (!btn.classList.contains("armed")) {
      btn.classList.add("armed");
      btn.textContent = L("common.confirm");
      timer = setTimeout(() => {
        btn.classList.remove("armed");
        btn.textContent = label;
      }, 3000);
      return;
    }
    clearTimeout(timer);
    btn.disabled = true;
    try {
      await action();
    } catch (e) {
      btn.disabled = false;
      btn.classList.remove("armed");
      btn.textContent = label;
      flash(errText(e), true);
    }
  });
}

/**
 * /app-people (Share > Who has its data…): who the app's shared data (on GUN) is shared with.
 * The owner changes a person's role or stops sharing with them, and adds someone through
 * Send to… with "Share its data too" ticked (they need the app as well as the data). On a
 * copy shared with you it only shows who else has it.
 */
export async function cmdPeople() {
  const t = front;
  if (!hasApp()) return flash(L("msg.open_app_first"), true);
  const title = t.widgetTitle || "";
  let space;
  try {
    const app = await call("gun_current_app", { task: t.id });
    if (!app?.space && !app?.shared?.collections) return flash(L("people.no_data"), true);
    space = await membersOf(app);
  } catch (e) {
    return flash(errText(e), true);
  }
  const add = await showOverlay("app-people", (card, close) => {
    card.classList.add("wide", "people");
    card.innerHTML = `<div><h2></h2><p class="sub"></p></div>
      <ul class="lib-list people-list" role="list"></ul>
      <p class="note empty" hidden></p>
      <div class="actions"><button type="button" class="add" hidden></button>
      <button type="button" class="primary done">${L("common.done")}</button></div>`;
    card.querySelector("h2").textContent = L("people.heading", { title });
    card.querySelector(".sub").textContent = L(space.mine ? "people.sub" : "people.sub_member");
    const list = card.querySelector(".people-list");
    const empty = card.querySelector(".empty");
    const addBtn = card.querySelector(".add");
    addBtn.textContent = L("people.add");
    addBtn.hidden = !space.mine;
    addBtn.addEventListener("click", () => close(true));
    const ROLES = ["member", "viewer"];
    const nameOf = (m) => m.name || L("people.unnamed");

    const row = (m) => {
      const li = document.createElement("li");
      li.innerHTML = `<span class="body"><span class="t"></span><span class="p"></span></span><span class="people-acts"></span>`;
      li.querySelector(".t").textContent = nameOf(m);
      const key = li.querySelector(".p");
      key.textContent = L("people.key", { key: m.pub.slice(0, 10) });
      key.title = m.pub;
      const acts = li.querySelector(".people-acts");
      if (!space.mine) {
        const role = document.createElement("span");
        role.className = "people-role";
        role.textContent = L(`people.role.${ROLES.includes(m.role) ? m.role : "member"}`);
        acts.append(role);
        return li;
      }
      const pick = document.createElement("select");
      pick.className = "people-role";
      pick.setAttribute("aria-label", L("people.role"));
      for (const r of ROLES) pick.append(new Option(L(`people.role.${r}`), r, false, m.role === r));
      pick.addEventListener("change", async () => {
        const was = m.role;
        pick.disabled = true;
        try {
          await setRole(space.uid, m, pick.value);
          m.role = pick.value;
          flash(L("people.role_changed", { name: nameOf(m) }));
        } catch (e) {
          pick.value = was;
          flash(errText(e), true);
        } finally {
          pick.disabled = false;
        }
      });
      const remove = document.createElement("button");
      remove.type = "button";
      remove.className = "del";
      remove.textContent = L("people.remove");
      remove.title = L("people.remove.title");
      confirmable(remove, L("people.remove"), async () => {
        await unshare(space.uid, m.pub);
        space.members = space.members.filter((x) => x.pub !== m.pub);
        li.classList.add("gone");
        setTimeout(render, 180);
      });
      acts.append(pick, remove);
      return li;
    };

    const render = () => {
      empty.hidden = space.members.length > 0;
      empty.textContent = L(space.mine ? "people.empty" : "people.empty_member");
      list.replaceChildren(...space.members.map(row));
    };

    card.querySelector(".done").addEventListener("click", () => close(false));
    render();
    card.querySelector(".done").focus();
    return { onEscape: () => close(false) };
  });
  if (add) await sendApp({ share: true });
}

/** A `mailto:` address; line breaks as CRLF, as the format asks. */
function mailto(to, subject, body) {
  const enc = (s) => encodeURIComponent(s.replace(/\r?\n/g, "\r\n"));
  const to_ = to.split(/[,;\s]+/).filter(Boolean).map((a) => encodeURIComponent(a).replace("%40", "@")).join(",");
  return `mailto:${to_}?subject=${enc(subject)}&body=${enc(body)}`;
}

/**
 * /send-email (Share > Send by email…): the card writes an email about the app on screen. When the
 * library's server sends email (`status.mail`), it goes from there in your name and the server keeps
 * it; otherwise it opens in the system's email app, to send from there. A published app's email
 * carries the page's address.
 */
export async function cmdSendEmail() {
  const t = front;
  if (!hasApp()) return flash(L("msg.open_app_first"), true);
  const title = t.widgetTitle || "";
  const viaServer = !!status?.mail;
  const done = await showOverlay("send-email", (card, close) => {
    card.classList.add("send-app");
    card.innerHTML = `<div><h2></h2><p class="sub"></p></div>
      <label class="send-field"><span></span><input class="send-to" type="email" multiple maxlength="400" autocomplete="email" spellcheck="false" /></label>
      <label class="send-field"><span></span><input class="send-subject" type="text" maxlength="200" /></label>
      <label class="send-field"><span></span><textarea class="send-note" rows="6" maxlength="5000" spellcheck="true"></textarea></label>
      <p class="send-error" role="alert" hidden></p>
      <div class="actions"><button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="primary yes">${L(viaServer ? "email.send" : "email.open")}<kbd>${L("help.k.enter")}</kbd></button></div>`;
    card.querySelector("h2").textContent = L("email.heading", { title });
    const sub = card.querySelector(".sub");
    const how = L(viaServer ? "email.sub_server" : "email.sub");
    sub.textContent = how;
    const [toLabel, subjectLabel, bodyLabel] = card.querySelectorAll(".send-field > span");
    // Your email app lets you choose the address there; the server needs it now.
    toLabel.textContent = L(viaServer ? "send.to" : "email.to");
    subjectLabel.textContent = L("email.subject");
    bodyLabel.textContent = L("email.body");
    const input = card.querySelector(".send-to");
    const subject = card.querySelector(".send-subject");
    const body = card.querySelector(".send-note");
    input.placeholder = L("send.to_placeholder");
    subject.value = title;
    body.value = L("email.body_default", { title });
    const error = card.querySelector(".send-error");
    const yes = card.querySelector(".yes");
    const addresses = () => input.value.split(/[,;\s]+/).filter(Boolean);
    let busy = false;
    const sync = () => {
      const to = addresses();
      yes.disabled =
        busy || !to.every(looksLikeEmail) || (viaServer && (!to.length || !subject.value.trim() || !body.value.trim()));
    };
    for (const el of [input, subject, body]) el.addEventListener("input", () => ((error.hidden = true), sync()));
    sync();
    // A published app: its page's address goes in the message, unless it was already edited.
    let edited = false;
    body.addEventListener("input", () => (edited = true), { once: true });
    call("current_app_pages", { task: t.id })
      .then((pages) => {
        const url = pages.find((p) => p.url)?.url;
        if (!url || !card.isConnected) return;
        sub.textContent = `${how} ${L("email.link_added")}`;
        if (!edited) body.value = L("email.body_published", { title, url });
      })
      .catch(() => {}); // signed out or offline: the message goes without a link
    const go = async () => {
      if (yes.disabled) return;
      busy = true;
      sync();
      error.hidden = true;
      try {
        if (viaServer) {
          await call("send_email", { to: addresses(), subject: subject.value.trim(), body: body.value });
          close(addresses().join(", "));
        } else {
          await call("open_email", { url: mailto(input.value.trim(), subject.value.trim(), body.value) });
          close(true);
        }
      } catch (e) {
        error.textContent = errText(e);
        error.hidden = false;
        busy = false;
        sync();
      }
    };
    yes.addEventListener("click", go);
    card.querySelector(".cancel").addEventListener("click", () => close(null));
    input.focus();
    // Enter sends (or opens) it, from the message too; Shift+Enter makes a new line there.
    return { onEnter: go, onEscape: () => close(null) };
  });
  if (typeof done === "string") flash(L("email.sent", { title, to: done }));
  else if (done) flash(L("email.opened"));
}

/** The picture of a sent app, or the coloured tile with its initial (as in the gallery). */
function thumbEl(item) {
  const pic = document.createElement("span");
  pic.className = "inbox-pic";
  if (item.thumb) {
    const img = document.createElement("img");
    img.alt = "";
    img.src = item.thumb;
    pic.append(img);
  } else {
    const hue = tileHue(item.title);
    pic.classList.add("tile");
    pic.style.background = `linear-gradient(135deg, hsl(${hue} 70% 62%), hsl(${(hue + 40) % 360} 65% 48%))`;
    pic.textContent = [...item.title.trim()][0]?.toUpperCase() || "?";
  }
  return pic;
}

export async function cmdInbox() {
  let items;
  try {
    items = await call("inbox_list", { pictures: false });
  } catch (e) {
    return flash(errText(e), true);
  }
  const groupWaiting = await groupInbox();
  let chosen = null; // the app to open once the card has closed
  let chosenGroup = null; // or the group just joined
  // The list comes without pictures: a row asks for its own when it comes near the view.
  const seen = new IntersectionObserver(
    (entries) => {
      for (const e of entries) {
        if (!e.isIntersecting) continue;
        seen.unobserve(e.target);
        const { item } = e.target;
        call("inbox_thumb", { id: item.id })
          .then((thumb) => {
            item.pictureAsked = true;
            if (!thumb) return;
            item.thumb = thumb;
            const pic = e.target.querySelector(".inbox-pic");
            if (pic) pic.replaceWith(thumbEl(item));
          })
          .catch(() => {});
      }
    },
    { rootMargin: "300px" }
  );
  await showOverlay("inbox", (card, close) => {
    card.classList.add("wide", "inbox");
    card.innerHTML = `<div><h2>${L("inbox.heading")}</h2><p class="sub"></p></div>
      <section class="ginbox-sec" hidden><h3>${L("ginbox.heading")}</h3><ul class="lib-list inbox-list ginbox-list" role="list"></ul></section>
      <h3 class="apps-h" hidden>${L("inbox.apps")}</h3>
      <ul class="lib-list inbox-list apps-list" role="list"></ul>
      <p class="note empty" hidden></p>
      <div class="actions"><button type="button" class="primary done">${L("common.done")}</button></div>`;
    const sub = card.querySelector(".sub");
    const list = card.querySelector(".apps-list");
    const groupRows = groupInboxRows(groupWaiting, { openIt: (id) => ((chosenGroup = id), close(null)) });
    card.querySelector(".ginbox-list").replaceChildren(...groupRows);
    card.querySelector(".ginbox-sec").hidden = !groupRows.length;
    const empty = card.querySelector(".empty");
    // Accepted this time the card is open: shown as in the library, with Open, until the card closes.
    const accepted = new Map(); // inbox id -> app id

    const waiting = () => items.filter((i) => !accepted.has(i.id)).length;
    const paintSub = () => {
      const n = waiting();
      sub.textContent = n ? L("count.inbox", { n }) : groupRows.length ? "" : L("inbox.sub_none");
      empty.hidden = items.length > 0 || groupRows.length > 0;
      empty.textContent = L("inbox.empty");
      card.querySelector(".apps-h").hidden = !(items.length && groupRows.length);
    };

    const row = (item) => {
      const li = document.createElement("li");
      li.innerHTML = `<span class="body"><span class="t"></span><span class="p from"></span><span class="inbox-note" hidden></span></span>
        <span class="inbox-acts"></span>`;
      li.prepend(thumbEl(item));
      if (!item.thumb && !item.pictureAsked) {
        li.item = item;
        seen.observe(li);
      }
      li.querySelector(".t").textContent = item.title;
      const from = li.querySelector(".from");
      from.textContent = L("inbox.from", { name: item.from_name || item.from_email, when: ago(item.sent_at) });
      from.title = item.from_email;
      if (item.note) {
        const n = li.querySelector(".inbox-note");
        n.textContent = item.note;
        n.hidden = false;
      }
      const acts = li.querySelector(".inbox-acts");
      if (accepted.has(item.id)) {
        li.classList.add("accepted");
        const done = document.createElement("span");
        done.className = "inbox-done";
        done.textContent = L("inbox.in_library");
        const open = document.createElement("button");
        open.type = "button";
        open.className = "open";
        open.textContent = L("common.open");
        open.addEventListener("click", () => {
          chosen = accepted.get(item.id);
          close(null);
        });
        acts.append(done, open);
        return li;
      }
      const decline = document.createElement("button");
      decline.type = "button";
      decline.className = "del";
      decline.textContent = L("inbox.decline");
      decline.title = L("inbox.decline.title");
      const accept = document.createElement("button");
      accept.type = "button";
      accept.className = "accept";
      accept.textContent = L("inbox.accept");
      accept.title = L("inbox.accept.title");
      confirmable(decline, L("inbox.decline"), async () => {
        await call("inbox_decline", { id: item.id });
        items = items.filter((x) => x.id !== item.id);
        li.classList.add("gone");
        setTimeout(render, 180);
      });
      accept.addEventListener("click", async () => {
        accept.disabled = decline.disabled = true;
        try {
          const res = await call("inbox_accept", { id: item.id });
          accepted.set(item.id, res.app_id);
          flash(L("inbox.accepted", { title: res.title }));
          li.replaceWith(row(item));
          paintSub();
        } catch (e) {
          accept.disabled = decline.disabled = false;
          flash(errText(e), true);
        }
      });
      acts.append(decline, accept);
      return li;
    };

    const render = () => {
      paintSub();
      list.replaceChildren(...items.map(row));
    };

    card.querySelector(".done").addEventListener("click", () => close(null));
    render();
    (list.querySelector(".accept") || card.querySelector(".done")).focus();
    return { onEscape: () => close(null) };
  });
  seen.disconnect();
  recountInbox();
  if (chosen != null) await openCached(chosen).catch((e) => flash(errText(e), true));
  else if (chosenGroup) await openGroup(chosenGroup);
}
