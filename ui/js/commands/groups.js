// The Groups menu (docs/GROUPS-DESIGN.md), on a library on a server:
// /groups (My groups…): the groups you are in; opening one shows its chat on the left and its gallery on the right.
// /new-group (New group…): a name and the addresses to invite; people without an account get an email.
// /join-group (Join a group…): ask whoever made a group, by its name and their address, to let you in.
// /share-to-group (Share this app with a group…): the app on screen goes into a group's gallery.
// /group-invitations (Invitations and requests…): accept, refuse or block; the Inbox shows the same.
// /blocked (Blocked people…): nothing from them reaches you; unblock them here.

import { call, callQuietly } from "../core/api.js";
import { errText, L } from "../core/i18n.js";
import { ago } from "../core/util.js";
import { flash } from "../stage/layout.js";
import { front } from "../stage/tasks.js";
import { picker, showOverlay } from "../overlays.js";
import { openCached } from "./app-files.js";
import { tileHue } from "./discover.js";
import { mountChat } from "../data/group-chat.js";
import { groupChat } from "../data/desktop.js";

const hasApp = () => !!(front.widget && front.widgetId);
const looksLikeEmail = (s) => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(s);
const addressesIn = (text) => text.split(/[\s,;]+/).map((s) => s.trim()).filter(Boolean);
const enc = encodeURIComponent;

/** One call to the server's groups (`/v1/groups…`, `/v1/blocks…`). */
export const groupCall = (method, path, body = null) => call("group_call", { method, path, body });

// ---- who wants to know when the groups change (the menu's Open a group, the inbox's dot)
const watchers = new Set();
export const onGroupsChanged = (fn) => watchers.add(fn);
const changed = () => watchers.forEach((fn) => { try { fn(); } catch {} });

/** The groups you are in, by name; none when the server cannot be reached. */
export const myGroups = () => callQuietly("group_call", { method: "GET", path: "/v1/groups", body: null }).catch(() => []);

/** First click arms the button, the second does it. */
export function armed(btn, label, action) {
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

const button = (cls, text, title = "") => {
  const b = document.createElement("button");
  b.type = "button";
  b.className = cls;
  b.textContent = text;
  if (title) b.title = title;
  return b;
};

/** The coloured tile with an app's initial, as in the gallery. */
function tileFor(title) {
  const t = document.createElement("span");
  t.className = "tile";
  const hue = tileHue(title);
  t.style.background = `linear-gradient(135deg, hsl(${hue} 70% 62%), hsl(${(hue + 40) % 360} 65% 48%))`;
  const i = document.createElement("span");
  i.className = "initial";
  i.textContent = [...(title.trim() || "?")][0].toUpperCase();
  t.append(i);
  return t;
}

// ---------------------------------------------------------------- My groups

/** /groups: the groups you are in. Choosing one opens its card. */
export async function cmdGroups() {
  let groups;
  try {
    groups = await groupCall("GET", "/v1/groups");
  } catch (e) {
    return flash(errText(e), true);
  }
  const waiting = await groupCall("GET", "/v1/groups/invitations").catch(() => ({ invitations: [], requests: [] }));
  const pick = await showOverlay("groups", (card, close) => {
    card.classList.add("wide", "groups");
    card.innerHTML = `<div><h2>${L("groups.heading")}</h2><p class="sub">${L("groups.sub")}</p></div>
      <ul class="lib-list groups-list" role="list"></ul>
      <p class="note empty" hidden></p>
      <div class="actions"><button type="button" class="waiting" hidden></button><button type="button" class="join"></button>
      <button type="button" class="new"></button><button type="button" class="primary done">${L("common.done")}</button></div>`;
    const list = card.querySelector(".groups-list");
    const empty = card.querySelector(".empty");
    empty.textContent = L("groups.empty");
    empty.hidden = groups.length > 0;
    const n = waiting.invitations.length + waiting.requests.length;
    const w = card.querySelector(".waiting");
    w.hidden = !n;
    w.textContent = `${L("groups.invitations")} (${n})`;
    w.addEventListener("click", () => close({ go: "invitations" }));
    card.querySelector(".join").textContent = L("groups.join");
    card.querySelector(".join").addEventListener("click", () => close({ go: "join" }));
    card.querySelector(".new").textContent = L("groups.new");
    card.querySelector(".new").addEventListener("click", () => close({ go: "new" }));
    card.querySelector(".done").addEventListener("click", () => close(null));
    list.replaceChildren(
      ...groups.map((g) => {
        const li = document.createElement("li");
        li.tabIndex = 0;
        li.innerHTML = `<span class="body"><span class="t"></span><span class="p"></span></span><span class="groups-acts"></span>`;
        li.prepend(tileFor(g.name));
        li.querySelector(".t").textContent = g.name;
        const owner = g.role === "owner" ? L("groups.made_by_you") : L("groups.made_by", { name: g.owner_name || g.owner_email });
        li.querySelector(".p").textContent = `${owner} · ${L("count.group_members", { n: g.members })}`;
        if (g.requests) {
          const r = document.createElement("span");
          r.className = "groups-badge";
          r.textContent = L("count.group_requests", { n: g.requests });
          li.querySelector(".groups-acts").append(r);
        }
        const open = () => close({ go: "group", id: g.id });
        li.addEventListener("click", open);
        li.addEventListener("keydown", (e) => e.key === "Enter" && (e.preventDefault(), e.stopPropagation(), open()));
        return li;
      })
    );
    (list.querySelector("li") || card.querySelector(".new")).focus();
    return { onEscape: () => close(null) };
  });
  if (!pick) return;
  if (pick.go === "group") return openGroup(pick.id);
  if (pick.go === "new") return cmdNewGroup();
  if (pick.go === "join") return cmdJoinGroup();
  if (pick.go === "invitations") return cmdGroupInvitations();
}

// ---------------------------------------------------------------- one group

/** The card of one group: its chat on the left, its gallery on the right, its members a click away. */
export async function openGroup(id) {
  let group;
  try {
    group = await groupCall("GET", `/v1/groups/${enc(id)}`);
  } catch (e) {
    return flash(errText(e), true);
  }
  const owner = group.role === "owner";
  let apps = await groupCall("GET", `/v1/groups/${enc(id)}/apps`).catch(() => []);
  const next = await showOverlay("group", (card, close, signal) => {
    card.classList.add("wide", "group");
    card.innerHTML = `<div class="group-head"><div><h2></h2><p class="sub"></p></div>
        <div class="group-tools"><button type="button" class="members-btn"></button></div></div>
      <section class="group-members" hidden><ul class="lib-list members-list" role="list"></ul></section>
      <div class="group-body">
        <section class="group-chat" aria-label=""><h3></h3><div class="chat-pane"><p class="note"></p></div></section>
        <section class="group-gallery"><div class="gallery-head"><h3></h3><button type="button" class="share-app"></button></div>
          <ul class="dlist gallery" role="list"></ul><p class="note empty" hidden></p></section>
      </div>
      <div class="actions"><button type="button" class="primary done">${L("common.done")}</button></div>`;
    const sub = card.querySelector(".sub");
    const paintHead = () => {
      card.querySelector("h2").textContent = group.name;
      const by = owner ? L("groups.made_by_you") : L("groups.made_by", { name: group.owner_name || group.owner_email });
      sub.textContent = `${by} · ${L("count.group_members", { n: group.members.length })}`;
    };
    paintHead();
    const chat = card.querySelector(".group-chat");
    chat.setAttribute("aria-label", L("group.chat"));
    chat.querySelector("h3").textContent = L("group.chat");
    const pane = chat.querySelector(".chat-pane");
    if (group.chat) {
      mountChat(pane, {
        open: () => groupChat(group.chat),
        owner: group.chat.split("/")[0],
        ownerName: group.owner_name || group.owner_email,
        signal,
      });
    } else {
      pane.querySelector(".note").textContent = L("gchat.unavailable");
    }

    // ---- members, with the owner's tools
    const tools = card.querySelector(".group-tools");
    const membersBtn = card.querySelector(".members-btn");
    const membersSec = card.querySelector(".group-members");
    const membersList = card.querySelector(".members-list");
    membersBtn.textContent = L("group.members");
    membersBtn.setAttribute("aria-expanded", "false");
    membersBtn.addEventListener("click", () => {
      membersSec.hidden = !membersSec.hidden;
      membersBtn.setAttribute("aria-expanded", String(!membersSec.hidden));
    });
    if (owner) {
      const invite = button("invite", L("group.invite"));
      invite.addEventListener("click", () => close({ go: "invite" }));
      const rename = button("rename", L("group.rename"));
      rename.addEventListener("click", () => close({ go: "rename" }));
      const del = button("del", L("group.delete"), L("group.delete_confirm", { name: group.name }));
      armed(del, L("group.delete"), async () => {
        await groupCall("DELETE", `/v1/groups/${enc(id)}`);
        flash(L("group.deleted", { name: group.name }));
        changed();
        close(null);
      });
      tools.append(invite, rename, del);
    } else {
      const leave = button("del", L("group.leave"), L("group.leave_confirm", { name: group.name }));
      armed(leave, L("group.leave"), async () => {
        await groupCall("DELETE", `/v1/groups/${enc(id)}/members/me`);
        flash(L("group.left", { name: group.name }));
        changed();
        close(null);
      });
      tools.append(leave);
    }
    const paintMembers = () => {
      const rows = group.members.map((m) => {
        const li = document.createElement("li");
        li.innerHTML = `<span class="body"><span class="t"></span><span class="p"></span></span><span class="member-acts"></span>`;
        li.querySelector(".t").textContent = m.name || m.email;
        li.querySelector(".p").textContent = `${m.email} · ${m.role === "owner" ? L("groups.role.owner") : L("group.joined", { when: ago(m.joined_at) })}`;
        if (owner && m.role !== "owner") {
          const rm = button("del", L("group.remove_member"), L("group.remove_member.title"));
          armed(rm, L("group.remove_member"), async () => {
            await groupCall("DELETE", `/v1/groups/${enc(id)}/members/${enc(m.id)}`);
            group.members = group.members.filter((x) => x.id !== m.id);
            apps = apps.filter((a) => a.owner_id !== m.id);
            flash(L("group.removed", { name: m.name || m.email }));
            paintHead();
            paintMembers();
            paintGallery();
          });
          li.querySelector(".member-acts").append(rm);
        }
        return li;
      });
      for (const inv of group.invites || []) {
        const li = document.createElement("li");
        li.className = "pending";
        li.innerHTML = `<span class="body"><span class="t"></span><span class="p"></span></span><span class="member-acts"></span>`;
        li.querySelector(".t").textContent = inv.email;
        li.querySelector(".p").textContent = L(inv.external ? "group.invited_email" : "group.invited", { when: ago(inv.sent_at) });
        const back = button("del", L("group.cancel_invite"), L("group.cancel_invite.title"));
        armed(back, L("group.cancel_invite"), async () => {
          await groupCall("DELETE", `/v1/groups/${enc(id)}/invites/${inv.id}`);
          group.invites = group.invites.filter((x) => x.id !== inv.id);
          flash(L("group.cancelled", { email: inv.email }));
          paintMembers();
        });
        li.querySelector(".member-acts").append(back);
        rows.push(li);
      }
      membersList.replaceChildren(...rows);
    };
    paintMembers();

    // ---- the gallery
    const gallery = card.querySelector(".group-gallery");
    gallery.querySelector("h3").textContent = L("group.gallery");
    const shareBtn = gallery.querySelector(".share-app");
    shareBtn.textContent = L("group.share_app");
    shareBtn.addEventListener("click", () => close({ go: "share" }));
    const list = gallery.querySelector(".dlist");
    const empty = gallery.querySelector(".empty");
    const thumbs = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (!e.isIntersecting) continue;
          thumbs.unobserve(e.target);
          const a = e.target.app;
          groupCall("GET", `/v1/groups/${enc(id)}/apps/${enc(a.owner_id)}/${a.app_id}/thumb`)
            .then((t) => {
              if (typeof t !== "string" || !t.startsWith("data:image/")) return;
              const tile = e.target.querySelector(".tile");
              tile.style.background = `center / cover no-repeat url("${t}")`;
              tile.querySelector(".initial").textContent = "";
            })
            .catch(() => {}); // no picture: the coloured tile stays
        }
      },
      { rootMargin: "300px" }
    );
    const paintGallery = () => {
      thumbs.disconnect();
      empty.textContent = L("group.gallery_empty");
      empty.hidden = apps.length > 0;
      list.replaceChildren(
        ...apps.map((a) => {
          const li = document.createElement("li");
          li.tabIndex = 0;
          li.title = L("group.open.title");
          li.innerHTML = `<span class="body"><span class="t"></span><span class="by"></span><span class="p"></span></span>`;
          li.prepend(tileFor(a.title));
          li.app = a;
          li.classList.toggle("mine", a.mine);
          li.querySelector(".t").textContent = a.title;
          li.querySelector(".by").textContent = `${a.mine ? L("group.by_you") : L("group.by", { name: a.owner_name })} · ${ago(a.shared_at)}`;
          const p = li.querySelector(".p");
          p.textContent = a.description;
          p.hidden = !a.description;
          if (a.mine || owner) {
            const out = button("del", L("group.unshare"), L("group.unshare.title"));
            out.addEventListener("keydown", (e) => e.stopPropagation());
            // Not the row's click (it opens the app). Not in the capture phase: stopped
            // there, the button's own listener below (armed's) would never run.
            out.addEventListener("click", (e) => e.stopPropagation());
            armed(out, L("group.unshare"), async () => {
              await groupCall("DELETE", `/v1/groups/${enc(id)}/apps/${enc(a.owner_id)}/${a.app_id}`);
              apps = apps.filter((x) => x !== a);
              flash(L("group.unshared", { title: a.title }));
              li.classList.add("gone");
              setTimeout(paintGallery, 180);
            });
            li.append(out);
          }
          const open = () => close({ go: "open", app: a });
          li.addEventListener("click", open);
          li.addEventListener("keydown", (e) => e.key === "Enter" && (e.preventDefault(), e.stopPropagation(), open()));
          thumbs.observe(li);
          return li;
        })
      );
    };
    paintGallery();
    card.querySelector(".done").addEventListener("click", () => close(null));
    card.querySelector(".done").focus();
    return { onEscape: () => close(null) };
  });
  if (!next) return;
  if (next.go === "invite") return inviteCard(group);
  if (next.go === "rename") return renameGroup(group);
  if (next.go === "share") return shareFromLibrary(group);
  if (next.go === "open") {
    try {
      const copied = await call("group_app_open", { group: id, owner: next.app.owner_id, app: next.app.app_id, mine: next.app.mine });
      await openCached(copied.app_id);
    } catch (e) {
      flash(errText(e), true);
    }
  }
}

async function renameGroup(group) {
  const got = await showOverlay("group-rename", (card, close) => {
    card.classList.add("send-app");
    card.innerHTML = `<div><h2>${L("group.rename_heading")}</h2></div>
      <label class="send-field"><span>${L("group.name")}</span><input class="send-to" type="text" maxlength="60" /></label>
      <p class="send-error" role="alert" hidden></p>
      <div class="actions"><button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="primary yes">${L("common.save")}<kbd>${L("help.k.enter")}</kbd></button></div>`;
    const input = card.querySelector("input");
    input.value = group.name;
    const error = card.querySelector(".send-error");
    const go = async () => {
      try {
        const s = await groupCall("PATCH", `/v1/groups/${enc(group.id)}`, { name: input.value });
        close(s);
      } catch (e) {
        error.textContent = errText(e);
        error.hidden = false;
      }
    };
    card.querySelector(".yes").addEventListener("click", go);
    card.querySelector(".cancel").addEventListener("click", () => close(null));
    input.select();
    return { onEnter: go, onEscape: () => close(null) };
  });
  if (got) {
    flash(L("group.renamed", { name: got.name }));
    changed();
  }
  return openGroup(group.id);
}

/** Share one of your library's apps with this group, from its card. */
async function shareFromLibrary(group) {
  let mine = [];
  try {
    mine = await call("list_app_briefs", { limit: 500 });
  } catch (e) {
    flash(errText(e), true);
  }
  if (!mine.length) {
    flash(L("group.share_none"), true);
    return openGroup(group.id);
  }
  const app = await picker({
    heading: L("group.share_pick", { name: group.name }),
    items: mine.map((a) => ({ value: String(a.id), label: a.title || "?" })),
    filter: mine.length > 8,
  });
  if (app) {
    try {
      await groupCall("POST", `/v1/groups/${enc(group.id)}/apps`, { app: Number(app) });
      flash(L("group.shared", { title: mine.find((a) => String(a.id) === app)?.title || "", name: group.name }));
    } catch (e) {
      flash(errText(e), true);
    }
  }
  return openGroup(group.id);
}

// ---------------------------------------------------------------- new group, inviting

/** /new-group: a name, the addresses to invite, and a message for the people who get an email. */
export const cmdNewGroup = () => inviteCard(null);

async function inviteCard(group) {
  const lang = window.i18n.lang();
  const result = await showOverlay("new-group", (card, close) => {
    card.classList.add("send-app", "new-group");
    card.innerHTML = `<div><h2></h2><p class="sub">${L("newgroup.sub")}</p></div>
      <label class="send-field name-field"><span>${L("group.name")}</span><input class="group-name" type="text" maxlength="60" /></label>
      <label class="send-field"><span>${L("newgroup.emails")}</span><textarea class="group-emails" rows="3" spellcheck="false"></textarea></label>
      <p class="sub small">${L("newgroup.emails_note")}</p>
      <label class="send-field"><span>${L("newgroup.message")}</span><textarea class="send-note" rows="3" maxlength="1000" spellcheck="true"></textarea></label>
      <p class="send-error" role="alert" hidden></p>
      <div class="actions"><button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="primary yes"></button></div>`;
    card.querySelector("h2").textContent = group ? L("invite.heading", { name: group.name }) : L("newgroup.heading");
    const name = card.querySelector(".group-name");
    const emails = card.querySelector(".group-emails");
    const message = card.querySelector(".send-note");
    card.querySelector(".name-field").hidden = !!group;
    name.placeholder = L("newgroup.name_placeholder");
    emails.placeholder = L("newgroup.emails_placeholder");
    message.placeholder = L("newgroup.message_placeholder");
    const yes = card.querySelector(".yes");
    yes.innerHTML = `${L(group ? "invite.send" : "newgroup.create")}<kbd>${L("help.k.enter")}</kbd>`;
    const error = card.querySelector(".send-error");
    let busy = false;
    const sync = () => {
      const list = addressesIn(emails.value);
      yes.disabled = busy || (group ? !list.length : !name.value.trim()) || list.length > 20;
    };
    for (const el of [name, emails, message]) el.addEventListener("input", () => ((error.hidden = true), sync()));
    sync();
    const go = async () => {
      if (yes.disabled) return;
      busy = true;
      sync();
      try {
        const list = addressesIn(emails.value);
        if (group) {
          const invites = await groupCall("POST", `/v1/groups/${enc(group.id)}/invites`, { emails: list, message: message.value, lang });
          close({ group, invites });
        } else {
          const made = await groupCall("POST", "/v1/groups", { name: name.value, emails: list, message: message.value, lang });
          close(made);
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
    (group ? emails : name).focus();
    // Enter makes the group from the name field; in the lists, Enter is a new line.
    return { onEnter: () => document.activeElement === name && go(), onEscape: () => close(null) };
  });
  if (!result) return group ? openGroup(group.id) : undefined;
  if (!group) {
    flash(L("newgroup.made", { name: result.group.name }));
    changed();
  }
  if (result.invites.length) await outcomesCard(result.group.name, result.invites);
  return openGroup(result.group.id);
}

/** What became of each address of an invitation. */
function outcomesCard(name, invites) {
  return showOverlay("group-invited", (card, close) => {
    card.classList.add("wide", "group-invited");
    card.innerHTML = `<div><h2></h2></div><ul class="lib-list" role="list"></ul>
      <div class="actions"><button type="button" class="primary done">${L("common.done")}</button></div>`;
    card.querySelector("h2").textContent = L("invite.results_heading", { name });
    card.querySelector("ul").replaceChildren(
      ...invites.map((o) => {
        const li = document.createElement("li");
        li.className = `outcome ${o.outcome}`;
        li.innerHTML = `<span class="body"><span class="t"></span><span class="p"></span></span>`;
        li.querySelector(".t").textContent = o.email;
        li.querySelector(".p").textContent = L(`invite.outcome.${o.outcome}`);
        return li;
      })
    );
    const done = card.querySelector(".done");
    done.addEventListener("click", () => close(null));
    done.focus();
    return { onEnter: () => close(null) };
  });
}

// ---------------------------------------------------------------- joining

/** /join-group: the group's name and its maker's address. The answer is the same whether it exists or not. */
export async function cmdJoinGroup() {
  const sent = await showOverlay("join-group", (card, close) => {
    card.classList.add("send-app");
    card.innerHTML = `<div><h2>${L("join.heading")}</h2><p class="sub">${L("join.sub")}</p></div>
      <label class="send-field"><span>${L("join.name")}</span><input class="group-name" type="text" maxlength="60" /></label>
      <label class="send-field"><span>${L("join.owner")}</span><input class="send-to" type="email" maxlength="200" spellcheck="false" /></label>
      <label class="send-field"><span>${L("join.note")}</span><textarea class="send-note" rows="2" maxlength="500"></textarea></label>
      <p class="send-error" role="alert" hidden></p>
      <div class="actions"><button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="primary yes">${L("join.send")}<kbd>${L("help.k.enter")}</kbd></button></div>`;
    const name = card.querySelector(".group-name");
    const owner = card.querySelector(".send-to");
    const note = card.querySelector(".send-note");
    owner.placeholder = L("send.to_placeholder");
    note.placeholder = L("join.note_placeholder");
    const yes = card.querySelector(".yes");
    const error = card.querySelector(".send-error");
    const sync = () => (yes.disabled = !name.value.trim() || !looksLikeEmail(owner.value.trim()));
    for (const el of [name, owner]) el.addEventListener("input", () => ((error.hidden = true), sync()));
    sync();
    const go = async () => {
      if (yes.disabled) return;
      yes.disabled = true;
      try {
        await groupCall("POST", "/v1/groups/join", { name: name.value, owner_email: owner.value.trim(), note: note.value });
        close(true);
      } catch (e) {
        error.textContent = errText(e);
        error.hidden = false;
        sync();
      }
    };
    yes.addEventListener("click", go);
    card.querySelector(".cancel").addEventListener("click", () => close(null));
    name.focus();
    return { onEnter: go, onEscape: () => close(null) };
  });
  if (sent) flash(L("join.sent"));
}

// ---------------------------------------------------------------- sharing the app on screen

/** /share-to-group: the app on screen goes into the gallery of the group you choose. */
export async function cmdShareToGroup() {
  const t = front;
  if (!hasApp()) return flash(L("msg.open_app_first"), true);
  const title = t.widgetTitle || "";
  let groups;
  try {
    groups = await groupCall("GET", "/v1/groups");
  } catch (e) {
    return flash(errText(e), true);
  }
  if (!groups.length) return flash(L("sharegroup.none"), true);
  const id = await picker({
    heading: L("sharegroup.heading", { title }),
    items: groups.map((g) => ({ value: g.id, label: g.name, detail: L("count.group_members", { n: g.members }) })),
    filter: groups.length > 8,
  });
  if (!id) return;
  try {
    await call("group_share_current_app", { task: t.id, group: id });
    flash(L("group.shared", { title, name: groups.find((g) => g.id === id)?.name || "" }));
  } catch (e) {
    flash(errText(e), true);
  }
}

// ---------------------------------------------------------------- invitations and requests

/**
 * The rows of the invitations waiting for you and of the requests to join your groups, each
 * with its answers, for the Invitations card and for the Inbox. `onAnswered` runs after each
 * answer; `openIt(id)` opens a group just joined.
 */
export function groupInboxRows(waiting, { onAnswered = () => {}, openIt } = {}) {
  const rows = [];
  const answer = async (li, path, how, said) => {
    const got = await groupCall("POST", path, { answer: how });
    li.classList.add("answered");
    const acts = li.querySelector(".inbox-acts");
    acts.replaceChildren();
    const done = document.createElement("span");
    done.className = "inbox-done";
    done.textContent = said(got);
    acts.append(done);
    if (how === "accept" && got?.id && openIt) {
      const open = button("open", L("common.open"));
      open.addEventListener("click", () => openIt(got.id));
      acts.append(open);
    }
    changed();
    onAnswered();
  };
  const row = (title, line, note) => {
    const li = document.createElement("li");
    li.innerHTML = `<span class="body"><span class="t"></span><span class="p from"></span><span class="inbox-note" hidden></span></span><span class="inbox-acts"></span>`;
    li.prepend(tileFor(title));
    li.querySelector(".t").textContent = title;
    li.querySelector(".from").textContent = line;
    if (note) {
      const n = li.querySelector(".inbox-note");
      n.textContent = note;
      n.hidden = false;
    }
    return li;
  };
  const acts = (li, path, yesLabel, said, name) => {
    const block = button("del", L("ginbox.block"), L("ginbox.block.title"));
    const refuse = button("del refuse", L("ginbox.refuse"));
    const yes = button("accept", yesLabel);
    const all = [block, refuse, yes];
    const run = (how, msg) => async () => {
      all.forEach((b) => (b.disabled = true));
      try {
        await answer(li, path, how, msg);
      } catch (e) {
        all.forEach((b) => (b.disabled = false));
        throw e;
      }
    };
    armed(block, L("ginbox.block"), run("block", () => L("ginbox.blocked", { name })));
    refuse.addEventListener("click", () => run("refuse", () => L("ginbox.refused"))().catch((e) => flash(errText(e), true)));
    yes.addEventListener("click", () => run(yesLabel === L("ginbox.accept") ? "accept" : "approve", said)().catch((e) => flash(errText(e), true)));
    li.querySelector(".inbox-acts").append(block, refuse, yes);
  };
  for (const i of waiting.invitations) {
    const name = i.from_name || i.from_email;
    const li = row(i.group_name, L("ginbox.invite_line", { name, when: ago(i.sent_at) }), i.message);
    li.querySelector(".from").title = i.from_email;
    acts(li, `/v1/groups/invitations/${i.id}`, L("ginbox.accept"), () => L("ginbox.joined", { name: i.group_name }), name);
    rows.push(li);
  }
  for (const r of waiting.requests) {
    const name = r.from_name || r.from_email;
    const li = row(name, L("ginbox.request_line", { name, group: r.group_name, when: ago(r.sent_at) }), r.note);
    li.querySelector(".from").title = r.from_email;
    acts(li, `/v1/groups/requests/${r.id}`, L("ginbox.approve"), () => L("ginbox.let_in", { name, group: r.group_name }), name);
    rows.push(li);
  }
  return rows;
}

/** What waits for an answer about groups; nothing when the server cannot be reached. */
export const groupInbox = () =>
  callQuietly("group_call", { method: "GET", path: "/v1/groups/invitations", body: null }).catch(() => ({ invitations: [], requests: [] }));

/** /group-invitations: invitations to groups and requests to join yours. */
export async function cmdGroupInvitations() {
  let waiting;
  try {
    waiting = await groupCall("GET", "/v1/groups/invitations");
  } catch (e) {
    return flash(errText(e), true);
  }
  const open = await showOverlay("group-invitations", (card, close) => {
    card.classList.add("wide", "inbox", "ginbox");
    card.innerHTML = `<div><h2>${L("ginbox.heading")}</h2></div>
      <ul class="lib-list inbox-list" role="list"></ul><p class="note empty" hidden></p>
      <div class="actions"><button type="button" class="primary done">${L("common.done")}</button></div>`;
    const rows = groupInboxRows(waiting, { openIt: (id) => close(id) });
    card.querySelector("ul").replaceChildren(...rows);
    const empty = card.querySelector(".empty");
    empty.textContent = L("ginbox.empty");
    empty.hidden = rows.length > 0;
    card.querySelector(".done").addEventListener("click", () => close(null));
    (card.querySelector(".accept") || card.querySelector(".done")).focus();
    return { onEscape: () => close(null) };
  });
  if (open) return openGroup(open);
}

// ---------------------------------------------------------------- blocked people

/** /blocked: the people you blocked, with Unblock. */
export async function cmdBlocked() {
  let people;
  try {
    people = await groupCall("GET", "/v1/blocks");
  } catch (e) {
    return flash(errText(e), true);
  }
  await showOverlay("blocked", (card, close) => {
    card.classList.add("wide", "blocked");
    card.innerHTML = `<div><h2>${L("blocked.heading")}</h2><p class="sub">${L("blocked.sub")}</p></div>
      <ul class="lib-list" role="list"></ul><p class="note empty" hidden></p>
      <div class="actions"><button type="button" class="primary done">${L("common.done")}</button></div>`;
    const list = card.querySelector("ul");
    const empty = card.querySelector(".empty");
    empty.textContent = L("blocked.empty");
    const render = () => {
      empty.hidden = people.length > 0;
      list.replaceChildren(
        ...people.map((p) => {
          const li = document.createElement("li");
          li.innerHTML = `<span class="body"><span class="t"></span><span class="p"></span></span>`;
          li.querySelector(".t").textContent = p.name || p.email;
          li.querySelector(".p").textContent = `${p.email} · ${L("blocked.since", { when: ago(p.at) })}`;
          const un = button("open", L("blocked.unblock"));
          un.addEventListener("click", async () => {
            un.disabled = true;
            try {
              await groupCall("DELETE", `/v1/blocks/${enc(p.id)}`);
              people = people.filter((x) => x !== p);
              flash(L("blocked.unblocked", { name: p.name || p.email }));
              render();
            } catch (e) {
              un.disabled = false;
              flash(errText(e), true);
            }
          });
          li.append(un);
          return li;
        })
      );
    };
    render();
    card.querySelector(".done").addEventListener("click", () => close(null));
    card.querySelector(".done").focus();
    return { onEscape: () => close(null), onEnter: () => close(null) };
  });
}
