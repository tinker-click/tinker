# Shared data

An app can keep data that several people use: the people who open its published web page (Share > Publish to the web: bookings, sign-ups, RSVPs, votes, quiz answers, a guestbook, shared high scores), and other Tinker users the owner shares it with (Share > Send to… with "Share its data too": a family shopping list, a team rota). The same app runs everywhere: in Tinker it is the owner's view (or a member's), on the web the visitor's. Declare what each may do in this block; Tinker enforces it for everyone:

```html
<script type="application/json" id="tinker-shared">
{ "slots": { "write": "owner" }, "bookings": { "perVisitor": 1 } }
</script>
```

Per collection: `write` is `"visitors"` (default), `"owner"` or `"members"` (only people the owner shared the app's data with); `read` is `"private"` (the default when visitors write: everyone sees which keys are taken, only the owner and the sender see what is in them), `"public"` (the default when the owner writes) or `"members"` (the owner and members only; not with `write: "visitors"`); `perVisitor` (default 10, up to 100) and `max` (default 500, up to 2000) limit the records. Up to 10 collections; a record is at most 4 KB of JSON (the owner's 64 KB). Keys have no `~`.

- `tinker.shared.role()` is `"owner"`, `"member"` (another Tinker user the owner shared the data with: they write like a visitor, and also `members` collections), `"viewer"` (a member who only reads), `"visitor"` or `"unpublished"` (in Tinker, neither published nor shared yet; the data is then a draft on this device). Build each view: the owner manages the offer and sees every answer with its `author` (`"owner"` or an id that stays the same for one person); members work on the data together; the visitor sees what is free and sends theirs.
- `tinker.shared.watch(collection, (records, {role, open}) => …)` calls back now and whenever the records change, from anyone, within seconds; `list(collection)` reads once. A record is `{key, value, mine, at, updated}`, without `value` when the reader may not see it.
- `claim(collection, key, value)` takes something scarce (a time slot, a seat) and resolves `{ok: true}` or `{ok: false, taken: true}`: on taken, say so and let them pick another. Two people never hold the same key; claiming your own key again updates it. `add(collection, value)` appends under a new key; `remove(collection, key)` (visitors and members: only their own). Owner only: `put(collection, key, value)`, `clear(collection)`.
- Changes work offline and are sent when the connection is back; `info()` gives `{role, open, synced, locked}` (`synced` is false while changes wait). `claim` needs the connection, so it can reject offline.
- Every call can reject (offline, limits, a closed page, a viewer writing, the owner's storage full): show the message. `open` is false when the owner stopped taking answers: say so and disable sending. `locked` is true for a visitor who has not entered the page's access code yet (the page asks for it): records then come without values.
- Ask only for the personal data the task needs (a first name, not an email address). Visitors are anonymous: `mine` means "sent from this browser".
- While the role is `"unpublished"`, the owner's view says in one line that answers arrive once the app is published or shared, and your reply tells the user to publish it with Share > Publish to the web (where they can also set an access code) or to share it with Share > Send to….
