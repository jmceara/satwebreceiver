# swr-plugin-himawaricast

HimawariCast plugin (`crates/swr-plugin-himawaricast`), layer 3 ([modules.md](../architecture/modules.md)).
Epic 178; protocol: [himawaricast.md](../protocols/himawaricast.md).

## Purpose and state

Files and images of the HimawariCast broadcast. Delivered by task 369: the files from the datagrams and
their decompression; by task 373: the [products](#products) and their catalog. Not registered in the application yet (task 374): no pipeline of it can be started.
**Nothing was ever received by this software**; the file layer is verified on datagrams and files received
by someone else in 2020.

## Layer and allowed dependencies

Layer 3: may use `swr-core`, `swr-dsp`, `swr-decoder` (the LRIT headers) and `swr-plugin` (the PNG encoder).
`proptest`, `sha2` and `miniz_oxide` in tests only. Enforced by `crates/app/tests/dependency_direction.rs`.

## Files from datagrams

`fazzt::Datagram::parse` reads one UDP payload (rows HC-FZ-01 to -03): information, content or complete. It
refuses a length field that disagrees with the datagram, an unknown type, a part size other than 1 411
octets, a length above 16 MiB or above what the parts sent can hold, and a name that is not safe as a file
name (ASCII letters, digits, `.`, `_`, `-`, no leading dot).

`fazzt::FileAssembler` puts files together in any order of arrival and reports each once:

| Event | When |
|---|---|
| `Received` | every part that **holds** the file has arrived; the redundant parts (HC-FZ-05) are not waited for and not used |
| `Incomplete` | the *complete* datagram, two minutes without a datagram of the file, the bounds, or `finish` closed it with a part missing; the name is absent when no information datagram arrived. The data is discarded |

- Bounds: 64 open files and 64 MiB buffered; the file idle the longest is closed first.
- Age is counted in datagrams (263 per second of the broadcast), never by a clock, so a recording gives the
  same files at any speed.
- The identifiers of the last 256 closed files are remembered: a late datagram opens nothing.

## Decompression

`bzip2::decompress(data, limit)` restores a file of one stream or several (HC-FILE-01). Every block and
stream checksum is verified, the output is bounded, and a file that fails gives an error and no data. The
obsolete randomized blocks are refused. Why it is the project's own code:
[dependencies.md](../development/dependencies.md#bzip2-task-369).

## Products

`images::Products::push(name, octets)` takes a received file, still compressed; `next_product()` gives the ready
products one at a time, each with its record (`swr-product-record/1`); `finish()` closes what is open.

| Product type | Contents |
|---|---|
| `himawari-hrit-image`, `himawari-lrit-image` | one image per band, observation and form (HC-FILE-02, -03), `IMG_DK01<band>_<time>.png`, 16-bit grayscale with the counts unchanged and 10 significant bits (`sBIT`, HC-FILE-07) |
| `himawari-segment` | a segment as received: its image is over 36 Mi samples or its PNG over 32 MiB (what `swr-image` and a file unit hold), or the file could not be used (status `not-extracted` and the reason) |
| `himawaricast-grid`, `-observations`, `-winds`, `-other` | other files as received, with `himawaricast.contents=as received, not decoded` |

- **What is believed.** `segment::SegmentName` reads band, form, time and number from the name; `segment::Segment` the
  headers. A segment is used only when name, segment record, line, size and number of octets agree with each other and
  with the segments already there.
- **Memory.** A whole observation is open at once, 14 bands of 15 MB, so the segments wait compressed. Every segment is
  decompressed twice: to be checked when it arrives, and when its image closes. Bounds: 54 images, 128 MiB; beyond, the
  oldest observation closes.
- **Closing** (`image.closed`): `complete`; `superseded`, 30 minutes of observation time older than the newest
  segment; `evicted`; `end-of-stream`. No clock is used. Missing segments are 0 and named in the record as in
  [swr-image.md](swr-image.md#incomplete-images). A segment that comes later is ignored.
- **Satellite.** `HIMAWARI-9`, the operational one; no file says which Himawari made it.

Limits:

- **The visible band at 1 km (11 000 × 11 000) is not put together**: its segments are stored as received. The same
  observation comes as an image in the LRIT form at 5 km.
- **No physical values.** The data function is kept in the record, but `swr-image` reads at most 10 bits and separate
  lines, and these functions declare 16 bits and end their lines with a carriage return: the viewer shows counts.

The catalog (`catalog/himawaricast.json`) describes every product type and the 15 band codes.

## Tests

| Test | Checks |
|---|---|
| `tests/fazzt.rs` | the reference set: 18 files announced, 474 content datagrams joined into the bzip2 stream of the manifest, bit exact; loss, repetition, order, interleaved files, bounds, refused fields; property: a file is delivered exactly when every part that holds it arrived; arbitrary datagrams |
| `tests/bzip2.rs` | files written by libbzip2; the three received files against the SHA-256 of the manifest; every cut and every changed bit of a file; the output bound; arbitrary octets |
| `tests/images.rs`, `src/segment.rs` | the three received segments: headers, place, samples equal to those of the file; ten synthetic segments in any order; missing, repeated, late and foreign segments; the LRIT form; superseded, evicted, too large; every contradiction; other files; properties: any name and any octets |
| `crates/app/tests/himawaricast_products.rs` | the received segments as `swr-image` reads them: listed under `himawari-9`, never under the transmitter; incomplete; navigation; thumbnail; the catalog |

Known gap: no received file has both its information and its content datagrams, so the join of the two is
tested with the real files cut into datagrams by the test.
