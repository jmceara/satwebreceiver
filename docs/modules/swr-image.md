# swr-image

Image Manager (`crates/swr-image`), layer 3 ([modules.md](../architecture/modules.md)).

## Purpose

Keeps a database index of every stored product so that the gallery and the later image tasks list,
filter and sort without reading the files. The index is a copy: the files are the source of truth and
the index is rebuilt from them (ADR-006).

## Layer and allowed dependencies

Layer 3. May depend on: `swr-core`, `swr-storage` (and `swr-config` in tests only, to open a store
with the default `database` section). Enforced by `crates/app/tests/dependency_direction.rs`. The
crate never opens the database: the table and the queries are the repository
`swr_storage::index` ([swr-storage.md](swr-storage.md#product-index)).

## Exclusive resource

The product index (`product_index`).

## Current state

`Available` (task 088): the index, its extraction, indexing on arrival, removal handling, re-indexing and
the product resources of the Web API. Thumbnails and the gallery are task 089 ([Thumbnails](#thumbnails)); the viewer, filters and the rest come with their tasks. The standard state ([ImageIndex::state]): `Running` while a product is being indexed or a
re-indexing runs, `Available` when idle, `Warning` (`image.indexing_failing`) while the last product failed
to index, `Error` (`image.database_unavailable`) while the database does not serve, `Stopped` after shutdown.

## Index schema (stable contract)

Table `product_index` (migration 3, `0003_product_index.sql`), one row per stored product, linked to
`stored_files.id` (`ON DELETE CASCADE`). Backend-neutral: only the portable data model of ADR-024.

| Column | Meaning |
|---|---|
| `id` | The identifier of the file reference (32 hexadecimal characters); the identifier the API uses |
| `satellite`, `channel`, `region`, `format` | Nullable: `NULL` is **unknown**, never a guess |
| `product_type` | The product type of the reference |
| `reception_status` | `complete`, `incomplete`, `in_progress`, `unknown`; open text, so a later protocol adds values without a schema break |
| `media` | `image` (the gallery shows it as a picture) or `other` |
| `product_time`, `time_from_reception` | UTC microseconds; the reception time with the flag set when the product carries no time |
| `width`, `height`, `bit_depth` | Nullable |
| `reception` | The pipeline instance, when known |
| `indexed_at` | When the row was written |

Database indexes: `product_time`, `(media, product_time)` and one `(criterion, product_time)` index for the
satellite, channel, region, product type, format and reception status.

## Extraction

`extract::extract(reference, record, head, now)`. The **record** is the `swr-product-record/1` text beside the
product (`<name>.record`, at most 64 KiB, values unescaped); the **head** is the first 25 octets of the
file. Attributes: satellite from the reference (the profile), else `image.satellite`; channel `image.channel`;
region `image.region`; format `image.format`, else `png` when the file is a PNG, else the extension;
status from `status` (`complete`; `incomplete` and `not-extracted` are `incomplete`; `in-progress` is
`in_progress`; anything else, or no record, `unknown`); dimensions and bit depth from the PNG header, else
`image.columns`, `image.lines`, `image.png_bit_depth`. `media` is `image` when the file is a PNG or the record has
`image.format`. Text values are trimmed, stripped of control characters and cut to 64 characters. No
satellite-specific value is known here; the names come from what the plugin wrote.

## Indexing on arrival and removal

`ImageIndex::start(database, directories, &stored, &removed, queue_capacity, &threads)`. One thread
(`swr-image-index`, `LowPriority`) reads the bounded subscriptions of `product stored` and `product removed`.
A product is indexed outside the reception path: if the store could not write the file reference
(`referenced = false`) it is written first; then the row is written; a row with the same attributes is left
alone. A failure publishes `IndexEvent::Failed` (logged in the `Image` category by the composition root) and
leaves the file intact. Events lost to a full queue are counted (`IndexStatus::dropped`) and published as
`IndexEvent::Dropped`; re-indexing finds those products. `product removed` (`ProductRemoved`, published by the
retention of task 171, which does not exist yet) deletes the row only. A product whose status changes
(`in_progress` to `complete` or `incomplete`) changes through `index::set_status_blocking`, an update of the row;
the reception chain of this version delivers images only when they are closed, so nothing publishes
`in_progress` yet.

## Re-indexing

`ImageIndex::reindex()` starts one run on a thread of its own (`swr-image-reindex`, `LowPriority`), with a short
pause every 32 files. It **only reads files**. 1. Walks the products directory (symbolic links are not
followed; `.record`, `.part` and hidden files are not products). For each file: finds its reference or rebuilds
it (size, SHA-256, satellite and product type from the layout, the time of the record when it has one, else the
file's modification time with `time_from_reception` set; the plugin is `unknown`), then extracts and writes the
row. 2. Reconciles: the references of the products area whose file no longer exists are removed from the database
(reference and row), the file is never touched. A directory that cannot be read **fails** the run
(`image.products_directory_unreadable`, `image.products_directory_incomplete`) before anything is removed, so an
unplugged volume never empties the index. Idempotent: a second run reports every row `unchanged`. `cancel_reindex()`
ends it at the next file with the index consistent (each file is one transaction). `ReindexReport`: state
(`running`, `cancelling`, `finished`, `cancelled`, `failed`), phase, the counters (`files_seen`, `indexed`,
`updated`, `unchanged`, `references_added`, `errors`) and the first 100 names in `unparsable` (the product file or
its record could not be read completely; the product is still indexed with what could be read) and `missing`.
A rebuilt row does not know the plugin or the reception, and a product with no time of its own gets the time of its
file: those differences from the original row are the only ones.

## Events

`ImageIndex::events()` is an `EventBus<IndexEvent>`: `Indexed`, `Updated`, `Removed`, `Failed`, `Dropped`,
`ReindexStarted`, `ReindexFinished`. Never a path. The Web API turns the first three and the end of a
re-indexing into the `products.indexed` channel ([swr-api.md](swr-api.md#products)).

## Query contract

`swr_storage::index::list(&Database, &IndexQuery)`: any combination of satellite, channel, region, product type,
format and status (equality), media, and a time range (`from` inclusive, `to` exclusive); one sort (time,
satellite, channel, region, type, format, status; default newest first); `limit` 1 to 200 and `offset`; the total
over every page. The order is total (the sort, then the time, then the identifier) and a nullable column sorts
`NULL` last, so paging never repeats or skips a row.

## Thumbnails

Task 089. `thumbnail::make(png, size)` decodes a non-interlaced grayscale PNG (1, 2, 4, 8 or 16 bits, with or without alpha) and reduces it with a
box filter to at most `size` pixels on the longer side, never enlarging; the result is an 8-bit grayscale PNG. It is written from the PNG
specification over the `miniz_oxide` DEFLATE the workspace already uses (task 084): no image library was added. The values are scaled by the
significant bits (`sBIT`, else the bit depth), so a 10-bit image in a 16-bit PNG fills the range. A colour, palette or interlaced PNG is
`Unsupported`, a damaged one `Corrupt`, one over 128 MiB decompressed (or 65 536 pixels on a side) `TooLarge`: never a wrong picture. Rows are
unfiltered and reduced one at a time; the memory is the decompressed image plus a few rows (a 5424 x 5424 16-bit image takes about 59 MiB
for the time it is processed, on the one worker thread).

The worker (`swr-image-thumbs`, `LowPriority`) takes ids from a bounded queue (256; a queued id is not queued twice; what does not fit is dropped and
counted) fed after each product is indexed and by requests. It reads the original (at most 96 MiB), makes the thumbnail and writes it with
`swr_storage::cache` to `<data>/cache/thumbnails/<2 characters of the id>/<id>-<size>.png` (hidden partial file, then rename); the original is only
read and the cache is regenerable (deleting `cache/` loses nothing; nothing in it is referenced in the database). The size is read from
`images.thumbnailSize` each time one is made, so a changed setting takes effect on the next thumbnail and old files stay until the cache is
cleared. `ImageIndex::thumbnail(&product)` answers `Ready { png, size }`, `Pending` (queued) or `Unavailable` (not an image, or a failure remembered for
up to 1 024 products). A failure publishes `IndexEvent::ThumbnailFailed` (logged in the `Image` category). Re-indexing does not queue
thumbnails: they are made when first asked for.

## Errors

`image.*` ([ERROR_CODES](../../crates/swr-image/src/lib.rs)): `image.invalid_query` (with the field codes
`image.invalid_filter`, `image.invalid_time`, `image.invalid_sort`, `image.invalid_page`, `image.unknown_parameter`,
`image.repeated_parameter`, `image.malformed_query`), `image.invalid_identifier`, `image.product_not_found`,
`image.reindex_running`, `image.reindex_not_running`, `image.index_unavailable`, `image.thumbnail_not_ready`, `image.thumbnail_unavailable`, and the state reasons above.

## Tests

`crates/swr-image` (extraction; arrival through the real product store; the query: each criterion alone and
combined, ranges, sorts and paging; status transition; removal; re-indexing: rebuild from the files after the
references and rows are forgotten, second run changes nothing, unreadable record and missing file reported, an
unreadable directory never empties the index, cancellation; originals compared by checksum before and after),
`crates/swr-api/tests/products.rs` (the REST contract). No real hardware is needed. Verified on Windows x86_64
only, with synthetic products (PNG headers, not decodable images) written by the real store; not run against a live
reception and not on Linux.
