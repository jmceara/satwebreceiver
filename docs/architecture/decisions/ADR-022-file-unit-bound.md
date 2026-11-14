# ADR-022 — A separate bound for file units

- **Status:** Accepted (option B approved by the project owner on 2026-11-14)
- **Date:** 2026-11-14 (task 229)

## Context

Every data unit of the pipelines has a maximum size fixed when it is created; the largest any unit may
declare is `swr_core::MAX_UNIT_BOUND`, 16 MiB ([swr-core](../../modules/swr-core.md#data-units)). File
units (`FileUnit`) carry the products to the product sink, and since task 085 the images of the GOES-R
HRIT broadcast as lossless PNG. On the 40-minute capture of task 200 the visible (channel 2) full disk at
local noon encodes to 14 927 327 octets, 89 % of the bound; DEFLATE level 9 saves 3.5 %. An image whose
PNG exceeds the bound is not delivered (`encoding_failures`), so a busy daytime full disk can be lost.
The worst case is known from the protocol: the largest image of the broadcast is 5 424 × 5 424 samples of
8 bits (LRIT-IMG-09, [lrit.md](../../protocols/lrit.md#image-products)); if it does not compress, its PNG
is about 29.5 MB.

Options compared in task 229: raise
`MAX_UNIT_BOUND` for every unit (A); a separate bound for file units with a byte budget on the product
queue (B); products split into parts reassembled by the sink and the store (C); another lossless format
(D, only moves the limit); tiles or per-segment images (E, breaks one image per channel and region).

## Decision

Option B.

- **`MAX_FILE_UNIT_BOUND` = 32 MiB** for `FileUnit` only: the uncompressed size of the largest image of
  the broadcast (29 419 776 octets) plus the PNG overhead, rounded up to a power of two. Sample, bit,
  frame and packet units keep `MAX_UNIT_BOUND` (16 MiB): nothing on the sample path changes.
- A file unit is allocated at its bound, and every producer gives the exact size of its product, so the
  larger bound costs nothing for small products.
- The image handler's encoded-image limit defaults to `MAX_FILE_UNIT_BOUND`: every image within the
  documented maxima is delivered whatever its content.
- **The product store queue gets a byte budget** besides its count bound: a product that would take the
  queued octets past the budget is refused (the sink holds it and the pipeline waits, as for a full
  queue: never the receiver), except into an empty queue, so a product larger than the budget is still
  stored. Default 64 MiB (two worst-case images).
- A stage declares, on its output port, the largest unit it really emits: the file reconstruction stage
  declares the larger of its file limit and the largest product of its handlers.

## Consequences

- Memory of the product path is bounded in octets: at most the byte budget in the store queue (or one
  product above it), the sink's held products (at most 2) and its pending product, and the units of one
  stage output. Encoding the worst-case image (an incompressible 5 424 × 5 424 image, PNG 29 429 898
  octets) peaks at 72.4 MiB, measured by task 229
  ([swr-plugin-goes-hrit.md](../../modules/swr-plugin-goes-hrit.md#image-processing)); on a Raspberry Pi 3
  (1 GB) with three open images of 28 MiB this stays under 200 MB for the image path.
- `MAX_FILE_UNIT_BOUND` is a new public constant of `swr-core`; `FileUnit::with_bound` accepts up to it.
  Consumers assessed: the GOES HRIT handlers (EMWIN, text, image, raw delivery), the file reconstruction
  stage, the product sink of `app` and the product store of `swr-storage`. No REST, WebSocket, JSON or
  SQLite contract changes.
- Products larger than 32 MiB (16-bit images of the largest size, none on the broadcast) are still
  refused and counted: the bound is a maximum, not a promise for every future format.
