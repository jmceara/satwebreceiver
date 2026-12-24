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

`Available` ([ADR-025](../architecture/decisions/ADR-025-product-storage-policy.md)), with three parts delivered: the **product store** (tasks 168 and 087), which writes received
products and their metadata records into the versioned file layout, behind a disk-space guard and with one database
reference per file; the **database store** (task 154, [ADR-024](../architecture/decisions/ADR-024-database-backends.md)):
contract, SQLite backend, migrations, integrity, snapshots and the database threads; and the **stored-file table**
(migration 2, task 087). The product index repository is delivered (task 088, [Product index](#product-index)); the retention (task 171,
[Retention](#retention)) is the only deleter of received files, and, with the [lossless compaction](#lossless-compaction)
(task 223), the only one that stores an original again in another form, and only with an enabled policy. The [backups](#backup-and-restore) (task 030) save the configuration and a logical snapshot of the database, and restore them all or nothing. Operator view: [storage.md](../operations/storage.md). The derived versions an enhancement produces are stored by [`derived`](#derived-versions) (task 096).

## Layout

`src/layout.rs`, pure functions with no disk access. `LAYOUT_VERSION` (1) is recorded with every reference.

```
<data root>/products/<satellite>/<YYYY>/<MM>/<DD>/<product type>/<name>[.record]
<data root>/derived/   <data root>/cache/   <data root>/tmp/
```

`Area` (`Products`, `Derived`, `Cache`) names the area of a reference. `storage.productsDir` (task 233) moves
`products/` only; `tmp/` is `<data root>/tmp` (the store is started with `StoreOptions::data_dir`; without it, `tmp`
beside the products directory). **Names**: `sanitize_name` and `sanitize_component` map every character outside
`[A-Za-z0-9._-]` to `_`, strip leading `.`, `_`, `-` and trailing `.`, prefix a Windows device name with `_`, append
`_` to a name ending in `.record` or `.part`, shorten to 240 bytes (64 for a component) keeping a short extension,
and return `unnamed` when nothing is left; the result always satisfies `is_valid_component` (a deterministic
property sweep of 20 000 hostile inputs proves it, and that a path built from them has one normal component each).
`numbered(name, n)` is `<stem>~<n><.ext>`. **Date**: `civil(time)`, `utc_date`, `utc_timestamp` and
`parse_utc_timestamp` (the inverse; anything it cannot read is `None`, never guessed).

## Product store

`src/products.rs`. `ProductStore::start_at(root, StoreOptions, &ThreadManager)` starts one writer thread
(`swr-products`, role `Storage`) behind a bounded queue (`Reject` policy; the composition root sizes it with
`productQueueCapacity`). `offer(StoredProduct)` never blocks and never touches the disk: it queues the
product or hands it back when the queue is full, over its byte budget, or the store is stopped. **Byte budget**
(`StoreOptions::max_queued_octets`, default `DEFAULT_MAX_QUEUED_OCTETS`, 64 MiB, two of the largest file units;
[ADR-022](../architecture/decisions/ADR-022-file-unit-bound.md), task 229): the octets of the products and records queued
or being written; a product that would pass it is refused (`refused`, and `over_budget`), unless nothing is queued, so a
product larger than the budget is still stored. The caller (the product sink of a
pipeline, [app.md](app.md#product-output)) turns a refusal into backpressure, so a slow or failing disk
never reaches acquisition ([data-flow.md](../architecture/data-flow.md)).

**Product** (`StoredProduct`): `plugin`, `satellite` (optional), `kind` (product type), `name`, `bytes`,
`record` (the text of its metadata record), `received` (wall clock), `product_time` (the time the product carries,
optional) and `reception` (the pipeline instance, optional). `place(&product)` gives its `Placement` (directory,
sanitized names, the time the date comes from, and whether that is the reception time).

**Contract surface.** `offer`, `status`, `state`, `events`, `stored_events`, `directory`, `set_directory`,
`set_min_free_bytes` and `shutdown`: there is **no operation that updates, overwrites, moves or deletes a stored
file**, and none takes a path. `products/` grows through the store only; the retention ([Retention](#retention)) is the
only deleter, a separate operation that needs an enabled policy, or the operator's deletion of one image (`Retention::delete_product_blocking`, task 294), recorded in the history as a manual run.

**Rules.**

| Rule | How |
|---|---|
| Path confinement | Every component (satellite, plugin, product type, name) is sanitized ([Layout](#layout)), so the result is always inside the products directory; nothing is refused for its name |
| Safe write | Product and record are written to `tmp/<pid>-<n>.part` (`create_new`), synchronized, then published under their names by a hard link (it fails when the name exists; where the file system has no hard links: existence check, then rename; across volumes: a copy to a hidden partial file beside the target, then a rename there). The temporary name is removed; the product is published first, then the record. Both are then marked read-only (best effort). A `.part` file is never a product. A failed attempt removes only its own partial files |
| No overwrite | A name already taken by a file with **other content** (or by a lone record) is numbered before its extension: `name~1.TXT`, `name~2.TXT`… up to 9 999, then `storage.too_many_duplicates` and the product is counted `rejected`; a `StoreEvent::NameTaken` is published (logged in the Storage category) and `renamed` counts it |
| Idempotence | A file of that name with the same size and SHA-256 is the same product: nothing is written (`duplicates`), no `product stored` event; the record is written if it is missing (a crash between product and record) and the reference is added if it is missing |
| Immutable originals | The contract has no mutation; the files are read-only on disk; the checksum is recorded in the reference. Verified by checksum before and after a test run that offers the same names with other content, the same content again and hostile names |
| Orphans | At start, `remove_orphans(tmp)` removes the `*.part` files an interrupted write left (only those, only in `tmp/`); `StoreStatus::orphans_removed` counts them. The recovery routine of task 158 will call the same function (task 158 is not implemented; the call is recorded in its file) |
| Failure | A write that fails (disk full, permission, missing volume) is retried every second with the same product: the queue fills and the producer is refused. Nothing is lost while the store runs. `StoreEvent::Failing` (with the system's error kind, never a path) and `Recovered` are published on the transitions only. A step that fails after the product was published (the record) is finished by the next attempt, which counts the product as stored once |
| Shutdown | `shutdown(deadline)` closes the queue, writes what is queued and joins the writer; products that still cannot be written are counted as `abandoned` (`StoreEvent::Abandoned`). `state()` is then `Stopped` |

### Disk-space guard

`src/guard.rs`. The free space comes from `StoreOptions::free_space` (`FreeSpace = Arc<dyn Fn(&Path) -> Option<u64>>`),
injected by the composition root from the system's volume list (the measurement of the storage monitoring, task 033;
`swr-storage` does not depend on `swr-monitor`). The writer thread measures at most every
`space_check_interval` (5 s by default, also while idle, so the state is visible without traffic) and subtracts what
it writes in between. Levels (`SpaceLevel`): `Unknown` (not measurable, or minimum 0), `Ok`, `Low` (free below twice the
minimum: `StoreEvent::SpaceLow`, state `Warning` `storage.low_space`), `Exhausted` (free below the minimum:
`StoreEvent::SpaceExhausted`, state `Error` `storage.insufficient_space`). Before each write the product is refused when
`free < minimum + its size`: it is **dropped and counted** (`not_stored`), never retried, so reception is not held;
nothing is deleted. `StoreEvent::SpaceRestored` when the level returns to `Ok`. Events are published on transitions only.
`set_min_free_bytes` (from `storage.minFreeMib`, applied by the sink factory when a reception starts) takes effect at
once on the last measurement.

### Database reference and the `product stored` event

`src/files.rs`, table `stored_files` (migration 2, `src/db/migrations/sqlite/0002_stored_files.sql`; PostgreSQL and
MariaDB scripts come with tasks 235 and 236 and must pass the same repository tests). One row per file: `id` (the
first 32 hexadecimal characters of SHA-256 of `<area>/<path>`: the same file always has the same id), `area`
(`products`, `derived`, `cache`), `path` (relative to the **area directory**, `/` separated: the products directory
can be outside the data root, so the area directory is the base that can be relocated), `size_bytes`, `checksum` and
`checksum_algorithm` (`sha256`, lowercase hexadecimal), `layout_version`, `satellite`, `plugin`, `product_type`,
`product_time` (microseconds, UTC) with `product_time_from_reception` (1 when the product carries no time and the
reception time was used), `stored_at`, `reception`, `parent_id` (the original of a derived version; foreign key) and
`UNIQUE (area, path)`. `record_blocking(&Database, &FileReference)` inserts the row unless one exists, in one
transaction on the database writer thread, waiting for the answer from the dedicated writer thread (a busy queue is
tried again three times); `find` and `count` read. **The row is written after the file is complete and renamed**; a
failure of the database never stops the store: the file stays, `unreferenced` counts it, `StoreEvent::ReferenceFailing`
is published once and the state is `Warning` `storage.reference_failing` until a reference succeeds again
(`ReferenceRecovered`). Re-indexing (task 088, [swr-image.md](swr-image.md#re-indexing)) adds the rows of files that have none.

`ProductStore::stored_events()` is an `EventBus<ProductStored>` (`swr-core` bus): one event per product stored
(`file: FileReference`, `id`, `referenced`), never for a duplicate. The image index and the reception history (tasks 088
and 170) subscribe to it.

**Status** (`StoreStatus`, atomics, read from memory): `written`, `bytes`, `rejected`, `duplicates`, `renamed`,
`not_stored`, `failed_attempts`, `failing`, `abandoned`, `refused`, `over_budget`, `referenced`, `unreferenced`,
`reference_failing`, `orphans_removed`, `queued`, `capacity`, `queued_octets`, `max_queued_octets`, `last_written`,
`free_bytes`, `min_free_bytes`, `space`. `state()` gives the standard state: `Error` below the minimum, `Warning` near
it, while writes fail or references fail, `Stopped` after shutdown, otherwise `Running`. The Web API serves it at
`GET /api/v1/storage/status` ([swr-api.md](swr-api.md#storage-status)).

### Survey of Phase 8 persistence (task 087)

Every product written to disk by the reception path goes through one place. The survey of the crates that create files
(`fs::write`, `File::create`, `OpenOptions`, `create_dir_all`, `fs::rename`) found: the product store (this module); the
IQ recording writer (`swr-dsp::recording`, **its own writer by design**, task 064, out of scope here); the logging
writer; the configuration persistence (`swr-config`); the database files (`swr-storage::db`); the data directory probe;
and tools, benches and build scripts. No plugin (`swr-plugin-goes-hrit` and the others) writes to disk: plugins emit
`Unit::File` through the pipeline's product output, the composition root connects it to the store
(`crates/app/src/products.rs`, `StoreSink`), and the sink never touches the disk. Nothing needed rerouting; the task
changed what the store does with what it receives. The one change to a contract: `StoredProduct` gained two optional
fields (`product_time`, `reception`) and the rejection `UnsafeName` / code `storage.unsafe_product_name` was removed
(names are sanitized instead of refused); the layout of task 168 (`<plugin>/<satellite>/<date>/<type>`) is replaced by
the one above. Files already written under the previous layout stay where they are: nothing in this module moves
files, and they have no reference (the operator can move them).

## Derived versions

`src/derived.rs` (task 096). The file an enhancement of an original produces is stored in the `derived/` area beside a reference whose `parent_id` is the
original; the module names the original and never touches the products area (the product store still has no operation that updates or deletes a stored file).
`store_blocking(&Database, directory, &NewDerived)` (for a dedicated thread) places the file under `<satellite>/<YYYY>/<MM>/<DD>/<kind>/<name>` of the
**original's** satellite and product time (components sanitized as in [Layout](#layout), so a hostile name stays inside the area), checks `count_blocking` against `MAX_DERIVED` (100,
`DerivedError::TooMany`), writes it with the safe write of the product store (a hidden partial file in the target directory, synchronized, renamed, read-only afterwards,
no partial file left on failure) and then records the reference (`area` `derived`, `plugin` = what made it, the original's satellite, time and reception). The rules:
the same content already at the name is **the same version** (nothing is written, the reference is added if it is missing: a failure after the write is finished by the next identical request,
`StoredDerived::created` false); other content at the name gets the next numbered name (`name~1`, up to 99, then `DerivedError::NameTaken`); a database failure is `Database`, a file failure `Io`.
`store_file_blocking(&Database, directory, &NewDerivedFile)` (task 222) is the same for a **finished file** instead of bytes in memory (an exported animation of up to 200 MiB): the checksum is read in blocks and the file is moved into place (renamed, or copied through a hidden partial file when the volumes differ) with the same placement, numbering, read-only mark and reference; the source is gone afterwards, also when the same version was already stored, and is left where it was when the write fails.
`set_metadata_blocking` stores the fields that say how the version was made in `product_metadata` (keyed by the reference, [Product metadata and history](#product-metadata-and-history));
`is_derived_of_blocking` checks that a file is a derived version of a given original. The derived files are removed by the retention with their original ([Retention](#retention): derived
versions first). The write does not consult the disk-space guard. The Image Manager also lists the version in the product index ([swr-image.md](swr-image.md#enhancement)); `IndexedProduct::parent_id` (selected with the row from `stored_files.parent_id`) tells a derived version from a received product. Tests: the satellite, date and kind placement, the reference, read-only and no partial file; the same content stored once and
other content numbered with the first file untouched; a lost reference found again; a hostile name inside the area and the metadata kept and replaced; the bound of 100 versions.

**Several parents** (task 104). `parent_id` holds one parent. An RGB composition of three originals uses its **red** source as the primary parent (the retention and the limit of `MAX_DERIVED` work on it, unchanged) and
records all three in its metadata fields (`enhance.parent.red|green|blue`, [swr-image.md](swr-image.md#rgb-composition)); **no schema change**: a table `derived_parents` was considered and not made, because every
migration is a numbered script per backend with a released fixture and pinned version numbers in the tests, and the PostgreSQL and MariaDB scripts of tasks 235 and 236 would repeat it. `files::derived_named_in_metadata(database, names, value)`
returns the derived files that have one of the metadata fields `names` with the value `value` (oldest first, at most `MAX_DERIVED`, each once), walking from the derived files through the `(area, path)` index and the primary key of the metadata, so its cost
follows the number of derived files; the Web API lists a composition under each of its sources with it. A source that is not the primary parent can be removed (retention) without breaking anything: the version is a file of its own whose
record names the parent that is gone. `index::originals_between_blocking(database, satellite, region, from, to, limit)` lists the image originals (no `parent_id`) of a satellite and region within a time range (the files of one scan), case-insensitive on the
satellite and region, oldest first. Tests: `derived::tests::the_derived_files_that_name_a_file_in_their_metadata_are_found_from_it` (each file once for two roles, other names, values and the original not found, no name); the range query through
`swr-image` `tests/compose.rs` (siblings of a scan).

## Processing history

Migration 10, `0010_processing_history.sql` (task 106; the PostgreSQL and MariaDB scripts come with tasks 235 and 236 and must pass the same repository tests). `src/processing.rs`, tables
`processing_history(derived_id PRIMARY KEY REFERENCES stored_files ON DELETE CASCADE, kind, chain, recipe, created_at, software_version)` and `processing_parents(derived_id, position, parent_id, role)`:
how every derived version was made. `kind` is `chain`, `composition`, `composite` or (task 222) `animation`, whose `recipe` holds the parameters of the export and whose parents are at most 16 frames; `chain` is the JSON array of steps (`id`, `version`, every parameter) so a record can be read and applied
again without the original it came from, `recipe` the recipe of a composition or composite, `created_at` microseconds in UTC and `software_version` the version of the application that made it.
A parent row has a position and, for a composition or composite, the role or slot; it is **not a foreign key** (the lineage of a version whose original the retention removed can still be read),
while the rows go with the derived version (`ON DELETE CASCADE`). The derived-parents question left open in [Derived versions](#derived-versions) (a table was considered and not made) is closed
by this migration: the parents of a version are queryable here, `stored_files.parent_id` still holds the primary one.

- `record_blocking(&Database, &NewProcessing)`: writes the record and its parents in one transaction; a second call for the same version keeps the first record (a version found again keeps how it
  was first made); texts over 256 KiB or more than 16 parents are `InvalidRequest`.
- `get_blocking`, `for_original_blocking`: the record of a version, and the records of the versions that name an original among their parents, oldest first.
- `delete_derived_blocking(&Database, derived_directory, id)`: deletes a derived version, its file and its rows together. The file is moved aside, the rows (index row and reference, with
  metadata, history, tile access and processing rows by cascade) are deleted in **one transaction**, and the file is unlinked only after the commit; a failed transaction puts the file back.
  An original (no parent, or an area other than `derived`) is `DeleteError::NotDerived`, a version another version is made from is `HasDependants`, a path that is not plain is refused; there is no
  operation on the products area in this module. Not covered: the cached thumbnails and renditions of the version are left to the cache policy.

Tests (unit, through the real database): the record with its chain, parents, time and software version and the first record kept; a composition found from each of its parents with the roles and the
recipe; deleting a derived version removes the file and the rows and leaves the originals; an original is refused. The migration tests (`db::tests`) cover the fixture `v0010.sqlite`.

## Cache

`src/cache.rs` (tasks 089 and 219): the regenerable files of `<data>/cache/`, the thumbnails and the renditions. `thumbnail_path(cache, id, size)` builds
`thumbnails/<id[0..2]>/<id>-<size>.png` from a product identifier (32 lowercase hexadecimal characters; anything else gives `None`), never from text of a
product, so the path cannot leave the directory. `write` is a safe write (hidden partial file, synchronized, renamed; an existing file is replaced);
`read` reads a regular file of at most 16 MiB. Cache files have no database reference: they are not received files.

The renditions of an image (task 219, [swr-image.md](swr-image.md#renditions)) live in one directory per product, built from the identifier only:
`rendition_directory` (`renditions/<id[0..2]>/<id>/`), `preview_path` (`preview-<max side>-q<quality>.jpg`), `tiles_directory` (`tiles/`),
`tiles_manifest_path` (`tiles/manifest.json`), `tile_path` (`tiles/<z>/<x>_<y>.jpg`) and, for the viewer (task 090), `display_path` (`display-full.png`, or `display-<max side>.png`; read back by `read_display`, up to 128 MiB, because a full-size rendition can be larger than any other cache file). `partial_display_path` (task 094: `display-partial-<full|side>-<coverage token>.png`, the display rendition with the lines that were never received transparent; the token must be hexadecimal) and `remove_stale_partial_displays` (keeps only the one named). `marked_path`, `find_marked` and `remove_stale_marked` (task 394: `marked-<hash>.<extension>`, the copy with the watermark; 16 hexadecimal digits and a known format only). `remove_tiles` deletes the tile pyramid of a product (the
daily sweep) and `remove_renditions` its whole directory (a removed product); both remove only that directory, never follow a symbolic link, and
report a missing directory as nothing to do. These are the only deletions of the crate, and they touch regenerable cache files only.

## Rendition access

`src/renditions.rs`, table `rendition_access` (migration 4, `0004_rendition_access.sql`; task 219): `file_id` (the product, `stored_files.id`,
`ON DELETE CASCADE`) and `last_access` (UTC microseconds), with an index on the time. `touch_blocking` (upsert of several products),
`last_access_blocking`, `older_than_blocking` (oldest first, at most 500) and `forget_blocking`; portable data model only, `*_blocking` for a
dedicated thread. Losing the table only delays the removal of unused tiles.

## Product metadata and history

Migration 5, `0005_product_metadata_history.sql` (task 093; PostgreSQL and MariaDB scripts come with tasks 235 and 236 and must pass the same
repository tests). `src/metadata.rs`, table `product_metadata` (`file_id` -> `stored_files.id` `ON DELETE CASCADE`, `position` from 0, `name`,
`value`, `flags`: bit 0 cut to the limit, bit 1 characters replaced): the source headers of a product, a copy that re-indexing replaces from the
file (`replace_blocking`, in the transaction of the index row); limits `MAX_FIELDS` 256, `MAX_NAME_CHARS` 64, `MAX_VALUE_CHARS` 1 024; reads `list`
and `list_blocking`. `src/history.rs`, table `product_history` (`file_id`, `seq` from 1 per product, `at` UTC microseconds, `kind`, `detail` JSON
object of at most 1 024 octets): **append-only**, the module has no update or delete operation (rows go only with their product); `append_blocking`
(a batch in one transaction, `seq` assigned per product in the order of the batch), `list` (newest first, at most `MAX_PAGE` 200, with the total) and
`list_blocking`. The kinds delivered are the `KIND_*` constants; the set is open. The history **cannot be rebuilt from the files**, so it is
operational data of the metadata backup: the logical export of the database (the backup of task 030) covers every table, and a test exports and
restores it. See [swr-image.md](swr-image.md#metadata-and-history).

## Reception history

Migration 6, `0006_receptions.sql` (task 170; PostgreSQL and MariaDB scripts come with tasks 235 and 236 and must pass the same repository tests).
`src/receptions.rs`, table `receptions`: one row for each run of a pipeline that reached `Running` (`id` opaque, `instance`, `started_at`, `ended_at`,
`end_reason` `stopped` \| `error` \| `interrupted` (`NULL` while it runs), `end_detail`, `end_is_checkpoint`, `last_checkpoint_at`, the satellite profile and
its version, the plugin and the pipeline with their versions, the source (`device` or `playback`, its identifier, model and serial as the driver reports them),
the frequency and the sample rate in use, the statistics and the signal quality summary). A statistic the pipeline does not provide is `NULL`
(**unavailable**) and is read back as `None`, never as zero. The products of a reception are not a second table: each stored file reference carries the
identifier of the reception in `stored_files.reception` (index `stored_files_by_reception`), and the record counts and lists them from there
(`product_count`; `GET /api/v1/receptions/{id}/products` uses the `reception` filter of the product index).
`index::originals_of_reception_blocking(reception, from, to, limit)` lists the image originals of one reception in a time window (ADR-037: the
channel images of one pass, which have no region, are the scan of an RGB composition).
A reception the pass gate started (task 303, migration 18) also keeps the pass it was started for, as predicted:
`NewReception::pass` (`PassMetadata { aos, los, max_elevation_deg }`, columns `pass_aos_at`, `pass_los_at`,
`pass_max_elevation_deg`); `None`/`NULL` for any other reception and for every record before the migration. They are estimates
from the orbital elements, never measurements. Test: `tests/receptions.rs`
(`a_gated_reception_keeps_its_predicted_pass_and_another_has_none`). `orbital::get_blocking` reads the stored elements of one
satellite from a service thread (the pass gate).

A reception whose plugin measures its link also keeps a **link summary** (task 310, migration 19): `Statistics::link_summary`, JSON
text in `receptions.link_summary`, written with each checkpoint and the close like the other statistics. Its shape and version belong to
the plugin (Meteor LRPT: `src/meteor_link.rs`, [app.md](app.md#pass-gate)); the table stores it as is. `None`/`NULL` is unavailable, for a
pipeline that measures no link and for every record before the migration. Test: `tests/receptions.rs`
(`the_link_summary_is_kept_with_the_statistics_and_absent_means_unavailable`), fixture `v0019.sqlite`.

Operations: `open_blocking`, `checkpoint_blocking` (the statistics and the time they were taken; refused once the reception is closed), `close_blocking`
(final statistics; a reception ends once; `Interrupted` is not accepted here) and `recover_interrupted_blocking`, which closes every record left open as
`interrupted` with the values of its **last checkpoint** and that checkpoint as the end time (`end_is_checkpoint`), or no end time when none was written;
the readers `list` (filters: start range, satellites, pipelines, end reasons including `in_progress`; ordered by start; paged, at most 200), `get`,
`get_blocking` and `facets`. The `*_blocking` operations are for a dedicated thread. `ReceptionEvent` (`Opened`, `Checkpointed`, `Closed`) is what the
recorder publishes. The history **cannot be rebuilt from the files** ([ADR-006](../architecture/decisions/ADR-006-persistence.md)), so the table is part
of every backup: the logical export covers every table, and a test exports it. Who writes it: the recorder of the composition root
([Reception history recorder](../architecture/threading.md#reception-history-recorder) and [the user guide](../user-guide/reception-history.md)).

## Saved text search filters

Task 378, `src/text_filters.rs`; migration 24 (`0024_text_search_filters.sql`), table `text_search_filters`: `id`, `owner` (user identifier; 0 when authentication is off), `name`, `source` (`bulletins` or `dcs`), `definition` (the JSON of the filter, columns and sort the screen saved; the API checks it against the catalogue before it is stored, and again when it is used), `created_at`, `updated_at`; `UNIQUE (owner, name)`. `list`, `get`, `create`, `replace` and `delete` take the owner and never see another owner's row; `create` and `replace` run in one transaction on the writer thread and answer `Stored`, `NameTaken`, `LimitReached` (50 for an owner) or `NotFound`. A name is 1 to 80 characters, a definition at most 64 KiB. Part of every backup and of the logical export; the filters of a deleted user stay until the owner is gone from the database (they are never read by another user). Tests: the inline tests of the module and the fixture `tests/data/db/sqlite/v0024.sqlite` of the migration tests. `DbError::Timeout` (`storage.database_timeout`, temporarily unavailable) is the answer of a statement that passed its deadline (`Session::set_deadline`).

## Table export

Task 351 ([ADR-040](../architecture/decisions/ADR-040-export-and-integration-hooks.md) decision 2). `src/table.rs` is the **generic** table writer of the data
exports; the product list (task 352) and the text search export (task 378) use it with their own columns. A `TableSpec` is the format name, its version
and the column names; a row is a list of `Cell`s (`Empty`, `Text`, `Time`, `Integer`, `Unsigned`, `Real`, `Bool`). `TableWriter` appends the header (or the
start of the JSON object, with `generatedAtUtc`, `total` and `truncated` from a `Preamble`), each row and the end to a buffer the caller owns; it does no
I/O and holds no row, so the caller streams. It refuses a row of the wrong width, a row before `begin` or after `finish`, and a row past
`MAX_EXPORT_ROWS` (100 000); `rows_to_send(total)` says how many rows to send and whether the table is cut.

- **CSV:** UTF-8 without a byte order mark, RFC 4180 (comma, CRLF, header row, quotes only where a field has a comma, a quote or a line break), `.` as decimal
  separator, unknown is an empty field. A `Text` that starts with `=`, `+`, `-`, `@`, a tab or a carriage return is written with a leading apostrophe;
  numbers, booleans and times are never changed, so a negative number stays a number.
- **JSON:** `{format, version, generatedAtUtc, total, truncated, items}`, items flat by column name, `null` for unknown, a text as it is.
  A value that is not finite is unknown in both.
- A new column goes at the end and keeps the version; removing, renaming or changing the meaning of one raises it.

`TableWriter::with_columns(format_name, version, columns, format, preamble)` (task 378) is the same writer for a table whose columns the reader chose (the text search export: `swr.text-bulletins` and `swr.text-dcs`, version 1); `new(spec, ...)` calls it. The names are constants of the code, never input.

`src/receptions_export.rs` defines `RECEPTIONS_TABLE` (`swr.receptions`, version 1, 35 columns) and `reception_row(reception, mask_serial)`. The source
identifier and the times and elevation of a predicted pass are not columns (they give the serial or the position of the station); the serial is passed
through the caller's masking function (HW-2). Times are RFC 3339 in UTC to the millisecond, as the API writes them. The route is in
[swr-api.md](swr-api.md#reception-history).

## Reception setting changes

Migration 14, `0014_reception_setting_changes.sql` (task 262, [ADR-029](../architecture/decisions/ADR-029-live-gain-of-a-pipeline-owned-device.md); PostgreSQL and MariaDB scripts come with tasks 235 and 236).
`src/setting_changes.rs`, table `reception_setting_changes(reception, seq, changed_at, setting, previous, value, actor, PRIMARY KEY (reception, seq))` and an index on
`changed_at`: the receiver gain, AGC and Bias-T applied while a reception was open. `setting` is `gain`, `agc` or `biasTee`; `previous` and `value` are compact JSON text
the writer produces (the store bounds them, 1 to `MAX_VALUE_BYTES` = 2 048 bytes); the values in effect when the reception opened are its first rows with `previous`
`NULL`; `actor` is `NULL` until authentication exists. `seq` is assigned inside the writing transaction (the largest of the reception plus one).

Operations: `record_blocking` (one transaction; a change beyond `MAX_PER_RECEPTION` = 10 000 rows of its reception is not written and the count of what was written
is returned, so the caller counts the rest; an invalid text refuses the whole batch with `InvalidRequest`) and `list` (asynchronous: `[from, to)`, optionally one
reception, oldest first, ties by reception and `seq`, paged, at most 1 000). Part of the reception history, so part of every backup and of the logical export.
Who writes it: the recorder of the composition root ([app.md](app.md#product-output), [threading.md](../architecture/threading.md#reception-history-recorder)); who reads
it: [swr-api.md](swr-api.md#reception-history). Tests: `tests/setting_changes.rs` and the fixture `tests/data/db/sqlite/v0014.sqlite` of the migration tests.

## Quality history

**Since task 423 nothing is written here**: the minutes live in the [quality store of swr-monitor](swr-monitor.md#minutes-of-the-quality-history-task-423). The tables stay as they are (no schema change), are read
for the rows of earlier versions and empty themselves as `keepDays` passes; `insert_minutes_blocking` is used only by the tests.

Migration 9, `0009_quality_history.sql` (task 226; PostgreSQL and MariaDB scripts come with tasks 235 and 236 and must pass the same repository tests; the SQLite script is `WITHOUT ROWID`, an engine detail the other scripts replace with their own primary key).
`src/quality.rs`, table `quality_minute(name, minute, min, max, mean, last, samples, unavailable, PRIMARY KEY (name, minute))`: one row for each measurement name and
UTC minute (`minute` is whole minutes since the Unix epoch). `samples` is how many values were folded and `unavailable` how many samples had no value; a minute in which every sample was
unavailable has `samples = 0` and `NULL` min, max, mean and last (**unavailable**, read back as `None`, never as zero). An index on `minute` serves the retention. The small table
`quality_series(name, last_minute)` lists the names that have rows so the list of names never scans the aggregates; it is written in the same transaction.

Operations: `insert_minutes_blocking` (all rows in **one transaction**, a repeated name and minute replaced, a name of 0 or more than 64 bytes refusing the whole batch, a value that is not finite stored as `NULL`),
`query_series` (asynchronous reader), `names` and `delete_before_blocking`. `query_series(names, from, to, max_points)` reads `[from, to)` in minutes: when the range has no more minutes than `max_points` the stored
rows are returned as they are; otherwise they are aggregated **in SQL** in buckets of `ceil(minutes / max_points)` minutes counted from `from` (`GROUP BY (minute - from) / bucket`, so there are never more than
`max_points` buckets; the integer division truncates, which every backend must do): the smallest minimum, the largest maximum, the mean **weighted by the samples** of each minute that has values, the `last` of the **last minute
of the bucket** (`NULL` when that minute had no value) and the sums of `samples` and `unavailable`; the last bucket may be shorter. At most 64 names; an empty range or no name is `InvalidRequest`.
`delete_before_blocking(cutoff)` deletes the minutes before the cutoff in transactions of six hours of minutes each and then forgets the names whose newest minute is older.

This is **operational history, not received products**: it is not in the backup set ([app.md](app.md#quality-history)); the logical export covers every table. Measured size: [storage.md](../operations/storage.md#reception-quality-history).
Who prunes it: the recorder of the composition root ([app.md](app.md#quality-history)); who reads it: [swr-api.md](swr-api.md#reception-quality-history).

## Alert history

Task 313, `src/alerts.rs`; migration 23 (`0023_alerts.sql`), table `alerts`: one row for each alert, with the rule, source,
condition, threshold and severity when it fired, the subjects (a JSON array of at most 16, and their number), the last value, the
occurrences, the state (`active`, `resolved`, `withdrawn`), when the condition began, when it was raised, last repeated (and how
many times) and ended, and when and by whom it was acknowledged. Codes and values only. The table is part of every backup.

`record_blocking` writes the records of the evaluation in order. A record has everything known about its alert, so the row
exists even when an earlier record was lost. The same transaction applies the bounds (`Bounds`): at most 10 000 alerts, and an ended
one leaves 90 days after its end. Only ended alerts are removed, the oldest first; the active ones are at most 4 096
([bounds](swr-alert.md#bounds-and-reload)). The bounds are constants, not policies of the file [retention](#retention), which only
removes files. `withdraw_active_blocking` closes what a previous run left active. For the API: `list` (filters by time, state,
severity, source, rule and acknowledgment; pages of at most 500, last raised first), `get`, `active_count` and `acknowledge` (the first
acknowledgment stays). Tests: `tests/alerts.rs` and the fixture `tests/data/db/sqlite/v0023.sqlite`.

## Orbital elements

Migration 15, `0015_orbital_elements.sql` (task 110, [ADR-030](../architecture/decisions/ADR-030-orbital-data-sources-and-outbound-requests.md)). `src/orbital.rs`, table
`orbital_elements(norad_id, name, epoch, format, data, source, fetched_at)`: the **latest** set of elements of each satellite the station knows, as the text it was received in (`data`: the TLE lines, or the
OMM object), with the identifier of the source or `upload`, the epoch and when the station got it (microseconds since the epoch, UTC). The store keeps text and numbers; parsing, validation and
propagation are `swr_satellite::orbit`. `store` (asynchronous, in one transaction): a new satellite is `Inserted`; a **newer** epoch `Replaced` the stored set; the **same** epoch only updates `source` and
`fetched_at` (`Refreshed`); an **older** epoch never replaces anything (`KeptNewer`, so a source that lags cannot make the data older); the table holds at most `MAX_OBJECTS` = 64 satellites and a new one is
refused with `Full` when it is full (a stored satellite can still be updated). `InvalidRequest` for a number outside 1 to 999 999 999, an empty or over-long text (8 192 bytes), a format other than `tle` or
`omm-json`, or an empty or over-long source. `get`, `list` (by catalog number) and `delete`. Part of every backup and of the logical export. Tests: `tests/orbital.rs` and the fixture
`tests/data/db/sqlite/v0015.sqlite` of the migration tests.

## Alignment log

Migration 12, `0012_alignment_log.sql` (task 114). `src/alignment.rs`, table `alignment_log(id, recorded_at, device, satellite, azimuth_deg, elevation_deg, skew_deg, notes,
spectrum_snr_db, spectrum_channel_power_dbfs, spectrum_level, decoder_channel_error_rate_percent, decoder_signal_level_dbfs)`: the readings an operator records while aligning an antenna.
The positions are what the operator entered (any may be absent, stored as `NULL`, never as zero); the signal columns are the readings the station took at that moment, the two
sources kept apart (the spectrum estimate: SNR, channel power and level of the band; the decoder: the channel error rate and the input level, both estimates). The station location is not
stored here. `id` is assigned inside the writing transaction (the largest plus one: the store contract has no sequences) and `recorded_at` is microseconds since the epoch, UTC.

Operations: `record` (asynchronous; refuses with `RecordError::Full` when the log holds `MAX_ENTRIES` = 1 000 entries, so nothing is dropped silently, and with `InvalidRequest` for a text
over its limit, an empty or over-long identifier or a value that is not finite), `list` (newest first) and `delete` (`false` for an identifier that does not exist). Operator data that cannot
be rebuilt, so it is part of every backup and of the logical export. Tests: `tests/alignment.rs` and the fixture `tests/data/db/sqlite/v0012.sqlite` of the migration tests.

Migration 13, `0013_alignment_gain.sql` (task 260), adds the nullable `gain` column: the receiver gain the device reported as applied when the entry was recorded, as compact JSON text that the
API writes and reads (the store only bounds it: 1 to `MAX_GAIN_BYTES` = 2 048 bytes, `InvalidRequest` otherwise). Entries recorded before keep `NULL`. Fixture `v0013.sqlite`.
Who serves it: [swr-api.md](swr-api.md#antenna-alignment).

Migration 16, `0016_alignment_assistant.sql` (task 115). `src/assistant.rs`, table `alignment_assistant(id, started_at, updated_at, step, satellite, completed_at)` with `id` always 1 (`CHECK`), so there is
one session at a time, and `step` from 1 to 8 (`CHECK`). It keeps where the operator is in the alignment assistant: no location, no reading and no secret. Operations: `get`, `put` (an `Update` of the step, the satellite and
whether it is complete, at a given time: it starts the session when there is none, keeps `started_at` and the first `completed_at`, and an update that is not complete reopens it; `InvalidRequest` for a step outside 1 to 8 or an
empty or over-long satellite identifier, and nothing is written) and `clear` (`false` when there was none). Small operator state, part of every backup and of the logical export. Tests: `tests/assistant.rs` and the fixture
`tests/data/db/sqlite/v0016.sqlite` of the migration tests.

## Product index

`src/index.rs`, table `product_index` (migration 3, `0003_product_index.sql`; PostgreSQL and MariaDB scripts come with tasks 235 and 236 and
must pass the same repository tests). The schema is documented in [swr-image.md](swr-image.md#index-schema-stable-contract). Operations
(portable data model only): `upsert_blocking` (insert or update; the same attributes write nothing), `set_status_blocking`, `remove_blocking`
(the row), `forget_blocking` (row and reference, for a file that no longer exists), `references_after_blocking` (the walk of re-indexing), and the
reads `get`, `count`, `list(IndexQuery)` with a total order, at most `MAX_PAGE` (200) rows, `neighbors(IndexQuery, id)` (previous, next, position and total in the same order, task 091), `facets(IndexQuery)` (the values of each criterion with their counts under the other filters, and the time bounds) `groups(IndexQuery)` (the groups of a grouped listing with their counts, task 092; [swr-image.md](swr-image.md#query-contract)) and `counts()` (the products per satellite, product type and channel with the latest product time, one `GROUP BY`, task 218; [swr-image.md](swr-image.md#product-catalog)). Task 249 (migration 11 adds `product_index.rule`): `IndexEntry::rule` and, since task 270 (migration 17), `IndexEntry::title` (display only, in the partition of `latest_per_product`), the criterion, facet and group `rule`, the `rule` of `SeriesKey` and of the partition of `latest_per_product`, `rule_versions_blocking(rule, parent)` (the outputs a re-run of a rule replaces) and `originals_in_range_blocking(from, to, after, limit)` (the walk of a back-fill, oldest first, paged by time and identifier). `ProductRemoved` (`files.rs`) is the event the
retention publishes for every file it removes. The `*_blocking` operations are for dedicated threads, never a runtime worker.

## File access

Every relative path the store holds is turned into a file path by `swr_core::confine` (task 122):
`read::StoredFile::open`, the retention removal, the compaction and reduction, the derived delete
and the backup file lookup call `open_regular` or `resolve_in`, which refuse a path that is not
plain (absolute, `..`, drive, stream, Windows device name, trailing dot, encoded separator) and any
symbolic link below the root. `read::is_plain_relative` is the helper re-exported; `layout` uses
the same device-name rule. Inventory, link policy and the start-up permission audit:
[file-protection](../security/file-protection.md).

## Retention

`src/retention.rs` (task 171, operator view [retention.md](../operations/retention.md)). The policies are
`swr_config::RetentionPolicy` (read through a `PolicySource` at each use); without an enabled one nothing is deleted (a configuration without the key has the four composite policies of task 431).

- **Evaluation** (`evaluate_blocking(database, policy, now, failed, offset, limit)`), the one function the preview and the
  run share: a keyset walk (1 000 rows a query, on a reader thread) of the references of the target (area, satellite,
  product type sets as `IN (...)` filters, the reception status set through a sub-select of `product_index`, and the derived versions of one rule of automatic enhanced products through `product_index.rule`, task 249) oldest first (product time, identifier); `maxAge` selects the files before the cutoff (`now - period`, task 257), `maxFiles`
  and `maxTotalMib` the oldest ones until the excess over the limit (computed over the whole target, protected files
  included) is covered. Protected, never candidates: stored less than `IN_FLIGHT_GRACE` (10 min) ago, a reception in
  progress (`receptions.end_reason IS NULL`), `product_index.reception_status = 'in_progress'`, a path that is not
  plain (`read::is_plain_relative`), the cache area. `failed` (files a run could not remove) are skipped but count as
  handled. Returns `Evaluation { count, total_bytes, items }` with the derived versions of each item counted;
  `stat_candidates` fills the size on disk (`None` when missing, never estimated).
- **Digest** (`policy_digest`): the first 32 hexadecimal characters of SHA-256 of the identifier, action, area,
  selector sets, status set and criterion in words (the rule selector only when set; the schedule is not part of it, since how often a policy runs is not what it selects). The preview returns it; enabling and running need it back (`check_digest`, `request_run`).
- **Run** (`Retention`, thread `swr-retention`, `LowPriority`): the scheduler runs each enabled policy at its own
  interval (its `schedule`, else `retentionIntervalMinutes`; the `Timetable` counts from the first time it saw the
  policy enabled or from its last scheduled run, and forgets a policy that is disabled), and one requested policy at a time (`request_run`; `Busy` while one runs or waits). A run
  writes its `retention_runs` row first (no row, no removal), then loops: wait while `busy()` (the store has products
  queued), stop when the thread stops or the policy is disabled or its digest changed (outcome `stopped`), evaluate the
  first `BATCH` (50) again, remove them, update the counters; `completed` when nothing is selected, `error` after
  `MAX_RUN_ERRORS` (100) failures or a database failure. The per-file operation is chosen by `RetentionAction`
  (`Delete`, `CompactLossless` of task 223 and `Reduce` of task 224 below).
- **Removal contract** (internal, the only delete of received files in the crate): re-read the reference (gone: already
  removed as a dependant); remove its derived versions first (recursively, at most 8 levels, 1 000 per original; a
  failed dependant keeps the original); `remove_files` refuses a non-plain path, a symbolic link, a non-file and a file
  whose canonical parent is outside the canonical area directory (`outside_data_root`), deletes the `.record` then the
  file (clearing the read-only flag; a missing file is not an error, which makes an interrupted run safe); then one
  transaction deletes the index row and the reference (metadata, history and tile access cascade) and inserts the
  `retention_removals` row; then `cache::remove_renditions` and `cache::remove_thumbnails`; then `ProductRemoved` and
  `RetentionEvent::Removed`. A failure records a `failed` row and publishes `RemovalFailed`; the reference stays.
- **Stored types** (`stored_types(database)`, task 257): the product types in the store with counts, sizes and whether the
  image index knows one of their files as an image; read-only, behind `GET /api/v1/storage/retention/product-types`.
- **History** (migration 7, `0007_retention.sql`): `retention_runs` (`id`, policy identifier and name, action,
  criterion `key=limit`, `run_trigger` `scheduled` | `manual`, `started_at`, `ended_at`, `outcome` `completed` |
  `stopped` | `error` | `interrupted` (`NULL` while running), `outcome_detail`, `files_removed`, `bytes_released`,
  `errors`) and `retention_removals` (`run_id`, `seq`, `at`, `file_id`, `area`, `path`, `size_bytes`, `dependant_of`,
  `outcome` `removed` | `failed`, `error`); migration 8 adds `files_skipped` to the runs and the compaction journal
  ([below](#lossless-compaction)). Readers `runs` (newest first, paged, at most 200), `runs_blocking`,
  `removals_blocking`; `recover_interrupted_blocking` closes the runs a crash left open (called by `Retention::start`,
  event `Recovered`). Part of the logical export, hence of the backup (task 030).
- **State** (`status()`, memory only): `Stopped` without an enabled policy or after shutdown, `Running` during a run,
  `Error` (`storage.retention_failed`) after a run that failed, until the next one, else `Available`; `next_run`.
- **Errors** (`RetentionError`): `storage.retention_policy_unknown` (`not_found`), `retention_policy_disabled`,
  `retention_preview_outdated`, `retention_busy` (`conflict`), `retention_stopped` (`temporarily_unavailable`),
  `retention_invalid_request` (`invalid_input`), or the database error.

IQ recordings have no stored-file reference, so the retention never removes them (it never deletes by path).

### Lossless compaction

`src/compaction.rs` (task 223, [ADR-021](../architecture/decisions/ADR-021-image-storage-tiers-and-reduced-fidelity-archival.md)
item 3, operator view [retention.md](../operations/retention.md#lossless-compaction)). The action `compactLossless` of the
retention stores an image original again as a smaller lossless file after the decoded pixels are verified identical. The
retention engine is the same: the preview and the run share `evaluate_blocking`, which for this action adds the
eligibility to the target (`COMPACTION_ELIGIBLE`: `product_index.media = 'image'`, `format = 'png'`, `bit_depth <= 8`,
`reception_status` not `reduced`, no `parent_id`, `compacted_at` and `compaction_skipped_at` empty) on top of the age
criterion and the protection rules.

- **The encoder is injected.** `swr-image` depends on this crate, so the encoding is a `Compactor` (`compact(original)`
  returns the new bytes, the pixel checksum and the depth after decoding its own output and comparing every pixel;
  `pixel_checksum(stored, depth)` decodes a stored file of either format) that the composition root passes in
  `RetentionOptions.compactor` (`swr_image::compaction::ImageCompactor`). Without a compactor a compaction policy ends its
  run with `error` and touches nothing. `CompactRefusal` says `Unsupported(reason)` (left as received, not tried again),
  `VerifyFailed` or `Failed(reason)`.
- **One file** (`compact_one`, internal): re-read the reference and the index row (an image, `png`, 8 bits or fewer, not
  compacted, not skipped), check the path (`checked_file`: plain, not a symbolic link, parent inside the area), read the
  file and require its SHA-256 to be the reference's (`checksum_mismatch` leaves a changed or damaged file alone), run the
  compactor, require the new file to be at least `MIN_SAVING_PERCENT` (2) smaller (else mark `compaction_skipped` =
  `not_smaller`), write the journal row (`pending`), write the new file under the hidden name `.<name>.compacting` in the
  same folder (`create_new`, `sync_all`), read it back and require its checksum and its pixel checksum, rename the
  original to `.<name>.original`, rename the new file to the name, update in **one transaction** (`stored_files`: `size_bytes`,
  `checksum`, `received_checksum`, `pixel_checksum`, `compacted_at`, only `WHERE checksum = <old>`; `product_index.format`
  = `webp`; a `compacted` entry of `product_history` with `bytesBefore`, `bytesAfter`, `policy`, `pixelChecksum`), mark the
  file read-only, remove the backup and close the journal row. A failure before the transaction removes what was
  written and, after the swap, puts the original back.
- **The path and the identifier do not change.** The identifier derives from the area and the path
  ([Database reference](#database-reference-and-the-product-stored-event)), and the metadata record, the index row, the
  history and the renditions are keyed by it, so a new file name would need a new identifier and lose the history. The file
  keeps its name; its content is WebP, which the index `format`, `IndexedProduct.received_checksum`, the media type served
  and the name offered for download say. (The task text says the reference's path changes; this is recorded in its
  execution log.)
- **Recovery** (`recover_blocking(database, products)`, called by `Retention::start` before the scheduler runs, event
  `CompactionRecovered`; task 158 registers it in its contract): for each journal row `pending`, from the reference and
  the checksums: reference updated and the new file in place: remove the backup (`completed`); reference not updated:
  remove the new file and put the original back in place from its backup if it was moved (`restored`, row `failed` with
  detail `recovered`); anything else (a file whose checksum is neither) is left exactly as found, `unresolved`, row
  still `pending` for the next start.
- **Journal and audit** (migration 8, `0008_compaction.sql`): columns `received_checksum`, `pixel_checksum`,
  `compacted_at`, `compaction_skipped_at`, `compaction_skipped` of `stored_files`; `files_skipped` of `retention_runs`;
  the table `retention_compactions` (`run_id`, `seq`, `at`, `file_id`, `area`, `path`, `size_before`, `size_after`,
  `checksum_before`, `checksum_after`, `outcome` `pending` | `compacted` | `skipped` | `failed`, `detail`). Readers
  `state_blocking(id)` (`State`) and `journal_blocking(run)`. The run counts files compacted in `files_removed`, octets saved
  in `bytes_released` and files left as received in `files_skipped`. Events `Compacted`, `CompactionSkipped`,
  `CompactionFailed`, `VerifyFailed` (counted by `status().compaction_verify_failed`, the counter
  `compaction.verify_failed`) and `CompactionRecovered`; the composition root writes each to the `Storage` log (an
  error for `VerifyFailed`).
- **Reduced fidelity** (task 224, migration 21 `0021_reduction.sql`, operator view
  [retention.md](../operations/retention.md#reduced-fidelity-archival)). The `Compactor` trait has a second method,
  `reduce(original, ReduceParams)`, that returns a `Reduced` (bytes, format, new and previous dimensions, depth, whether
  the display mapping was applied); the default says `Unsupported("reduction_unavailable")`. `reduce_one` shares the
  replacement with `compact_one` (`install`, the journal, the hidden siblings, the guarded reference change, the
  recovery); the commit differs by `Change::Reduce`: `product_index.reception_status = 'reduced'`
  (`ReceptionStatus::Reduced`), format, dimensions and depth, `received_checksum` and `pixel_checksum` cleared, the JSON
  of `stored_files.reduction` and the history entry `reduced` (`KIND_REDUCED`). `ReductionInfo` (`reduction()`,
  `reduction_blocking()`) reads the record. A file refused or not smaller is marked in `reduction_skipped_at`,
  `reduction_skipped` and `reduction_skipped_key` (the parameters); another key makes it eligible again. After a
  success the run deletes the renditions and thumbnails of the file (`cache::remove_renditions`, `remove_thumbnails`).
- **Preview estimate**: for the first page of a preview, `estimate_compaction` encodes up to 5 of its files, spread over the
  page, in memory through the compactor (nothing is written) and extends the saving to `total_bytes`
  (`Evaluation.estimate`: samples, octets before and after, the extended saving); a sample that would stay as received
  counts as no saving.
- **Readers of originals.** `IndexedProduct.received_checksum` (the join of `stored_files.received_checksum`) lets the
  renditions keep a tile pyramid made from the received bytes. The files of the other consumers are `swr-image`
  ([compaction](swr-image.md#lossless-compaction)).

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
version, and `in_use`, set while a process has the store open). Migration 3 (`product_index`, task 088) creates the product index. Migration 4 (`rendition_access`, task 219) creates the access times of the zoom tiles ([Rendition access](#rendition-access)). Migration 2 (`stored_files`, task 087) creates the
table of file references ([Database reference](#database-reference-and-the-product-stored-event)). Every other table comes with its
consumer task, for every implemented backend. The fixture of each released version is `tests/data/db/sqlite/vNNNN.sqlite` (`v0001` to `v0004`)
(written once by the ignored test `write_the_fixture_of_the_current_version`; `v0007` adds the retention history,
task 171; `v0008` the lossless compaction, task 223; `v0009` the quality history, task 226; `v0010` the processing history, task 106; `v0011` the rule of a derived version, task 249; `v0012` the alignment log, task 114; `v0013` the gain of an alignment entry, task 260; `v0014` the receiver setting changes of a reception, task 262; `v0015` the orbital elements, task 110; `v0016` the alignment assistant state, task 115; `v0017` the product title, task 270; `v0018` the pass of a gated reception, task 303; `v0020` the operating state and the recovery reports, task 158). Migration 10 (`processing_history`, task 106) creates the [processing history](#processing-history). Migration 11 (`product_rule`, task 249) adds the nullable `product_index.rule` (the rule of automatic enhanced products that made a derived version) and the index `(rule, product_time)`. Migration 12 (`alignment_log`, task 114) creates the [alignment log](#alignment-log); migration 13 (`alignment_gain`, task 260) adds its `gain` column. Migration 16 (`alignment_assistant`, task 115) creates the state of the alignment assistant. Migration 17 (`product_title`, task 270) adds the nullable `product_index.title`, the name a product is shown under when it has neither a rule nor a channel. Migration 20 (`recovery`, task 158) creates `operating_state` and `recovery_reports` ([Recovery](#recovery)). Migration 18 (`reception_pass`, task 303) adds the nullable `receptions.pass_aos_at`, `pass_los_at` and `pass_max_elevation_deg`, the [predicted pass of a gated reception](#reception-history).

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
5. Pending migrations (task 404): an embedded store is first backed up with `VACUUM INTO` into the `backups`
   folder beside the file, `<file>.before-v<from>-to-v<to>-<YYYYMMDDTHHMMSSZ>` (folder `0750`, file `0600` on
   Linux). The copy is opened and must report schema `<from>` before the migration starts. The backup is kept:
   the newest `SWR_MIGRATION_BACKUPS_KEPT` (default 3, at least 1) per database stay, older ones are deleted, and
   the one just taken is never deleted. When the free space of the volume (if measurable) is below twice the
   size of the store, or the folder, the copy or the check fails, the migration does not run and the state is
   `Error` (`storage.database_io`); the store is untouched. `SWR_MIGRATION_BACKUP=off` skips the backup (the
   log then carries a warning that a rollback is not possible). Every database that migrates (metadata,
   credentials, text index) goes through this one path; a new store and a store already current take no
   backup. A failure of a migration rolls back that migration: the store stays at the previous version, the
   backup is kept, the state is `Error` (`storage.database_migration_failed`) and the store does not serve.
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
- `export::replace` (task 030; `Database::replace_blocking` inside the crate): deletes every record and loads
  a logical export at the same schema version in one transaction, foreign keys checked at its end: all or
  nothing; the `store_info` row of the target is kept.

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

### Reading a stored file

Task 095, `src/read.rs`: the read contract the export uses. `StoredFile::open(directory, relative)` opens a file **read-only** from the directory of
its area by the relative path of its reference; a path that is not plain (empty, absolute, a drive, a backslash, a NUL, or with an empty, `.` or `..`
part) and a directory are `ReadError::Invalid` before anything is opened, a missing file `ReadError::Missing`. `window(start, length)` reads a byte
range in chunks of at most `CHUNK_BYTES` (64 KiB), one buffer at a time; a file that shrank after it was opened is an I/O error, never a short answer
taken for a whole one. `checksum()` hashes the file in blocks. Nothing here writes, renames or removes: reading never changes a stored file. The
callers are on threads that may block; the module takes no lock of the store, so a read never delays a product write.

## Recovery

`swr_storage::recovery` (task 158; sequence and rules in
[recovery](../operations/recovery.md#unexpected-shutdown)).

- **Run marker**: `acquire(data_dir, version, now)` creates `<data>/recovery/run.marker`, takes an
  exclusive lock on it (`File::try_lock`) and writes the start time, the version and the process;
  `RunMarker::release` removes it. A held lock is `MarkerError::SecondInstance`; a marker found and
  lockable is the previous run (`Acquired::previous`, unknown values when its content is torn).
- **Unclean starts**: `record_unclean_start(data_dir, now, window)` appends to
  `<data>/recovery/unclean-starts.json` (at most 64, through a temporary file and a rename) and returns
  how many fall in the window.
- **Temporary files**: `remove_temporary(participant, directory, relative, TemporaryPattern)` removes
  the regular files whose name has the prefix and the suffix of one writer's atomic writes, directly in
  that directory, and lists them.
- **Operating state** (migration 20, table `operating_state`, key participant and subject):
  `record_state_blocking` replaces the intended state (`running`, `stopped`), `states_blocking` lists
  them. Names at most 256 bytes.
- **Reports** (migration 20, table `recovery_reports`): `store_report_blocking` (compact JSON, at most
  256 KiB; beyond 10 open reports the oldest is acknowledged), `open_reports_blocking`, async
  `acknowledge`; `report_to_json` and `report_from_json` (times in seconds). Both tables are in every
  backup.

Tests: the unit tests of `recovery::marker` and `recovery::temp`, `tests/recovery.rs` and the fixture
`tests/data/db/sqlite/v0020.sqlite` of the migration tests.

## Backup and restore

Task 030, `src/backup/` ([backup.md](../operations/backup.md) for the operator view, the validation chain
and the archive format). `Backups` (clonable handle) over the `Database` and the `ConfigManager`:

- `archive`: the container (format version 1: magic, entries `manifest.json` stored, `configuration.json`
  and `database.jsonl` raw DEFLATE through `miniz_oxide`, SHA-256 per entry and over the file). `write` goes
  through `<file>.part` and a rename; `read`/`read_from` check every length against `Limits` before
  allocating, compare entry names with the allow-list, inflate into staging files named by the code under
  the declared length, and verify every checksum (`ArchiveError`).
- `manifest`: `Manifest::to_bytes` and `Manifest::parse` (every field checked; `ManifestError`).
- `names`: identifiers `backup-<UTC>-<kind>[-n]`, parsed character by character before naming a file.
- `verify::prepare`: the validation chain; the database export is imported into a private SQLite file at
  its schema version (`migrations::apply` up to it), migrated, integrity-checked and exported again.
- `restore::apply`: safety backup, configuration (`ConfigManager::apply_document`), `replace_blocking`,
  integrity check; rollback of the configuration and of the records on failure.
- Jobs: `request_create`, `request_verify`, `request_restore(id, confirm)`, `begin_upload` (an `UploadSlot`
  that reserves the single job slot until submitted or dropped; `create_upload_file`), `run_queued_blocking`;
  `list`, `path_of`, `delete`, `status` (running, queued, last `JobReport`, next automatic, postponed).
  One job at a time (`storage.backup_busy`).
- `Backups::start` spawns `swr-backup` (low priority): queued jobs, then the automatic backup every
  `storage.backupIntervalHours` (postponed while `BackupOptions::busy` says products wait), pruning automatic
  backups beyond `storage.backupKeep` and safety backups beyond `SAFETY_KEPT` (3); manual backups are kept.
- Events `BackupEvent` (created, failed, postponed, removed, verified, restore starting, restored, restore
  failed), logged by the composition root (`crates/app/src/backup.rs`).

Tests (`src/backup/tests.rs`, no hardware): round trip into an empty data directory, verification of a
flipped byte, a missing entry and a wrong checksum, the malicious archives (traversal names, extra entry,
oversized file, compression bombs, truncation, wrong type, newer versions, invalid configuration, corrupt
database) with nothing applied, an older backup migrated, a failure injected after each apply step rolled
back, the archive content (no received file, no credential), schedule and kept count, the samples of
`tests/data/backup/`, and mutated archives (the body of the fuzz target `backup_archive`).

## Weather bulletins

Task 212 ([ADR-019](../architecture/decisions/ADR-019-weather-bulletin-triage.md)); `src/bulletins.rs`.
Keeps the classified EMWIN text bulletins by retention tier inside a storage budget. The tier rules,
the defaults and the results on the real bulletins are in
[weather-bulletins.md](../protocols/weather-bulletins.md#retention-tiers).

- **Input.** The store does not depend on the parser (it sits in a higher layer): the caller builds a
  `BulletinInput` (name, bytes, class, office, product, issue time, reception time, retention keys, VTEC
  events with their end, UGC expiry and areas). The application does it in `crates/app/src/bulletins.rs`.
- **Queue.** `bulletins::queue(capacity)` is a bounded queue; `BulletinSender::try_submit` never blocks
  and counts a bulletin refused because the queue is full (`queue_dropped`). One dedicated thread calls
  `BulletinStore::process` or `drain`. Reception never waits for storage ([data-flow.md](../architecture/data-flow.md)).
- **Policy.** `BulletinPolicy` (grace days, event days, follow days and list, dropped classes, budget,
  largest bulletin, queue capacity) with limits in `bulletins::limits`; `clamped()` brings any value inside
  them. The `storage.bulletin*` settings feed it ([configuration.md](../operations/configuration.md)); the application
  builds it in `bulletin_worker::policy_from` and applies a change at the next cycle with `set_policy`.
- **Storage.** The metadata and the retention index are in SQLite (migration 22), the text is one zlib file
  per bulletin, `<data>/bulletins/<first two hex digits>/<sha256>.z`, written to a private temporary file and
  renamed, read and removed only through `swr_core::confine`. A file without a row (an interrupted write) is
  removed when the store opens. Only the columns the screens will filter on are indexed (tier and issue
  time, tier and expiry, class, office); there is no text index, and searching the areas is for task 214.
- **Operations** (blocking, for a dedicated thread): `process`, `sweep(now)` (retention end of tiers A and
  B), `enforce_budget(now)` (called after each stored bulletin), `inventory`, `read_text`, `stats`,
  `take_removals` (the removals since the last call, for the caller to log).

**Schema 22** (`0022_bulletins.sql`): `bulletins` (`id` = SHA-256 hex primary key, `name`, `tier` in `A B C`,
`class`, `office`, `product`, `issue_time`, `received_at`, `expires_at` (tier A: event expiry; tier B: end of
retention), `areas`, `event_keys`, `size_raw`, `size_stored`) and `bulletin_keys` (`key` primary key,
`bulletin_id` with `ON DELETE CASCADE`: the holder of each tier C key). Statistics are in memory, not in
the database. The committed fixture `tests/data/db/sqlite/v0022.sqlite` covers the upgrade.

**Tests:** `src/bulletins/tests.rs` (duplicates and restart, tier C replacement and multi-key holders,
tier rules, bounded alert expiry, follow expiry, budget order and unexpired alerts, files and orphans, full
queue, limits) and the replay of the 847 real bulletins in `crates/app/src/bulletins/tests.rs`
(external data, `--ignored`).

## Text index

Task 376 ([text-index.md](text-index.md), [ADR-042](../architecture/decisions/ADR-042-text-search-database.md));
`src/text_index/`. The search database of the received text: its own SQLite file `text-index.sqlite`
(`Database::open_text_index`, migration set `TEXT_INDEX_MIGRATIONS`, schema 1), the `TextStore` trait with the
SQLite implementation, the memory buffer with its writer thread and the queries over buffer and database.
`BulletinStore::set_text_index` connects it: every bulletin that reaches the store is offered to the index
without waiting (those the policy stored with their file, and, unless the days follow the tiers, those it only
counted, replaced or found expired; duplicates and refused bulletins are not), and a bulletin file that leaves
the store is released in the index (`release_files`). The files of `<data>/bulletins/` are written as before.

## Interface preferences (task 407)

`src/ui_preferences.rs`; migration 25 (`0025_user_ui_preferences.sql`), table `user_ui_preferences(user_id PRIMARY KEY, user_created_at, revision, json, updated_at)` in the
**metadata database** (not in `auth.sqlite`, which holds credentials only). The store keeps one JSON document for each user and does not know its shape (the API validates it,
[swr-api.md](swr-api.md#interface-preferences-task-407)); `MAX_JSON_BYTES` is 48 KiB. `get(user, created)` answers the document or `None`; `put(user, created, expected, json, now)`
writes only when `expected` is the current revision (`0` when there is none) and otherwise answers `Stale` with the current document, in one transaction. The user lives in another
database, so a row carries the creation time of its user: a row whose `user_created_at` differs (SQLite gave the identifier of a deleted user to a new one) is ignored by `get` and replaced by `put`.
`delete_user` removes the row of a removed user and `sweep(users)` removes every row without a user (called in the background at start). Part of every backup and of the logical export.
Tests: `tests/ui_preferences.rs` (the migration of a version 24 database adds the table and keeps a verified backup, revisions and conflict, identifier reuse and sweep, the size limit) and the
fixture `tests/data/db/sqlite/v0025.sqlite` of the migration tests.

## Planned

PostgreSQL and MariaDB backends (tasks 235, 236; each adds its scripts of the migrations and runs the repository
tests), selection and transfer (task 237); the reduction as a retention action (task 224). The call of `remove_orphans` from the recovery routine: task 158.

## Errors

Error type `StorageError` (`src/error.rs`), convertible into `swr_core::Error`.

| Code | Class | Meaning |
|---|---|---|
| `storage.not_implemented` | `not_implemented` | The feature does not exist yet in this version |
| `storage.invalid_capacity` | `invalid_input` | A product store was asked for with a queue of no capacity |
| `storage.thread_unavailable` | `internal` | The system refused the writer thread |
| `storage.too_many_duplicates` | `invalid_input` | Every numbered name of a product is taken |
| `storage.insufficient_space` | `invalid_input` | The free space would fall below the minimum: the product is not stored (rejection and state reason) |
| `storage.low_space` | state reason | The free space is near the minimum (`Warning`) |
| `storage.write_failing` | state reason | Writes fail and are retried (`Warning`) |
| `storage.reference_failing` | state reason | Files are stored but the database did not take their references (`Warning`) |
| `storage.database_busy` | `temporarily_unavailable` | A database request queue is full; nothing was done |
| `storage.database_unavailable` | `temporarily_unavailable` | The store is not open, is closed, or its server cannot be reached |
| `storage.database_not_implemented` | `not_implemented` | The configured engine does not exist in this version |
| `storage.database_newer` | `conflict` | The store was written by a newer version of the application |
| `storage.database_corrupt` | `internal` | The store is damaged |
| `storage.database_migration_failed` | `internal` | A migration failed and was rolled back |
| `storage.database_migration_altered` | `internal` | An applied migration differs from the one this version carries |
| `storage.database_constraint` | `conflict` | A uniqueness, key or check rule refused the change |
| `storage.database_invalid_request` | `invalid_input` | An identifier or a value the portable model refuses |
| `storage.database_timeout` | `temporarily_unavailable` | A statement passed its deadline and was cancelled (task 378) |
| `storage.database_failed` | `internal` | Another engine failure |
| `storage.database_io` | `internal` | A file of the store cannot be used (the system's error kind only) |
| `storage.database_password_missing` | `internal` | A server backend has no stored password |
| `storage.database_password_unsafe` | `internal` | The password file is readable by others |
| `storage.database_export_invalid` | `invalid_input` | An export file is not valid for this store |
| `storage.database_not_empty` | `conflict` | An import needs a store without records |
| `storage.retention_policy_unknown` | `not_found` | No retention policy has this identifier |
| `storage.retention_policy_disabled` | `conflict` | The retention policy is disabled: it does not run |
| `storage.retention_preview_outdated` | `conflict` | The digest sent is not the one of the policy in force |
| `storage.retention_busy` | `conflict` | A retention run is in progress or already asked for |
| `storage.retention_stopped` | `temporarily_unavailable` | The retention is stopped |
| `storage.retention_invalid_request` | `invalid_input` | A parameter of a retention request is not valid |
| `storage.retention_failed` | state reason | The last retention run ended with an error (`Error`) |
| `storage.backup_not_found` | `not_found` | No backup has this identifier |
| `storage.backup_busy` | `conflict` | A backup operation is running or waiting |
| `storage.backup_confirmation_required` | `invalid_input` | A restore was asked for without its confirmation |
| `storage.backup_stopped` | `temporarily_unavailable` | The backups are stopped |
| `storage.backup_invalid` | `invalid_input` | The archive is not a valid backup; the detail names the check |
| `storage.backup_newer` | `invalid_input` | The archive, its manifest or a schema is newer than this version |
| `storage.backup_configuration_invalid` | `invalid_input` | The configuration document does not pass the validation |
| `storage.backup_database_invalid` | `invalid_input` | The database export cannot be restored or fails its integrity check |
| `storage.backup_restore_failed` | `internal` | Applying failed; the previous state was put back |
| `storage.backup_rollback_failed` | `internal` | Applying failed and putting the previous state back failed too |
| `storage.backup_io` | `internal` | A backup file cannot be read or written (the system's error kind only) |

## Tests

Task 226, `tests/quality.rs`: minutes stored and read back as they are (a repeated minute replaced, the names listed with their newest minute); a minute without values stays unavailable and a value that is
not finite is not stored; a batch with a bad name writes nothing; the bucket aggregation against a hand-computed expectation with an uneven last bucket (10 minutes in 4 points: buckets of 3, 3, 3 and 1 minutes); the weighted mean
ignoring minutes without values and a last minute without a value giving no last value; a 30-day range never above `max_points` points for every limit tested, with every sample accounted for; invalid requests refused; the
retention deleting only the minutes before the cutoff and the names left with nothing; and the measured size of a day of 100 series.

`cargo test -p swr-storage`: the layout (`src/layout.rs`: directory of a product, UTC dates and timestamps round trip and malformed ones refused, hostile names with their expected result, a long name keeping its extension, a deterministic sweep of 20 000 hostile inputs whose results are always valid names inside the target directory); the guard (`src/guard.rs`: levels against the minimum, a product that would pass the minimum, measurement interval, minimum 0); the reference (`src/files.rs`: identifiers, SHA-256 vectors); `tests/products.rs`: the layout and the record beside the product, read-only originals, an empty `tmp/`; the date directory from the product's time and the reception fallback (flagged in the reference); hostile metadata sanitized and confined (also with a configured directory); idempotent duplicates, numbered names, a collision reported once, no overwrite of ours, foreign or lone record files; originals unchanged by checksum after offers of the same names, other content and hostile names; interruption between each step of the write (temporary, product, record) leaving no file or a complete one and finishing once, with one `product stored` event; orphan cleanup at start; a failing medium retried and reported; a full queue refused without waiting and a stop abandoning what cannot be written; a stop writing what is queued; the byte budget; the guard (warning near the limit, refusal and error below it, the counter and events, space returning, nothing deleted, a product that would pass the minimum, minimum 0 and unmeasurable volumes); a product ending as a file, one reference and an event; a database that does not serve leaving the file stored with a warning.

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

Task 171: `src/retention.rs` unit tests (the digest; hostile paths, a symbolic link out of the area (Unix), a
read-only file and its record removed, a missing one not an error, a directory refused) and `tests/retention.rs`: a full
scheduler cycle with the default configuration and with a disabled policy removes nothing (checksums of every file and
the references unchanged, no run recorded); each criterion selects exactly the expected files oldest first, the page and
the on-disk size; selectors by satellite, product type and area (and by the rule of a derived version, task 249); the preview is read-only and equals what the run removes
(identifiers, `product removed` events in order, history rows with sizes); protected files (stored a moment ago, a
reception in progress, a path out of the area) are never candidates; derived versions, the record, thumbnails and
renditions go with their original and no orphan reference remains; a failed removal keeps its reference, is recorded and
does not make the run remove a newer file; a crash during a run is closed as interrupted at the next start and the next
run removes the reference of a file already gone; disabling a policy stops the run at the batch boundary and a disabled
policy or an outdated digest is refused; the history is in the logical export.

Task 223: `src/compaction.rs` unit tests (the cut steps settled from the journal: before any byte, a half-written new
file, the original moved aside, the new file in place before the reference changed, the reference changed before the
backup was removed, and what cannot be settled left as found; a reference that changed during the verification putting
the original back; a leftover hidden file never written over; hostile paths) and `tests/compaction.rs`, with a stand-in
compactor: only an image of 8 bits or fewer, old enough, not protected, not derived, not already webp or looked at is
selected; the preview writes nothing (files, bytes, rows) and equals what the run compacts, with its estimate from 5
samples on the first page only; a replacement leaves the new file read-only under the same name beside its record only,
the reference with the received checksum, the pixel checksum and the time, the index format `webp`, the history entry with
the sizes and the journal closed; a file not 2 % smaller is kept, marked and not encoded again (the edge is exact); a new
file that does not verify (at once, or when read back) keeps the original byte for byte, is counted and logged and not
tried again; a refused image is marked; a damaged original is not encoded; no compactor or a disabled policy touches
nothing; a compaction cut by a crash is settled at the start of the retention with an event; the journal and the new
columns are in the logical export.

Task 095: `src/read.rs` unit tests (only plain relative paths are opened; a window reads exactly its octets in chunks of at most 64 KiB; a missing file, a
directory and a hostile path are refused; a file that shrinks is an error; checksum and head do not depend on the read position).
