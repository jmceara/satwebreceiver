# swr-storage

Storage Manager (`crates/swr-storage`), layer 1 ([modules.md](../architecture/modules.md)).

## Purpose

See the conceptual contract of the module in [modules.md](../architecture/modules.md).

## Layer and allowed dependencies

Layer 1. May depend on: `swr-core`, `swr-config`. The rule is enforced by the manifest and by the test
`crates/app/tests/dependency_direction.rs`.

## Exclusive resource

The database (whatever its engine) and the file layout on disk.

## Current state

`Available`, with two parts delivered: the **minimal product store** (task 168), which writes received
products and their metadata records to the data directory, and the **database store** (task 154,
[ADR-024](../architecture/decisions/ADR-024-database-backends.md)): contract, SQLite backend, migrations,
integrity, snapshots and the database threads. It holds no consumer table yet. The product index, retention
and storage limits are not implemented (tasks 087, 171, 088): nothing here deletes or indexes.

## Product store

`src/products.rs`. `ProductStore::start_at(root, StoreOptions, &ThreadManager)` starts one writer thread
(`swr-products`, role `Storage`) behind a bounded queue (`Reject` policy; the composition root sizes it with
`productQueueCapacity`). `offer(StoredProduct)` never blocks and never touches the disk: it queues the
product or hands it back when the queue is full, over its byte budget, or the store is stopped. **Byte budget**
(`StoreOptions::max_queued_octets`, default `DEFAULT_MAX_QUEUED_OCTETS`, 64 MiB, two of the largest file units;
[ADR-022](../architecture/decisions/ADR-022-file-unit-bound.md), task 229): the octets of the products and records queued
or being written; a product that would pass it is refused (`refused`, and `over_budget`), unless nothing is queued, so a
product larger than the budget is still stored. `StoreStatus` gives `queued_octets` and `max_queued_octets`. The caller (the product sink of a
pipeline, [app.md](app.md#product-output)) turns a refusal into backpressure, so a slow or failing disk
never reaches acquisition ([data-flow.md](../architecture/data-flow.md)).

**Product** (`StoredProduct`): `plugin`, `satellite` (optional), `kind` (product type), `name`, `bytes`,
`record` (the text of its metadata record) and `received` (wall clock).

**Directory layout**, under the products directory (`<products>`; `<data>/products` unless
`storage.productsDir` says otherwise, task 233; `ProductStore::start(data_dir, ...)` is `start_at(data_dir/products, ...)`):

```
<products>/<plugin>/<satellite>/<YYYY-MM-DD>/<kind>/<name>
<products>/<plugin>/<satellite>/<YYYY-MM-DD>/<kind>/<name>.record
```

The root is chosen by the composition root and every path below it is built from safe components only, so the
confinement rules below hold for any root (tested with an absolute root outside the data directory).
`set_directory(dir)` changes the root for the products offered from then on and moves nothing; it is refused
while products are queued or being written, so a product is never written to a directory other than the one in
force when it was offered. `directory()` returns the root in force.

`<satellite>` is the satellite profile identifier, or `unknown-satellite` when the pipeline has none; the
date is the reception date in UTC; `<kind>` is the product type (`emwin-text`, `lrit-dcs`, …). The record is
written by whoever produced the product (its format belongs to the producer:
[swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#emwin-processing)); the store writes it unchanged beside the
product, so that the index of tasks 087 and 088 can take in what was received before it existed.

**Rules.**

| Rule | How |
|---|---|
| Path confinement | Every component (plugin, satellite, kind, name) must be a plain file name: letters, digits, `.`, `_`, `-`, starting with a letter or a digit, not ending with a dot, not a Windows device name (`CON`, `NUL`, `COM1`…), at most 64 bytes (240 for the name); a name ending in `.record` or `.part` is refused. Anything else is rejected (`storage.unsafe_product_name`), counted, and nothing is created |
| Atomic write | Product and record are written to `.<name>.<pid>-<n>.part` in the destination directory, synchronized, then published under their names; a `.part` file is never a product. A failed attempt removes only its own partial files |
| No overwrite | Publication is a hard link, which fails when the name exists (where the file system has no hard links: existence check, then rename). A name already taken, by a product or by a record, is numbered before its extension: `name~1.TXT`, `name~2.TXT`… up to 9 999, then `storage.too_many_duplicates` |
| Nothing deleted | No published file is ever removed or changed |
| Failure | A write that fails (disk full, permission, missing volume) is retried every second with the same product: the queue fills and the producer is refused. Nothing is lost while the store runs. `StoreEvent::Failing` (with the system's error kind, never a path) and `Recovered` are published on the transitions only |
| Shutdown | `shutdown(deadline)` closes the queue, writes what is queued and joins the writer; products that still cannot be written are counted as `abandoned` (`StoreEvent::Abandoned`) |

**Status** (`StoreStatus`, atomics): `written`, `bytes`, `rejected`, `failed_attempts`, `failing`, `abandoned`,
`refused` (offers handed back), `queued`, `capacity`, `last_written`. Helpers: `is_safe_component`,
`is_safe_product_name`, `relative_directory`, `utc_date`, `utc_timestamp`.

## Database

`src/db/` (task 154, [ADR-024](../architecture/decisions/ADR-024-database-backends.md)). The database holds
metadata, histories, statistics and indexes — never the configuration — and references files, never their
content. Only this crate links a database driver, holds SQL or names an engine (besides the `database` section of
`swr-config`); `crates/app/tests/database_boundary.rs` enforces it.

### Store contract

`db::contract`: every backend implements `Backend` (`prepare`, `connect(Purpose::Write | Read)`, `integrity`,
`engine_version`, `size`; an embedded engine also `preserve_damaged`, `copy_to`, `pre_migration_copy_path`) and
`Session` (`execute`, `query_each`, `execute_script`, `begin`/`commit`/`rollback`, `defer_constraints`,
`tables`, `upsert_statement`). Repositories use only `Session` and the portable operations: `execute`, `query`
(bounded results), `transaction`, `upsert`, `insert_many`, `PAGE` with `page_params`, `like_prefix`. A new
backend (PostgreSQL, task 235; MariaDB, task 236) implements the two traits and changes no repository or consumer.

**Portable data model** (each rule proved by the conformance suite on every backend):

| Rule | How |
|---|---|
| Values | `DbValue`: `Null`, `Integer` (i64), `Real` (finite f64), `Text` (UTF-8 without NUL), `Blob`. A boolean is 0/1 (`DbValue::from_bool`), a time is microseconds since the epoch in UTC (`DbValue::from_time`, `time_from_micros`), structured data is JSON text never queried by an engine operator. A NaN, an infinity or a NUL is refused (`storage.database_invalid_request`) |
| Keys | Given by the application: no `AUTOINCREMENT`, sequence or `RETURNING` |
| Text | `=` is case-sensitive; ordering is by code point; a nullable column sorts with `ORDER BY (c IS NULL), c`; `LIKE` is case-sensitive with `!` as escape (`LIKE ? ESCAPE '!'`, pattern from `like_prefix`) |
| Pagination | `… ORDER BY <total order> LIMIT ? OFFSET ?` (`PAGE`, `page_params`) |
| Upsert, bulk insert | `upsert(table, columns, keys, rows)` and `insert_many(table, columns, rows)` only; all or nothing inside `transaction` |
| Identifiers | Lowercase ASCII letters, digits and `_`, at most 63 bytes, never quoted (`is_portable_identifier`); checked by every operation that builds SQL |
| Statements | Static text of this crate, values always bound (`?`); a backend rewrites placeholders when its engine needs it |
| Errors | Typed: a uniqueness or key violation is `storage.database_constraint` on every engine; an engine message never leaves the backend (it may name a value or a path) |

### Backends

| Backend | State | Notes |
|---|---|---|
| SQLite | Implemented (`backends::SqliteBackend`, `rusqlite` 0.41.1, bundled SQLite 3.54.1) | File `database.sqliteFile` (default `<data>/metadata.sqlite`), created owner-only (`0600` on Linux; the data directory ACL on Windows). Writer: `journal_mode = WAL`, `synchronous = NORMAL` (the file survives a power loss; the last transactions of a history may be lost, which is accepted), `foreign_keys = ON`, busy timeout 5 s, `case_sensitive_like = ON`, `trusted_schema = OFF`, `BEGIN IMMEDIATE`. Readers: read-only, `query_only = ON` |
| PostgreSQL | `Not Implemented` (task 235) | The configuration refuses it; `Database::open_config` reports `Error` with `storage.database_not_implemented` and creates nothing |
| MariaDB | `Not Implemented` (task 236) | Same |

### Migrations

`db::migrations`. A migration has a backend-neutral identity (number from 1 without gaps, portable name) and one
SQL file per implemented backend, `src/db/migrations/<backend>/NNNN_name.sql`, embedded with `include_str!`.
`check_sets` fails when a migration lacks a script for an implemented backend (`IMPLEMENTED`) or has one for
another; a test also compares the files on disk with the registry. Each migration runs in its own transaction
with its row in `schema_migrations` (version, name, SHA-256 of the script with `\r\n` read as `\n`, time,
application version). Forward only; a released migration is never edited (`storage.database_migration_altered`).
Migration 1 (`baseline`) creates `schema_migrations` and `store_info` (creation and last opening time and
version, and `in_use`, set while a process has the store open). Every other table comes with its consumer task,
for every implemented backend. The fixture of each released version is `tests/data/db/sqlite/vNNNN.sqlite`
(written once by the ignored test `write_the_fixture_of_the_current_version`).

### Opening

`Database::open_config(&settings.database, data_dir, DatabaseOptions, &ThreadManager, EventBus<DatabaseEvent>)`
always returns a handle; its state says whether it serves:

1. `prepare` (SQLite: the file, owner-only, when missing).
2. A **read-only** connection reads the bookkeeping: a version newer than the application → `Error`
   (`storage.database_newer`), nothing modified (byte-identical file); a known migration recorded with another
   checksum → `Error` (`storage.database_migration_altered`).
3. Integrity check when the store was left `in_use` (not closed cleanly) or `DatabaseOptions::check_integrity`
   is set (task 158 asks for it after an unexpected shutdown).
4. A damaged SQLite file (not a database, corrupt, failed integrity check) is kept under
   `<file>.damaged-<YYYYMMDDTHHMMSSZ>` (with its `-wal` and `-shm`), never deleted; a new store is created and the
   state is `Warning` (`storage.database_corrupt`). The index can be rebuilt from files; histories come back from
   a backup (task 030). A server database is never altered: the same finding is `Error`.
5. Pending migrations: an embedded store is first copied (`<file>.before-v<N>-<time>`, removed once they all
   succeed). A failure rolls back that migration: the store stays at the previous version, the copy is kept, the
   state is `Error` (`storage.database_migration_failed`) and the store does not serve.
6. `store_info` records the opening (`in_use = 1`); the writer and `databaseReadConnections` readers connect and
   their threads start; the state is `Running`.

A **server that cannot be reached** leaves the state `Error` (`storage.database_unavailable`) and a thread
(`swr-db-connect`) tries again with a back-off doubled each time from 1 s up to 60 s, until it connects or the
store stops. A connection lost later sets `Warning` while reconnecting. There is never a fallback to SQLite,
requests are refused at once meanwhile, and acquisition is never affected.

### Concurrency

One writer thread (`swr-db-write`, role `Storage`) and `databaseReadConnections` reader threads
(`swr-db-read-<n>`), each owning its connection, fed by two bounded `async-channel` queues of
`databaseQueueCapacity` requests (the readers share one). The facade (`write`, `read`, internal to the crate's
repositories) enqueues with `try_send` and awaits the answer asynchronously: a full queue answers
`storage.database_busy` at once, the queue never grows, and no database call runs on a runtime worker or a
reception thread. A request that panics is rolled back and the thread keeps serving. `shutdown(deadline)` serves
what is queued, marks the store closed (`in_use = 0`) and joins the threads.

### Integrity, snapshots and export

- `check_integrity()`: the engine's check (SQLite: `PRAGMA integrity_check`, `foreign_key_check`) and the
  migration checksums; at most 20 findings of 200 characters, never row values. A failure on a running store sets
  `Warning`; nothing is replaced while it is in use.
- `snapshot(SnapshotForm, destination)` (task 030), on a reader while the store is in use: `Logical` — every row
  of every table in the export format below (any backend, restorable into another, task 237); `File` — a copy of
  the SQLite file (`VACUUM INTO`). Both owner-only; the destination must not exist.
- `import(source)`: restores a logical export into a store at the same schema version that holds no record
  (`storage.database_not_empty`), in one transaction with the foreign keys checked at its end; `store_info` is
  replaced.

**Export format** `satwebreceiver-database-export`, version 1 (`db::export`): UTF-8 JSON Lines. A header
(`format`, `formatVersion`, `schemaVersion`, `migrations` as version and name, `source`, `application`,
`exportedAt` in UTC microseconds); then per table, sorted by name, `{"table", "columns"}` followed by one
`{"row": [values]}` per row, a value being `null`, `{"i": n}`, `{"r": x}`, `{"t": "text"}` or `{"b": "hex"}`;
then `{"end": true, "tables", "rows"}`. The bookkeeping is described by the header and not exported (each backend
records its own checksums). Lines are read up to 16 MiB.

### Information and events

`info()` (memory only, no database call): backend, standard state, connection (`connecting`, `connected`,
`reconnecting`, `closed`), engine and version, schema version and newest known, last integrity report, size (file
plus write-ahead journal), latency of the last connection to a server. `DatabaseEvent` on the event bus: `Opened`,
`Migrated`, `MigrationFailed`, `Refused`, `DamagedPreserved`, `IntegrityChecked`, `Unreachable`, `Reconnected`,
`Closed` — never a path, a host or a secret ([app.md](app.md#startup-sequence) logs them).

### Server password

`db::secret` (ADR-024, owner decision): the password of a server is typed in the interface (write-only field,
task 237) and stored in `<data>/secrets/database-password` (`secrets` `0700`, file `0600`, written to a temporary
file then renamed), never in the JSON, a log, an API answer or a backup. `read_password` refuses a missing file
(`storage.database_password_missing`) or, on Linux, one readable by group or others
(`storage.database_password_unsafe`); the value is a `Sensitive<String>`.

## Planned

PostgreSQL and MariaDB backends (tasks 235, 236), selection and transfer (task 237); product index and
retention: M3 tasks (087, 171, 088).

## Errors

Error type `StorageError` (`src/error.rs`), convertible into `swr_core::Error`.

| Code | Class | Meaning |
|---|---|---|
| `storage.not_implemented` | `not_implemented` | The feature does not exist yet in this version |
| `storage.invalid_capacity` | `invalid_input` | A product store was asked for with a queue of no capacity |
| `storage.thread_unavailable` | `internal` | The system refused the writer thread |
| `storage.unsafe_product_name` | `invalid_input` | A path component of a product is not a plain file name |
| `storage.too_many_duplicates` | `invalid_input` | Every numbered name of a product is taken |
| `storage.database_busy` | `temporarily_unavailable` | A database request queue is full; nothing was done |
| `storage.database_unavailable` | `temporarily_unavailable` | The store is not open, is closed, or its server cannot be reached |
| `storage.database_not_implemented` | `not_implemented` | The configured engine does not exist in this version |
| `storage.database_newer` | `conflict` | The store was written by a newer version of the application |
| `storage.database_corrupt` | `internal` | The store is damaged |
| `storage.database_migration_failed` | `internal` | A migration failed and was rolled back |
| `storage.database_migration_altered` | `internal` | An applied migration differs from the one this version carries |
| `storage.database_constraint` | `conflict` | A uniqueness, key or check rule refused the change |
| `storage.database_invalid_request` | `invalid_input` | An identifier or a value the portable model refuses |
| `storage.database_failed` | `internal` | Another engine failure |
| `storage.database_io` | `internal` | A file of the store cannot be used (the system's error kind only) |
| `storage.database_password_missing` | `internal` | A server backend has no stored password |
| `storage.database_password_unsafe` | `internal` | The password file is readable by others |
| `storage.database_export_invalid` | `invalid_input` | An export file is not valid for this store |
| `storage.database_not_empty` | `conflict` | An import needs a store without records |

## Tests

`cargo test -p swr-storage`: the descriptor; safe names, numbering and UTC dates (unit tests);
`tests/products.rs`: the layout and the record beside the product; hostile metadata (traversal, absolute and
drive paths, separators, hidden and device names, control characters, hostile plugin, satellite and kind)
creates nothing anywhere; an existing file, ours or foreign, and a lone record are never overwritten; an
interrupted write leaves only partial files and the product is written whole once the medium recovers, with
the `Failing` and `Recovered` events; a full queue refuses without waiting and a stop abandons what cannot be
written; a stop writes what is queued; a queue needs a capacity.

`src/db/` (task 154): the conformance suite of the portable data model on SQLite (`db::conformance`, reusable by
tasks 235 and 236 with their own `schema`); fresh creation (version, bookkeeping, store information, owner-only
file, clean close); every released fixture and every earlier version upgrading to the current one; a failing
migration rolled back with the previous version and the copy kept; a newer store and an edited migration refused
with the file byte-identical; a file that is not a database kept and replaced (`Warning`); the integrity check on
a healthy and on a damaged store (on demand and at open); a store left in use checked at the next open; readers in
parallel with continuous writes (whole transactions only); a full queue answering busy at once and requests
running on the database threads; file and logical snapshots taken during writes, the export restoring every table
equal, a second import and an import of another schema version refused; a server backend of the configuration
refused without any file; the default configuration opening SQLite; a fake unreachable server retried with a
bounded back-off, never replaced by SQLite, never slowing a reception loop, connecting when it comes up and
reconnecting after a loss, with no password in any event, state or error; migration sets (a registered second
backend without its script fails); value, error, export encoding and password file units.
