# Database backends: SQLite for small servers, a server database for large ones

Status: design, not implemented (2026-11-19). The choice between Postgres and MariaDB is still
open (section 3); this document recommends Postgres. Counts are from text searches of `store/src`
and `server/src` on that date. None of the SQL has been run against Postgres or MariaDB yet.

The goal:

1. **SQLite stays** for small servers, and for the desktop and mobile apps, exactly as today.
2. **A server database** (Postgres or MariaDB) for larger deployments: several API servers on
   several machines (`DEPLOYMENT-SCALING.md`, 5.2).
3. **A way to move** a server from one to the other, in both directions.

No existing server moves unless someone runs the copy tool (section 6). SQLite remains the default.

## 1. Where we are

- One file, `tinker.sqlite`, holds the accounts and every person's library. Two connections use
  it: the library's (`store/src/sqlite/`) and the accounts' (`server/src/auth.rs`).
- The library's SQL, about 330 statements, goes through a small wrapper with its own value and
  row types (`store/src/db.rs`). Only that file and `schema.rs` know `rusqlite`.
- The accounts' SQL, about 240 statements in `server/src/auth.rs` and `server/src/auth/`, calls
  `rusqlite` directly on one `Mutex<Connection>`. `tinker-cli` has about 20 more.
- About 65 tables. The schema is at version 27 (`PRAGMA user_version`), reached through 58
  `ALTER TABLE` steps in `store/src/sqlite/schema.rs` and `server/src/auth.rs`.
- Every statement of the library is limited to one person's rows by the SQL function `owner()`
  (147 uses), which the connection defines (`store/src/sqlite/mod.rs`).
- What several processes must agree on is already in the database (`DEPLOYMENT-SCALING.md`, 5.1),
  so that part of running several servers is done.

## 2. What changes

| Area | Size today | What it needs |
|---|---|---|
| Accounts, billing, groups (`server/src/auth*`) | ~240 statements | Move onto the store's wrapper. The largest mechanical piece, and the only one that touches the code existing servers run |
| Library (`store/src/sqlite/`) | ~330 statements | A second driver under `db.rs`, and the dialect changes of section 4 |
| `tinker-cli` | ~20 statements | The same; and its copy of the file before each change needs another form (section 7) |
| Schema | ~65 tables | A second schema, written by hand, starting at the current version. The old upgrade steps are not needed there. From then on every schema change is written twice |
| Export, import, merge (`store/src/sqlite/transfer.rs`) | 943 lines | They use SQLite's backup and attached files. The server database needs a version that copies rows; the copy tool (section 6) is the same code |
| Operations | backup script, install scripts, `SERVER.md` | Section 7 |

The desktop and mobile apps do not change. The new driver is a build feature of the server only.

## 3. Postgres or MariaDB

| | In the code today | Postgres | MariaDB |
|---|---|---|---|
| `ON CONFLICT` | 43 | Works as written | Rewrite to `ON DUPLICATE KEY UPDATE` |
| `INSERT OR IGNORE`, `INSERT OR REPLACE` | 17 | Rewrite to `ON CONFLICT`, which SQLite accepts too: one statement for both | Rewrite to a form only MariaDB has. `INSERT IGNORE` also hides other errors |
| `owner()` | 147 | A real function `owner()` that reads a setting of the transaction; the SQL stays | A session variable, and the SQL is rewritten |
| Placeholders `?1` | everywhere | Renamed to `$1` by the wrapper; a number can be used twice | Rewritten to `?` by the wrapper, repeating a value used twice |
| Large values | HTML up to 4 MB, files up to 5.4 MB | `TEXT` and `BYTEA` as they are | `LONGTEXT`, `LONGBLOB`, `VARCHAR` for keys, and a larger `max_allowed_packet` |
| Comparing text | exact | Exact, as SQLite | Ignores case, accents and trailing spaces unless every column gets a binary collation |
| `COLLATE NOCASE` | 18 columns | `citext`, or an index on `lower()` | A collation per column |
| Indexes on an expression or with `WHERE` | 1 each | As they are | A generated column; a plain index |
| Schema changes | 58 `ALTER TABLE` so far | Inside a transaction, as SQLite | Each commits by itself: an upgrade that fails can be half done |
| Transactions that read, then write | 39 | `SERIALIZABLE`, tried again when it fails: one loop in the wrapper | `SELECT … FOR UPDATE` at each place, and deadlocks to handle |
| Types of parameters | loose | Strict: every integer `BIGINT`, and `?1 IS NULL OR x = ?1` needs a cast | Loose, as SQLite |
| `SUM`, `/` | 24 `SUM(` | `SUM` gives `numeric` (cast it); `/` as SQLite | `SUM` and `/` give decimals |
| `instr`, `printf`, `hex`, `randomblob`, `group_concat` | 16 | Other names (`strpos`, `format`, `encode`, `string_agg`) | Mostly there |

**Recommendation: Postgres**, unless a customer or the people who run the large deployments
require MariaDB. It needs fewer rewrites, a schema change cannot be left half done, and the
transactions that read and then write keep today's "one at a time" behaviour with one loop instead
of a change at each of 39 places. Its cost is the strict types, which show up as errors in the
tests, not as wrong results.

The rest of this document holds for either.

## 4. One set of SQL, two dialects

- The wrapper (`store/src/db.rs`) gets a second driver and knows which dialect it speaks. It
  rewrites placeholders, and `Db::insert` returns the new id with `RETURNING id` in both.
- Statements are written once, in SQL both understand, wherever that exists (`ON CONFLICT`, for
  one). A function with another name there (the scalar `max(a, b)` is `GREATEST`) takes its name
  from the wrapper. A statement that cannot be shared has two texts, side by side, chosen by
  dialect.
- `owner()` is set when a store takes a connection from the pool, for that transaction only. A
  mistake here shows one person the rows of another, so it has tests of its own: two owners, one
  pool, many threads.
- `unicode_lower()` is the database's own `lower()` there. Searches with `LIKE` (59) are checked
  one by one: SQLite's `LIKE` ignores the case of ASCII letters, the others do not.
- The full-text table `apps_fts` and its three triggers are not queried anywhere but in one test.
  They are left out of the new schema, and can be dropped from SQLite later.
- The server's database work already runs on blocking threads (`spawn_blocking`), so a driver
  that blocks fits. Postgres's blocking driver fails when called straight from an async task:
  any call not on a blocking thread has to be found first.

## 5. Risks

**Existing data.** Low, because nothing moves. The risk is a mistake while moving the accounts'
code onto the wrapper (step 1 below), which changes code that runs on SQLite today. The server's
tests and the store's shared test (`api::testing::conformance`) run before and after, unchanged.

**Several writers at once.** The larger risk. Today one mutex per process and `BEGIN IMMEDIATE`
put every write in a line. With a pool of connections, the 39 transactions that read and then
write (credit, invite codes, version numbers) can run into each other. Each is reviewed; see the
row in section 3 for how each database handles it.

**Two schemas drifting apart.** A test creates both and compares tables, columns and indexes.

**What the newest copy of production holds** (`tinker-1795100004.sqlite`, 228 MB, schema 27,
44 accounts, 1,237 apps, 2,619 versions; the six older copies were not checked):

- The integrity check passes, and no foreign key points at a missing row.
- No value has another type than its column declares.
- All text is valid UTF-8 and has no NUL byte (Postgres refuses those). 1,314 values have emoji,
  so MariaDB would need `utf8mb4`.
- None of the 56 unique keys on text has two values that differ only in case, accents or trailing
  spaces, and none is longer than 700 bytes (MariaDB's limit for a key is 3,072).

Nothing in it stands in the way of a copy to either database.

## 6. Moving a server from one to the other

```
tinker-cli db copy --from <database> --to <database>
```

1. The server is stopped. Both sides are at the same schema version; the tool makes the schema on
   an empty destination and refuses one that has rows.
2. Tables are copied in the order their foreign keys need, keeping every id. The counters for new
   ids are then set past the largest.
3. For each table, the number of rows and a hash of its values, read back from the destination,
   must match the source. Only then does the tool report success.
4. The source is never changed. Going back is pointing the server at it again.

Sealed values (connector secrets, keys) are copied as they are: the key that opens them is not in
the database. The same copying of rows gives the server database its export and import, since a
SQLite file stays the format the desktop app exchanges.

Before it is used on a real server, the tool is run on each copy of production we have, there and
back, and the two SQLite files are compared.

## 7. Operations

- `TENKTS_DATABASE_URL` chooses the server database; without it the server uses `tinker.sqlite`
  in its data folder, as today.
- Backups: `tenkts-backup.sh` and Litestream are for SQLite. The server database uses its own
  dump and continuous archiving, or the provider's.
- `tinker-cli` copies the SQLite file before each change and writes the copy's name in
  `audit_log.backup`. On a server database it does not: the audit row is still written, with an
  empty name, and going back relies on restoring to a point in time.
- `SERVER.md`, `SERVER-SETUP.md` and the install scripts describe both.

## 8. Order of work

1. Move the accounts' code and `tinker-cli` onto the wrapper. SQLite only, no change in what the
   server does. This can go out by itself.
2. The second driver, the second schema, and every test run against both databases.
3. The copy tool, rehearsed on the copies of production.
4. Review of the 39 transactions with several connections, then the operations work.

Steps 2 to 4 wait for the numbers to call for them (`DEPLOYMENT-SCALING.md`, stage 2).

## 9. Open questions

- Postgres or MariaDB (section 3): does any customer, or whoever runs the large deployments,
  require MariaDB?
- Which blocking driver and pool, and how many connections per server.
- Whether a managed database at the current provider is good enough, or a self-run one.
- Whether SQLite servers should drop `apps_fts` now, since nothing reads it.
