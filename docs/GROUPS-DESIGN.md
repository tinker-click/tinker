# Groups: design and plan

Status: implemented, all seven phases (section 8):
- the server: groups, invitation emails, the gallery (`server/src/auth/groups.rs`,
  `server/src/groups.rs`, `server/src/group_mail.rs`);
- the desktop menu and cards (`ui/js/commands/groups.js`, `ui/css/groups.css`,
  `src-tauri/src/commands/groups.rs`, strings in `ui/locales/*/groups.js`);
- the chat (`ui/js/data/group-chat.js`, the super node's `POST /group`, `Auth::sync_group_chat`);
- the phones' Groups tab (`Groups.kt`, `Groups.swift`, `GroupsAPI.swift`);
- the docs.

My groups has no shortcut, and leaving is `DELETE /v1/groups/{id}/members/me`.

**Phase 5, as built (differs from §3.4 and §4):**

- The chat is drawn by the desktop's host page from this account's data host
  (`ui/js/data/group-chat.js`, `mountChat`), not a built-in app in a sandboxed frame: the host
  page already runs the data host, the chat is our own code (no untrusted app to isolate), and a
  frame would have needed a stand-in library app and its bridge wiring. `mountChat` needs only a
  data host's `space`, so the phones' data-host web views can use the same file.
- The super node's `POST /group {pair, uid, members, keep}` is idempotent: it writes the rules
  once (`messages`: members read and write, up to 2000 records, sealed with the group key from
  the first message, the owner holding it alone until someone joins), lets in and takes out
  whoever differs from `members`, and drops the oldest messages past `keep` (`CHAT_KEEP`,
  1500). The server sends it after every change of who is in a group (in the background), when
  someone's GUN key is registered, and every ten minutes for what failed (`chat_dirty`, a change
  counter on `user_groups`). Deleting a group takes its space down.
- Rules changed for this (`ui/js/data/shared-rules.js`, also on the super node): a collection
  that only members read and write may take up to 2000 records from one member (visitors
  stay at 100), and the owner may remove anyone's record in their space (the owner's `remove`
  was refused by the super node before).
- Names in the chat come from the space's members, which the server writes from account
  names; a message carries only its text.
- The chat looks for new messages every 1.5 s while its card is open (the data host's `list`
  answers "unchanged" cheaply); push to the page is still to do (GUN design §12 item 5).

**Phase 6, the phones:** Android (`Groups.kt`, compiled) and iOS (`Groups.swift`,
`GroupsAPI.swift`, not compiled: no Mac was at hand). Both have a Groups tab beside Library and
Discover (a Groups window on tablets), the same list, group page, chat, sheets and Inbox section
as the desktop, the Share menu's "Share this app with a group…" and the six slash commands. The
chat is native on each, through the data host the phones already run (`DataHost`'s
`shared_list` / `shared_op` and `members`), not the desktop's `group-chat.js`. Their strings use
the desktop's English, so `Localizable.xcstrings` got the 7 phone languages from
`ui/locales/*/groups.js`. Renaming is also `POST /v1/groups/{id}` (Android's HTTP client cannot
send PATCH). The desktop's group chat strings are `gchat.*` (as `chat.*` they hid the Ask a
question chat's).

**Phase 7, the docs:** `ARCHITECTURE.md` (Groups section, files), `SERVER.md` (Groups, invitation
emails, routes), `GUN-SHARED-DATA-DESIGN.md` §15 (group chats and the two rule changes),
`gun-node/README.md` (`POST /group`), and the Ask a question assistant's knowledge
(`core/prompts/blocks/chat.md`). The in-app help lists the Groups commands in their own section.

Left: a run of each phone against a server (and an iOS build), and a message for a member whose
key is not registered yet that says why (today it says they are being let in).

Server side in
`server/src/auth/groups.rs`, routes in `server/src/groups.rs`, the email in
`server/src/group_mail.rs`, models in `store/src/model.rs`. Differences from below: the table is
`user_groups` (`groups` is an SQL keyword); invitations are kept by address only and matched to
an account with that confirmed address when read, so no step is needed at confirmation;
outcomes also include `full` (50 invitations already waiting); there is no token link page
(§3.3).
The gallery keeps only references (`group_apps`: group, owner, app id) and reads each app from
its owner's library when listed, so changes show at once and an app deleted from the library
leaves the gallery; leaving or being removed takes what that person shared with them.

People make groups of other Tinker users. Each group has its own gallery of shared apps and a
chat on GUN. One new menu, **Groups**, holds all of it.

## 1. What exists today, and what is missing

- **Inbox** (`server/src/auth/inbox.rs`, `sent_apps`). It holds only apps sent with Send to…, so
  every item is an app. It has no item kind and no way to block a sender. Accepting and
  declining happen on the client (`src-tauri/src/commands/inbox.rs`, `ui/js/commands/inbox.js`).
- **Email** (`server/src/mail.rs`). `Mailer::send(sender, Outgoing)` sends as "Name via
  Tinker" with the sender as Reply-To, and `sent_emails` keeps a daily limit. Templates are
  hard-coded in Rust per language (`confirm_mail.rs`). No email carries a download link yet. The
  download URL comes from `app_releases` or `TENKTS_SERVER_DOWNLOAD_URL`, and both are shown in
  `/v1/health`.
- **Gallery** (`server/src/gallery.rs`). It is all or nothing: an app is either public to the
  whole server or private. No app can be shared with chosen people.
- **GUN** (`docs/GUN-SHARED-DATA-DESIGN.md`). Spaces are `~<owner>/apps/<uid>`, and the owner
  signs a manifest that lists members. `members` collections are encrypted with a group-key
  ring, and removing someone rotates the key. The server keeps each account's key pair, and the
  super node can sign with it (`/pair`, `/import`, section 14).
- **Not there at all:** groups, contacts, blocking, and invitations for people without an
  account.

## 2. Concepts

| Thing | Rule |
|---|---|
| Group | It has a name of 1–60 characters, unique per creator (case-insensitive), so "name + creator's email" picks out exactly one group. The creator is its **owner**. |
| Member | `owner` or `member`. The owner invites people, removes them, approves join requests, renames the group and deletes it. Members can leave and can share apps into the group. |
| Invitation | The group's owner asks a user to join. The user can **accept**, **refuse** or **block** the inviter. |
| External invitation | The address has no account on this server. It gets an email, and the invitation waits for that address. When an account with that address is confirmed, the waiting invitation becomes a normal one in their Inbox. |
| Join request | Any user asks to join, by group name and creator's email. The owner sees it in their Inbox and can approve, refuse or block. |
| Block | `A blocks B` hides everything from B to A: invitations, join requests and apps sent with Send to…. Nothing tells B. A can unblock under Groups > Blocked people…. |
| Group gallery | Apps that members have shared into the group. Members see them and open them, which puts a copy in their library, as the public Gallery does. |
| Group chat | One GUN space per group, owned by the group's owner, with a `messages` collection that only members can read and write (encrypted). |

Limits, to start with: 50 groups owned per user, 200 members per group, 20 addresses per
invitation batch, external emails count against the existing daily mail limit, 50 pending
outgoing invitations per group, a message of up to 2,000 characters, and 300 apps per group
gallery.

## 3. Server (`server/src/auth/groups.rs`, new)

### 3.1 Tables

The schema is added in `with_connection` (`auth.rs`), in the same way as `invites::SCHEMA`.

```sql
groups(id TEXT PK, owner_id TEXT FK users ON DELETE CASCADE, name TEXT, name_key TEXT,
       created_at, gun_uid TEXT, UNIQUE(owner_id, name_key))
group_members(group_id FK groups ON DELETE CASCADE, user_id FK users ON DELETE CASCADE,
              role TEXT, joined_at, PK(group_id, user_id))
group_invites(id PK, group_id FK, from_id FK users, to_id FK users NULL, to_email TEXT,
              message TEXT, token_hash TEXT NULL, sent_at, expires_at,
              UNIQUE(group_id, to_email))            -- to_id NULL = external, waiting
group_requests(id PK, group_id FK, from_id FK users, note TEXT, sent_at,
               UNIQUE(group_id, from_id))
group_apps(group_id FK, owner_id FK users, app_id INTEGER, shared_at, PK(group_id, owner_id, app_id))
user_blocks(user_id FK users, blocked_id FK users, at, PK(user_id, blocked_id))
```

### 3.2 Routes

All of these are in `protected`. Guests are refused, as `creates_apps()` already does.

| Route | Does |
|---|---|
| `GET /v1/groups` | My groups, with role, member count and unread hint |
| `POST /v1/groups {name, emails[], message?}` | Create the group and invite everyone. Answers one outcome per address: `invited` / `emailed` / `already` / `no_mail` |
| `GET /v1/groups/{id}` | Name, owner and members (name and email, visible to members only) |
| `PATCH /v1/groups/{id} {name}` | Rename (owner only) |
| `DELETE /v1/groups/{id}` | Delete (owner only). Takes the chat space down |
| `POST /v1/groups/{id}/invites {emails[], message?}` | Invite more people (owner only) |
| `DELETE /v1/groups/{id}/members/{user}` | Remove a member (owner), or leave (yourself) |
| `GET /v1/groups/invitations` | Invitations and join requests waiting for me (for the Inbox) |
| `POST /v1/groups/invitations/{id} {answer: accept\|refuse\|block}` | Answer an invitation |
| `POST /v1/groups/join {name, owner_email, note?}` | Ask to join. **Always answers "sent"**, so nobody can probe for groups or addresses |
| `POST /v1/groups/requests/{id} {answer: approve\|refuse\|block}` | The owner answers a join request |
| `GET/POST/DELETE /v1/groups/{id}/apps[/{owner}/{app}]` | List, share and unshare apps in the group gallery (members only; unsharing is for the person who shared it, or the owner) |
| `GET /v1/groups/{id}/apps/{owner}/{app}[/thumb]` | One shared app, and its picture |
| `GET /v1/blocks`, `DELETE /v1/blocks/{user}` | See and remove blocks |

Blocking is checked in `send_app` (Send to…), in invitations and in join requests. A blocked
sender gets the same answer as when the item went through, and nothing reaches the other person.

### 3.3 The external invitation email

- It goes through `mailer.send(sender, …)`, so it reads "Name via Tinker" and replies go to the
  inviter. Each one is reserved in `sent_emails` and counts against the inviter's daily limit.
- `group_mail::invitation_email(lang, …)`, in all 12 languages, writes the subject ("Ann
  invited you to Chess club on Tinker") and the body: the inviter's own message, then who
  invited them to what, and three steps:
  1. download Tinker.click, one link per platform from the announced releases (`/v1/health`),
     else the site;
  2. create an account with **this address** on **this server** (`public_url`);
  3. open Groups > Invitations and requests… and press Accept; it waits 30 days.
- The language is the inviter's app's (`lang` in the request, else `Accept-Language`): the
  invitee's is not known.
- No link page: the email already carries the steps, and the invitation is found by the
  address once the account's address is confirmed (phase 1), so a token would add nothing.
- Each external address's outcome is `emailed`, `no_mail` (the server sends no email) or
  `not_emailed` (past the daily limit, or sending failed). The invitation waits in every case,
  and the UI tells the inviter to pass it on themselves when it was not emailed.
- **Allow lists.** On a server whose sign-up is limited to an allow list, an address with a
  waiting invitation, or whose account is in a group, is let in (`groups::admits`). With a
  password this holds only while addresses are confirmed (`verification`), since nothing
  reaches an account before then. Someone taken out of every group meets the allow list again.

### 3.4 The chat space and membership on GUN

Membership must reach the GUN manifest even when the owner's app is closed. Only the owner can
sign that manifest, and the server already keeps the owner's pair, which the super node can sign
with (design doc §13–14). So:

- When a group is created, the server pins `~<owner>/apps/group-<gid>` and asks the super node
  to write its manifest:
  - `messages: {write: "members", read: "members", max: 5000}`;
  - closed to visitors.
- **New super node control route `POST /members {owner, uid, add: [{pub, epub, name}], remove: [pub]}`.**
  - It runs the data host as the owner (as `/import` does), calls `setMember` or `removeMember`,
    and rotates the group key on removal.
  - The server calls it whenever someone joins, leaves or is removed. A `group_sync` flag on the
    row retries in the background, as `move_old_pages` does.
- A member who has no GUN key yet gets one at first sign-in to a device, as today. The server
  adds them to the manifest once their key is registered.
- The space counts against the owner's quota. When `messages` is full, the oldest messages are
  dropped (the owner's data host, or the super node, trims them).

## 4. The chat: a built-in Tinker app

The chat is a **built-in app** (`ui/apps/group-chat.html`), not special host UI:

- it uses `tinker.shared` (`list` / `watch` / `add`) with `role() == "member"`, and it is given
  the group's space as its data link, in the same way as an app accepted with shared data;
- it runs in the normal app sandbox, so it needs no network access and sees no keys;
- the same file works on the desktop, Android and iOS, through the data hosts that already
  exist, so there is one chat instead of three;
- it is shown **pinned** as the first item of every group, and drawn in the left pane of the
  group card.

What it does: messages grouped by day, with the author's name, time and their own on the right;
Enter sends; up to 2,000 characters; pasted links stay as text; the newest message is kept in view.

Two small extensions are needed:

- `watch` must push rather than poll every 4 s. That means a `.on()` subscription in
  `gun-host.js` routed to the runtime, which design doc §12 item 5 already lists as left to do.
- `tinker.shared.members()` must give names, so messages show who wrote them.

## 5. Desktop UI

### 5.1 The Groups menu

It sits after Share, for users and up, and only with a library on a server (`ui/js/menu.js`,
`registry.js`). Items:

```
Groups
 |-- My groups...                     Ctrl+Shift+G
 |-- Open a group                  >  (one item per group; up to 20)
 |-- ------------------------------
 |-- New group...
 |-- Join a group...
 |-- ------------------------------
 |-- Share this app with a group...                [app]
 |-- ------------------------------
 |-- Invitations and requests...                   (badge with the count)
 `-- Blocked people...
```

Each item is a slash command, so the web build and the phones reach them too: `/groups`,
`/new-group`, `/join-group`, `/share-to-group`, `/group-invitations`, `/blocked`.

### 5.2 Cards (`ui/js/commands/groups.js`, `ui/css/groups.css`)

- **My groups.** A list of groups: name, owner, member count, and how many invitations or
  requests are waiting. Clicking a group opens its card.
- **Group card** (`#card.wide.group`). It has a two-column grid:
  - **Left, about 40 %:** the chat app in an app frame.
  - **Right:** the group gallery, which reuses the `tile()` markup and `tileHue` from
    `discover.js`, has a search box, and has a "Share an app…" button.
  - **Header:** name, members (a popover with names and emails), and, for the owner, Invite…,
    Rename, Requests (n) and Delete. For a member there is Leave.
  - **Narrow windows:** the panes stack, with the chat first.
- **New group / Invite more.** A form based on the Send to… card: a name, an address field that
  turns each address into a chip (each chip marked "on Tinker" or "will get an email" once the
  form is sent), and the message to people without an account. The result says what happened to
  each address.
- **Join a group.** A form with group name, creator's email and a note. The answer is always
  "Request sent".
- **Share this app with a group.** A picker of my groups, with a tick per group.
- **Inbox.** The existing card gets a second section above the apps, **Groups**. An invitation
  row has Accept, Refuse and Block…, and a join request row has Approve, Refuse and Block….
  Block asks for confirmation. `inbox-watch.js` counts these items too, so the badge covers them.
- **Blocked people.** A list with Unblock.

The Tauri side gets `src-tauri/src/commands/groups.rs`, and the store client gets
`store/src/api.rs` with models in `store/src/model.rs`. The web demo gets stubs that answer
`not_on_web` (`server/src/web/mod.rs`).

## 6. Phones (later phase)

- A **Groups** tab next to Library and Discover (`PhoneTab`), with the same lists and forms as
  native sheets. The group screen puts the chat on top and the gallery below it, and the chat is
  the same built-in app in the app web view.
- The Inbox gets the Groups section.
- Slash commands go into `Commands.kt` and `SlashCommands.swift`.
- Strings go into `Localizable.xcstrings` and `strings-android.json`, then `export-commands.py`
  and `ios-tone.mjs` are run.

## 7. Privacy and abuse

- Join requests always answer "sent", so they do not reveal whether a group or an address
  exists. Invitations do say whether an address is "on Tinker", as Send to… does today.
- Member emails are visible only to that group's members.
- Blocks are silent and one-way.
- External invitations:
  - a person can be invited to the same group only once per 30 days;
  - the daily email limit applies;
  - the email is sent from the server's address and names the inviter.
- Leaving or being removed rotates the chat's group key. Messages already received cannot be
  taken back; the Leave and Remove dialogs say so.
- Deleting an account takes down the chat spaces of the groups it owns and removes its apps from
  group galleries, through the ON DELETE CASCADEs plus a `take_down_spaces` call.

## 8. Plan

| # | Phase | Work | Done when |
|---|---|---|---|
| 1 | Server core | `groups.rs` with its schema; create, invite, accept, refuse, block, join request, approve, leave, remove, rename and delete; blocks in `send_app`; routes; tests in `server/tests/api.rs` | All flows pass the API tests, including the blocking cases and the "always sent" answer |
| 2 | External invitations | `group_invite_email` in 12 languages; the token link page; waiting invitations matched at email confirmation | A test signs up with an invited address and finds the invitation |
| 3 | Group gallery (server) | `group_apps`; list, share, unshare and one app; thumbnails; members only | Tests: non-members get 404, and leaving hides the apps |
| 4 | Desktop: menu and cards | Groups menu and slash commands; My groups, New group, Join, Share with group, Blocked; the Inbox Groups section and badge; the group card with the gallery pane; locales in all 12 languages; `docs/menus/*.txt` | Driven in the app against a local server with two accounts |
| 5 | Chat | Super node `POST /members` and its tests; space pinned when a group is created; membership sync with retry; push `watch`; `members()` names; the built-in chat app in the card's left pane | Two accounts chat live, a removed member cannot read new messages, and the owner's app is closed throughout |
| 6 | Phones | Android and iOS Groups tab, Inbox section, chat app; strings | Android compiled and run; iOS compiled on a Mac |
| 7 | Docs | `ARCHITECTURE.md`, `SERVER.md`, the GUN design doc (group spaces), the help card | — |

Phases 1–3 are server only. Phase 4 needs 1 and 3, phase 5 needs 1, and phase 6 needs 4 and 5.

## 9. Questions for the product owner

1. **Who may invite?** Proposed: only the owner invites, and members can only share apps and
   chat. Should members be able to invite as well?
2. **Servers with an allow list.** Should an external group invitation let that address sign up
   on a server whose sign-up is limited to an allow list, as invite codes do? Proposed: yes, but
   only for the invited address.
3. **Shared app data.** Should an app shared into a group also share its GUN data with the group
   (so the group's members become the app space's members)? Proposed: not in this round. Shared
   apps are copies, as in the Gallery.
4. **Chat as a built-in app.** Proposed: the chat is a built-in sandboxed app on `tinker.shared`
   (section 4), rather than host UI written per platform.
5. **Phones in this round?** Proposed: desktop first (phases 1–5), then phones.
