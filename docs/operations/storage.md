# Storage

Where the station keeps what it receives, how a file gets there, and what protects the disk. For the
operator; the code contract is in [swr-storage](../modules/swr-storage.md) (task 087).

## File layout (version 1)

Everything lives under the **data root** (`general.dataDir`, `data` by default; a change needs a restart and
**never moves files**). The layout has a version, written in the database with every file reference, so a future
change of the shape never confuses what is already stored.

```text
<data root>/
  products/   received originals, immutable once written (storage.productsDir may point elsewhere)
    <satellite>/<YYYY>/<MM>/<DD>/<product type>/<name>
    <satellite>/<YYYY>/<MM>/<DD>/<product type>/<name>.record
  derived/    derived versions of an original (renditions, thumbnails: later tasks)
  cache/      files that can be regenerated
    thumbnails/<2 characters of the id>/<id>-<size>.png
    renditions/<2 characters of the id>/<id>/preview-<side>-q<quality>.jpg
    renditions/<2 characters of the id>/<id>/tiles/manifest.json
    renditions/<2 characters of the id>/<id>/tiles/<level>/<column>_<row>.jpg
  tmp/        writes in flight
```

- `<satellite>` is the satellite profile identifier (`goes-19`), or `unknown-satellite` when the reception has no
  profile. `<product type>` is the type the plugin gives (`emwin-text`, `image-abi`, `unhandled-dcs`, …).
- **The date** is the UTC time **of the product** when it carries one (an image's observation time, taken from its
  record), otherwise the UTC time of **reception**. The database reference says which one it is
  (`product_time_from_reception`); nothing is guessed from a time that cannot be read.
- Each product has a `.record` file beside it (a text of `key=value` lines: type, size, completeness, originating
  file, reception time, satellite). It lets the image index rebuild what was received if the database is lost.
- `derived/` is created by the tasks that fill it; nothing writes there yet. `cache/` holds the thumbnails and the
  renditions ([Cache and renditions](#cache-and-renditions)).

`storage.productsDir` places `products/` on another disk or folder (absolute path, or a folder name inside the data
root). The other areas stay in the data root. Products already written are not moved when it changes: they stay in
the folder where they were, and you can move them yourself while no reception is running. The database stores
paths **relative to the area**, so a moved folder only needs the option updated.

## What is stored

By default the station stores **the satellite images only** (`storage.keepOnlyImages`, task 255; the *Keep only
images* switch of Configuration → Storage): the `image-abi`, `image-nws` and `image-other` products, and everything
the image tasks make from them (thumbnails, renditions, enhanced, false colour and composed versions). The other
kinds of the broadcast (EMWIN text and graphics, text messages, DCS, other files, the original LRIT files of the
images) are dropped by the plugin as they arrive: they cost no write and no record (with the search database on, the EMWIN
text and the DCS messages are still decoded for it, task 386, and cost database rows of their own), and the products folder of a new station has no `emwin-*`, `text-*`, `unhandled-*` or `lrit-image`
folder. They are counted, not lost: the Dashboard shows *Not stored (images only)*
([where and how](../modules/swr-plugin-goes-hrit.md#images-only-reception)). The Advanced mode turns the switch off
and chooses the kinds one by one ([configuration](configuration.md#options)). A change applies when a reception starts.
What was stored before stays: the switch never deletes or hides a file; the retention policies do
([retention.md](retention.md)).

## Cache and renditions

Everything in `cache/` is made from the originals and can be deleted at any time, with the application running or
stopped: it is made again when it is asked for, and no original is touched. Per image:

| File | Made | Size measured on a full disk (5424 x 5424, channel 2, the most detailed) |
|---|---|---|
| Thumbnail (PNG, `images.thumbnailSize`) | After the image is indexed | Not measured |
| Preview (JPEG, `images.previewMaxSide`, `images.jpegQuality`) | After the thumbnail | 0.77 MB at 2048 pixels, quality 85 |
| Zoom tiles (JPEG, `images.tileSize`) | The first time the image is zoomed | 7.3 MB in 171 tiles of 512 pixels, quality 85 |

One image measured, on 2026-11-15; other channels and smaller images take less. The zoom tiles are the large part, so
they are the only ones deleted automatically: once a day the tiles of the images nobody zoomed for
`images.tilesKeepDays` days (7 by default) are removed. Previews and thumbnails stay until you clear the cache or until a
retention policy removes their image ([retention.md](retention.md)). The free-space guard counts the cache like any other file of
the volume; it never deletes anything.

## File names

Names come from the air and from plugins, so they are never used as received. Every name goes through an
allow-list: letters, digits, `.`, `_` and `-`; every other character becomes `_`; leading dots, underscores and
hyphens and trailing dots are removed (no hidden file, no `.` or `..`); a Windows device name (`CON`, `NUL`,
`COM1`…) gets a leading `_`; a name that would end in `.record` or `.part` gets a trailing `_`; at most 240 bytes
(64 for the satellite, plugin and product type), keeping a short extension; nothing usable left becomes `unnamed`.
A path separator can therefore never appear, and a file can never leave its directory.

**A name is never overwritten.** If the name exists:

| The file there | What happens |
|---|---|
| Same content (same size and SHA-256) | Nothing is written: the product is a duplicate, counted (`duplicates`), no new reference, no `product stored` event |
| Other content | The new product is stored as `name~1.ext`, `name~2.ext`, … (up to 9 999), counted (`renamed`) and logged in the Storage category |

## How a file is written

1. The product and its record are written to `tmp/` under a name ending in `.part`, flushed and synchronized to
   the disk.
2. Each is given its final name by a hard link (it fails if the name exists) and the temporary name is removed;
   where the file system has no hard links, or `tmp/` is on another volume, a rename or a copy next to the target is
   used. The product comes first, then its record.
3. The product and its record are marked **read-only** where the platform allows.
4. Only then the **database reference** is recorded (table `stored_files`: area, path, size, SHA-256 checksum,
   satellite, plugin, product type, product time, whether that time is the reception time, time stored,
   reception, layout version, and the parent file for derived versions) and the `product stored` event is
   published.

A crash at any point leaves either **no file** under the product's name or a **complete** one. A `.part` file is
never a product and never appears under `products/`. A file without a reference (a crash between 2 and 4, or a
database that was unavailable) is found again by re-indexing (task 088); a reference never exists without its file.
The identifier of a reference is derived from its area and path, so re-indexing cannot create a second one.

**At startup** every `*.part` file left in `tmp/` by an interrupted write is removed (the count is in the
log line `product store ready` and in the status). The recovery routine of task 158 will call the same function.

## Originals are immutable

The store has no operation that changes or deletes a stored file: it can only add. The `products/` files are read-only on
disk, the checksum recorded with each lets the integrity be verified, and retention ([retention.md](retention.md)), the only
deleter, is separate, explicit and off by default. Nothing in the guard below deletes either.

## Disk-space guard

`storage.minFreeMib` (default **512** MiB; `0` turns the guard off) is the free space the volume of the products
must keep. The store measures the free space at most every 5 seconds and subtracts what it writes in between.

| Free space | Level | State | Effect |
|---|---|---|---|
| At least twice the minimum | `ok` | Running | Products are stored |
| Less than twice the minimum | `low` | Warning (`storage.low_space`) | Products are stored; the log says so once |
| Less than the minimum, or a product that would leave less than the minimum | `exhausted` | Error (`storage.insufficient_space`) | The product is **not stored**: it is counted (`notStored`, and in `pipeline.products_lost`), the log says so once, reception continues, **nothing is deleted** |
| Not measurable, or minimum `0` | `unknown` | — | Nothing is refused |

When the space comes back, storing resumes and the log says so once. A change of `storage.minFreeMib` applies when
a reception starts.

## Reading the state

`GET /api/v1/storage/status` (no authentication needed on the allowed networks; it answers from memory): the state
with its reason, the data root and products directory, the layout version, the space (free, minimum, level), the
counters (`stored`, `storedBytes`, `duplicates`, `renamed`, `notStored`, `rejected`, `abandoned`, `referenced`,
`unreferenced`, `failedAttempts`, `orphansRemoved`) and the queue. `Warning` also appears when writes keep failing
(`storage.write_failing`: the store retries, the pipeline is held and acquisition is never blocked) or when files
are stored but the database does not take their references (`storage.reference_failing`: the files are safe).

## Reception quality history

The station keeps per-minute aggregates (minimum, mean, maximum, last value, samples, unavailable samples) of the numeric
reception and pipeline measurements in daily files, `metrics/YYYYMMDD.swq` in the data directory, for
`monitoring.qualityHistory.keepDays` days (default 30, 1 to 365), for the charts of the Reception Quality module
([how it works](../modules/app.md#quality-history)). It is **operational history, not received products**: it has its own
retention (a daily deletion of the files older than `keepDays`), it is not in the backup set, and the rule that nothing
received is deleted without an enabled retention policy does not apply to it.

**Memory first.** The minutes reach the disk every `monitoring.metricsHistory.flushMinutes` (default 10) and when the station
stops in order; a power cut loses at most that interval. Versions before task 423 wrote one database transaction a minute;
their rows are still shown and are deleted as they expire (the database file does not shrink by itself).

**Expected size.** About **42 bytes** for one measurement and one minute, less when the value did not change during the
minute. With the default prefixes (`pipeline.`, `reception.`) the station publishes 36 numeric measurements, so at most
(measured for 30 days on Windows x86_64, the others in proportion; not measured on a Raspberry Pi):

| `keepDays` | Size |
|---|---|
| 1 | 2.1 MiB |
| 30 (default) | 62 MiB |
| 90 | 190 MiB |
| 365 | 760 MiB |

The figures follow the number of series: a configured prefix that matches more measurements (`cpu.`, `memory.`, `storage.`)
grows the files in proportion, and the disk-space guard of the products does not watch them. Reception never waits for them:
with a disk that refuses, the minutes wait in memory (at most 1 500) and the oldest are dropped and counted
(`quality_history.dropped_minutes`).

## Related

[configuration.md](configuration.md) (`storage.*`), [recovery.md](recovery.md),
[../architecture/data-flow.md](../architecture/data-flow.md) (storage yields before processing),
[../architecture/decisions/ADR-006-persistence.md](../architecture/decisions/ADR-006-persistence.md).
