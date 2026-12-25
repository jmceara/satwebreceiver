# swr-image

Image Manager (`crates/swr-image`), layer 3 ([modules.md](../architecture/modules.md)).

## Purpose

Keeps a database index of every stored product so that the gallery and the later image tasks list,
filter and sort without reading the files. The index is a copy: the files are the source of truth and
the index is rebuilt from them (ADR-006).

## Layer and allowed dependencies

Layer 3. May depend on: `swr-core`, `swr-storage`, `swr-image-proc` (the enhancement operations, task 096; [swr-image-proc.md](swr-image-proc.md)) and `swr-config` (the watermark settings, task 394). External crates: `miniz_oxide` (the zlib stream of PNG), `jpeg-encoder` (the
JPEG of the renditions), `serde` (the catalog types, task 218) and `serde_json` (the tile manifest and the catalog), all recorded in
[dependencies.md](../development/dependencies.md). Enforced by `crates/app/tests/dependency_direction.rs`. The
crate never opens the database: the table and the queries are the repository
`swr_storage::index` ([swr-storage.md](swr-storage.md#product-index)).

## Exclusive resource

The product index (`product_index`).

## Current state

`Available` (task 088): the index, its extraction, indexing on arrival, removal handling, re-indexing and
the product resources of the Web API. Thumbnails and the gallery are task 089 ([Thumbnails](#thumbnails)); the preview and the zoom tiles are task 219 ([Renditions](#renditions)); the image content of the viewer is task 090 ([Image content](#image-content)); the source headers and the history of a product are task 093 ([Metadata and history](#metadata-and-history)); the coverage, the partial renditions and the status flow of incomplete images are task 094 ([Incomplete images](#incomplete-images)); the download of the original and of its derived versions is task 095 ([Export](#export)); the lossless re-encoding of an original that the retention asks for is task 223 ([Lossless compaction](#lossless-compaction)); filters, sorting and grouping are task 092 ([Query contract](#query-contract)); the enhancement of an original into derived versions is task 096 ([Enhancement](#enhancement)), and the storage and rendering of colour versions task 251 ([Colour images](#colour-images)); the rest come with their tasks. The standard state ([ImageIndex::state]): `Running` while a product is being indexed or a
re-indexing runs, `Available` when idle, `Warning` (`image.indexing_failing`) while the last product failed
to index, `Error` (`image.database_unavailable`) while the database does not serve, `Stopped` after shutdown.

## Index schema (stable contract)

Table `product_index` (migration 3, `0003_product_index.sql`), one row per stored product, linked to
`stored_files.id` (`ON DELETE CASCADE`). Backend-neutral: only the portable data model of ADR-024.

| Column | Meaning |
|---|---|
| `id` | The identifier of the file reference (32 hexadecimal characters); the identifier the API uses |
| `satellite`, `channel`, `region`, `format` | Nullable: `NULL` is **unknown**, never a guess. `satellite` is the satellite **the image is of** (task 243, [Extraction](#extraction)), which is not always the satellite of the reception that stored it: the reception's is `stored_files.satellite` |
| `product_type` | The product type of the reference (`enhanced` for a derived version made by task 096) |
| `reception_status` | `complete`, `incomplete`, `in_progress`, `unknown`; open text, so a later protocol adds values without a schema break |
| `media` | `image` (the gallery shows it as a picture) or `other` |
| `product_time`, `time_from_reception` | UTC microseconds; the reception time with the flag set when the product carries no time |
| `width`, `height`, `bit_depth` | Nullable |
| `reception` | The pipeline instance, when known |
| `indexed_at` | When the row was written |
| `rule` | Migration 11 (task 249): the rule of automatic enhanced products that made a derived version, so each rule is a product line of its own; `NULL` for a received product and a version made by hand. Only named: a rule removed from the configuration leaves its versions listed |
| `title` | Migration 17 (task 270): the name a product is shown under when it has neither a rule nor a channel, derived once when the product is indexed ([Extraction](#extraction)); for display only, the channel and rule columns keep their meaning. `NULL` for a product indexed before the migration and for one nothing names: the interface then shows the label of its product type |

Database indexes: `product_time`, `(media, product_time)` and one `(criterion, product_time)` index for the
satellite, channel, region, product type, format, reception status and rule.

## Extraction

`extract::extract(reference, record, head, now)`. The **record** is the `swr-product-record/1` text beside the
product (`<name>.record`, at most 64 KiB, values unescaped); the **head** is the first 25 octets of the
file. Attributes: satellite from `image.satellite` of the record, written as a profile identifier (lowercase: `GOES-18` is
`goes-18`), **else** from the reference (the satellite profile of the reception that stored the file), unless the record says
`image.origin=not-identified` (then unknown); channel `image.channel`;
region `image.region`; format `image.format`, else `png` when the file is a PNG, else the extension;
status from `status` (`complete`; `incomplete` and `not-extracted` are `incomplete`; `in-progress` is
`in_progress`; anything else, or no record, `unknown`); dimensions and bit depth from the PNG header, else
`image.columns`, `image.lines`, `image.png_bit_depth`. `media` is `image` when the file is a PNG or a WebP or the record has
`image.format`. A file that starts like a WebP (a product the lossless compaction of task 223 stored again) has format
`webp` whatever the record says (the record still describes the PNG that was received), its dimensions from the WebP
header and its bit depth from the record: re-indexing accepts a compacted file and does not report it damaged. Text values are trimmed, stripped of control characters and cut to 64 characters. No
satellite-specific value is known here; the names come from what the plugin wrote.

**The satellite of an image is not the satellite of the reception (task 243).** The GOES-19 broadcast relays the imagery
of other satellites (a GOES-18 full disk on virtual channel 17, NOAA `product_id` 18). Until task 243 the index took the
satellite of the reference (the reception profile, `goes-19`) before `image.satellite`, so a relayed GOES-18 image was
stored, indexed, listed and filtered as GOES-19 and the facet never offered GOES-18 (the finding is recorded in
the task). The record now wins: an image whose record
names its satellite is indexed under it, and only a product whose record names none (EMWIN, NWS charts) falls back to the
satellite of the reception, which is then the only satellite known for it. An image the plugin cannot attribute (a relay it
does not know, `image.origin=not-identified`) has **no** satellite: it is certainly not known to be of the one received (task 344). `IndexedProduct::reception_satellite` (read with the row from `stored_files.satellite`, no schema change) keeps the
satellite of the reception, and the API says `relayedVia` when it differs from the satellite of the image
([swr-api.md](swr-api.md)). Rows written before the change hold the satellite of the reception; **re-indexing corrects them**
(an `updated` row, the files untouched). The file stays under the folder of the reception (`goes-19/...`): the path is the
storage layout and is not an attribute of the image; the retention policies select by that folder.

**Title (task 270).** A product with no channel is named, once, when it is indexed, from what the software already knows
about it; the interface shows, in this order, the rule, the channel, the title and the label of the product type, and never
"unknown" for a product whose type is known. `extract` derives the title of a received product with no channel (a product with a
channel is named by it and has no title): the `image.product` of the record for an ABI level 2 product (`ACHA`, `LST`, …),
the name in the file name for a weather graphic (`image-nws`, `emwin-graphic`: `20261114170000-pac24_latestBW.gif` is
`pac24_latestBW`, the time prefix left out). The products the software makes name themselves when they are listed:
`extract::composite_title(recipe name, channels)` for a composite or an RGB composition without a rule
(`True colour (C01, C02, C03)`, the channels of the sources listed once) and `extract::series_title(rule, channel, title of the
first frame, region)` for an animation, a panel animation, a transition and a contact sheet (`ACHA · FD`); a version made by a
chain keeps the title of its source. No backfill: a row indexed before the migration has no title, and a reset of the data
is the way to clean the existing products.

## Indexing on arrival and removal

`ImageIndex::start(database, directories, &stored, &removed, queue_capacity, &threads)`. One thread
(`swr-image-index`, `LowPriority`) reads the bounded subscriptions of `product stored` and `product removed`.
A product is indexed outside the reception path: if the store could not write the file reference
(`referenced = false`) it is written first; then the row is written; a row with the same attributes is left
alone. A failure publishes `IndexEvent::Failed` (logged in the `Image` category by the composition root) and
leaves the file intact. Events lost to a full queue are counted (`IndexStatus::dropped`) and published as
`IndexEvent::Dropped`; re-indexing finds those products. `product removed` (`ProductRemoved`, published by the
retention of task 171, [swr-storage.md](swr-storage.md#retention)) deletes the row and the renditions of the product (its
directory in the cache, [Renditions](#renditions)) and always publishes `IndexEvent::Removed` (the retention deletes the
row with the reference in one transaction, so the row is usually gone already); the retention itself removes the
thumbnail files. A product whose status changes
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

## Table import

Task 103, `src/table_import.rs`; the resources are in [swr-api.md](swr-api.md#endpoint-reference); the formats are in
[swr-image-proc.md](swr-image-proc.md#tables-task-103). `table_import::import(&Request)` reads a file the operator chose into the
canonical text of a lookup table, a colour map or a gradient (one table per block for a Goestools gradient file). The file is
untrusted: at most `MAX_BYTES` (64 KiB), UTF-8 text in the text format of its kind, the `[handler.gradient.NAME]` blocks of a Goestools
configuration (gradients only, the unit given by the request, `K` by default) or a **PNG strip**: one pixel wide or high, 2 to
`MAX_STRIP` (512) pixels, non-interlaced, 8-bit grayscale (a lookup table, each octet spread to 0..65 535), 16-bit grayscale (a lookup
table), RGB or RGBA (a colour map, or with the values of its first and last pixel a gradient whose stops are spread evenly between them;
an RGBA strip keeps its alpha). The IHDR is read and the sizes checked **before** the data is inflated, and the inflation is bounded by the
size the header implies. What comes out is re-read through the format of its kind and has to fit in the 8 KiB a step can carry, so every table
that is imported can be used. `ImportError`: `TooLarge`, `Malformed(reason)`, `Unsupported(reason)`, `MissingRange`. The library (files under
`<data>/image-tables/`) is the Web API's business ([swr-api.md](swr-api.md)); nothing here touches the disk. 7 unit tests: canonical form,
Goestools blocks, grayscale strips in both directions and at 16 bits, colour strips as map and as gradient, alpha, every refusal
(colour strip as a lookup table, grayscale as a gradient, not a PNG, a single pixel, 513 pixels, a truncated file, invalid UTF-8, an
oversized text).

## Reduced fidelity (task 224)

`src/reduction.rs`: `reduce(original, ReduceParams) -> Reduced` for the `reduce` action of the retention
([retention.md](../operations/retention.md#reduced-fidelity-archival)). It decodes a PNG or WebP original, maps more than 8 bits to the
display values (`to_eight_bits`, recorded as `tone_mapped`), reduces width and height by the divisor with the block-mean
`downscale::resize` (never below 1 pixel) and encodes JPEG (quality 60 to 95) or lossless WebP (grey of 8 bits or fewer; colour with
transparency is refused). `ImageCompactor::reduce` is the `Compactor` implementation the composition root already
wires. `ProductManager::read_entry` keeps the status `reduced`, the new format, the dimensions and the depth of a
reduced file when it is re-indexed (it reads `reduction_blocking`). A reduced original is read as any JPEG or WebP one
(`normalize::readable`, the content endpoint), and its renditions are generated again from it.

## Image content

Task 090, `src/content.rs`. The viewer is given the image in a form a browser shows, decided from the index row alone
(`ContentPlan::of(&entry, max_side)`; `None` when the product is not an image).

| Plan | When | What is sent |
|---|---|---|
| `Original` | the format is PNG, WebP, GIF or JPEG and the bit depth is at most 8 (or unknown), and no reduction applies | the file **as stored**, byte for byte; the media type is fixed from the first octets of the content (`image/png`, `image/webp` for a file the compaction of task 223 stored again, `image/gif`, `image/jpeg`), never from a name; a file whose content is none of them is `Unavailable` |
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
`ThumbnailFailed`, `RenditionFailed` (`kind` is `preview` or `tiles`), `HistoryDropped` (history entries lost to a full queue, task 093), `ReindexStarted`, `ReindexFinished`. Never a path. The Web API turns the first three and the end of a
re-indexing into the `products.indexed` channel ([swr-api.md](swr-api.md#products)).

## Query contract

`swr_storage::index::list(&Database, &IndexQuery)`: any combination of satellite, channel, region, product type,
format and status (each a **list of values**, a product matches any of them; the criteria all apply), media, a
time range (`from` inclusive, `to` exclusive), a UTC time-of-day range (`time_of_day_from` from the start of a minute,
`time_of_day_to` up to the end of a minute, as minutes from 00:00) and one grouping; one sort (time, satellite, channel,
region, type, format, status; default newest first); `limit` 1 to 200 and `offset`; the total over every page. The order
is total (the group, the sort, then the time, then the identifier) and a nullable column sorts `NULL` last, so paging never
repeats or skips a row. The time of day is `product_time % 86 400 000 000` and the day is `product_time` minus that remainder,
integer arithmetic only, so the same statement runs on every backend of ADR-024. Values are bound; the `IN (...)` list is built
from fixed fragments with one placeholder per value; the REST layer allows at most `MAX_FILTER_VALUES` (20) per criterion.

### Facets and groups (task 092)

`index::facets(&Database, &IndexQuery)` returns, for each of satellite, channel, region, product type, format, reception
status and rule (task 249), the distinct non-empty values present in the index with their counts (`GROUP BY` in the database, at most
`MAX_FACET_VALUES` = 200 per criterion, the most frequent first, `truncated` when there are more), each computed **under every
other filter** (a criterion's own filter is left out); and the earliest and latest product time under the criteria and the media
(not under the date range or the time of day). A product with no value for a criterion (unknown) is in no facet: it can be seen
unfiltered, grouped (as the group *unknown*) or sorted (last), but not selected as a value. `index::groups(&Database, &IndexQuery)`
returns, for a listing with `group` set, every group in the order of the listing with its count over every page (at most 200;
`truncated`), the date as the start of the UTC day in microseconds. Neither is cached: the database answers at each request, and the
`neighbors` of a grouped listing use the same `ORDER BY` as `list`, so previous and next follow the groups.

**Measured** (2026-11-16, Windows x86_64, Intel Core i7-7700K, release build, SQLite, the ignored test
`measure_the_filter_queries_on_a_large_index`, 30 000 image rows with 16 channels, 7 regions, 2 statuses, one product every 10
minutes, an average of five runs): list, newest first, 48 rows 1.7 ms; list with two channels, one status and a time-of-day range
0.2 ms; facets with no filter (six aggregations) 71 ms; facets with filters 7 ms; groups by channel 12 ms and by date 7 ms; a grouped
list by channel at offset 24 000 (the deepest page) 119 ms. No database index was added: the list and the facets use the indexes of
task 088. Not measured: PostgreSQL and MariaDB (tasks 235 and 236), a Raspberry Pi, an index of hundreds of thousands of rows (the
facets with no filter read every row of the table once per criterion, so they grow linearly: at 300 000 rows expect about 0.7 s on this
machine; if that proves too slow a covering index per criterion is a recorded contract change).

### Gallery address (stable contract)

The Image Gallery keeps its whole view in the address, and the viewer, and the product catalog of task 218, read the same names:
`page` and `size` (24, 48 or 96); `satellite`, `channel`, `region`, `type`, `format` and `status`, each repeated once per value
(`channel=C02&channel=C13`, at most 20); `from` and `to`, UTC days as `YYYY-MM-DD` (both included; the gallery turns them into the
instants `from` and `to` of the API); `timeFrom` and `timeTo`, a UTC time of day as `HH:MM` (both included to the end of the minute);
`sort` (`time`, `satellite`, `channel`, `region`, `type`, `format`, `status`), `order` (`asc`, `desc`) and `group` (`none`,
`date`, `satellite`, `channel`, `region`, `type`, `format`, `status`). A value that is not valid is ignored and a reversed range keeps
its start only; an address with none of `sort`, `order` and `group` uses the sort and grouping the browser remembers
(`swr.gallery.organization` in the local storage), the filters are never remembered. Opening a viewer carries all of it
(`/image-viewer?product=<id>&page=<n>&size=<n>&<filters>&<organization>`), so the neighbors follow the listing and the way back leads to the
same view. A link from another screen, such as the catalog, is `/image-gallery?channel=C13&satellite=goes-19`.

### Comparison address (task 172)

The comparison screen is `/image-comparison?a=<id>&b=<id>[&mode=side|swipe|alternate][&sync=off]`, plus the gallery parameters above (`page`, `size`,
filters, organization), which only lead back to the same gallery view. `a` and `b` are product identifiers (32 hexadecimal characters; anything else is
*not found* for that side without asking the server); `mode` defaults to `side` and an unknown value is ignored; `sync=off` unlinks zoom and pan in side by
side (linked is the default). A mode that needs equal pixel sizes falls back to `side` when the sizes differ, without changing the address. No endpoint was
added or changed: the comparison reads `GET /api/v1/products/{id}`, `/coverage` and `/image?maxSide=` (1024, 2048, 4096, then the full content as the zoom
needs), and the picker the list of `GET /api/v1/products`. Any product identifier is accepted, so an original and a derived version of it can be compared
once Phase 10 delivers derived versions.

### Neighbors (task 091)

`swr_storage::index::neighbors(&Database, &IndexQuery, id)` returns the `previous` and `next` identifiers, the `position` (from 1) and the
`total` of the listing that `IndexQuery` describes (its page and offset are ignored). It runs on the index in one statement with the window
functions `LAG`, `LEAD`, `ROW_NUMBER` and `COUNT` over the **same `ORDER BY` as `list`** (one function builds both), so the order is identical by
construction, including the tie-break by identifier. It returns identifiers only. `None` when the product is not part of the listing (it does
not exist, was removed, or the criteria leave it out); the REST layer tells the two apart ([swr-api.md](swr-api.md#products)). The statement
reads the rows of the listing (a window over the filtered index); it is meant for the one call a viewer makes per image, not for a loop.

## Metadata and history

Task 093, `src/metadata.rs` and `src/history.rs`; storage in [swr-storage.md](swr-storage.md#product-metadata-and-history).

**Source headers.** Every `key=value` field of the product record (`.record` file, [Extraction](#extraction)) is kept as received, in the
order the producer wrote it, with its original name (`metadata::capture`). Header values come from the air and are untrusted: at most 256
fields per product, 64 characters per name and 1 024 per value (a longer text is cut and flagged `truncated`); a control character or an
invalid encoding is replaced by U+FFFD and flagged `replaced`; markup is stored unchanged and is only ever shown as text. They are written in
the same transaction as the index row, on arrival and in every re-indexing run (the headers are read from the file again). A product with no
record has none; nothing is invented.

**History.** `ImageIndex::append_history(id, at, kind, &detail)` is the append contract for later tasks (processing, export): `kind` is 1 to 32
lowercase letters, digits or `_` (an open set: a new kind needs no schema change), `detail` is a JSON object of at most 1 024 octets. The entry
is checked and put in a **bounded queue** (4 096 entries; `HistoryRefused::{InvalidKind, InvalidDetail, QueueFull, Stopped}`) and returns at
once; the index thread writes the queue in batches of up to 256, one transaction each. A full queue drops the entry, counts it
(`IndexStatus::history_dropped`) and publishes `IndexEvent::HistoryDropped`; it never blocks the store or the reception. The table is append-only.
Entries recorded by this crate: `received` (time of reception; plugin, reception) and `stored` (size) on arrival, `indexed` (status) when the row
is first written, `status_changed` (`from`, `to`) through `ImageIndex::change_status` and re-indexing, `reindexed` (`change`: `rebuilt`, `updated`
or `headers`) when a re-indexing run changed something about the product (a run that changes nothing adds nothing), `rendition_created` (`kind`
`thumbnail`, `preview`, `display` or `tiles`) by the rendition workers. `exported` (`version`, `sizeBytes`, `fileName`, `status`) is appended by the download resources of task 095 ([Export](#export)). A history lost with the database is
**not recreated**: re-indexing keeps what exists and only adds its own entry.

## Physical values

Task 244, `src/calibration.rs` and `src/pixel.rs`; the rules of the text are [LRIT-IMG-13 and LRIT-IMG-14](../protocols/lrit.md#image-products); the
viewer is in [image-viewer.md](../user-guide/image-viewer.md#value-under-the-cursor).

**Calibration** (`Calibration`). The image data function the plugin keeps in the record (`lrit.data_function`, task 085) is parsed into a table:
count to value (`value_of`), value to count (`count_of`, the nearest count, the lower on a tie, none outside the scale or for a value that is
not finite, for the gradients of task 103), the value range, the count range and the direction (`Direction::Increasing` or `Decreasing`, read from
the table: the brightness temperature channels are decreasing). `Quantity` names what is measured: `BrightnessTemperature`
(`toa_brightness_temperature`), `ReflectanceFactor` (the albedo-times-cosine name of the reflective channels) or `Other`, which keeps the `_NAME`
and `_UNIT` the product gives (Level 2+ products). The text is untrusted and bounded: 64 KiB, 4 096 lines, 1 to 10 bits (1 024 levels), names
of 128 and units of 16 characters without control characters; a duplicate count, a count out of range, a value that is not finite, a `$DISCRETE`
or `$OVERLAY` block, fewer than two levels, equal levels throughout or a reversal of direction are refused (`CalibrationError`). The stored bytes
are never changed. A product with no record or no function has **no calibration** (`calibration()` answers `Ok(None)`); one whose function is
refused gets `Err`, and the API treats both as "no physical value". Products stored before this task gain the calibration with no re-index: it is read
from the record of the product each time it is asked for, nothing is rewritten.

**Pixel readout** (`ImageIndex::pixel`). The pictures the viewer draws are renditions (JPEG preview and tiles), not the transmitted counts, so the
count under the pointer is read from the **original**: decoded once (the reader of the renditions) and kept in memory, one original at most, for
two minutes after the last request, then released by the periodic work of the rendition worker; a request for another product replaces it. The
decoding holds the lock, so simultaneous requests for one image wait for one decoding. Since task 292 **two** originals are kept (`KEPT`: a derived
version and the source its values come from, so moving the pointer over a false colour does not decode the two files in turn); a third replaces the
least recent, which is released before the next is decoded. Only an 8-bit original has a readout (the decoder maps
other depths to 8 bits for display, and a mapped value is not the count). A line the coverage says was not received is marked `received: false`:
its count is the fill value, not a measurement. `PixelLookup`: `Ready`, `NotAnImage`, `OutOfRange { width, height }`, `Unavailable(reason)`. A colour version answers its RGB or RGBA and no count ([Colour images](#colour-images)). The time to
decode a full disk of 5 424 x 5 424 on a Raspberry Pi was not measured; it is paid once per image looked at.

**Limit: pixels outside the disk.** The count of a pixel of the space around the Earth is read like any other: in the stored full disk of channel 13 of
2026-11-14 the corners are count 0, which the table calls 340.35 K, the same as the warmest ground. The navigation ([below](#native-navigation)) tells the
disk from space: the API adds `onDisk` to the pixel.

## Native navigation

Task 245, `src/navigation.rs`; the rules of the headers are [LRIT-IMG-15](../protocols/lrit.md#image-products); the viewer is in
[image-viewer.md](../user-guide/image-viewer.md#value-under-the-cursor). Reprojection, region cropping and other product types are task 187; drawing
borders on the image is task 246.

**Model** (`Navigation::from_record`, pure). From the record of the image: the projection name `geos(<longitude>)` (any case), CFAC, LFAC, COFF and LOFF of
the navigation record plus the start column and line of the segment the headers came from, `image.columns` and `image.lines`, and from the ancillary text the
sweep axis, the ellipsoid, the satellite height and the GOES-R fixed grid. The scan angle of pixel `i` is `origin + i * step` (0-based, a whole number is the
centre of a pixel, `y` north positive); the fixed grid gives origin and step when it agrees with the record within one pixel and 0.1 % of scale
(`NavigationSource::FixedGrid`), the record alone gives them otherwise (`NavigationRecord`, half a pixel off on an even full disk). Missing ellipsoid or height
values default to GRS80 and 35 786 023 m (GOES-R PUG); values out of the Earth's range, an unknown sweep axis (absent from the text, and the image is not of
GOES-16 to GOES-19), another projection, a zero scaling factor, a missing field or a size out of 1 to 65 535 give
`NavigationLookup::NotGeoreferenced(reason)`: the image has no location and none is guessed.
An image of a Himawari satellite (task 344) has no ancillary text: it takes the sweep axis `y`, a satellite height of
35 785 863 m and the reading of COFF and LOFF of [LRIT-IMG-18](../protocols/lrit.md#image-products).

**Functions.** `to_geographic(column, line)`: the geodetic latitude and longitude (degrees, longitude in \[-180, 180)) where the line of sight meets the
GRS80 ellipsoid (the nearer root of the quadratic of the GOES-R PUG), or `None` off the disk. `to_pixel(point)`: the fractional column and line where a
point is seen, `None` when it is behind the limb; the pixel may be outside a sector (`contains`). Both sweep axes are written (`x` for GOES-R, `y` for the
CGMS convention). `sun_elevation(point, time)`: the geometric elevation of the centre of the Sun seen from the centre of the Earth, without refraction, from
the low-precision formulas of the Astronomical Almanac (Michalsky 1988): about 0.01° between 1950 and 2050; near the horizon refraction lifts the visible Sun
by about 0.5°, which is not added.

**Through the index.** `ImageIndex::navigation(&product)` reads the record file of the product (so products stored before this task are navigated with no
re-index; nothing is stored); a product that is not an image or has no record is not georeferenced. A derived version has no record file, so it is not
georeferenced by itself: it inherits the navigation of a source when its recipe moved no pixel ([below](#map-layers-and-values-of-a-derived-version-task-292)).

**Scaled navigation** (`Navigation::scaled_to(columns, lines)`, task 292). The navigation of the same scan on an image the alignment of a composition
made from this one: the centre of pixel `i` of the new image is at `(i + 1/2) * s / g - 1/2` of this one (the formula of `compose::align`), so the
angle stays linear with origin `origin + step * (s / (2g) - 1/2)` and step `step * s / g`. The same size is the same navigation (tested on the full disk,
doubled and halved, to 10⁻⁹°).

**Accuracy.** The formulas reproduce the worked example of the GOES-R PUG to 10⁻⁵°; pixel → ground → pixel returns the same pixel to 10⁻⁶ over the disk. On the
real GOES-19 full disk of channel 13 of 2026-11-14 17:00:20 UTC, the edge of the disk in the image is within **1 pixel** of the computed limb on 334 lines,
and five landmarks read by eye on the image (Cabo San Lucas, Punta Pariñas, Cap-Vert, the centre of Lake Titicaca, the Brazilian coast at 5.48° S) are within
**2 pixels** of where the navigation puts them; the documented tolerance is **3 pixels** (6 km at nadir, more toward the limb), the precision of reading a coast
on 2 km pixels.

## Incomplete images

Task 094, `src/coverage.rs`, `src/rendition/partial.rs`; the viewer is in [components.md](../frontend/components.md#incomplete-image-viewing-task-094).

**Coverage.** `Coverage::of(&IndexEntry, &[MetadataField])` reads which parts of an image were received from the record fields stored with the
index row (task 093); no table was added and no contract of Phase 8 was extended: the keys are the ones the HRIT image handler already writes
([swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#image-processing)), and they are now **consumed** by this crate, so changing them is a change of
this contract. Keys read: `image.columns`, `image.lines`, `image.segments`, `image.segments_received`, `image.missing_segments`, `image.missing_lines`,
`image.missing_line_count`, `image.filled_lines`, `image.filled_line_count`, `image.closed`, `reason`, and since task 302 `image.missing_areas`. No segment
size or count is known here: a region is a full-width block of lines taken from the line ranges the plugin wrote (`a-b,c,+N-more-ranges`), in the coordinates
of the image, or a rectangle of `image.missing_areas` (`x0-x1:y0-y1,…,+N-more-areas`, inclusive pixel bounds, kind `missing`): the missing segments of a
partial line block of a Meteor LRPT channel image ([swr-plugin-meteor-lrpt.md](swr-plugin-meteor-lrpt.md#pass-products)), whose other segments were
received. The key is optional and new: a record without it reads as before, so the contract changed compatibly (no new record format); an area that is
malformed or outside the image makes the coverage unknown, as a malformed line range does. **Areas are not masked** in the partial rendition and the
thumbnail (`missing_rows` gives whole lines only): the viewer covers them with its opaque missing-area layer, as it covers the preview and the tiles. Rules, all of them
"unknown stays unknown": a count that is not in the record is `None`; coverage is `known` for a complete product and for an incomplete one whose record
carries the lists, and is **not** known (`known` false, no region) for an incomplete product whose record says nothing, or whose ranges are malformed or
lie outside the image; a summarized list (`+N-more-ranges`, or a value cut at 1 024 characters) is `regions_complete` false; lines a recovered file carries
as fill are regions of kind `recovered-fill`, never-received lines of kind `missing`. `Coverage::token()` is a short hash of the regions and the received
count, used to name renditions made from it.

**Partial renditions.** For an image whose coverage is known and has missing lines, `ContentPlan::of_covered(entry, max_side, &coverage)` is
`ContentPlan::Partial { max_side, token }` instead of the original or the display rendition. The worker (job `Kind::PartialDisplay`) decodes the
original (only read) and writes `<cache>/renditions/<id[0..2]>/<id>/display-partial-<full|side>-<token>.png`: an 8-bit **grayscale PNG with alpha**
(`rendition::partial`), where each output pixel is the rounded mean of the **received** pixels it covers and an output line that covers no received
line is `(0, 0)`: transparent, no data. The fill the producer wrote into the missing lines never reaches a pixel of the rendition, nothing is
interpolated, and a reduction never darkens a box with the fill. `Variant::Partial` (`X-Image-Variant: partial-rendition`) labels it; its `ETag` carries
the token, so a changed coverage never serves the previous rendition; older partial files of the product are deleted after a new one is written. The
**thumbnail** of such an image is made the same way (`thumbnail::make_masked`): grayscale with alpha, transparent where its box holds only missing
lines; an image with no missing line keeps the plain grayscale thumbnail. The **preview and the zoom tiles are JPEG** (no alpha) and are made from the
stored file as before, so they carry its fill: the viewer covers those areas with the opaque missing-area layer, and asks for the partial rendition
(`maxSide=2048`) as its picture whenever the coverage says whole lines are missing.

**Status flow and regeneration.** An image in reception has status `in_progress` (the record value `in-progress`); it ends `complete` or `incomplete`
through `ImageIndex::change_status`, which now also publishes `IndexEvent::Updated` (the Web API turns it into `products.indexed` `updated`), or through
a re-indexing or a new record. Whenever a row is updated (status, attributes) or its headers change, `Shared::invalidate_derived` deletes the thumbnail
and the renditions of the product (cache files, regenerable), forgets their remembered failures and queues the thumbnail and the preview again, so
nothing made from an older state is served. Nothing in this version produces `in_progress` yet: the reception chain delivers images when they are
closed ([Indexing on arrival and removal](#indexing-on-arrival-and-removal)); the refresh path is exercised with the contract above and in tests.

**Resources.** `GET /api/v1/products/{id}/coverage`, and `completeness` (`segmentsReceived`, `segmentsExpected`, each `null` when unknown) on the
items of the product list and on the detail of a product that is `incomplete` or `in_progress` ([swr-api.md](swr-api.md#products)).

## Export

Task 095, `src/export.rs`; reads go through [`swr_storage::read`](swr-storage.md#reading-a-stored-file); resources in [swr-api.md](swr-api.md#products).

**Versions.** A product has one **original** (the stored file, `ImageIndex::open_original`) and derived versions, each addressed by an identifier
and never by a path: the display rendition of task 090 (identifier `display`, kind `display-rendition`, listed once it is in the cache; listing
never asks for one to be made, and the partial renditions, thumbnails, previews and tiles are not offered) and the **stored files whose
`parent_id` is the original** (`swr_storage::files::derived_of`, up to 100): the versions Phase 10 creates appear without a change, with their
product type as the kind. A derived version is only ever an existing file: nothing is converted here, and a missing original is reported and
never rebuilt. `DerivedVersion` carries kind, format (the extension of the file), the dimensions when the file is a PNG (read from its header),
size, creation time, the stored SHA-256 (none for a cache rendition, which is hashed when it is downloaded) and `available` (the file is on disk).

**Names.** `file_name(entry, label, format)` builds `<satellite>_<product type>_<channel>_<UTC time>_<label>.<extension>`, for example
`goes-19_image-abi_C13_20261114T120500Z_original.png`. Each part comes from the index and keeps only `A-Z a-z 0-9 -`; any other run of characters
becomes one `_`, the ends are trimmed, a part is at most 48 characters and an empty or unknown part is left out; the extension is the format with
letters and digits only (at most 8, `bin` when nothing is left). The label is `original` or `derived-<kind>` (sanitized the same way), so a derived
version never carries the name of the original. The media type is fixed per format (`png`, `jpeg`, `gif`, `text/plain`; everything else
`application/octet-stream`) and never taken from the file.

**Errors.** `ExportError::{NoSuchVersion, Missing, Unreadable}`; the resources answer `image.version_not_found`, `image.file_missing` and
`image.file_unreadable`, and `image.too_many_downloads` / `image.range_not_satisfiable` for the limits.

## Enhancement

Task 096, `src/enhance/`; the operations are [swr-image-proc.md](swr-image-proc.md); the storage of the derived file is
[swr-storage.md](swr-storage.md#derived-versions); resources in [swr-api.md](swr-api.md#endpoint-reference); the operator view is
[image-enhancement.md](../user-guide/image-enhancement.md). The Image Manager reads an original, runs a chain on it and either answers
a **preview** or stores a **derived version**. The original is only read: its bytes, its record and its checksum are the same afterwards
(tested), and a derived version is a new file with a new reference.

**Worker.** One low-priority thread (`swr-image-enhance`, `LowPriority`) behind a bounded queue of `QUEUE_CAPACITY` (8) jobs. A request
that finds the queue full is refused at once with `EnhanceError::Busy` (the API answers `429 image.enhancement_busy` with `Retry-After`);
a request that is not answered within 60 s (preview) or 10 minutes (store) is dropped if it has not begun (`TimedOut`); a stopped index
answers `Stopped`. Processing never runs on a reception thread or on a runtime worker, and under load it yields to them because of its
priority. One image is worked on at a time: the memory is one decoded original and one result, two octets per pixel each (118 MiB for a
5424 x 5424 full disk; **measured** peak working set of the process 141.5 MiB, below). The decoder keeps the samples as transmitted
(`rendition::decode::decode_samples`: 1 to 16 bits, `sBIT` honoured; a WebP the compaction stored again is read as 8 bits because its pixels are display
values); a damaged file or one over the bounds is `Unavailable` with a stable reason, never a wrong picture.

**Preview** (`ImageIndex::enhance_preview(product, chain, max_side)`, `max_side` 64 to 2048). The original is decoded and **reduced** to
`max_side` by an area average; the chain runs on the reduced image (so the cost is that of a small image) and the result is mapped to 8 bits
(the display mapping of the renditions) and encoded as a PNG. The reduced original of the last preview is kept in memory for `KEEP` (120 s), so
moving a slider does not decode the original again; another product, another size or another checksum replaces it. The geometry of the
operations is in fractions of the image, so the picture shows the area the stored version will have; an image that fits `max_side` is not
reduced and its preview is **exactly** the display of the stored version (tested). An empty chain shows the original. A preview is a picture
for the screen: 8 bits and reduced; the stored version keeps the transmitted bit depth and size, and the interface says so.

**Stored version** (`ImageIndex::enhance_save(product, chain)`). The chain runs on the **full** original at its transmitted bit depth
(`swr_image_proc::Chain::apply`); the result is written as a PNG (`enhance/png.rs`): grayscale with 8-bit samples up to 8 significant bits and 16-bit
above, an `sBIT` chunk when the significant bits are fewer than the container has (so the renditions, the pixel readout and any viewer scale it
as the original was), or, for the result of a colour operation (task 251), an 8-bit RGB (colour type 2) or RGBA (colour type 6) PNG; each row is
filtered with the best of none, sub and up, and a `tEXt` chunk `SWR-Chain` carries the chain as JSON (so the file says how it was made
without the database). It is stored through `swr_storage::derived::store_blocking` in the `derived/` area under
`<satellite>/<YYYY>/<MM>/<DD>/enhanced/<original stem>_enh-<digest>.png`, where `digest` is the first 8 hexadecimal characters of the SHA-256 of
`Chain::canonical()`: **the same chain on the same original is the same version and is stored once** (`created` false the second time). The
reference has `parent_id` = the original, product type `enhanced` (the `kind` clients see), `plugin` `swr-image-proc` and the satellite, time and
reception of the original. The **metadata** of the version are stored beside the reference (`product_metadata` keyed by the version, no schema change): `enhance.engine`,
`enhance.parent`, `enhance.parent_checksum`, `enhance.parent_status`, `enhance.chain_digest`, `enhance.created`, `enhance.width`, `enhance.height`,
`enhance.bit_depth`, `enhance.channels` (1, 3 or 4; task 251, written for every new version; a version stored before it has none and is grayscale), `enhance.step_count` and `enhance.step.<n>` (one field per step, JSON `{"id","version","parameters"}` with every parameter). A new version
adds a `derived_created` entry (`version`, `kind`, `digest`, `operations`) to the **history of the original**. An original has at most
`MAX_DERIVED` (100) derived versions (`TooManyVersions`). A failure after the file was written (the reference, the metadata) leaves the file, and the same request
finds it again and finishes the job. `describe_enhancement` rebuilds the chain of a version from its metadata; `enhancement_picture(reference, max_side)`
makes the 8-bit PNG a browser shows of a stored version (the worker, no cache: the answer carries a validator).

**Scale of the counts and colour results** (task 103). `enhance/mod.rs` reads the image data function of the record of the product
(`calibration::Calibration`, task 244) when it loads an original and attaches it to the image as a `swr_image_proc::ValueScale` (the value of
every count in thousandths of the unit), but only when the bit depth of the function is the one of the decoded image; with no function, an
unreadable one or another depth the image has no scale and a gradient step is refused with the reason (never coloured from invented values).
A chain that ends in a colour map or a gradient gives an 8-bit **RGB or RGBA** image: the preview encodes it as a colour PNG
(`enhance/png.rs` writes colour types 2 and 6; `EnhancedPreview.channels` is 1, 3 or 4) and the API says so in `X-Image-Channels`.
**A colour result is stored like any other** (task 251): `enhance_save` writes the 8-bit RGB or RGBA PNG through `swr_storage::derived` with the same
name (original name and chain digest), parent, chain metadata, history entry and idempotence as a grayscale version. The record says the channel
count and the depth: `enhance.channels` (3 or 4) and `enhance.bit_depth` (8), `SavedEnhancement::channels`, `Enhancement::channels` and the
index row (`bit_depth` 8). The renditions, thumbnails and tiles read the file as described in [Colour images](#colour-images). A colour version is **not a
valid input of another chain** (an enhancement starts from a grayscale original): saving or previewing a chain on it answers
`Unavailable("the image is not a grayscale PNG: an enhancement starts from a grayscale image")`.

**Errors** (`EnhanceError`): `NotAnImage`, `Unavailable(reason)`, `Chain(ChainError)`, `Busy`, `TimedOut`, `Stopped`, `TooManyVersions`,
`NotStored(reason)`, `NoSuchVersion`. (the refusal of a colour chain that task 103 added, with its API error, was removed by task 251.)
`EnhanceStatus` (`enhance_status()`): previews made, versions stored, failures, refusals, jobs waiting.

**Measured** (2026-11-18, Windows 11 x86_64, Intel Core i7-7700K, release build, the ignored test `measure_the_enhancement_of_a_real_image` with
`SWR_ENHANCE_SAMPLE` set to the real GOES-19 full disk of channel 2 of 2026-11-14, 5424 x 5424, 8 bits, 14 927 327 octets of PNG; chain
levels 15 % to 85 %, crop 5 % of each side, rotate 90, invert): the preview at 1024 takes 0.34 s the first time (decode and reduction) and 0.04 s afterwards,
at 2048 0.48 s and 0.15 s; the stored version (decode, chain, PNG, write, checksum, reference) takes 1.5 to 1.6 s and gives 4882 x 4882 pixels, 8 bits,
8 920 618 octets; the peak working set of the whole process (test harness included) was **141.5 MiB**. Not measured: a 10-bit original of that size
(the decoded samples are the same size; the PNG is larger), a Raspberry Pi, an SD card.

**Listed in the gallery** (owner decision of 2026-11-18). A stored version is also a row of the product index, **with the identifier of the
version** (`index_version`): the satellite, channel, region, product time, reception and status of the original, `product_type` `enhanced`, format
`png`, and the size and bit depth of the result. The gallery, the viewer, the thumbnails, the renditions, the metadata (its source headers are the
`enhance.*` fields), the history (`indexed`, `derived_created` with the parent and the operations), the exports and the download therefore treat it
like any image product; the filter *type* `enhanced` selects only the versions. `IndexedProduct::parent_id` (the `parent_id` of its reference, no
schema change) is `None` for a received product and the identifier of the original for a version, and the API says `derivedFrom`. The file is
downloaded under a name with the label `derived-enhanced`, never `original` (`export::label_of`). A new row publishes `IndexEvent::Indexed`, so the
gallery updates like it does for a received image. The version has no record file: it has **no calibration** (no physical value under the cursor; the counts
changed, and the colour of a colour version is not a measurement) and its coverage follows its status (a version of an incomplete image is `incomplete` with the coverage unknown, never invented). The row is
written when the version is stored and again by the same request when it is found with its row missing (a lost database is repaired by saving the
chain again); **re-indexing does not walk the `derived/` area** and never removes a version, so a version whose row was lost with the database is not
listed until its chain is saved again. The retention removes the versions with their original and the index forgets their rows through the same event.

**Limits.** The write does not consult the disk-space guard of the product store: a full disk makes the store of a version fail with `NotStored`
(nothing is left behind), reception being unaffected. The latest-images overview and the product catalog count the versions under the product type
`enhanced` (which no plugin catalog describes: it is listed as undescribed); animations and series of a product are by product type, so versions are
never mixed into the series of the original.

## RGB composition

Task 104, `src/enhance/compose.rs` (the Image Manager's side of [`swr_image_proc::compose`](swr-image-proc.md#rgb-composition-task-104)) and
`src/recipe_library.rs`; resources in [swr-api.md](swr-api.md#rgb-composition-task-104); the storage in [swr-storage.md](swr-storage.md#derived-versions).
Three grayscale **originals of one scan**, one per role (red, green, blue), are merged by a recipe into one 8-bit RGB image, previewed or stored as a
derived version linked to all its parents. The originals are only read (tested byte for byte, record included).

**Matching.** `facts_of(product)` fills the `SourceFacts` of the engine from the index row: the satellite, region and channel, the scan time (`product_time`),
`complete` (reception status `complete`) and `derived` (the row has a parent, or its product type is `enhanced`); these are the **strict** facts
(`coverage_known` false, no `reception`) of the automatic products and the composites. An RGB composition the operator asks for (the preview, the save and
`resolve_recipe_for_operator`) uses `composable_facts(product, &coverage)` ([ADR-037](../architecture/decisions/ADR-037-composition-of-pass-images-with-known-gaps.md)):
`coverage_known` for an `incomplete` image whose [coverage](#incomplete-images) is known with every region listed and its size known, and the
`reception` of the row, so an incomplete image whose gaps are known composes and the channel images of one pass belong together without a satellite or
region. `match_recipe` decides whether the three belong
together and has the first word: **60 s** of tolerance on the whole spread of the three scan times (`SCAN_TOLERANCE_SECONDS`, from the documented scan behaviour,
not measured on real files), the same satellite and region, originals only, complete only, the channel the recipe asks for each role. A refusal is
`CompositionError::Mismatch(Mismatch { reason, role, against })`, returned by the preview and the save with the role and the stable reason code (`time_apart`,
`region_different`, `satellite_different`, `source_derived`, `source_incomplete`, `channel_wrong`, ...), never hidden and never composed anyway. A source that
is not an image is `Enhance(NotAnImage)`. The satellite and region compare ignoring case and surrounding blanks; the channel through `same_channel` (`02` is `2`).

**Preview** (`ImageIndex::compose_preview(&Sources, &Recipe, max_side)`, 64 to 2048). Through the **same** bounded low-priority queue and worker as every
enhancement (`QUEUE_CAPACITY` 8, `Busy` at once when full, `TimedOut` after 60 s, `Stopped`; the same counters). Each source is decoded **once** and reduced by
an area average to `max_side` **before** its pre-chain, so every step runs on a small image; scale and calibration play no part (the record is not read); one
16-bit source is alive at a time (`compose_with`). The reduced sources of the last preview (at most three, `KEEP` 120 s) stay in memory, keyed by product,
checksum and side, so changing a step of the recipe costs one composition of small images, not three decodings. A source smaller than the largest is enlarged by
the engine's bilinear alignment, so the preview has the geometry of the stored version scaled (tested: 400 x 300 and 200 x 150 sources, side 100 gives 100 x 75, the
version 400 x 300); a preview that is not reduced is exactly the display of the stored version (tested). The picture is an 8-bit RGB PNG; `EnhancedPreview.source_width` and
`source_height` are the grid of the full-size version before the finish chain.

**Stored version** (`compose_save(&Sources, &Recipe) -> SavedComposition`). The sources are matched again, then in the worker each is read, **hashed and
compared with the checksum that was matched** (`CompositionError::Changed(role)` when the file is not the one that was chosen, nothing is stored), decoded at its
transmitted depth and composed at full resolution by `compose_with`. The result is an 8-bit RGB PNG (`enhance/png.rs`, `tEXt` chunk `SWR-Recipe` with the **canonical text** of
the recipe, so a renamed recipe writes the same bytes) stored through `swr_storage::derived` under `<satellite>/<YYYY>/<MM>/<DD>/enhanced/<stem of the red file>_rgb-<digest>.png`.
`digest` is the first 8 hexadecimal characters of the SHA-256 of the canonical recipe **and the identifier and checksum of each of the three sources**: the same recipe on the same
files is the same version and is stored once (`created` false the second time; a renamed recipe, which changes no pixel, is the same version; another parameter, another source, another
scan is another). `SavedComposition { version: SavedEnhancement (bits 8, channels 3, digest), parents, recipe_digest (the recipe alone), grid }`. The version is listed in the product index
like any version (product type `enhanced`, format `png`, 8 bits, the satellite, region, time, status and reception of the **red** source) with **no channel**: a composition is three
(the API sends `channel: null`; the filter by channel never lists it under a channel it does not have). The thumbnail, preview and tiles are queued like for any colour version
([Colour images](#colour-images)).

**Gaps of the sources** (ADR-037, task 304). `save` reads the coverage of each source; the missing parts of every source whose coverage is known
(an incomplete source with its gaps known, or a complete pass image that lists the edges of the pass) are brought to the size of the stored version
(each bound scaled so that every output pixel that takes anything from a gap is covered), duplicates dropped, and written in its metadata as
`image.columns`, `image.lines` and `image.missing_areas` (`x0-x1:y0-y1`, at most 960 characters, then `+N-more-areas`); the version is indexed
`incomplete` when any source is (`reason` = `composed from an incomplete source`), whatever the red source is. The coverage of the version is then known
and the viewer, the thumbnail and the partial rendition treat it like any image with known gaps; no pixel is changed (the fill of the sources stays in
the file). Tests (`src/tests/compose.rs`): two pass images with no satellite or region and one reception (channel 1 incomplete with an area inside
and the edge, channel 2 complete with the edge) compose; the version is incomplete with both areas once, its coverage known; the siblings come from the
reception, the incomplete one usable; the operator's resolution finds the three roles and the strict one refuses channel 1; an incomplete image whose
record says nothing, and two receptions with no satellite or region, are refused.

**Parents** (multi-parent derived version). `stored_files.parent_id` holds one parent, so the **red source is the primary parent**: it is `parent_id` of the reference,
`IndexedProduct::parent_id` and `derivedFrom`, the limit of 100 versions (`TooManyVersions`) counts there, and the retention, which removes the derived versions of a file
with the file, removes the composition with its red source. **Every** parent is also recorded in the metadata of the version (`product_metadata`, no schema change; the
decision is below): `enhance.kind` = `composition`, `enhance.parent` / `enhance.parent_checksum` / `enhance.parent_status` (red, as for any version) and, per role,
`enhance.parent.<role>`, `enhance.parent_checksum.<role>`, `enhance.channel.<role>`; then `enhance.recipe_digest`, `enhance.tolerance_seconds` (60), `enhance.grid_width`,
`enhance.grid_height`, `enhance.engine`, the fields every version has (`created`, `width`, `height`, `bit_depth` 8, `channels` 3, `chain_digest` = the digest of the file name) and the
recipe, written one step per field like a chain: `enhance.recipe.name`, `enhance.recipe.description`, `enhance.recipe.<red|green|blue|finish>.step_count` and
`enhance.recipe.<...>.step.<n>` (JSON, with every parameter). There is no `step.<n>`: `describe_enhancement` gives no chain and `describe_composition(id)` gives the parents (role, id, checksum,
channel and whether the parent is still in the index), the recipe rebuilt and checked by `Recipe::from_json` (`None` if a step is damaged: a metadata value is limited to 1 024 characters, so a
step with a longer custom table is stored but not described again; the canonical text in the file is the authority), the digest, the tolerance and the grid. A version found again keeps its record (it is not
written twice). Since task 381 the merge of the recipe is kept in `enhance.recipe.merge` (JSON), so the recipe of a false colour or GeoColor version is described with it, and the credit of a
method in `enhance.credit`. The history gets a `derived_created` entry on **every** parent (`version`, `kind` `composition`, `digest`, `roles`, `recipe`; one entry for a file that feeds two roles) and one on the version (`kind`, `parents`: role and id, `digest`, `recipe`).
*Why metadata and not a table `derived_parents`:* the project's migrations are numbered scripts per backend with released fixtures and version numbers pinned in the tests, and the PostgreSQL and
MariaDB scripts of tasks 235 and 236 would have to repeat the table; the need (list a version under every source, describe its parents) is met by
`swr_storage::files::derived_named_in_metadata`, a query that starts from the derived files (the `(area, path)` index), so its cost follows the number of derived files and
not of products. Consequences, accepted and tested: a source other than the red one lists at most 100 compositions; **removing a source other than the red one leaves the version
whole** (a file of its own with its record; the parent is reported with `available` false, never a broken reference), removing the red source removes it as a dependant.

**Scan lookup.** `scan_siblings(product) -> Vec<Sibling>`: the image **originals** (no derived version) of the same satellite and region (`index::originals_between_blocking`), or,
for a product with no region (a Meteor LRPT pass image), of the same **reception** (`index::originals_of_reception_blocking`, ADR-037), whose scan time is
within `SCAN_TOLERANCE_SECONDS` of the product's, **one per channel**: when several, the usable ones (complete) first, then the closest in time, then the lowest identifier. Ordered by channel (numbers
in numeric order). Each is `{product, offset_ms (signed, from the product's time), usable, coverage_known, reason (Incomplete), anchor}`; an incomplete original is listed with its reason, not as
usable, unless every missing part of it is known (`coverage_known`, then usable; its record is read for that). A
product with no satellite or region has no siblings. `resolve_recipe(&Recipe, anchor) -> [Resolved { role, channel, resolution }]` (strict: complete originals only, the automatic products) and
`resolve_recipe_for_operator` (the composition screen, ADR-037: an incomplete original whose gaps are known is found too) find, for each role, `Found { product, offset_ms }` (the sibling of the recipe's channel),
`Missing` (no original of the channel in the scan) or `Refused(Mismatch)` (it is incomplete, or **the three together** fail the rules: each file is within 60 s of the anchor but the earliest and the latest can be 120 s
apart, so `match_recipe` runs on the three and names the role it refuses: the answer is the one the preview would give).

**Recipe library** (`RecipeLibrary`, `src/recipe_library.rs`), like the colour tables of task 103: one file per recipe in `<data directory>/image-recipes/<id>.json`, at most 64
(`MAX_RECIPES`), a recipe at most 64 KiB of canonical JSON (`MAX_RECIPE_BYTES`), the identifier 1 to 48 lower case letters, digits and single dashes (`is_valid_id`, checked and never repaired
because it becomes a file name). A recipe is read by `Recipe::from_json` against the operations of the build **before** it is stored, and stored in canonical form (every parameter written out).
Writes are one at a time and atomic (a temporary file, synced, renamed); an existing recipe, or the identifier of a built-in example, is **never replaced silently**: `save(id, json, replace)` is
`LibraryError::Exists` unless `replace` is set (and an example never is); the creation time is kept on a replacement. A file that is not a document of version 1 whose identifier is its name and
whose recipe is valid is not listed and not read. `delete` removes the file only: nothing made with the recipe changes, a version carries its own. The built-in examples are
`swr_image_proc::compose::examples()`, marked `example`, labelled "Example, not a calibrated product.".

**Errors.** `CompositionError`: `Mismatch(Mismatch)`, `Shape(role)` (a source is not the same area: the engine refuses to stretch it), `Changed(role)`, `Step { field, message }` (a step of a
chain that the recipe allows but the image cannot take, for example `levels` points that round to the same count at 8 bits: the path in the recipe, `roles.green.chain[0]` or `finish[1]`) and `Enhance(EnhanceError)`
(busy, timed out, stopped, not an image, unavailable, too many versions, not stored). `LibraryError`: `InvalidId`, `Invalid(RecipeError)`, `TooLarge`, `Exists`, `Full`, `NotFound`, `Unavailable`.
API codes: `image.invalid_recipe`, `image.composition_mismatch`, `image.recipe_not_found`, `image.recipe_library_full`, `image.recipe_exists`, `image.recipes_unavailable`.

**Memory and time.** The merge holds three 8-bit planes and the 16-bit-cell result, 9 octets per pixel (265 MB for a 5424 x 5424 full disk), after one 16-bit source at a time; the PNG encoder adds
its row buffers. **Measured** (2026-11-18, Windows 11 x86_64, Intel Core i7-7700K, release build, the ignored test `measure_a_full_disk_composition`: three **synthetic** 5424 x 5424 channels at
10 bits in 16-bit PNGs, a chain on each role and a finish chain; the working set of the process sampled every 20 ms from outside): the preview at 1 024 takes 0.55 s the first time (three decodings and
reductions) and 0.05 s with the sources kept; `compose_save` takes **1.12 s** and writes 5424 x 5424 x 3, 821 036 octets; the working set during the save peaked at **263 MiB** (15 MiB before), the computed
figure. The synthetic images are smooth and their PNGs only 335 KB: the decoding is faster than a real full disk of about 15 MB of PNG each (one real channel is decoded in about 0.3 s, see above), so a real
composition is expected to take about 1 to 3 s longer; **not measured with real channels**, nor on Linux, a Raspberry Pi 3, 4 or 5 or an SD card.

### Two-dimensional tables (task 105)

`table2d` (`swr_image::table2d`): the import and the library of the two-dimensional false colour tables. A **table** is a PNG of
256 x 256 pixels, 8-bit RGB or RGBA (alpha dropped as Goestools drops it), not larger than 512 KiB; a **curve** (the `remap.ch02`)
is a PNG of 256 x 1 (or 1 x 256), 8-bit grayscale (`parse_table`, `parse_curve`; refusals `Unreadable`, `TooLarge`, `WrongSize`,
`WrongFormat`). The library keeps the **decoded octets** (`<id>.rgb`, `<id>.curve`, `<id>.title`) in `<data>/image-tables-2d/`,
written to a temporary name and renamed, at most 16 tables, an identifier of lower case letters, digits and single dashes, the
built-in identifiers (`wxstar`, `wxstar-sat20`, `usradioguy`, `split-window`, `usradioguy-night`, `usradioguy-natural`, `usradioguy-day-night`, `himawari9`, `himawari9-night`) never taken, replacing only when asked, a file of
the wrong size neither listed nor read. `ImageIndex::set_table_directory` tells the worker where the library is (the API calls it
before every composition); a composition looks a recipe's `merge.table` and `merge.curve` up in the built-in tables first, then
in the library, and a name nobody has is the `Step` refusal at `merge.table`. The full-size and the reduced source of every role now
carry the **scale of the counts** (task 244), which the `stretch` operation reads. A lookup recipe reads only its red and green
sources (the blue source of a lookup repeats green and is never decoded); the version records the three parents as before, green
and blue being the same product.

## Composites (task 247)

`enhance/composite.rs` is the Image Manager's side of `swr_image_proc::composite` ([Composites](swr-image-proc.md#composites-task-247)): two colour renditions of one
scan are combined by a recipe, previewed or stored as a **derived version linked to every source it was made from**. It is built like the RGB composition above
and shares its worker, its preview cache and its storing code.

- **Sources.** `CompositeSources` is one product per slot of the recipe, in the order of `CompositeRecipe::slots()`. `ImageIndex::resolve_composite(recipe, anchor)` finds,
  for each slot, the original of the right channel in the scan of the anchor (`scan_siblings`, one per channel, the usable first, then the closest in time) as
  `Found`, `Missing` or, when all are found but do not belong together or one is incomplete, with the `SlotMismatch` that refuses it. `check` matches the sources again at
  preview and save (`MixError::Mismatch` with the slot and the reason).
- **Preview and save.** Through the same bounded low-priority worker as every enhancement (`EnhanceError::Busy` when its queue is full). The preview reduces every source
  to the side asked **before** its steps (the reduced sources of the last preview are kept for two minutes, up to five of them, so editing a mode costs no decoding); the save
  works on the full images, one source decoded at a time, and checks the bytes of each against the checksum that was matched (`MixError::Changed(slot)`). The composition
  renditions run through the engine of task 104 (`compose_with_tables`, so the imported 2-D tables are found), the channel renditions through their chain; a step that cannot
  be applied is `MixError::Step` with its place in the recipe (`top.chain[0]`, `base.composition.finish[1]`, `mode.key`).
- **Sun elevation.** For a `dayNight` recipe the elevation grid is built from the navigation of the **first source** (`Navigation::from_record`) at its **scan start time**
  (`product_time`), scaled to the size of the picture (the preview is a reduction of the full image). An image that is not georeferenced is refused
  (`MixError::NotGeoreferenced(reason)`). **Limit:** the scan of a full disk takes about ten minutes, so near the terminator of the lower part of the disk the true
  elevation of a pixel differs from the one at the start by up to about two degrees; the twilight band (default 8 degrees) is meant to absorb it, and no per-line time is
  used because the record carries only the start time.
- **Stored version.** The file is named `<stem of the first source>_mix-<digest>.png`; the digest covers the canonical recipe **and** the id and checksum of every source, so
  the same recipe on the same files is the same version (`created` false) and a different opacity or file is another one. The recipe is also a `SWR-Recipe` text chunk of the PNG. It
  is listed in the index beside its first source as an *Enhanced* 8-bit image with no channel of its own (it is several). `stored_files.parent_id` holds the first source (the
  primary parent: retention removes the version with it and the limit of 100 versions counts it there); **every** source is recorded in the metadata (`enhance.kind` =
  `composite`, `enhance.parent.<slot>`, `enhance.parent_checksum.<slot>`, `enhance.channel.<slot>`, `PARENT_FIELDS`), so each source lists the version among its enhancements. The
  recipe is written as `enhance.recipe.{name,description,mode,base,top}` (a long value is split into `.chunks` and `.chunk.N` fields: a field holds at most 1 024 characters), and
  `describe_composite` rebuilds it, with whether each parent is still in the index. No schema change; the history of every distinct parent and of the version gets a
  `derived_created` entry naming the slots.
- **Errors.** `MixError`: `Mismatch(SlotMismatch)`, `Shape`, `Changed(slot)`, `Step {field, message}`, `NotGeoreferenced(reason)`, `Enhance(EnhanceError)`.

Tests (`tests/composite.rs`, 12 integration tests through the real store, database, index and worker): a blend stored once with every parent, the originals byte for byte, the file name, the
listing in the index and under each source (the top one included), the metadata and the recipe read back, the same recipe stored once and another opacity as another version; the preview
equal to the stored version for an unreduced image; the layer changing part of the picture; the day/night merge taking the day rendition on the lit side and the night one on the dark side from
a navigation record (the lit pixels west of the dark ones at 22:13 UTC for a sub-satellite longitude of -75); no navigation refused; time apart, another satellite and an incomplete original
refused with the slot; another size and a layer on alpha with an opaque top refused; a stale checksum and missing sources; the resolution of the slots; the real scan below.
Real data: the ignored test `measure_the_composites_on_a_real_scan` on the GOES-19 full disk of 2026-11-14 17:00:20 UTC, channels 2 and 13 (complete; channel 14 of that scan is
incomplete and the capture has no channel 15 of it, so the blend uses channel 13 as its infrared): preview at 1 024 px 0.77 s, 0.74 s and 0.80 s; stored version 5.8 s, 5.0 s and
5.9 s (release build, Windows x86_64; 5 424 x 5 424, 42 to 47 MB of PNG, dominated by the encoding); the pictures were looked at: the layer shows the cold tops in colour over the
false colour, and the day/night merge shows the false colour everywhere except the northern polar rim, where the sun is below the horizon (northern winter), with a smooth twilight.

## Editing a derived version from its recipe (task 273)

Every derived version made by the enhancement framework has its **recipe** in the processing history (task 106): the process (`chain`,
`composition` or `composite`), every parameter, the source of each role or slot and, for a version of several sources, the chain applied after
the combination under `post` (task 249). The interface reads it (`GET /api/v1/products/{original}/processing/{version}`) to prefill the Image
Enhancement screen; no schema change and no re-indexing. A version stored before task 106 has no record and is not edited.

So that what the operator adds to a composition or a composite can be stored like a rule's finish, the screens' preview and save take that
chain too: `compose_preview_with` / `compose_save_with` and `composite_preview_with` / `composite_save_with` with an `Output { post, rule: None }`.
`post_chain(value)` reads it: `[]` is no chain, and only [`POST_OPERATIONS`] (`overlay`, `annotate`) are accepted (`PostError::NotAllowed { step }`,
`PostError::Chain`). `Output::finish_within(shared, picture, sources, full)` is the finish of a picture that may be a **reduction** of a result of
`full` pixels: the georeference is the navigation of the first source of `full` pixels, attached only when the picture has the size `full`
reduces to (`reduction_of`, the arithmetic of `Image::reduced`), so the overlay of a reduced preview lands where it does on the stored version; the
save passes the size of the result, as before. The same recipe, sources and `post` are the same version (`created` false): the recipe read back
from the record stores nothing new, and a grid added to it is a new version beside the first.

Tests (`tests/edit_recipe.rs`): a false colour with borders after the combination previewed (another picture than without), stored (another
version than without), recorded with `post` and its three parents by role, read back and saved again as the same version, and with the grid added
as a new one; a composite recording `post`; `post_chain` refusing any other operation with its step; `reduction_of` equal to `Image::reduced`.

## Map layers (task 246)

The Image Manager attaches the **native navigation** (task 245) to an original it decodes for an enhancement as its georeference (`enhance::georeference_of`, only when the record's navigation is that of an image of
the decoded size), so the `overlay` operation of a chain finds the lines of the map in the pixels of the image; a crop, a rotation or a flip drops it. For the viewer, `ImageIndex::overlay(product, layers, grid_step)` (`overlay.rs`)
projects the layers through `swr_image_proc::map::projected` (cached per navigation), simplifies them to within 0.3 pixels and cuts them to the image plus 16 pixels (a region image does not carry the lines of the whole disk), and
answers `OverlayLookup::Ready(OverlayGeometry)`, `NotGeoreferenced(reason)` (no record, no navigation, or a derived version that inherits none) or
`NotAnImage`. Since task 292 a derived version is projected with the navigation it inherits ([below](#map-layers-and-values-of-a-derived-version-task-292)): `OverlayGeometry::navigation_from` names the source, the width and height
are those of the version, and when the version is larger than its grid (a legend band) the lines are cut at the edge of the grid with no margin. The credit of the data (`MAP_CREDIT`) travels with the answer. Nothing is stored and the image is never touched.

Tests (`tests/overlay.rs`): the borders layer within 1.5 pixels of the four coastline landmarks read on the real full disk (limit 3) and the lake shore; every point on the disk; simplified lines inside the image and a graticule with more lines for a finer step;
the layers of an original, a derived version and an image without navigation, and a text; the overlay previewed and stored as a version (white lines never darken, the same chain again is the same version, the original byte for byte), refused without navigation and after a crop.
The ignored test `measure_the_overlay_on_the_real_full_disk` measures the real full disk (set `SWR_OVERLAY_DIR`).

## Map layers and values of a derived version (task 292)

`src/inherited.rs`. A derived version has no record, so no navigation and no calibration of its own; it shares the scan of its sources. `ImageIndex::inherited(product)`
reads its processing record (task 106) and answers `InheritedLookup::Ready(Inherited)` or `Unavailable(reason)`:

- **Recipe.** No record is `NO_RECIPE` (a version made before task 106). A step `crop`, `rotate` or `flip` (`MOVING_STEPS`) anywhere in the chain or the recipe (role chains,
  `finish`, `post`) is `MOVED`: its pixels are no longer those of the scan. A step is an object with an `id` and `parameters` (or only `id` and `version`); the identifier of
  a recipe is not one.
- **Sources.** The parents of the record still in the index, once each, in the order of the recipe (`SOURCES_GONE` when none is). The **grid** is the size of the source with the
  most pixels, the first on a tie (the rule of `compose::align`; a chain has one source). The version must have the grid's size, or with an `annotate` step a band below
  or to the right (`SIZE_MISMATCH` otherwise); the pixels of the scan are the top left grid (`Inherited::in_grid`).
- **Navigation.** A georeferenced source of the grid's size first (the one the `overlay` step of a recipe uses), else the first georeferenced one, scaled to the grid
  (`Navigation::scaled_to`); `NO_NAVIGATION` when none is.
- **Values.** The first source of 8 bits whose calibration is a **brightness temperature** (the infrared), else the first calibrated one (`NO_VALUES`). `inherited_pixel(inherited, x, y)`
  reads the count of the source pixel whose area holds the centre of the version pixel, `source_index(i, g, s) = min(floor((2i + 1) * s / (2g)), s - 1)`, through
  `pixel` (the originals cache): a transmitted count of that place, never the bilinear value the alignment blended for the colour (an interpolated count is not a
  measurement). `None` outside the grid or without a source of values.

Nothing is stored and nothing is re-indexed: every request reads the record, the index rows and the records of the sources. A version of a version is not followed (the
parent of a chain version is an original; a composition refuses derived sources). The `overlay` and `pixel` of the API and the metadata use it ([swr-api.md](swr-api.md#endpoint-reference)).

Tests: `src/inherited.rs` (the source pixel at the same, half and a quarter of the size and one pixel larger; the steps of a chain and of a recipe) and `src/tests/inherited.rs`
through the real store, database, index and worker: an inverted channel inherits the navigation (the same latitude and longitude at test pixels), the counts and the
layers of its source, named; a false colour of a 120-pixel visible and a 60-pixel calibrated infrared takes the visible's navigation and reads the infrared count at
`floor((2X + 1) / 4)` (five test pixels, the corners included), with the version and the infrared kept decoded together; with the visible not navigated, the infrared's
navigation scaled (equal to the source at `(X + 1/2) / 2 - 1/2` to 10⁻⁹°) and its layers; refusals: an original, a crop (also in the overlay), no record, another size, and with the
infrared removed from the index no navigation and no values for the false colour and no source for the chain version. `navigation.rs` tests `scaled_to`.

## Legend and caption (task 248)

The Image Manager attaches the **caption facts** of the product to the original it decodes (`enhance::caption_facts`: satellite, product type,
channel and region from the index row, and the time in UTC to the minute as `YYYY-MM-DD HH:MM UTC`), so the `annotate` step of a chain
finds them. The **recipe** and the **station name** are not known to the index: those fields are empty (the configuration has no station
name today, and a recipe is not passed through yet); a template that uses them simply shows nothing there.
`ImageIndex::enhance_legend(product, chain)` runs the chain **without its `annotate` steps** on a 256-pixel reduction of the original and
returns a `LegendView` (`legend: Option<Legend>`, `facts: Option<Facts>`): what the colours of the picture of the chain mean, for the
overlay of the viewer; `None` when the chain makes no gradient or colour map picture. Nothing is stored. The download with the legend is not
a separate store: the chain with `annotate` appended is saved with `enhance_save` like any other chain (the same chain is the same version).

Tests (`tests/annotate.rs`): the legend of a channel 13 chain through the real store (unit `K`, the 238 K hard step as a tick, the facts of
the product, no legend for a grayscale chain) and a chain with `annotate` stored with the band below the image.

## Processing history (task 106)

`src/processing.rs`; storage in [swr-storage.md](swr-storage.md#processing-history). The enhancement framework writes **one record for every derived version it saves** (`enhance_save`,
`compose_save` and `composite_save`), after the file and its metadata are stored and on every call, so a version found again whose record is missing gets one; a failure to write it is
`EnhanceError::NotStored`. A chain record holds the steps as the chain JSON (`id`, `version`, every parameter), a composition or composite record its recipe and **all** of its parents with the
role or slot (one entry for each role, so a file that feeds two roles appears twice); the software version is the version of the crate. This table is separate from the lossy, bounded `derived_created` entries of the
product history ([Metadata and history](#metadata-and-history)), which remain.

- `ImageIndex::processing_history(id)`: the records of the versions made from an original, oldest first, each parent with whether it is still in the index (`ProcessingEntry`). `processing_of(id)`: one record.
- `ImageIndex::processing_reapply(version, product)`: reads the chain of `version` **against the operations of this build** (`enhancement_chain`) and saves it on `product` as a new version with the usual
  `enhance_save`. `ReapplyError::NoRecord` (no record), `NotAChain` (a recipe version: it is applied again through the compositions), `Unavailable(ChainError)` (an operation or version this build no longer has,
  with its step, or a parameter that no longer holds) and `Enhance(..)`. Nothing is stored on a refusal.
- `ImageIndex::processing_delete(id)`: [`delete_derived_blocking`](swr-storage.md#processing-history) and, when a version was deleted, a `derived_deleted` entry (`version`) in the history of each of its originals.
  The originals are never touched; an original is `DeleteError::NotDerived`.

Error codes added: `image.not_a_chain`, `image.not_a_derived_version`, `image.version_in_use`. Tests (`tests/processing.rs`, `tests/compose.rs`): a chain save records the steps with their versions, the
parent, the time and the software version (the same chain once, another chain another entry); a composition is in the history of each of its three originals with its roles and recipe and cannot be applied as a chain; a
chain is applied again to another original (a new version with the same chain), refused with its step when an operation version is gone (a record written by an older release) and with no record; a deleted version
removes its file and rows and leaves both originals byte for byte as they were.

## Automatic enhanced products (task 249)

`auto_products` and `rules` ([ADR-027](../architecture/decisions/ADR-027-automatic-derived-products.md)): the station makes coloured
products by itself as images arrive, from **rules**, the way Goestools' `goesproc` does. Task 252 started it as an easy mode with two
switches (`auto_colour`); task 249 replaced that runner with the rules, and the switches became the defaults of the rules (see
[swr-config.md](swr-config.md#automatic-enhanced-products)).

**Rules** (`swr_image::rules`). A rule arrives as the JSON the configuration writes; `Rule::from_value(id, &value)` reads it and
`Rule::prepare()` checks it against the operations and the built-in recipes of the build, giving a `Prepared` rule or a `RuleError` that
names the member at fault (`recipe.steps` with `step 2: unknown operation`, `recipe.example` with `unknown recipe`). The work of a rule is:

- `Work::Chain`: an operation chain on one product (a gradient, a colour map, any steps), with the **finish** of the rule appended: the
  `overlay` step (borders, states, grid, colour) and the `annotate` step (legend and caption band) when the rule asks for them.
- `Work::Composition`: a built-in composition of task 104/105 by identifier (`false-colour-fc`), and `Work::Composite`: a built-in composite
  of task 247 (`fc-ir-cold-tops-blend`); their finish is a chain applied **after** the combination (`enhance::Output::post`), with the
  georeference of the source whose navigation describes an image of the result's size and the caption facts of the first source.

`Rule::selects(attributes, channels)`: the satellite and the region among those listed (an empty list selects any value; compared without
regard to case); for a chain rule the channel (`same_channel`: `07` is `7`) and the Level 2+ product code (`image.product` of the record,
`ImageIndex::product_code`) too; a rule of several channels is triggered by an original of one of its channels.

**Runner** (`swr_image::auto_products::AutoProducts`), started by the composition root over an `ImageIndex`
(`AutoProducts::start(&index, settings, &threads)`), one low-priority thread (`swr-image-rules`), a bounded subscription to the index events
(64) and a `ProductSettingsSource` (`{enabled, rules}`) it calls at each event, so a change of the configuration applies to the next image.

- **Trigger.** `IndexEvent::Indexed` and `IndexEvent::Updated` of a **complete original image** (no parent, product type not `enhanced`,
  status `complete`, media `image`). The master switch off returns before the index is read. Each enabled rule is prepared again only when
  it changed; a rule that cannot run is reported once per version of it (`ProductEvent::Invalid`, `RuleStatus::last_error`), never run.
- **A chain rule** is stored with `ImageIndex::enhance_save_as(product, chain, Some(&tag))`.
- **A rule of several channels** resolves the scan (`resolve_recipe` / `resolve_composite`, the rules of task 104, tolerance 60 s). A channel
  missing or incomplete puts the scan in a **waiting table** (at most `MAX_WAITING` = 32 scans, one entry per rule, satellite, region and scan
  within the tolerance, each with the wait of its rule, 1 to 60 minutes); the arrival or completion of the channel is another event. A scan
  whose deadline passes is **given up** (`ProductEvent::GivenUp` names the rule, the channel and the wait). Another satellite or a scan too far
  apart is `NotCombined`, never stored; the neighbouring scan below is the exception a rule asks for. With every source found, `compose_save_with` / `composite_save_with` store it with the finish and the
  tag.
- **The neighbouring scan** (task 446, `Rule::neighbour`, `neighbourMinutes` of a composition; the built-in `usrg-geocolor` has 10). When the wait of a scan
  ends without the channel, `ImageIndex::resolve_neighbours` takes the red source of the scan (or the closest one) and, for each other role, the
  complete original closest in time to it, up to the minutes of the rule and the 60 s of one scan more (the clocks of two disks are not exactly 10 minutes apart). The exact scan is
  always preferred: it is made at once, a red source that has a version or still waits is left alone, and an exact channel that arrives later **replaces** the
  version. So there is one picture per red source, with its time; `enhance.scan_time.<role>` and `enhance.tolerance_seconds` record the difference. Nothing found: given
  up as before. A back-fill and the preview of the rule do the same without the wait.
- **USRG GeoColor and GeoFusion** (task 381, the four `usrg-*` rules) are compositions like any other here: the sources carry the georeference of their
  own record and the engine gets the time of the red source, so a relayed satellite uses its own view. An image without navigation is a `Failed` with that reason. Tests: both products once per scan with their links and credit, a missing channel, no navigation, GOES-18 and a synthetic Himawari-9 with the land of their own view; `measure_geocolor_on_a_full_disk` (ignored) gives the time and the memory.
- **Idempotent; a changed rule replaces.** The same rule on the same sources is the same file (its name is a digest of the work, the finish
  and the sources): `AlreadyStored` (counter `skipped`). When a rule stores a **new** version, the versions it made before from the same
  primary source (`ImageIndex::rule_versions`, `swr_storage::index::rule_versions_blocking`) are deleted with their file and rows
  (`processing_delete`; `RuleStatus::replaced`, `ProductEvent::Replaced`).
- **Labelled.** The index row of an output has product type `enhanced` and `rule` = the identifier of the rule; its metadata has
  `enhance.rule`, `enhance.rule_kind` (`enhanced`, `false-colour`, `composite`) and, for a version of several sources, `enhance.post` (the
  finish chain); the processing history records the chain with its finish, or the recipe with the finish under `post`.
- **Back-fill.** `backfill_count(rule, from, to)` counts the originals of `[from, to]` (at most `MAX_BACKFILL_RANGE` = 31 days, walked in
  pages of 100, at most `MAX_BACKFILL_SCAN` = 20 000 originals: `truncated` beyond) the rule selects, each scan once for a rule of several
  channels (only the originals of its first channel). `start_backfill` starts one (refused while one runs, for an unknown rule, a rule that
  cannot run or a bad range), whether the rule is enabled or not and whatever the master switch says; the thread does one original
  between two looks at the live events and does not wait for a missing channel (the scan is skipped). `cancel_backfill` stops it after the
  original it works on. `backfill()` gives the state (`total`, `processed`, `made`, `skipped`, `failed`, `running`, `cancelled`);
  `ProductEvent::BackfillEnded` reports the end. It never starts by itself.
- **Bounded, never in the way.** The jobs go through the shared enhancement queue of task 096 (8 jobs). A full queue returns
  `EnhanceError::Busy` at once: the job is **dropped and counted** (`dropped`; also counted: an event the subscription lost, and a scan
  that finds the waiting table full; ADR-027 amendment of task 432 records the measured memory of the table at 16, 24 and 32 entries and why it is 32; `measure_the_waiting_table` (ignored) repeats it). Nothing on the reception path calls the runner.
- **Counters and log.** `status()` (`waiting`, `done`, `skipped`, `given_up`, `failed`, `dropped`) is published by the composition root as
  the monitor measurements `images.colour.*` (the names of task 252 are kept; `app::images::ColourSource`); `rule_status()` gives per rule
  `done`, `skipped`, `failed`, `given_up`, `replaced`, `last_error`, `last_made`. The events are logged in the `Image` category.
- **Overlay on colour (swr-image-proc).** Since task 249 the `overlay` operation accepts a colour image (`ChannelRule::Any`; white, black
  and gray are 255, 0 and 128 in each channel, the alpha of an RGBA image made opaque under the line) and the colour operations
  (`gradient`, `colormap`) keep the georeference of their source, so a chain can draw the borders after a gradient.
- **File format.** PNG (the decision of task 252 stands: the thumbnail, preview and tile paths decode PNG only and a JPEG decoder is a new
  dependency); the gallery and the viewer serve a JPEG preview. The `jpg` output format and its quality are therefore not rule options.
- **Measured** (Windows x86_64, Intel Core i7-7700K, release build, the ignored acceptance test
  `ext_the_default_rules_make_their_products_from_the_capture` over the 40-minute capture `goes19-hrit-vcdu-long`): the 30 images of the
  capture gave **22 outputs**, all with borders, none failed, the originals unchanged: the enhanced infrared images of every channel 07, 08,
  09, 13, 14 and 15 received complete (5, 2, 2, 6, 1, 1) and the false colour of the five scans with both channels (FD, two M1, two M2);
  the GOES-18 full disk relayed with channel 13 only was given up after the wait. One run of each default rule on the real GOES-19 full
  disk (5424 x 5424, decoding, chain or composition, borders, encoding): ch07 **4.4 s**, ch08 **2.7 s**, ch09 **2.7 s**, ch13 **3.9 s**,
  ch14 **4.1 s**, ch15 **3.9 s**, false colour **4.9 s**; the whole test process (which also decoded the capture and made the thumbnails
  and renditions) peaked at **616 MiB** working set. The capture has no Level 2+ product: the Level 2+ rules are covered by the tests with
  synthetic records only. **Not measured** on a Raspberry Pi or Linux; the master switch is off by default on every profile.

**Animation of a rule (task 392).** Before this task the only producer of an `animation` product was the export a person starts (task 222,
`POST /api/v1/animations/exports`); no rule made one. A rule with `animationFrames` of 2 or more (`Rule::animation`; on in every built-in rule since task 400, 24 frames of 500 ms, off when a saved rule has no key) makes,
in `Runner::made` after each new output, the animated GIF of the newest N outputs of that output's line (satellite, region, channel) through
`ImageIndex::animation_submit` with `Request::automatic = true`: the bounded export queue of task 222 (a full queue skips it, nothing waits),
at most once per line every `ANIMATION_INTERVAL` (15 minutes, in memory), 768 pixels at most (the preview side when smaller), `1000 / frameMs`
frames per second, the size limit of the export (`images.animationMaxExportMib`). Only an automatic request lists the product **under the rule**
(`IndexEntry::rule`, product type `animation`): an export a person asked for keeps no rule, which is how the public gallery tells them apart
([ADR-036](../architecture/decisions/ADR-036-public-gallery-anonymous-access.md)). When a new one is asked for, the older animations of the
line but the newest are deleted (`processing_delete`). The frames come from `swr_storage::index::series_blocking`. Tests in
`src/tests/auto_products.rs` (made once from synthetic outputs, listed under the rule, off by default).

**On by default (task 400).** The built-in rules carry `animationFrames` 24 and `animationFrameMs` 500 (`swr-config`). The bounds are those above and
unchanged: at most one animation per line every 15 minutes, 768 px at most, the bounded export queue (`MAX_QUEUED` waiting, one more is refused
with `SubmitError::Busy` and the animation is skipped without being recorded, so a later output asks again), one low-priority thread, reception never
waits. Tests in `src/tests/auto_products.rs`: a default rule makes its GIF once inside the interval and within 768 px; with the encoder held and the
queue full the animation is skipped, the outputs go on being made and nothing waits; under a watermark scope that covers the gallery the animation a default
rule makes has its marked copy (`marked-<hash>.gif`, the original stays unmarked).

**Cost of the default animation (task 400, measured).** `measure_the_default_animation_under_a_busy_receiver` (`src/tests/animation.rs`, `--release`,
`--ignored`) builds 24 colour frames of 1024 x 768 with their previews and encodes the GIF at 768 px, 2 frames a second, without a watermark, three times
per load level, while *busy threads* (a complex multiply-accumulate filter, normal priority) stand in for the receiver; it prints the encode time and how
much the busy threads' throughput fell while the encode ran. Source frames of a real full disk are larger, but the encode reads the preview renditions
(2048 px at most), so only their decoding is larger.

| Machine | Busy threads | Encode (mean of 3) | Busy throughput during the encode | Peak memory |
|---|---|---|---|---|
| PC, 8 logical cores (Windows) | 0 / 7 / 8 | 0.50 s / 1.33 s / 1.36 s | 1.00 / 0.93 / 0.95 | not read on Windows |
| Raspberry Pi 3 B+ (4 cores, `pi-station-4`, a flight tracker using about a third of a core) | 0 | 2.92 s | 1.00 | 29 MiB |
| | 1 | 3.39 s | 0.99 | 28 MiB |
| | 2 | 3.52 s | 0.98 | 28 MiB |
| | 3 | 3.9 s, 4.9 s, 4.7 s (three series) | 0.82, 0.93, 0.93 | 28 to 30 MiB |
| | 4 | 12.1 s mean (5.5, 11.4, 19.3 s: held back) | 0.94 | 30 MiB |

The budget of task 389 (encode under 120 s on the Pi 3, reception not
slowed) holds on these figures: the worst case measured is 19 s with every core busy, and a receiver on one or two cores is slowed by 1 to 2 % (inside the noise of
the runs). The 0.82 of one series with three busy threads was not reproduced in the two repeats (0.93 both). What these figures are **not**: a real reception (the
board has no antenna; the receiver is stood in for by arithmetic, not by the decoder), the Pi 4 and the 5 000-file and watermark parts, which stay in task 389.

Tests: `src/rules.rs` (a chain rule with its finish in one chain; the false colour needs channels 2 and 13 with its finish apart; an unknown
operation, recipe or parameter refused with its member; the selection lists; every default rule of the configuration prepares) and
`src/tests/auto_products.rs` through the real store, database, index and workers (the false colour in either order, linked to its three
parents, labelled with its rule; a repeated event already stored; an incomplete original then completed; another region or a scan 120 s
apart not combined; the neighbouring disk 604 s apart, the exact one preferred, the late one replacing, 20 minutes, a channel that never came and a rule without the setting; a scan given up with the reason; a region, a rule or the master switch off; disabling a rule stops its outputs; the
infrared gradient stored and failing without a calibration; a Level 2+ rule by its product code; a changed rule replaces its output; a
rule that cannot run reported once; a back-fill counted, run and refused; each rule a product line of its own in the latest images, the
series, the list filter and the facet; the borders burned into a chain and a composition output; a full queue dropping the job).

## Thumbnails

Task 089. `thumbnail::make(png, size)` decodes a non-interlaced grayscale PNG (1, 2, 4, 8 or 16 bits, with or without alpha) or, since task 251, an 8-bit
RGB or RGBA PNG, and reduces it with a box filter to at most `size` pixels on the longer side, never enlarging; the result is an 8-bit grayscale PNG, or an 8-bit RGB PNG
for a colour image (RGBA when the image has an alpha channel or lines are missing; see [Colour images](#colour-images)). It is written from the PNG
specification over the `miniz_oxide` DEFLATE the workspace already uses (task 084): no image library was added. The values are scaled by the
significant bits (`sBIT`, else the bit depth), so a 10-bit image in a 16-bit PNG fills the range. A palette, interlaced or 16-bit colour PNG is first written as a plain 8-bit PNG in memory (`normalize::png_to_octets`: the palette expanded, RGBA with a `tRNS` chunk, the Adam7 passes put back in place, 16-bit samples cut to their high octet; a `tRNS` colour key of a gray or RGB image is not applied), and only if that fails is it The previews, tiles and display renditions read the same sources through `normalize::readable` (a GIF with no transparent pixel becomes an RGB picture, so its preview is a JPEG).
`Unsupported` or `Corrupt` (reason text `the PNG is not a non-interlaced grayscale, 8-bit RGB or 8-bit RGBA image`). A **GIF** original (the NWS and EMWIN graphics) is read by `gif_source`: its first frame is laid on the canvas and written as an RGBA PNG in memory, which is then reduced like any colour PNG; a **JPEG** original (EMWIN) is decoded by `normalize::jpeg_to_png` with `zune-jpeg`, already a dependency (grayscale or RGB; CMYK is `Corrupt`). A damaged one `Corrupt`, one over 128 MiB decompressed (or 65 536 pixels on a side) `TooLarge`: never a wrong picture. Rows are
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
Both are JPEG files (PNG files for a colour image with an alpha channel, see [Colour images](#colour-images)) in the regenerable cache, made from the original, which is only read; deleting `cache/` loses
nothing. A rendition that does not exist yet is never answered with an invented picture: the lookup says `Pending`
(queued), `Unavailable` (with a stable reason) or `NotAnImage`.

| Kind | When | File (under `<data>/cache/renditions/<2 characters of the id>/<id>/`) |
|---|---|---|
| Preview | Queued right after the thumbnail, for every image product | `preview-<previewMaxSide>-q<jpegQuality>.jpg` |
| Card picture | Written with the preview from the same pixels; for an older image on the first request (the preview answers meanwhile) | `preview-768-q70.jpg`: 768 pixels on the longer side, for a card on a phone |
| Tiles | On the first request of the manifest or of any tile; only for an image whose longest side is larger than `images.previewMaxSide` | `tiles/<z>/<x>_<y>.jpg`, then `tiles/manifest.json` |

**Pixel pipeline.** `decode` reads the original with the PNG reader of the thumbnails (non-interlaced grayscale, 1 to 16
bits, and, since task 251, non-interlaced 8-bit RGB and RGBA; a palette, interlaced or 16-bit colour PNG and the GIF and JPEG graphics of EMWIN are
`Unsupported`, so those products have no rendition) and bounds the dimensions before allocating (the bounds of [Thumbnails](#thumbnails)). `display` maps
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
`{format, width, height, tileSize, levels, encoding: "jpeg", quality, sourceChecksum}` (`encoding` is `"png"` for the pyramid of a colour image with an alpha channel); a pyramid whose manifest names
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

## Marked files (task 394)

`src/watermark/` ([ADR-043](../architecture/decisions/ADR-043-watermark.md)). A **marked file** is a copy of an image with the watermark, in the
rendition directory of its product: `marked-<hash>.<png|jpg|webp|gif|mp4>`. The animations call it since task 395 ([below](#marked-animations-task-395)); the editor and the
serving rule are tasks 396 and 397.

- `Mark::new(settings, station, logos)` prepares `images.watermark` once for any number of images; `hash()`, `facts(entry)`, and `overlay(facts,
  width, height)` for the frames of an animation or a preview. A missing logo is an error, not a mark without it.
- `ImageIndex::marked_file(product, mark) -> Option<PathBuf>` is the one question of serving code: the file of the current mark, or nothing.
- `ImageIndex::mark_product(product, mark, jpeg_quality)` (`apply_watermark` for a file) decodes the original, only reading it, draws and writes the
  copy whole or not at all, then deletes the copies of other marks. It does nothing when the file exists. If the original was replaced
  meanwhile, the copy is deleted and `MarkError::Changed` returned. It is heavy: for a low-priority thread, never a request.
- The format is that of the source; a still GIF becomes PNG and an animated one is refused. The missing lines of an incomplete image
  are transparent, in an 8-bit RGBA copy (PNG when the source is a JPEG).
- `store_logo(directory, bytes)` imports a logo into `<data>/watermark/` (`LOGO_DIRECTORY`): PNG, JPEG or still WebP, at most 2 MiB and 2048 pixels a side,
  decoded, written again as an RGBA PNG and named after its content.

- `render_preview(mark, shape, long_side)` (`preview.rs`, task 396) draws a procedural sample (`SampleShape::Disc|Wide|Standard`, 160 to
  1280 px) through the same `Mark::overlay` and returns a PNG with the bounds of the mark; the facts are made up ("sample"). `prune_logos(directory,
  keep)` deletes the oldest logos beyond `MAX_STORED_LOGOS` (16), never one in `keep`.

Tests: `src/watermark/tests.rs`, `src/tests/watermark.rs`. The serving rules, the views and the marking thread are in [Marked views and the marking thread](#marked-views-and-the-marking-thread-task-397); the cost on a full disk is measured there.

## Marked animations (task 395)

`animation/marked.rs` and `animation/remark.rs` ([ADR-043](../architecture/decisions/ADR-043-watermark.md#animations-task-395) has the decisions).

- **The second output of a job.** `animation::Settings.watermark` is `Watermarking::{Off, On(Arc<Mark>), Unavailable(reason)}`, read at each job
  (`app` builds it from `images.watermark`: every scope but `off` covers animations, the mark is kept until the settings change, and a mark
  that cannot be made is `Unavailable` and tried again at the next job). With `On`, `make_file` runs a second time over the same
  frames wrapped in `MarkedFrames`, which draws the `Overlay` (rendered once for the plan size) on each frame; the palette of a GIF counts the
  mark rectangle once more through `Frames::mark_bounds`. The partial file of the copy waits beside the original's; when the original is stored
  the copy is moved to `marked_path(cache, id, hash, "gif"|"mp4")` (the product id is known only then) and the copies of other marks are deleted.
  Contact sheets are marked from their canvas (PNG or JPEG).
- **`JobView.marked`** is `NotAsked`, `Encoding` (second stage: `frames_done` restarts at 0), `Made` or `Failed(reason)`; `swr-api` tells it as `marked` and
  `markedError`. A cancel while `Encoding` cancels the job and stores nothing; a failed copy (size limit, encoder, logo) leaves the original stored.
- **Marking an exported file:** `ImageIndex::mark_animation(product, mark, cancel)` decodes a GIF (disposal and sub-rectangles composed on the canvas,
  each delay kept, a new palette from the marked frames) or an MP4 (through `ffmpeg`: a second lossy generation, impossible without the program) and
  writes the copy whole or not at all; it returns the existing copy when there is one. It refuses what it cannot decode with
  `MarkError::CannotBeMarked(reason)`: such a file is not publishable under a public scope. Prefer regenerating from the series. It is for the
  back-fill of task 397.
- **Cost** (24 colour frames of 1024 x 768 from previews, release build, one job at a time; the copy is the second stage of the same job):

  | Machine | Output | One output | Two outputs | The copy adds |
  |---|---|---|---|---|
  | PC (Intel Core i7-7700) | GIF 768 px | 0.50 s | 1.00 s | 0.50 s (21 ms a frame) |
  | PC | GIF 512 px | 0.37 s | 0.75 s | 0.37 s |
  | PC | MP4 768 px (`ffmpeg` 9.1) | 0.61 s | 1.15 s | 0.54 s (22 ms a frame) |
  | PC | MP4 512 px | 0.41 s | 0.82 s | 0.42 s |
  | Raspberry Pi 3 (`pi-station-4`, Debian 13, `ffmpeg` 7.1) | GIF 768 px | 3.26 s | 6.58 s | 3.33 s (139 ms a frame) |
  | Pi 3 | GIF 512 px | 2.54 s | 5.11 s | 2.57 s |
  | Pi 3 | MP4 768 px | 7.30 s | 14.01 s | 6.71 s (280 ms a frame) |
  | Pi 3 | MP4 512 px | 4.69 s | 9.41 s | 4.72 s |

  Mean of three jobs each, previews already made. On the Pi 3 an export of 24 frames at 768 px is 7 s (GIF) to 14 s (MP4) with the copy: a
  background job that runs on the one low-priority animation thread, one at a time. **The cost is a factor of 2 in time, on every machine.**
  The Raspberry Pi 4 was not measured (no machine of that kind was needed for the decision; task 389 measures it after the update).

  Memory: one frame, the overlay (the rectangle of the mark) and the encoder, as for the original; the copy adds no frame buffer that lives
  across frames. On the Pi 3 the peak of the whole test process (store, database, index, previews and the jobs) went from 38 420 KiB after the
  jobs with one output to 38 752 KiB after those with two, and to 38 800 KiB with the MP4: **no measurable increase**. Measure with `cargo test -p swr-image --release --lib measure_the_cost -- --ignored --nocapture` (`SWR_TEST_FFMPEG` adds MP4).
Tests: `tests/animation_mark.rs`: the GIF job (original with no mark pixel; copy with the mark on every frame at the relative place, the same frame count,
delays and size, nothing outside the rectangle changed; the copy is no product and is not in the derived area; the two stages on the event bus), the scope
off (one file; the stand-in encoder ran once), the palette under a semi-transparent coloured mark, the MP4 raw frames of both encodes (stand-in with a
`dump` mode), the size limit and the cancellation during the copy (stand-in modes `big2nd` and `hang2nd`: the original stays valid, no partial file), a mark
that cannot be made, a comparison animation and a contact sheet, marking an exported GIF and refusing a damaged file, a still and a cancelled run, the
reading of `ffmpeg -i`; and, **ignored unless `SWR_TEST_FFMPEG` names a real `ffmpeg`**, a real MP4 decoded frame by frame with the mark in the
rectangle and also marked again. The set passes on the PC (Windows, with the real `ffmpeg` 9.1 for the ignored one) and on the Pi 3 (Linux ARM64, `ffmpeg` 7.1: all
11 tests; the stand-in encoder needs `rustc` on the `PATH`).

## Marked views and the marking thread (task 397)

`src/watermark/views.rs`, `marker.rs`, `mark_cache.rs`, `download.rs`
([ADR-043](../architecture/decisions/ADR-043-watermark.md#serving-rules-marked-views-and-back-fill-task-397) has the decisions).

- **Views.** `ImageIndex::marked_view(product, mark) -> Option<IndexedProduct>` is the stand-in product of a marked file (id
  `view_id(id, hash)`, area `cache`, the marked file as path); `None` while the file does not exist, so the original is never an
  answer. `watermark::resolve(shared, id)` looks a view up (registry of 512, rebuilt from `view.txt` in the rendition directory) and
  then the database; the thumbnail workers and `rendition::image_product` use it, so previews, tiles and thumbnails of a view are made
  from the marked file with the usual queues and the hash in the key.
- **The marking thread** (`swr-image-marker`, started with the index). `ImageIndex::set_marking_source(source)` gives it the plan
  (`Wanted::{Off, Unavailable(reason), On(MarkingPlan{mark, jpeg_quality, published, window_start, per_minute})}`), read at every step;
  `app` builds it with `swr_api::marking_source`, which is `On` only when the scope covers the public gallery and the gallery is on, and
  `published` is the gallery's own test. It reacts to `Indexed`/`Updated` events (queue of 64, drops counted as `MarkingDropped`), scans the
  index newest first (at most 100 000 products) for published products without the file of the current mark, and makes them at most
  `per_minute` (default 30) a minute. A change of the plan is seen as a new hash: the old files are out of date and are made again.
  A product that cannot be marked is `unmarkable` (not retried until the next scan after a change), a transient failure is retried after five
  minutes, a scan repeats every 30 minutes, and `sweep` (every 6 hours and after a pass) removes the files of other marks, of removed
  products and dead views. An MP4 animation is marked with its first frame. `regenerate_marks`, `cancel_marking`, `marking_status`
  (`MarkingStatus{state, hash, reason, ready, out_of_date, made, failed, unmarkable, dropped, cleaned, marked_bytes, per_minute,
  last_error}`), `is_marked`, `marked_size` and `forget_marked` are the interface; events `MarkingFailed`, `MarkingDropped`,
  `MarkingPass` are logged by `app`.
- **Exports.** `open_marked_original` and `open_marked_version` (`download.rs`) make the marked copy of a stored original or version on
  demand and return the open file, or `DownloadError::{Mark, Open}`.
- **Tests:** `src/tests/marking.rs` (views and their renditions from the marked file, another mark another view, new and existing
  products marked and regenerated on a change, resumption from the disk, unpublished ignored, cancel, one failure does not stop the pass,
  off and unavailable, sweep) and the security tests of `swr-api` (`tests/public_watermark.rs`).
- **Cost of marking a full-disk image** (5424 x 5424, 8-bit gray PNG, text mark, release build; the `measure_marking_a_full_disk`
  test, `cargo test -p swr-image --release --lib measure_marking_a_full_disk -- --ignored --nocapture`; the source compresses to 180 KiB,
  its samples are 29 MB):

  | Machine | `mark_product`, three runs | Back-fill by the thread of three more images | Peak memory of the test process |
  |---|---|---|---|
  | PC (Intel Core i7-7700, Windows) | 0.64, 0.66, 0.60 s | 2.48 s (73 a minute) | 178 MiB (working set, six full disks stored and indexed included) |
  | Raspberry Pi 3 (`pi-station-4`, 1 GB, Debian 13) | 3.87, 4.04, 3.63 s | 11.61 s (15.5 a minute) | 122 MiB before marking, 196 MiB after one, 224 MiB after the back-fill |

  Marking one full disk adds about 75 MiB of peak memory on the Pi 3 (the decoded samples and the output buffer, one image at a time).
  A Pi 3 makes about 15 full-disk copies a minute, below the 30 a minute ceiling: the ceiling is a limit, the speed is the CPU's, on one
  low-priority thread. A station receives a full disk every 10 minutes, so the marking of the new products keeps up with a wide margin;
  the back-fill of a 5 000-product history takes about 5.5 hours on a Pi 3 and 70 minutes on the PC, and the gallery shows each product
  as it is made. Not measured: the Raspberry Pi 4, the MP4 first-frame path with a real `ffmpeg`, and the effect of the thread on
  decoding while a pass runs on a station that is receiving.

## Colour images

Task 251, `src/colour.rs` and the colour branches of `thumbnail`, `rendition` and `pixel`. A chain that ends in a colour operation (a colour map or a gradient, task 103)
is stored as a derived version ([Enhancement](#enhancement)); this is what lets the thumbnail, the preview, the tiles, the pixel readout, the gallery and the viewer
read it. Decisions:

- **Reading.** Non-interlaced **8-bit RGB (colour type 2) and RGBA (colour type 6)** PNGs are read by the thumbnail reader (`thumbnail::header`) and by `rendition::decode` with the
  bounds of grayscale (dimensions before allocating, at most 128 MiB inflated: a 5424 x 5424 RGBA full disk is 118 MB). **Palette, interlaced and 16-bit colour PNGs stay `Unsupported`**,
  and a colour type with a depth the PNG specification does not allow is `Corrupt`; the `Unsupported` reason text is `the PNG is not a non-interlaced grayscale, 8-bit RGB or 8-bit RGBA image`.
  Colour is always 8 bits (the per-channel `sBIT` of a colour PNG is ignored). A colour image takes about twice its pixel count in octets while it is decoded (the inflated file and the
  samples): 235 MB for a 5424 x 5424 RGBA full disk, on the one worker. The enhancement chain keeps reading grayscale only (`decode_samples` refuses colour); `decode_samples_any` reads a
  colour version for its picture.
- **`rendition::Image`** gains `channels` (1, 3 or 4) and keeps `pixels` as interleaved samples; the grayscale code paths are the ones of tasks 219 and 094, unchanged, and the files they
  write are byte for byte the same (the golden tests of thumbnails, previews, tiles and display renditions pass unchanged).
- **Averaging** (`colour::ColourSum`). Every reduction (the thumbnail, `downscale::{halve, resize}` of the preview and of the levels of the pyramid, `partial`) takes the mean of
  each channel with the **alpha as the weight** (premultiplied): a transparent pixel adds nothing to the colour of its neighbours, so a colour map with a transparent background has no dark fringe;
  the alpha of the result is the plain mean of the alphas, and a box of only transparent pixels is transparent black. An opaque image (RGB, or RGBA with alpha 255) averages exactly like
  three grayscale images, tested channel by channel. Integer arithmetic only.
- **Formats.** A colour image **without alpha** gives a three-component baseline JPEG (YCbCr, **no chroma subsampling**, so the edges of a colour map stay sharp) for the preview and the
  tiles; one **with alpha** gives PNG (a JPEG has no alpha): the preview and the tiles are PNG and the manifest says `"encoding": "png"` (`Manifest::alpha`). The cache files keep their `.jpg`
  names (the cache is regenerable and nothing reads the extension); `Preview::content_type()` and `Tile::content_type()` take the media type from the content, and the API sends it. The display
  rendition (`make_display`) is the RGB or RGBA PNG; a stored colour PNG is already displayable, so `ContentPlan` sends the version as stored.
- **Thumbnail.** An RGB thumbnail (colour type 2); RGBA (type 6) when the image has an alpha channel or lines were never received (`make_masked`: a box of only missing lines is transparent, and missing
  lines are never averaged in). The partial display rendition (`partial`) of a colour image is RGBA.
- **Pixel readout** (`ImageIndex::pixel`): `Pixel` has `channels` (1, 3, 4), `count` (`Some` only for grayscale) and `colour` (`Some([r, g, b, a])` only for colour; alpha 255 for RGB). A colour is not a
  measurement: there is no count and no physical value, and no calibration is invented (a version has no record file, so `calibration()` is `None`).
- **Compaction and retention** (decision of task 251). The lossless compaction is for grayscale originals only. `ImageCompactor` refuses an RGB or RGBA PNG as `Unsupported` (`head.channels != 1`), so a colour
  file is **left as received**, marked as skipped and not tried again (tested through a retention run, which also checks that the file is byte for byte unchanged and its thumbnail still served); and the
  selection of the compaction already excludes every derived version (`s.parent_id IS NULL`, and a version carries a `tEXt` chunk, which the compaction would lose), so a colour version is never a
  candidate. The retention by age, count or size treats a colour version like any file: it is removed with its original and its renditions go with it (the same event as for a grayscale version).

## Lossless compaction

Task 223, `src/compaction.rs`, [ADR-021](../architecture/decisions/ADR-021-image-storage-tiers-and-reduced-fidelity-archival.md)
item 3; the replacement of the file, the journal and the recovery are [swr-storage](swr-storage.md#lossless-compaction),
the operator view [retention.md](../operations/retention.md#lossless-compaction). This crate holds the encoding because
it holds the image formats; `ImageCompactor` implements `swr_storage::retention::Compactor`, and the composition root
hands it to the retention.

- **Decoding** (`decode_samples`): the grayscale PNG of the products (one channel, 1, 2, 4 or 8 bits, not interlaced) is
  read into its samples through the same chunk, inflate and unfilter code as the renditions
  ([Renditions](#renditions)). A colour or 16-bit PNG (an RGB or RGBA PNG, as a colour version is, is refused before anything is decoded), an interlaced one, one with a chunk besides `IHDR`, `IDAT`, `IEND`
  and an `sBIT` equal to the depth (it would be lost) and an image over `MAX_PIXELS` (36 Mpx, about 9 octets of memory
  for each) are `Unsupported`: they stay as received. A damaged file is `Corrupt`.
- **Encoding** (`image-webp` 0.2.4, pure Rust, `forbid(unsafe_code)`, [dependencies.md](../development/dependencies.md)):
  WebP has no gray mode, so the lossless encoder writes the three colour channels equal (`ColorType::L8`; its
  subtract-green transform makes that cost almost nothing). The value written is the **display value** of the sample (the
  mapping of [Renditions](#renditions): the sample itself for 8 bits, spread over 0 to 255 for fewer, which is one to one),
  so the file shows correctly in any viewer and the renditions read it without knowing the depth; the sample is recovered
  exactly from the depth the index keeps (`pixel_checksum_of`).
- **Verification** (`compact`): the encoder's output is decoded again (`decode_display`: a still, lossless WebP without
  alpha whose three channels are equal) and compared with the samples one by one; a difference, a size that changed or
  a file that does not decode is `VerifyFailed` and nothing is returned. The retention checks the written file again
  through `pixel_checksum`. The **pixel checksum** is SHA-256 of width and height (32 bits each, big-endian), the depth
  (8 bits) and the samples, one octet each, row by row: the same value for the PNG received and the WebP that replaces it.
- **Readers of originals.** `rendition::decode::decode` reads a WebP (its pixels are already the display values);
  the thumbnail worker turns a WebP into an 8-bit PNG in memory (`display_png`) for the thumbnailer; `content` serves the
  file with `image/webp`; `export::content_type_of("webp")` and the name offered end in `.webp`; the tile pyramid made
  from the received bytes stays current (`is_current` also accepts `received_checksum`), so **renditions are not
  regenerated**, and when they are made again from the WebP they are byte for byte the same (tested).
- **Measurement** (task 223, development host: Windows 11 x86_64, release build; the images the HRIT image handler of
  task 085 writes from the 2026-11-14 capture of task 200, 8 bits, `cargo test -p swr-image --release --test compaction --
  --ignored --nocapture measure` with `SWR_COMPACTION_SAMPLES` set):

  | Image | Pixels | PNG | WebP lossless | Saving | Encode and verify | Decode of the WebP |
  |---|---|---|---|---|---|---|
  | GOES-18 full disk, channel 13 | 2712 x 2712 | 2 617 064 | 2 551 242 | 2.5 % | 0.22 s | 0.08 s |
  | GOES-19 full disk, channel 13 | 5424 x 5424 | 8 466 863 | 8 384 098 | 1.0 % | 1.07 s | 0.35 s |
  | GOES-19 mesoscale 1, channel 7 | 500 x 500 | 102 899 | 104 778 | -1.8 % | 0.01 s | 0.00 s |
  | GOES-19 mesoscale 1, channel 13 | 500 x 500 | 102 312 | 101 466 | 0.8 % | 0.01 s | 0.00 s |
  | total | | 11 289 138 | 11 141 584 | 1.3 % | | |

  The average saving is below the 5 % the task names; as it asks, it is **recorded and the action is kept** (the operator
  decides, and the preview estimates the saving of the real store before anything runs). Of these four images only the
  GOES-18 full disk clears the 2 % threshold; the others would be left as received and marked. The PNG writer of task 085
  already filters and deflates these images well, and `image-webp` has no match search (LZ77) and a simple predictor choice,
  so it does not win much on noisy brightness-temperature images; flat and smooth images do better (the unit tests). The
  peak memory of the process compacting the full disk, the harness included, was 246 MiB (original, samples, encoded file
  and the decoder's buffers): a Raspberry Pi 3 (1 GiB) needs the compaction to run alone with little else, which it does
  (one file at a time, on a low-priority thread). Not measured: 16-bit images (not eligible), a Raspberry Pi, an SD card.

## Product catalog

Task 218. `src/catalog.rs` holds the **generic** contract of the product catalog; the data is the plugin's. A plugin describes the
product kinds and channels it produces in a JSON file of format `swr-product-catalog/1` and exports it as a constant
(`swr_plugin_goes_hrit::PRODUCT_CATALOG`, [swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#product-catalog); `swr_plugin_meteor_lrpt::PRODUCT_CATALOG`,
[swr-plugin-meteor-lrpt.md](swr-plugin-meteor-lrpt.md#pass-products), task 302); the composition root
(`crates/app/src/plugins.rs`, `catalogs()`) parses it into the `CatalogSet`, keyed by plugin id, that the Web API serves
([swr-api.md](swr-api.md#product-catalog)). No satellite, instrument or band value is written in this crate.

`Catalog::parse(text) -> Result<Catalog, Vec<String>>` reads at most 256 KiB, refuses unknown fields (`deny_unknown_fields`) and
reports every reason: `format` other than `swr-product-catalog/1`, `schemaVersion` other than 1, a duplicate `id` among the kinds or among
the channels, an empty English or Brazilian Portuguese text, an empty `source`, a `verifiedOn` that is not `YYYY-MM-DD`, a wavelength
outside 0.1 to 20 micrometers. A **product kind** has `id` (exactly the product type of the index), `name`, `description` (each `{ "en", "pt-BR" }`),
`virtualChannels`, `nominalRepeatMinutes` (`null` for a continuous or variable product; tasks 220 and 221 use it to flag stale products), `source`,
`verifiedOn`. A **channel** has `id` (exactly the `channel` value of the image records), `instrument`, `number`, `wavelengthMicrometers`,
`category`, `shortName`, `shows`, `uses`, `transmissions` (the ids of the satellite transmissions that carry it), `source`, `verifiedOn`. A value
that could not be verified is left out of the file, never guessed.

**Counts.** `swr_storage::index::counts(&Database)` (the query module of the index, [swr-storage.md](swr-storage.md#product-index)) returns, per
satellite, product type and channel, the number of indexed products and the latest product time, in one `GROUP BY` over `product_index`
(at most 5 000 rows, in a fixed order). The REST layer joins it to the catalog; a value present in the index and absent from every catalog is
returned `described: false` with its raw id. A catalog is never required: without one the screens show what the index holds.

### Latest per product (task 220)

`swr_storage::index::latest_per_product(&Database, satellite)` returns, for one satellite (compared without regard to case), the newest
indexed row with `media = image` of each `(product_type, channel, region, rule, title)` (an unknown channel or region is one value of its own;
since task 249 the outputs of each rule of automatic enhanced products are a line of their own), chosen
by `ROW_NUMBER() OVER (PARTITION BY product_type, channel, region, rule, title ORDER BY product_time DESC, id DESC) = 1`, in the order of those
columns (task 270: the title tells apart the products that have no channel, such as the ABI level 2 products; a row with no title is one line, as before) and at most `MAX_LATEST_ROWS` (200). Products of other satellites and non-image products are never returned. It is served
by `GET /api/v1/products/latest` ([swr-api.md](swr-api.md#products)); the Latest Images page compares the age of each row with
`nominalRepeatMinutes` of the product kind (the catalog above) to flag a stale product.

### Series (task 221)

`swr_storage::index::series(&Database, &SeriesKey, from, to, max_frames)` returns the `media = image` rows of one product, that is the same
satellite (without regard to case), product type, channel, region and rule of automatic enhanced products (task 249; a `None` channel,
region or rule matches the rows that have none), with
`from <= product_time < to`, **oldest first**, taking the newest `max_frames + 1` rows: the one beyond the limit tells the caller that rows were
left out. `swr_image::series` holds the pure rules: `keep_newest(rows, max)` cuts the list to the newest `max` rows and says whether it cut;
`gaps(frames, from, to, now, repeat_minutes)` lists the intervals in which frames should have arrived and did not. With a nominal repeat time
`r` (the catalog of the plugin, `nominalRepeatMinutes`; `None` or `0` gives no gap, because the interval between two images of a continuous or
variable product says nothing about a loss), every interval between consecutive frames, between `from` and the first frame and between the last
frame and `min(to, now)` that is longer than `1.5 x r` is a gap `{from, to, missingFrames: round(interval / r) - 1}`; a range with no frame is one
gap. A range that reaches into the future counts only up to `now`. The REST layer starts the gaps at the first frame kept when the series was
cut. The range is at most `series::MAX_RANGE` (7 days). It is served by `GET /api/v1/products/series` ([swr-api.md](swr-api.md#products)); the
Image Animation module plays the frames ([components.md](../frontend/components.md#image-animation-components-task-221)). The task named the
query "in the query module of `swr-image`"; as for the latest images it is in `swr_storage::index`, where every index query lives, and is
tested from `swr-image`.

Tests (task 221): `src/series.rs` (frames on the repeat time; a gap in the middle with the number of frames missing and the 1.5 x edge; gaps at the
start and at the end; the end limited by `now`; an empty range; no repeat time; truncation keeping the newest) and `src/tests.rs` (the series
of one product: the half-open range, the order, the one row beyond the limit, products with no channel and region, other channels, regions,
satellites and media left out).

## Animation export (task 222)

`animation/` (`mod.rs`, `job.rs`, `frames.rs`, `mp4.rs`) exports the animation of a series as an **animated GIF** (always
available) or an **MP4** (when a working external `ffmpeg` is configured) by a **background job**, and stores the result as a
derived product. The pure parts (palette, GIF writer, limits) are in [swr-image-proc.md](swr-image-proc.md#animation-export-the-pure-part-task-222).

- **Jobs.** `ImageIndex::animation_submit(Request)` queues a job (`Request`: the series as asked, the frame identifiers
  oldest first, and the `Output`); the output is validated against its limits and the preview size, an MP4 against the
  program (`SubmitError::Unsupported` with the reason), and the queue against its bound: **one job runs, four wait**, the
  next is `SubmitError::Busy`. One thread, `swr-image-animation`, at low priority, runs them one at a time. A job is
  `queued`, `running` (with `frames_done` of `frames_total`), `done` (with the product), `failed` (with a stable code and a
  reason) or `cancelled`; `animation_cancel` removes a waiting job at once and tells a running one to stop (it ends at its next
  frame, or at once for MP4 because the encoder is killed). Jobs live in memory (the last 32 finished ones are kept) and
  their identifiers are decimal numbers valid until the station restarts; the products they made remain. Every change and every
  frame is published on `animation_events()` (lossy, bounded per subscriber; the API relays it as the `animation.export`
  channel).
- **Frames.** Only the **previews** of the products are read (task 219; the originals never), decoded one at a time:
  `zune-jpeg` for the JPEG preview (the decoder paired with `jpeg-encoder`, recorded in
  [../development/dependencies.md](../development/dependencies.md)), the project's own reader for a PNG preview (a colour image
  with alpha), then reduced to the size of the animation with `rendition::downscale::resize` (called, not copied). A preview
  that is not made yet is waited for up to 60 s. The size and the kind (grayscale or colour) of the animation are those of the first
  readable frame; a frame that cannot be read, has another size or another kind of picture is **left out and counted**
  (`frames_skipped`, with its identifier and the reason in the record), **never replaced** by another frame; with no readable frame
  the job fails with `image.export_no_frames`. The memory is one decoded frame, the frame held back to give the last frame its
  hold, and the palette histogram (128 KiB).
- **GIF.** A grayscale animation uses the 256 gray levels (the pixels are exactly those of the previews); a colour one a global
  palette from a histogram of up to eight evenly spaced frames, no dithering, no local palettes, so the same colour is the same
  index in every frame. The last frame lasts `dwellLastMs` longer.
- **MP4.** `mp4.rs` runs the configured program as a **separate process** with an **argument vector** (no shell, nothing a user
  typed: the numbers are validated integers and the output is a path this code made): `-hide_banner -loglevel error -f rawvideo
  -pix_fmt gray|rgb24 -s <W>x<H> -r <fps> -i - -vf pad=ceil(iw/2)*2:ceil(ih/2)*2 -c:v libx264 -pix_fmt yuv420p -crf 23 -movflags
  +faststart -f mp4 -y <partial file>` (`-f mp4` is added to the vector of the task text because the temporary file has no
  extension). The frames go to its standard input; the last frame is repeated for the hold. Its standard error is read to the end
  and the first 64 KiB are kept; on a failure the last lines are the job's reason and are never more than 300 characters. A
  watchdog thread **kills** the program when the job is cancelled (even while a write is blocked) or after **10 minutes**.
  `check_path` accepts only an absolute path to an existing file; `probe` runs `<program> -version` with a 5 s limit and keeps its
  first line (the encoder name recorded with the product). On Windows no console window is created.
- **Limits.** A file larger than `images.animationMaxExportMib` (default 200 MiB) aborts the job (a GIF between two frames, an
  MP4 when the program ends) and the temporary file is removed on every way out (a guard removes it).
- **Storage.** The file is written to a hidden partial file in the derived area and moved into place by
  `swr_storage::derived::store_file_blocking` (new in this task: the checksum is read in blocks and the file is renamed, so the
  memory does not grow with the file; the same name and content are the same version, other content under a taken name is
  numbered). The product is `animation` (`.gif` or `.mp4`) in `derived/<satellite>/<date>/animation/`, named
  `<first frame>_anim-<digest of its parameters>.<ext>`, so **the same request makes the same file**. Its `parent_id` is its first
  frame; it is indexed as an image product of type `animation` with the format, the size and the satellite, channel, region and time of
  the first frame, so the gallery lists it and the export mechanism of task 095 downloads it
  (`GET /api/v1/products/{id}/download`, `image/gif` or `video/mp4`; also as a derived version of its first frame). The
  processing record (`kind` `animation`, [swr-storage.md](swr-storage.md)) holds the parameters (series, format, fps, size,
  dwell, the encoder name and version, the palette, the identifiers of **every** frame made, the frames left out) and the parents:
  the record keeps **16 parents at most** (the first, the last and evenly spaced ones between, roles `first`, `frame`, `last`),
  so the complete list is in the parameters. The metadata fields `animation.*` repeat them, and a `derived_created` entry is
  appended to the history of the first frame and of the animation. The originals are never touched.
- **Thumbnail.** The gallery card of an animation has no thumbnail picture: the thumbnail reader reads PNG, and a GIF or an MP4 is
  `Unsupported` there (stated, not faked). It is downloaded, not opened in the Image Viewer.

Errors added to `ERROR_CODES`: `image.invalid_export`, `image.export_busy`, `image.export_not_found`, `image.export_unsupported`,
`image.export_no_frames`, `image.export_too_large`, `image.export_failed`, `image.export_unavailable`.

Tests (`tests/animation.rs`, `animation::mp4`, `animation::frames`): the GIF of grayscale frames decoded back with the `gif` decoder
(count, delays, hold, the pixels of the previews); a colour GIF (one palette, at most 256 colours, no local palette, mean error
within 12 levels of the preview); the same request gives the same product; frames gone or not images left out and counted; no
readable frame fails; an output over the limit aborts and leaves no partial file (GIF and MP4); the request limits; MP4
unsupported without a program or with one that fails `-version`; the exact argument vector and the octets of standard input
(`W x H x frames x bytes per pixel`, with the hold) with a **stand-in program the tests build with `rustc`** (it records its
arguments and input and writes a fixed output; modes `ok`, `fail`, `hang`, `big`, `noversion`, `silent`); a failing program's
message and the bounded capture; the kill at the time limit and on cancel; one job running, four waiting and the sixth refused;
cancellation of a waiting and of a running job; the progress events. **No test needs a real `ffmpeg`;** a run with one is a manual
step ([../operations/animation-export.md](../operations/animation-export.md)).

## Comparison animations and contact sheets (task 250)

`animation/compose.rs` makes three more kinds of job of the queue of [task 222](#animation-export-task-222) (`Work::Panels`, `Work::Transition`,
`Work::Sheet`, submitted with `animation_submit_work`); the engine (`job.rs`) now takes the frames from a `Frames` source, so a series, the panels of
several product lines and a transition are all sources of frames written by the same GIF and MP4 writers, stored by the same
`store_product`, and reported by the same job.

- **Panels.** Product lines (`Line`: its criteria, an optional label and its frames with their scan times, oldest first) over the same range in a
  `Layout`. The **first line sets the frames**; every other line is matched to it with `layout::match_times` at `MATCH_TOLERANCE` (60 s). Each
  composed picture has one panel for each line: the preview of its frame fitted in the cell (never enlarged, another proportion centred on black),
  with a label strip above it (the operator's text, else *satellite channel-or-product region [rule]*, and the UTC time of the frame); a line with
  no frame in tolerance (or whose preview cannot be read) is a **gap tile** (a dark field with diagonal lines and *NO FRAME NEAR hh:mmZ* or *PICTURE
  NOT READ*), counted in `frames_skipped` and recorded, never replaced by a frame of another time. The picture is colour when any line is, and a
  gray panel on it is gray. The size is `layout::geometry` of the first line's frame at `max_side`; a cell under 64 pixels fails the job with
  *the pictures would be too small*. The product is `animation` (GIF or MP4), named `<first frame>_panels-<digest>`, its parameters record the
  layout, the range, the tolerance, every line and the frame it showed at each step (`null` for a gap) and the parents are the first frame of each
  line (`line1`, `line2`, …).
- **Transition.** Two lines matched the same way; the pairs of frames that went together are the scans (a scan with only one rendition is left out
  and counted). The speed, the hold and the duration give the frames (`transition::moments`): the first rendition held, the change (a cross-fade by
  weight, or a wipe whose edge is `weight * width / 256`), the second held. The pictures of a scan are read once and kept for its frames. A label
  strip on top says which rendition is mostly shown and the UTC time of the scan. At most 900 frames in all, refused at submission otherwise. Named
  `<first frame>_crossfade-<digest>` or `_wipe-`; parents `first` and `second`.
- **Contact sheet.** From 2 to 9 products laid out in `layout::sheet_grid`, each in its cell with its label (the operator's, else the product's
  facts, and its UTC time); a rendition that cannot be read is a gap tile and one that left the index is counted. The picture is encoded as PNG
  (`rendition::encode::png_channels`) or JPEG (quality 90) and stored by the same call as an animation, as a derived product of type
  `contact-sheet` (`.png` or `.jpg`), indexed as an image: a **PNG sheet gets a thumbnail and a preview** and opens in the Image Viewer (a GIF or an MP4
  does not). Parents: every picture (`first`, `panel`). The API checks that the pictures are renditions of **one scan** (times within 60 s).
- **Limits.** `Settings.composition_max_side` caps the longest side of a panel picture, a transition and a sheet by the memory of the station, as the
  rendition workers are (`app`): up to 1 GiB (a Raspberry Pi 3, or unknown memory) 1 024 pixels, up to 4 GiB 1 536, above that 2 048; it never exceeds
  the preview size. The file limit (`images.animationMaxExportMib`), the one-job-at-a-time queue, cancellation and the MP4 rules are those of task 222.
  The composition of a frame decodes at most nine previews and holds the canvas, the frame held back and the cached pair of a transition: a few
  megabytes at the sizes above.

Tests (`tests/compose_work.rs`, `animation::compose`): two lines side by side matched by scan time with a gap where one has no frame in tolerance
(the panels are the previews of their frames at their places, the label strip is white text, the gap field is not the frame of another time, the
record names the gap), a grid of four with an empty place black, the cross-fade frame by frame (the held pictures, the weights 85 and 171 of 256,
the next scan starting from the first rendition, the delay of the speed), the wipe edge frame by frame, a contact sheet of four renditions (each in its
place, the labels, the thumbnail, the parents, the grid) as PNG and as JPEG, cells too small failing the job, every refusal before queueing (layout
capacity, size, format, hold, duration, speed, frame total, number of pictures) and the cap of the hardware profile.

## Errors

`image.*` ([ERROR_CODES](../../crates/swr-image/src/lib.rs)): `image.invalid_query` (with the field codes
`image.invalid_filter`, `image.invalid_time`, `image.invalid_sort` (also the grouping), `image.invalid_page`, `image.unknown_parameter`,
`image.repeated_parameter`, `image.malformed_query`), `image.invalid_identifier`, `image.product_not_found`, `image.not_in_listing`,
`image.reindex_running`, `image.reindex_not_running`, `image.index_unavailable`, `image.thumbnail_not_ready`, `image.thumbnail_unavailable`, `image.rendition_not_ready`, `image.rendition_unavailable`, `image.not_an_image`, `image.invalid_tile`, `image.invalid_size`, the physical-value codes (`image.pixel_out_of_range`, `image.pixel_unavailable`, and the field code `image.invalid_coordinate`), the export codes (`image.version_not_found`, `image.file_missing`, `image.file_unreadable`, `image.too_many_downloads`, `image.range_not_satisfiable`), the table codes of task 103 (`image.invalid_table`, `image.table_exists`, `image.table_not_found`, `image.too_many_tables`, `image.tables_unavailable`; the refusal of a colour chain on save, added by task 103, was removed by task 251: a colour chain is stored), the enhancement codes (`image.invalid_chain`, with the fields `chain`, `chain[<step>]`, `chain[<step>].id`, `chain[<step>].version` and `chain[<step>].parameters.<name>`; `image.enhancement_busy`, `image.enhancement_unavailable`, `image.enhancement_failed`, `image.too_many_versions`), the processing history codes of task 106 (`image.not_a_chain`, `image.not_a_derived_version`, `image.version_in_use`; the others are the export and enhancement codes above), the composition codes of task 104 (`image.invalid_recipe`, whose field is the path of the member at fault **inside the recipe** (`roles.green.channel`, `roles.red.chain[1].parameters.gamma`, `finish[0]`, `$` for the recipe itself, `id` for the identifier of a saved recipe) and whose field code is the stable code of the recipe rules, or `step` for a step that cannot be applied to the image; `image.composition_mismatch`, field `sources.<role>` and field code the reason: `source_missing`, `source_duplicate`, `source_derived`, `source_incomplete`, `channel_missing`, `satellite_unknown`, `satellite_different`, `region_unknown`, `region_different`, `time_apart`, `channel_wrong`, and `shape_different` and `source_changed` of the Image Manager; `image.recipe_not_found`, `image.recipe_library_full`, `image.recipe_exists`, `image.recipes_unavailable`), and the state reasons above (`image.invalid_page` and `image.unknown_parameter` also answer the history page).

## Tests

Task 104: `src/enhance/compose.rs` (the name of the file, the grid, the channel order), `src/recipe_library.rs` (the identifier rule; save, list, read and delete with nothing left behind; a canonical
stored recipe; replace only when asked and the creation time kept; a built-in example neither taken nor removed; an invalid recipe or identifier refused and nothing written; 64 recipes and the 65th refused, a recipe over the size
limit refused; a damaged, mismatched or no longer valid file not listed) and `src/tests/compose.rs` through the real store, database, index and worker: three channels of one scan composed, stored and read back
(the pixels equal to what the engine makes of the decoded files and to the formula worked out by hand, the file name, the tEXt chunk with the canonical recipe, **every parent in the metadata** with its checksum, the version found
under the red source's derived files and under the others through the metadata, the recipe and the parents rebuilt, the index row with product type `enhanced`, 8 bits and no channel, the thumbnail, the history of every parent
and of the version, the originals and their records byte for byte); the same recipe on the same sources stored once, a renamed recipe the same version, another parameter, another scan another version; **refusals** for a different
time (61 s), region, satellite, an incomplete source, a derived source, the wrong channel and a text product, each by the preview and the save with the role and the reason and nothing stored; a stale checksum refused; a source of half the size enlarged
with the version at the grid of the largest, the preview 100 x 75 for a 400 x 300 version, the whole-size preview equal to the stored pixels; a step that cannot be applied named by its place in the recipe; the siblings of a scan
(one per channel, the closest, an incomplete one with its reason, other region, satellite and scan left out, ordered by channel, offsets) and a recipe resolved against them (found, missing, refused, and the three files within 60 s of the anchor but 100 s apart refused
as `time_apart` on the right role); a removed parent reported and the version whole; the record read back and a damaged recipe not believed; the composition jobs waiting in the same bounded queue (a held worker and eight waiting jobs make a preview and a save `Busy`
at once and the refusals are counted) and a stopped index; and the ignored measurement of a full disk. `swr-storage`: `derived::tests::the_derived_files_that_name_a_file_in_their_metadata_are_found_from_it`. The contract tests are in
[swr-api.md](swr-api.md#tests). Verified on Windows x86_64 with synthetic images; not on Linux, not on a Raspberry Pi, not with real channels of one scan of a real reception.

Task 251: `src/colour.rs` (alpha-weighted mean, a transparent pixel does not darken, nothing added is transparent black), `src/thumbnail.rs` (RGB and RGBA decode with every filter, the mean of the boxes
per channel, alpha weighting, missing lines of a colour image, palette, 16-bit colour and interlaced files `Unsupported`, damaged colour types `Corrupt`, the memory bound for colour), `src/rendition/`
(`decode` of RGB and RGBA with every filter and the refusal of colour by the chain; `downscale` per channel equal to the grayscale code and premultiplied alpha; `encode` three-component JPEG without subsampling,
PNG for alpha and the round trip through the decoder; `partial` RGBA; `pyramid` colour tiles with the geometry of the grayscale ones and the manifest `encoding`), `src/tests/colour.rs` through the real store, database and
workers (a colour map saved: file bytes equal to what the writer makes of the chain, parent, kind, name, metadata with `enhance.channels` 3 and `enhance.bit_depth` 8, history entry, idempotent second save, the
index row, the thumbnail equal to the boxes computed in the test, the JPEG preview, no tiles for a small image, the picture of the version, the pixel readout of the colour and no count, no calibration, a re-indexing that keeps
the version; an RGBA gradient with its RGBA thumbnail, PNG preview and PNG tiles; a 2 100 pixel wide colour version with its tiles; a grayscale version byte for byte what the writer makes and one channel; a colour version
refused as the input of a chain), `tests/compaction.rs` (a colour file refused by the compactor and left byte for byte by a retention run), and the contract tests in `crates/swr-api/tests/image_tables.rs` and `products.rs`
(see [swr-api.md](swr-api.md#tests)). Verified on Windows x86_64 only, with synthetic images; not on Linux, not on a Raspberry Pi, and not against a stored colour version of a real full disk.

Task 243: `extract::tests::the_satellite_of_the_image_wins_over_the_satellite_of_the_reception` (a record of GOES-18 with a GOES-19
reference is `goes-18`; no satellite in the record gives the reference's) and
`tests::a_relayed_image_is_listed_under_its_own_satellite_and_says_who_relayed_it` through the real store, database and workers (a
product stored by the `goes-19` reception whose record says `GOES-18` is listed by the filter `goes-18`, not by `goes-19`, keeps
`reception_satellite` `goes-19`, appears in the facet and in the latest-per-product view of GOES-18, and a row indexed the old way is corrected
by re-indexing); the contract test `a_relayed_image_is_listed_under_its_own_satellite_and_says_it_was_relayed` in
`crates/swr-api/tests/products.rs`. The products of these tests are **synthetic stand-ins** (the PNG is a header); the real
GOES-18 image is in `ext_relayed_images_of_the_long_capture_are_listed_under_their_own_satellite`
(`crates/app/tests/goes_hrit_inventory.rs`, ignored: needs `goes19-hrit-vcdu-long`).

Task 094: `src/coverage.rs` unit tests (missing segments become full-width regions with the real counts; a product the record says nothing about is
unknown; ranges outside the image or malformed make the coverage unknown; a summarized list is not complete; recovered fill is its own kind and the token
follows the regions; the row mask), `src/rendition/partial.rs` (missing lines transparent and received ones unchanged at full size; a reduction averages
only received lines; the PNG has an alpha channel), `swr_storage::cache` (partial rendition names and stale files) and `tests/incomplete.rs` through the
real store, database and workers (coverage of an incomplete reference; the partial rendition has the received lines of the original and nothing else, its
thumbnail too, and the original file is byte for byte unchanged; a complete image has a plain thumbnail; `in_progress` to `complete` and to `incomplete`
with an `Updated` event and a stale cached thumbnail regenerated), plus the contract tests in `crates/swr-api/tests/products.rs` (coverage known, unknown
and complete; completeness in the list; the labelled partial rendition with validators; unknown coverage sent as stored). The reference products are
synthetic (a PNG whose lines 8 to 15 hold fill and a record that lists them); no incomplete reception from the air was used.

Task 302: `src/coverage.rs` unit tests of `image.missing_areas` (rectangles beside the whole missing lines, sorted; only whole lines are
masked; the token follows the areas; malformed, reversed or outside areas make the coverage unknown; a summarized list is not complete). The Meteor
LRPT images through the store and the index: `crates/app/tests/meteor_lrpt_pass_products.rs`.

Task 093: `src/metadata.rs` and `src/history.rs` unit tests (every field stored in order, hostile and over-long values, the queue bound and its counters, invalid kinds and details) and `src/tests/metadata_history.rs` through the real store and database (one entry per event in order, re-indexing keeps the history and adds one entry, a second run adds none, headers re-read from the file), plus the contract tests in `crates/swr-api/tests/products.rs`. `crates/swr-image` (extraction; arrival through the real product store; the query: each criterion alone and
combined, ranges, sorts and paging; status transition; removal; re-indexing: rebuild from the files after the
references and rows are forgotten, second run changes nothing, unreadable record and missing file reported, an
unreadable directory never empties the index, cancellation; originals compared by checksum before and after),
`crates/swr-api/tests/products.rs` (the REST contract). Task 218: `src/catalog.rs` (a valid file; an unknown field, a duplicate id, a missing or empty `pt-BR` text, a wavelength out of range, a wrong `schemaVersion`, a bad date and a file over the limit are each refused with a reason) and the counts query on a fixture index (satellites, product types and channels with known counts and latest times). Task 092: a criterion with several values, the time-of-day range, the facets (counts under the other filters, the bounds, an empty index, the limit of 200 values), the grouped order, its paging across a group boundary, the group counts and the neighbors of a grouped listing (`crates/swr-image`), and the repeated filters, the groups of the list, the facets resource and the validation of every new parameter (`crates/swr-api/tests/products.rs`). Renditions: the unit tests of `src/rendition/` (the display mapping of 10-bit, 12-bit
and 8-bit values; the box filter on known 4 x 4 and odd-sized inputs and the area average of a gradient; the JPEG frame;
the level and tile counts and the edge tile sizes of a 5424 x 5424 pyramid, built in full; the manifest written last and
a build interrupted before it treated as absent; identical files after a rebuild; the access times and their bound) and
`tests/renditions.rs` through the real store, database and workers (the preview made after indexing; a tile request
before the build answered `Pending` and queuing it; reuse; rebuild after the cache is deleted; settings; the sweep
deleting only the tiles nobody asked for; the renditions of a removed product removed with it; originals compared before
and after). The ignored test `measure_the_renditions_of_a_real_image` gives the figures above. No real hardware is needed. Verified on Windows x86_64
only, with synthetic products (PNG headers, not decodable images) written by the real store; not run against a live
reception and not on Linux.

Task 095: `src/export.rs` unit tests (the file name pattern, hostile attribute values leaving only safe characters, the label separating a derived
version from the original, the version identifiers, the fixed media types) and the contract tests in `crates/swr-api/tests/products.rs` (see
[swr-api.md](swr-api.md#tests)). Verified on Windows x86_64 with synthetic products; not on Linux, and no real incomplete reception was exported.

Task 244: `src/calibration.rs` unit tests on the 7 real functions of the channels 02, 07, 08, 09, 13, 14 and 15 of GOES-19 (`tests/data/data-functions/`,
from the capture of 2026-11-14: the table ends of LRIT-IMG-14, channel 13 255 = 89.62 K and 0 = 340.3495 K, the round trip count to value to count on all
256 counts, the nearest count between two levels, the direction), a Level 2+ function built from the documented ends of `ACHT` and a millimetre
function (labelled as built, not recorded), tables with gaps, CRLF, and every refusal and limit (oversized text, lines, names, units, bits, duplicates,
non-monotonic, discrete blocks, an unreadable record); `src/tests/pixel.rs` through the real store, database and index (the calibration read from
the record, a product without a function or with a broken one has none, the count of pixels of a real 8-bit PNG at the corners and inside, pixels outside
the image, lines not received, a 16-bit original and a text file refused, the original kept for the next pixel and released after two minutes or by another
product). Contract tests in `crates/swr-api/tests/products.rs` (see [swr-api.md](swr-api.md#tests)). Verified on Windows x86_64 only; no real Level 2+ product
(`ACHT`, `TPW`) was available to the parser; the full-disk decoding time was not measured on a Raspberry Pi.

Task 245: `src/navigation.rs` unit tests (the worked example of the GOES-R PUG both ways, the sub-satellite point at the centre of the full disk, pixel →
ground → pixel over the whole disk, the corners and the limb, a point behind the Earth, a mesoscale sector placed by its offsets and found at the same ground
point in the full disk, a later segment counted from its start line, the record alone half a pixel from the fixed grid, a fixed grid that disagrees ignored,
both sweep axes, the 4 km GOES-18 relay, every refusal, the sun elevation against the example of the NREL Solar Position Algorithm and the sub-solar point of
2026-11-14 17:00 UTC), all on the headers of the real files of task 200; `src/tests/navigation.rs` through the real store, database and index, the five
landmarks read on the real full disk, and the ignored test of the limb on the reconstructed real full disk (`SWR_NAVIGATION_IMAGE` or
`samples/gallery-demo/png/`, not in the repository). Verified on Windows x86_64 only.

<a id="tests-task-096"></a>
Task 096: `src/enhance/png.rs` (since task 381 the filtered rows are compressed one by one into the file, the same octets as all at once, tested; every depth, 2 to 16 bits, comes back from the readers of the project unchanged; a smooth image compresses; the chain in a `tEXt` chunk the readers skip) and
`src/tests/enhance.rs` through the real store, database, index and worker: the preview of a chain equals the chain on the pixels and an empty chain shows the original; a
preview on a reduced image has the geometry of the stored version and announces the reduction; the preview of the whole image equals the display of the stored version; a stored
version has its parent, kind, name, checksum, pixels equal to the chain applied to the decoded original, the chain in the metadata (one field per step, rebuilt by `describe_enhancement`),
in the file and a `derived_created` history entry, **and the original and its record are byte for byte unchanged with the same checksum**; the same chain is stored once and another chain is another version;
a 10-bit original (16-bit PNG with `sBIT`) keeps its 10 bits and values above 255; a text product, an undecodable image, an empty chain and a step that leaves no image are refused; the picture of a stored
version at full size and reduced; the bounded queue (the first jobs wait and time out, the next is `Busy`, a stopped queue answers `Stopped`, an index shut down answers `Stopped`). The
products of these tests are small synthetic images written by the real store. The contract tests of the resources are in
[swr-api.md](swr-api.md#tests). Verified on Windows x86_64 only.
