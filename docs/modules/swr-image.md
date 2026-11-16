# swr-image

Image Manager (`crates/swr-image`), layer 3 ([modules.md](../architecture/modules.md)).

## Purpose

Keeps a database index of every stored product so that the gallery and the later image tasks list,
filter and sort without reading the files. The index is a copy: the files are the source of truth and
the index is rebuilt from them (ADR-006).

## Layer and allowed dependencies

Layer 3. May depend on: `swr-core`, `swr-storage` (and `swr-config` in tests only, to open a store
with the default `database` section). External crates: `miniz_oxide` (the zlib stream of PNG), `jpeg-encoder` (the
JPEG of the renditions) and `serde_json` (the tile manifest), all recorded in
[dependencies.md](../development/dependencies.md). Enforced by `crates/app/tests/dependency_direction.rs`. The
crate never opens the database: the table and the queries are the repository
`swr_storage::index` ([swr-storage.md](swr-storage.md#product-index)).

## Exclusive resource

The product index (`product_index`).

## Current state

`Available` (task 088): the index, its extraction, indexing on arrival, removal handling, re-indexing and
the product resources of the Web API. Thumbnails and the gallery are task 089 ([Thumbnails](#thumbnails)); the preview and the zoom tiles are task 219 ([Renditions](#renditions)); the image content of the viewer is task 090 ([Image content](#image-content)); filters and the rest come with their tasks. The standard state ([ImageIndex::state]): `Running` while a product is being indexed or a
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
retention of task 171, which does not exist yet) deletes the row and the renditions of the product (its directory in the
cache, [Renditions](#renditions)); the thumbnail files of the product stay until the cache is cleared (task 171 lists them
with the other cache dependants). A product whose status changes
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

## Image content

Task 090, `src/content.rs`. The viewer is given the image in a form a browser shows, decided from the index row alone
(`ContentPlan::of(&entry, max_side)`; `None` when the product is not an image).

| Plan | When | What is sent |
|---|---|---|
| `Original` | the format is PNG, GIF or JPEG and the bit depth is at most 8 (or unknown), and no reduction applies | the file **as stored**, byte for byte; the media type is fixed from the first octets of the content (`image/png`, `image/gif`, `image/jpeg`), never from a name; a file whose content is none of the three is `Unavailable` |
| `Display { max_side }` | a PNG deeper than 8 bits (a browser shows 10-bit samples in a 16-bit PNG nearly black), a format a browser does not show, or the caller asked for a size smaller than the image | a **display rendition**, an 8-bit grayscale PNG of the same pixels, `max_side` `0` meaning the full size |

`max_side` is one of `DISPLAY_SIDES` (1024, 2048, 4096); the caller validates it, so the cache cannot grow with arbitrary
requests. An image that is not larger than the asked side is sent as it is. The rendition is made by the worker of the
thumbnails (kind `Display(side)`, the same bounded queue, `LowPriority`, one original decoded at a time, so reception, storage and
indexing never wait for it) through the pixel pipeline of the renditions: `decode` and `display` (`value >> (b - 8)` above 8
significant bits, no contrast stretch), `downscale` when a side is asked, and `encode::png` (the PNG writer of the thumbnails). It
is written to `<data>/cache/renditions/<id[0..2]>/<id>/display-full.png` or `display-<side>.png` (`swr_storage::cache::display_path`,
read back by `read_display` up to 128 MiB) and is regenerable; the original is only read. `ImageIndex::content(&product, plan)`
answers `Ready(Content { bytes, content_type, variant })`, `Pending` (queued), `NotAnImage` or `Unavailable(reason)`. A colour,
palette or interlaced PNG cannot be decoded: when the whole image is asked for and its format is one a browser shows, the original is
sent and labelled `Original`; a reduction of it is `Unavailable`. `Variant::name()` is `original` or `display-rendition`: the API
sends it in `X-Image-Variant`, so a rendition is always identified as one. The original dimensions and depth stay in the product
information, which the viewer shows beside the picture. `RenditionStatus::displays` counts the renditions made.

## Events

`ImageIndex::events()` is an `EventBus<IndexEvent>`: `Indexed`, `Updated`, `Removed`, `Failed`, `Dropped`,
`ThumbnailFailed`, `RenditionFailed` (`kind` is `preview` or `tiles`), `ReindexStarted`, `ReindexFinished`. Never a path. The Web API turns the first three and the end of a
re-indexing into the `products.indexed` channel ([swr-api.md](swr-api.md#products)).

## Query contract

`swr_storage::index::list(&Database, &IndexQuery)`: any combination of satellite, channel, region, product type,
format and status (equality), media, and a time range (`from` inclusive, `to` exclusive); one sort (time,
satellite, channel, region, type, format, status; default newest first); `limit` 1 to 200 and `offset`; the total
over every page. The order is total (the sort, then the time, then the identifier) and a nullable column sorts
`NULL` last, so paging never repeats or skips a row.

### Neighbors (task 091)

`swr_storage::index::neighbors(&Database, &IndexQuery, id)` returns the `previous` and `next` identifiers, the `position` (from 1) and the
`total` of the listing that `IndexQuery` describes (its page and offset are ignored). It runs on the index in one statement with the window
functions `LAG`, `LEAD`, `ROW_NUMBER` and `COUNT` over the **same `ORDER BY` as `list`** (one function builds both), so the order is identical by
construction, including the tie-break by identifier. It returns identifiers only. `None` when the product is not part of the listing (it does
not exist, was removed, or the criteria leave it out); the REST layer tells the two apart ([swr-api.md](swr-api.md#products)). The statement
reads the rows of the listing (a window over the filtered index); it is meant for the one call a viewer makes per image, not for a loop.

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
thumbnails or previews: they are made when first asked for.

## Renditions

Task 219, `src/rendition/`. Besides its thumbnail, every image product has a **preview** sized for a screen and, on
demand, a **tile pyramid** for deep zoom, so that a phone, a Raspberry Pi or an animation never moves the full original.
Both are JPEG files in the regenerable cache, made from the original, which is only read; deleting `cache/` loses
nothing. A rendition that does not exist yet is never answered with an invented picture: the lookup says `Pending`
(queued), `Unavailable` (with a stable reason) or `NotAnImage`.

| Kind | When | File (under `<data>/cache/renditions/<2 characters of the id>/<id>/`) |
|---|---|---|
| Preview | Queued right after the thumbnail, for every image product | `preview-<previewMaxSide>-q<jpegQuality>.jpg` |
| Tiles | On the first request of the manifest or of any tile; only for an image whose longest side is larger than `images.previewMaxSide` | `tiles/<z>/<x>_<y>.jpg`, then `tiles/manifest.json` |

**Pixel pipeline.** `decode` reads the original with the PNG reader of the thumbnails (non-interlaced grayscale, 1 to 16
bits; a colour, palette or interlaced PNG and the GIF and JPEG graphics of EMWIN are `Unsupported`, so those products
have no rendition) and bounds the dimensions before allocating (the bounds of [Thumbnails](#thumbnails)). `display` maps
each sample to 8 bits: with `b` significant bits (`sBIT`, else the bit depth) above 8, `value >> (b - 8)`; 8 bits
unchanged; fewer than 8 spread over the range; a value over the significant bits shows white. There is no contrast
stretch (enhancement is a later phase). `downscale` is integer arithmetic: a factor-2 box filter (`halve`, the edge of an
odd size averages the pixels that exist) and an area average to an arbitrary smaller size (`resize`); nothing is enlarged.
`encode` writes a one-component baseline JPEG with the standard Huffman tables; only the quality is a setting, so the
same original and settings give the same octets (a deleted rendition is rebuilt identically).

**Pyramid** (`pyramid`). Level `levels - 1` is the image at full resolution; each level below is half the one above,
rounded up; level 0 is the first that fits in one tile (5424 x 5424 with tiles of 512: 5 levels of 121, 36, 9, 4 and 1
tiles). A level is cut in square tiles of `images.tileSize`; the tiles of the right and bottom edges are smaller, never
padded. The build writes the tiles of a level, then halves it into the next (the original is decoded once and two levels
are in memory at most), each tile through `swr_storage::cache::write`, and the manifest **last**: a manifest on disk means
the pyramid is complete, and tiles without one are removed by the next build. Manifest (`swr-tiles/1`):
`{format, width, height, tileSize, levels, encoding: "jpeg", quality, sourceChecksum}`; a pyramid whose manifest names
another tile size, quality or original checksum than the current ones is built again. A tile the manifest promises but
the cache lost removes the manifest and queues the build.

**Worker.** The thumbnail worker makes the renditions: the same bounded queue (256 jobs; a job is a product and a kind;
a job that is queued or being done is not queued twice; what does not fit is dropped and counted, and asked again by the
next request), the same low priority, never the reception path. The number of worker threads is 1 when the machine has
1 GiB of memory or less (or the memory is unknown), otherwise 2 (`worker_count`, from the platform description); each
worker has one original decoded at a time. A failure that will not change (not a readable image) is remembered and
answered `Unavailable`; a cache that cannot be written is tried again at the next request. Both publish
`IndexEvent::RenditionFailed`.

**Settings** (`RenditionSettings`, read each time from `images.previewMaxSide`, `images.tileSize`, `images.jpegQuality`
and `images.tilesKeepDays`, [swr-config.md](swr-config.md)): a change applies to the next rendition; the preview carries
its settings in its name and the pyramid in its manifest, so nothing made with other settings is served.

**Tile sweep** (`sweep`). The time of the last request of the tiles of a product is kept in memory (at most 4 096
products) and written to the table `rendition_access` at most once per hour per product, by the first worker between two
jobs: a request never touches the database. Once a day (the first time soon after the start) the same worker deletes the
`tiles` directory of every product whose last request is older than `images.tilesKeepDays`; previews and thumbnails are
never swept, and a deleted pyramid is rebuilt on the next request. `ImageIndex::sweep_tiles(now)` runs it on demand.

**Lookups.** `ImageIndex::preview(&product)`, `tiles_manifest(&product)` and `tile(&product, z, x, y)` answer
`RenditionLookup::{Ready, Pending, NotAnImage, Unavailable(reason), OutOfRange}`; `rendition_status()` gives the counters
(previews, pyramids, failures, pyramids swept, workers).

**Measured** on the development host (Windows x86_64, Intel Core i7-7700K, release build, one thread, 2026-11-15) with
the largest reference image at hand, a GOES-19 full disk of channel 2 received on 2026-11-14 (5424 x 5424, 8 bits,
14 927 327 octets of PNG): decoding 0.26 s; preview (2048 x 2048, quality 85, 770 784 octets) 0.11 s; pyramid (5 levels,
171 tiles of 512, 7 285 802 octets, each tile written and synchronized) 0.63 to 0.75 s; **peak memory of the process
61.7 MiB** (the highest of three runs, the whole sequence, test harness included). Not measured: a 16-bit original of
that size (its decompressed data is twice as large, so the peak is higher), a Raspberry Pi, an SD card.

## Errors

`image.*` ([ERROR_CODES](../../crates/swr-image/src/lib.rs)): `image.invalid_query` (with the field codes
`image.invalid_filter`, `image.invalid_time`, `image.invalid_sort`, `image.invalid_page`, `image.unknown_parameter`,
`image.repeated_parameter`, `image.malformed_query`), `image.invalid_identifier`, `image.product_not_found`, `image.not_in_listing`,
`image.reindex_running`, `image.reindex_not_running`, `image.index_unavailable`, `image.thumbnail_not_ready`, `image.thumbnail_unavailable`, `image.rendition_not_ready`, `image.rendition_unavailable`, `image.not_an_image`, `image.invalid_tile`, `image.invalid_size`, and the state reasons above.

## Tests

`crates/swr-image` (extraction; arrival through the real product store; the query: each criterion alone and
combined, ranges, sorts and paging; status transition; removal; re-indexing: rebuild from the files after the
references and rows are forgotten, second run changes nothing, unreadable record and missing file reported, an
unreadable directory never empties the index, cancellation; originals compared by checksum before and after),
`crates/swr-api/tests/products.rs` (the REST contract). Renditions: the unit tests of `src/rendition/` (the display mapping of 10-bit, 12-bit
and 8-bit values; the box filter on known 4 x 4 and odd-sized inputs and the area average of a gradient; the JPEG frame;
the level and tile counts and the edge tile sizes of a 5424 x 5424 pyramid, built in full; the manifest written last and
a build interrupted before it treated as absent; identical files after a rebuild; the access times and their bound) and
`tests/renditions.rs` through the real store, database and workers (the preview made after indexing; a tile request
before the build answered `Pending` and queuing it; reuse; rebuild after the cache is deleted; settings; the sweep
deleting only the tiles nobody asked for; the renditions of a removed product removed with it; originals compared before
and after). The ignored test `measure_the_renditions_of_a_real_image` gives the figures above. No real hardware is needed. Verified on Windows x86_64
only, with synthetic products (PNG headers, not decodable images) written by the real store; not run against a live
reception and not on Linux.
