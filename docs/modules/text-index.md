# Text index (search database of the received text)

Task 376; code `crates/swr-storage/src/text_index/`; run time `crates/app/src/text_index.rs`. Decision:
[ADR-042](../architecture/decisions/ADR-042-text-search-database.md). The query API (task 378) and the
search screen (task 379) are built on this module.

## What it is

Every EMWIN weather bulletin received, and later every GOES DCS message (task 377), is also recorded in a
query database: one table for each source, searchable columns, indexes and a full-text index (FTS5).
The index is a **copy for queries**. The original bulletin files (`<data>/bulletins/…/<sha256>.z`, task 212)
are written as before and are not touched by the index. With the default storage choices (**Keep only images**)
the raw EMWIN and DCS files are not stored, and the text still reaches the index (task 386, below). The existing history is **not** imported (owner decision);
only what arrives after the feature is on is recorded.

SQLite is the default engine and sits behind the `TextStore` trait (insert batch in one transaction, query,
count, delete older than, evict oldest, compact, statistics). Nothing outside `text_index::sqlite` knows SQL.
No dependency was added: FTS5 is part of the bundled SQLite (`rusqlite` with `bundled`); a test fails if it is
missing from a build.

## Placement

The index has its **own file**, `text-index.sqlite`, beside the metadata database, opened with
`Database::open_text_index` (the same database threads, integrity check and migration runner as the credential
store, with its own migration set `TEXT_INDEX_MIGRATIONS`). Reasons: the heavy full-text writes and a possible
rebuild stay away from the settings database; the retention, the size cap and the flush interval are tuned apart;
the file can be deleted to rebuild the index without touching metadata. The module lives in `swr-storage`
because that crate owns the bulletin store, the retention and the SQLite backend and does not depend on the
plugins; the application turns a parsed bulletin into a record (`crates/app/src/bulletins.rs`).

## RAM first, SD card later

A record enters a bounded buffer in memory (`TextIndex::push_bulletin`, `push_dcs`):

- The push takes a lock for a constant time, builds nothing under it and **never waits for the database**.
- The buffer is bounded in records (default 2 000) and in bytes (default 16 MiB). When it is full the **oldest**
  record is dropped and counted (`text_index.dropped_records`); a warning is logged once per episode. If the whole
  buffer is being written (a flush took every record) the incoming record cannot displace an older one and is
  dropped and counted.
- One record's text is cut at `textCap` (256 KiB) and flagged `truncated`; the original size is kept.
- A writer thread (`swr-text-index`) takes the **whole buffer** out under the lock and writes it **in one
  transaction** outside it, when the flush interval has elapsed since the oldest waiting record (default 60 s,
  5 s to 1 h, 0 refused) or when the batch size is reached (default 500). It also writes at normal shutdown (the
  bulletin service stops the worker first, then the writer, then closes the database, with a deadline of 15 s).
- A failing flush keeps the batch in the buffer (inside the bound), retries after a pause (the interval, at most
  30 s), logs one warning for the episode and one line when it recovers.
- The clock is injected (`Clock`), so the tests of the interval and of the shutdown do not sleep.

**Loss window.** A power loss or a crash loses at most one flush interval of records (and the records that the
buffer dropped). The bulletin files are unaffected. SQLite runs with `synchronous = NORMAL` in WAL mode: a
committed flush survives a power loss.

## Queries see the buffer

`TextIndex::query` and `count` merge the database and the buffer, with the same filter and order for both:

1. The buffer is snapshotted (`Arc` clones, cheap). Identifiers grow in arrival order and records leave the
   buffer oldest first, so the buffer is always a suffix of the identifiers; the records being written stay
   visible until the transaction commits.
2. The database is read for identifiers **below the first identifier of the snapshot**. A record flushed in
   between is read once, from the snapshot; none is missed and none is returned twice.
3. The buffered records are matched in memory by the same typed filter tree (`filter.rs`) that the SQL builder
   (`sqlite.rs`) turns into a `WHERE` fragment, then both are merged by the sort keys. A test runs 33 filters
   over the same data, once in memory and once after the flush, and requires equal answers and counts.

## Schema (migration 1 of the text index store)

| Table | Content |
|---|---|
| `text_sources` | `bulletins` and `dcs` with their title and table (the fields catalogue of task 378 reads it) |
| `text_bulletins` | `id` (assigned when the record enters the buffer), `received_at`, `issued_at` (UTC milliseconds), `satellite` (empty: the EMWIN hand-off does not carry the spacecraft yet), `station`, `wmo_header` (`TTAAii`), `office` (`CCCC`), `product` (AWIPS), `class`, `tier` (`A` to `D`), `name`, `header` (the heading words), `size`, `truncated`, `checksum` (unique), `file_id` (name of the stored file, NULL when it is gone or never existed), `text` |
| `text_dcs_messages` | `id`, `received_at`, `address`, `carrier_start`, `carrier_end`, `signal_dbm`, `freq_offset_hz`, `phase_noise_deg`, `modulation`, `data_rate`, `channel`, `spacecraft`, `parity_errors`, `crc_ok`, `size`, `truncated`, `payload`, `text` (created here, filled by task 377) |
| `text_bulletins_fts`, `text_dcs_messages_fts` | FTS5, external content (the rows are not stored twice), tokenizer `unicode61` without diacritics folding; columns `header, text` and `address, text`; kept consistent by `AFTER INSERT` and `AFTER DELETE` triggers in the transaction of the row |

Indexes: `received_at`; `(station, received_at)`, `(wmo_header, received_at)`, `(office, received_at)`,
`(product, received_at)`, `(class, received_at)` and the unique `checksum` for bulletins; `received_at`,
`(address, received_at)`, `(spacecraft, received_at)`, `(channel, received_at)` for DCS. A test records the
`EXPLAIN QUERY PLAN` of the newest, time, station, header, office, product, class, platform, spacecraft and
channel queries and requires an index and no temporary tree for the sort (the bound on `id` is written `+id < ?`
so that it never takes the place of the index of the order).

A bulletin whose checksum is already in the table is ignored (`ON CONFLICT DO NOTHING`) and counted
(`text_index.duplicates`); inside one process the bulletin store already drops duplicates before the index.

## The filter and the fields

`Filter` is a plain tree (`And`, `Or`, `Not`, `Condition { field, operator }`), not SQL text. Operators: equals,
not equals, contains, starts with, ends with (ASCII case-insensitive), in, not in, between, greater/less (and
or-equal), is empty, not empty and `Match` (full text, only on the field `text`, which covers the text and the
heading). A comparison with a missing value is false, a negation is made two-valued, so SQL and memory agree.
The fields of each source (name, type, sortable) are one table in code (`fields.rs`); a field that is not in it
cannot be filtered, sorted or selected, and a value must have the type of its field. The tree is limited to depth
16 and 256 conditions (the API of task 378 sets lower limits, 5 and 50, and its own error codes).

**Full-text input** is turned into a safe query by `FtsQuery`: words, `prefix*` and `"quoted phrases"`, every
part required; each part reaches the engine as a quoted phrase of letters and digits, so `OR`, `NEAR`, column
filters and quotes of the engine cannot be used. The memory matcher tokenizes the same way.

## Retention

- **Days** (`textIndexBulletinDays`, default 30; `textIndexDcsDays`, default 30): rows older than their days are
  deleted in bounded batches (2 000 rows a statement, at most 25 statements a run); the run continues at the next
  one. The writer runs the retention every 10 minutes.
- **Follow the tiers** (`textIndexBulletinDays` = 0): a bulletin leaves the index in the same flush in which its
  stored file is removed by the tier rules of task 212 (replaced, expired or removed by the budget), and
  bulletins the policy only counts, replaces or refuses are **not recorded**. A row never outlives the file it
  points to.
- **Days kept** (> 0, the default): bulletins the policy only counts (tier D) are recorded too, so that the
  search covers what was received; when the file of a bulletin is removed the row **keeps its text and loses the
  reference** (`file_id` becomes NULL) and goes with the days. Recorded decision: the owner wants the search to
  cover what was received, and the routine replacement of tier C (one bulletin per station) would otherwise erase
  most of the history from the search.
- **Size cap** (`textIndexMaxMib`, default 1 024): when the pages in use (file minus free pages) exceed the cap,
  the oldest rows go first, enough to reach 90 % of the cap, then the full-text index is compacted (`optimize`)
  so that the pages are free before the size is measured again. The file does not shrink (there is no `VACUUM`
  on the reception path; freed pages are reused); shrinking the file is an operator action with the station
  stopped.
- A file removal reaches the index through `TextIndex::release_files`: buffered rows change at once, rows already
  written at the next flush.

**Size estimate** (an estimate, not a measurement): the index stores the text plain and the file is zlib
compressed (about 3 to 4 times smaller for text), and the full-text index adds roughly the size of the text again,
so a row costs about 5 times the compressed file. The file budget of task 212 (256 MiB by default) therefore
corresponds to about 1.3 GB of index if every bulletin were indexed; the default cap of 1 GiB and the days bound it.

## Configuration

`storage.textIndex*` ([swr-config.md](swr-config.md#text-index-options),
[configuration.md](../operations/configuration.md)): `textIndexEnabled`, `textIndexFlushSeconds`,
`textIndexFlushBatch`, `textIndexBufferRecords`, `textIndexBufferMib`, `textIndexBulletinDays`,
`textIndexDcsDays`, `textIndexMaxMib`. They are flat keys of the `storage` section, like the bulletin options
(the task text asked for a `textIndex` section; a new section would have touched the section list, the schema
version and the screens for eight options of the same subject, so it was recorded as a deviation). All are read
live by the writer (`restart_required` false); a smaller buffer is enforced by the next push.

## Query API (task 378)

The HTTP layer is in [swr-api.md](swr-api.md#text-search-api-task-378); this part is what the index adds for it.

- **Time limit.** `TextIndex::query_until(query, deadline)` and `count_until` give the statement a deadline. The SQLite backend installs a progress handler
  (the `hooks` feature of `rusqlite`, no new crate) on the reader connection for the statement; when the deadline has passed the engine cancels it and the
  answer is `TextError::Timeout` (`storage.database_timeout`), and the reader serves the next statement. The buffer is scanned first, so a query is never
  cancelled half way through merging. `Session::set_deadline` is the contract hook; a backend without it ignores the deadline.
- **Late materialisation.** A page is read in two steps: a narrow select of the identifiers and the sort fields of the first `offset + limit` rows, then
  one `id IN (...)` select of the columns of the rows of the page. A deep page of a wide table does not read the text of the rows it skips.
- **Counts.** `IndexStatus.queries` and `.query_timeouts` are published as `text_index.queries` and `text_index.query_timeouts` (counts only, never text).
- **Saved filters** are a table of the metadata database (`text_search_filters`, migration 24): [swr-storage.md](swr-storage.md#saved-text-search-filters).

## Monitoring

The monitor source `text_index` (slow group) publishes `text_index.buffered_records`, `buffered_bytes`, `pushed`,
`flushed`, `dropped_records`, `flushes`, `flush_failures`, `duplicates`, `retention_deleted`, `last_flush_age`
(s), `last_flush_ms`, `bulletin_rows`, `dcs_rows`, `used_bytes`, `file_bytes`, `last_error`, `queries` and `query_timeouts` (task 378); all are
unavailable while the index is off. (The task called the dropped counter `textIndex.droppedRecords`; the monitor
contract allows lowercase names with `_` and `.`, so it is `text_index.dropped_records`.) The rows, size and last
error are refreshed every minute by the writer.

## DCS messages

Task 377. The GOES DCS files are decoded by the plugin (`swr-plugin-goes-hrit`, `dcs.rs` and `dcs_hub.rs`, layout in
[goes-dcs.md](../protocols/goes-dcs.md)); the application connects the hub to the index
(`text_index::connect_dcs`): each message that passes the platform filter becomes a `DcsRecord` and enters the **same
memory buffer** (`push_dcs`) as a bulletin, never waiting for the database, and is written at the flush interval or
at shutdown. Nothing is written to a jsonl file. Messages with a wrong block CRC are not decoded, so every row has
`crc_ok = 1`; the column stays for a later source that stores damaged messages. `parity_errors` is 0 or 1 (the
ground system reports a flag, not a count), `data_rate` is 100, 300 or 1200 (NULL when undefined), `spacecraft` is
the name of the spacecraft code of the channel word (`GOES-East`, `GOES-West`, `GOES-Central`, `GOES-Test`), the
`payload` is the message as received (type code first, parity bit set) and `text` its printable form. The original
LRIT file is stored or dropped by the storage choices as before (`unhandled-dcs`).

The **platform filter** (`storage.textIndexDcsAllPlatforms`, `storage.textIndexDcsFilterFile`) and the counters are in
[the plugin module](swr-plugin-goes-hrit.md#dcs-files). The DCS files are decoded whenever the index is on, whatever
raw files are stored ([Text without raw files](#text-without-raw-files)); with the index off and the DCS files not
stored, the class is dropped before decoding as before.

## Text without raw files

Task 386. Before it, the file-class selection of task 255 dropped the EMWIN and DCS classes before their handlers ran,
so with the default **Keep only images** nothing reached the index. Now `storage.textIndexEnabled` adds the EMWIN text
and the DCS to the plugin's *decoded* kinds (`Selection::decoding`; the kinds *stored* do not change, see
[the plugin module](swr-plugin-goes-hrit.md#text-decoded-for-the-search-database)). The DCS handler decodes every
file into the hub (filter and counters as in [DCS messages](#dcs-messages)) and delivers the raw file only when it
is stored. The EMWIN handler offers each complete text product to the tap's **index-only sink**
(`BulletinTap::offer_index_only`); the application queues it with `BulletinInput::index_only`, and the bulletin worker
calls `BulletinStore::process`, which for such a bulletin only computes the digest (a bounded set of 4 096 digests
drops repeats) and the tier, **writes no file, changes no tier, class or budget counter and replaces nothing**
(`indexed_only` counts them), then offers the record to the index with an empty `file_id`. With
`textIndexBulletinDays` = 0 (rows follow the files) such a bulletin is not recorded. If the same bulletin is later
stored (the choices changed) the existing row keeps its empty `file_id`: the checksum is unique. The queue is the
bounded one of task 212; a full queue drops and counts as before, so reception never waits.

## Tests

`src/text_index/tests.rs` (the writer with an injected clock and a fake store: interval, batch, one transaction,
shutdown, failing flush kept and recovered with one warning, retry pause, drop-oldest and its metric, a push that
returns while the database is blocked, the byte bound, a record that cannot fit; the SQLite store: schema and
indexes, a record found in the buffer and once after its flush, pages across both, SQL and memory agree, full
text words/prefixes/phrases and a deleted row leaving the index, truncation, duplicates, an all-or-nothing flush,
DCS, query checks and injection, `EXPLAIN QUERY PLAN`, retention by age, by size cap and by tier, the writer
thread, identifiers after a restart), `src/bulletins/tests.rs` (the store feeds the index and releases files) and
`crates/app/src/text_index/tests.rs` (readings, the path from the EMWIN hand-off to a query).

## Not done here

The screen (task 379) is a separate task; the query API is done (task 378, above). The DCS decoder (task 377) fills the DCS
table: [DCS messages](#dcs-messages) below. The
spacecraft of a bulletin is empty until the EMWIN hand-off carries it. A real Raspberry Pi 3 run (memory and SD
write measurements) was not made in this task.
