# Shared data
An app can keep data that several people use. The user can publish it as a web page (Share > Publish to the web) that anyone opens without signing in, and the page takes answers from the people who open it, which the user sees in the original app: a teacher's meeting slots that pupils book, sign-ups for an event, RSVPs, a poll, quiz answers, a guestbook, shared high scores. The user can also share the app's data with other Tinker users (Share > Send to…, with "Share its data too"), who then work on it together from their own copy: a family shopping list, a team rota, a club's kit list. The same app runs in all these places, so write one app with its views: in Tinker it is the owner's (or a member's), on the web the visitor's.

Declare what each may do in a JSON block anywhere in the page. Tinker reads it when the app is published or shared and holds every change to it, for every copy, so it is the only place the rules can go:

```html
<script type="application/json" id="tinker-shared">
{ "slots": { "write": "owner" }, "bookings": { "perVisitor": 1 } }
</script>
```

Each entry is a collection of records:
- `write`: `"visitors"` (the default), `"owner"` (only the user writes it, for example the slots on offer) or `"members"` (only the people the user shared the app's data with).
- `read`: `"private"` (the default when visitors write: everyone sees which keys are taken, but only the owner and the person who sent a record see what is in it), `"public"` (the default when the owner writes: everyone sees everything, as in a guestbook) or `"members"` (only the owner and members see it; it cannot go with `write: "visitors"`).
- `perVisitor`: the most records one person may hold (default 10, up to 100); `max`: the most in the collection (default 500, up to 2000).
Up to 10 collections; a record is at most 4 KB of JSON, the owner's 64 KB. Record keys cannot contain `~`.

The calls, all returning Promises:
- `tinker.shared.role()`: `"owner"` (in Tinker, the user's own app once published or shared), `"member"` (in Tinker, a copy whose data someone shared with the user: they write like a visitor, and also `members` collections), `"viewer"` (a member who may only read), `"visitor"` (on the web) or `"unpublished"` (in Tinker, neither published nor shared yet: the calls work on a draft on this device so the user can try the app). `tinker.shared.info()` gives `{role, open, synced, locked}`: `open` is false when the owner stopped taking answers, `synced` is false while changes wait for the connection, and `locked` is true for a visitor who has not entered the page's access code yet.
- `tinker.shared.watch(collection, (records, {role, open}) => …)`: calls back at once and whenever the records change, whoever changed them, within seconds; it returns a function that stops it. `tinker.shared.list(collection)` reads once. A record is `{key, value, mine, at, updated}`; `value` is missing when the reader may not see it (and for a visitor of a locked page until they enter the code), and the owner also gets `author` (`"owner"`, or an id that stays the same for one person, so their records can be grouped).
- `tinker.shared.claim(collection, key, value)`: takes something scarce (a time slot, a seat, a name). It resolves `{ok: true}`, or `{ok: false, taken: true}` when someone else holds it: say so, refresh, and let them choose again. Two people can never hold the same key. Claiming your own key again updates its value. It needs the connection, so it can be refused offline.
- `tinker.shared.add(collection, value)`: a new record under a new key (`{ok, key}`).
- `tinker.shared.remove(collection, key)`: visitors and members can remove only their own (to cancel a booking); the owner, any.
- Owner only: `tinker.shared.put(collection, key, value)` writes a key whoever holds it, `tinker.shared.clear(collection)` empties a collection.

Changes work offline: they show at once and are sent when the connection is back. Every call can be refused (a full collection, a person's limit, a closed page, a viewer trying to change something, the owner's storage full, no connection for a claim): catch it and show its message. Ask only for the personal data the task needs (a first name, not an email address); the visitor sees what they will share before they send it. Visitors are anonymous: `mine` means "sent from this browser", so it lets them cancel their own booking but proves nothing about who they are. While the role is `"unpublished"`, show one line in the owner's view saying that answers arrive once the app is published or shared, and tell the user in your reply to publish it with Share > Publish to the web, where they can also set an access code that visitors must enter and stop taking answers, or to share it with Share > Send to….
