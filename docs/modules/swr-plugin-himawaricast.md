# swr-plugin-himawaricast

HimawariCast plugin (`crates/swr-plugin-himawaricast`), layer 3 ([modules.md](../architecture/modules.md)).
Epic 178; protocol: [himawaricast.md](../protocols/himawaricast.md).

## Purpose and state

Files and images of the HimawariCast broadcast. Delivered by task 369: the files from the datagrams and
their decompression; by task 373: the [products](#products) and their catalog; by task 374: the [stages](#stages), the
[plugin and pipeline](#plugin-and-pipeline), the profile of the transmitter ([swr-satellite](swr-satellite.md#built-in-profiles))
and the registration. Operator: [user guide](../user-guide/himawaricast.md).
**Nothing was ever received by this software**; the file layer is verified on datagrams and files received
by someone else in 2020, the layers below it on synthetic signals only (task 375 is the real reception).

## Layer and allowed dependencies

Layer 3: may use `swr-core`, `swr-dsp` (the DVB-S2 receiver), `swr-decoder` (DVB-S2 frames, transport stream, LRIT headers) and `swr-plugin` (the PNG encoder).
`proptest`, `sha2` and `miniz_oxide` in tests only. The feature `test-support` adds `testing`, the synthetic sender: files to
datagrams to the samples of the carrier. Enforced by `crates/app/tests/dependency_direction.rs`.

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

## Stages

`src/stages.rs`: adapters around the library components, stage contract 1.5, each through the conformance kit.

| Kind | Input → output | Component | Parameters | Status, well-known counters |
|---|---|---|---|---|
| `himawaricast.demod` | complex samples → soft bits, 64 800 per unit, one unit per frame, with Es/N0 | `swr_dsp::dvbs2::Receiver` | `max_offset_hz` (50 kHz–5 MHz, default 1 MHz; limited to what the sample rate leaves) | `LockLost` while not locked; frames synchronized, sync losses |
| `himawaricast.fec` | soft bits → base-band frames of 4 836 octets; one that stays wrong is delivered as `corrected: false` | `swr_decoder::dvbs2::FecDecoder` | `iterations` (5–100, default 50) | decoding errors |
| `himawaricast.transport` | base-band frames → payloads of the datagrams to 239.0.0.1:8001 (channel: PID; application: port) | `PacketExtractor`, `MpeExtractor` | none | packets received (datagrams), packets lost (sections incomplete or damaged) |
| `himawaricast.products` | datagrams → products, each followed by its record (`product-record`) | `FileAssembler`, `Worker` | none | files reconstructed, images received |

- A sample rate under two or over eight samples per symbol (5.17 to 20.7 MS/s) is refused at build
  (`himawaricast.invalid_configuration`). A frame of another modulation or code is dropped and counted.
- A gap in the samples or a frame that stays wrong discards the packet and the section it cuts, never the file: the
  file is lost only when a part that holds it is.
- **Products thread.** Checking, decompressing and encoding take seconds per observation, which on the decode thread
  would hold the demodulator back. `worker::Worker` runs them on `swr-hc-products`, one per running pipeline, started by the
  first file; files waiting are bounded by 32 MiB and products by 2, beyond which the stage waits; a product leaves with the next datagram. The flush waits
  for the last product. An image takes about 0.7 s (Core i7-7700K, loaded), so a stop with a whole observation open can
  pass the 5 s of the engine: the stop is then reported as forced and the images not made yet are lost. If the thread is missing the stage reports `himawaricast.products_thread`.
- No report cells: nothing in the application would read them, and the counters above are published by the engine.

## Plugin and pipeline

`src/plugin.rs`: version 0.1.0; the description says that no real signal was received; hardware requirements
5 172 296 S/s and 3.103 MHz (HC-RX-01), so an RTL-SDR is refused as `Unsupported`; validated platform Windows x86_64
only. Pipeline `himawaricast-reception`: `engine.convert` → `engine.dc_block` → `engine.frequency_shift` → the four stages.
The composition root registers the stages (`crates/app/src/plugins.rs`), the plugin and the catalog.

## Tests

| Test | Checks |
|---|---|
| `tests/fazzt.rs` | the reference set: 18 files announced, 474 content datagrams joined into the bzip2 stream of the manifest, bit exact; loss, repetition, order, interleaved files, bounds, refused fields; property: a file is delivered exactly when every part that holds it arrived; arbitrary datagrams |
| `tests/bzip2.rs` | files written by libbzip2; the three received files against the SHA-256 of the manifest; every cut and every changed bit of a file; the output bound; arbitrary octets |
| `tests/images.rs`, `src/segment.rs` | the three received segments: headers, place, samples equal to those of the file; ten synthetic segments in any order; missing, repeated, late and foreign segments; the LRIT form; superseded, evicted, too large; every contradiction; other files; properties: any name and any octets |
| `crates/app/tests/himawaricast_products.rs` | the received segments as `swr-image` reads them: listed under `himawari-9`, never under the transmitter; incomplete; navigation; thumbnail; the catalog |
| `tests/plugin.rs` | metadata and pipeline; the conformance kit on every stage; samples (Es/N0 8 dB, 100 kHz off, inverted) to the files sent; a gap in the samples costs only the files it cuts; reset; refused sample rates |
| `crates/app/tests/himawaricast_reception.rs` | the application's wiring, with the profile of JCSAT-2B: two received segments and another file, as a synthetic recording at 6 MS/s, from the IQ file source to the stored and indexed products |

Known gap: no received file has both its information and its content datagrams, so the join of the two is
tested with the real files cut into datagrams by the test.
