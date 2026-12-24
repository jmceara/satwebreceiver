# swr-plugin-meteor-lrpt

Meteor-M LRPT plugin (`crates/swr-plugin-meteor-lrpt`), layer 3 ([modules.md](../architecture/modules.md)).
Epic 182; protocol: [meteor-lrpt.md](../protocols/meteor-lrpt.md).

## Purpose and state

Reception of the LRPT downlink of the Meteor-M satellites. Delivered by task 289: the protocol parameter
set of the link, the demodulator (IQ to soft symbols) and the link decoder (soft symbols to corrected
frames with quality metrics). Delivered by task 290: the packet decoder (corrected frames to source
packets), the MSU-MR segment decompression and the channel images of a pass with marked gaps. Delivered
by task 291: the stage adapters ([Stages](#stages)), the plugin metadata and pipeline
([Plugin and pipeline](#plugin-and-pipeline)), the satellite profiles of Meteor-M N2-3 and N2-4
([swr-satellite](swr-satellite.md#built-in-profiles)) and the registration in the application: the plugin
is listed by the Plugin Manager and a pipeline instance of it runs, storing the decoded packets of a pass.
Delivered by task 302: the channel images of a pass as lossless PNG products with their records, stored and
indexed in the gallery and the reception history ([Pass products](#pass-products)), and the product catalog
of the plugin. Delivered by task 303: the start and stop of an instance on the predicted passes
([app.md](app.md#pass-gate)). Delivered by task 304: the RGB composite of a pass ([RGB composite](#rgb-composite)) and the
[user guide](../user-guide/meteor-lrpt.md); Meteor-M N2-3 and N2-4 are not declared compatible
([compatibility.md](../operations/compatibility.md)). The epic was closed on 2026-11-25 with two items open: a
real pass of N2-3 or N2-4 (the Level 2 test and the first OQPSK reference set) and open item O4 of the
protocol document.

## Layer and allowed dependencies

Layer 3: `swr-core`, `swr-dsp`, `swr-decoder` and `swr-plugin`; `proptest` and the conformance kit of
`swr-plugin` in tests only. Enforced by `crates/app/tests/dependency_direction.rs`.

## Protocol parameter set

`src/protocol.rs` is the only place where a protocol value is written; every constant and type cites its
row of [meteor-lrpt.md](../protocols/meteor-lrpt.md) (`tests/protocol_rows.rs` fails otherwise).

| Item | Rows |
|---|---|
| `SYMBOL_RATE`, `ROLL_OFF` | LRPT-MOD-02, LRPT-MOD-03 |
| `Modulation` (`Qpsk`, `Oqpsk`), `LrptMode::QPSK_72K`, `LrptMode::OQPSK_72K` | LRPT-MOD-01, LRPT-MODE-01, LRPT-FEC-02 |
| `MODE_NAMES` (`qpsk-72k`, `oqpsk-72k`), `LrptMode::named` | LRPT-MODE-01 |
| `code()`: K = 7, polynomials `1111001` and `1011011` (newest bit most significant), second output inverted | LRPT-FEC-01, LRPT-FEC-03 |
| `sync_pattern(mode)`: the coded marker, 52 symbols at offset 12 | LRPT-SYNC-01, LRPT-SYNC-02 |
| `correction_config(mode)`: 1020-octet block, CCSDS randomizer, RS(255,223) × 4 in the conventional basis | LRPT-FRM-01, LRPT-RAND-01, LRPT-RS-01/02/03 |
| `TRANSFER_FRAME_OCTETS`, `FRAME_VERSION`, `INSERT_ZONE_OCTETS`, `MPDU_OCTETS`, `NO_HEADER_POINTER`, `MAX_FRAME_RATE` | LRPT-VCDU-01/02/03 |
| `PACKET_VERSION`, `PACKET_TYPE`, `IDLE_APID`, `MAX_PACKET_OCTETS`, `SEQUENCE_CYCLE`, `FIRST_IMAGE_APID`, `IMAGE_CHANNELS` | LRPT-PKT-01/02/03 |
| `SEGMENTS_PER_LINE`, `BLOCKS_PER_SEGMENT`, `BLOCK_SIDE`, `SEGMENT_WIDTH`, `IMAGE_WIDTH`, `SEGMENT_HEADER_OCTETS`, `SEGMENT_QFM`, `DAY_MS`, `LINE_BLOCK_PERIOD_MS` | LRPT-IMG-01/02/03/06 |
| `BASE_QUANTIZATION`, `DC_CODE_COUNTS`, `DC_SYMBOLS`, `AC_CODE_COUNTS`, `AC_SYMBOLS`, `ZIGZAG`, `quantization_table(q)` | LRPT-IMG-04/07/08 |

A satellite profile names its mode by `MODE_NAMES` in its transmission's `modeReference` (task 291); the
values of a mode are not repeated in profiles.

## Demodulator

`demod::Demodulator::new(&mode, &DemodConfig)`, `process(&iq, &mut soft) -> count`, `max_outputs(n)`,
`estimates()`. Steps, each an `swr-dsp` block ([swr-dsp.md](swr-dsp.md#demodulation)):

| Step | Block | Default (`DemodConfig::new(rate)`) |
|---|---|---|
| Working rate | `ResamplerChain` to `samples_per_symbol × 72 000` | 2 samples per symbol (144 kS/s), 60 dB |
| Gain control | `Agc` | 10 ms attack and decay |
| Matched filter | `root_raised_cosine` + `Fir` | roll-off of the mode (0.5), 16 symbols |
| Carrier recovery and Doppler tracking | `QpskCostasLoop`, on the filtered samples | 0.008 rad/sample, damping √2/2, ±8 kHz; lock window 4096 samples, on 0.30 / off 0.20 |
| Offset QPSK only | `InPhaseDelay` of half a symbol (1 sample) | — |
| Symbol timing | `SymbolSync` (Mueller & Müller, complex decisions) | 0.002 rad/symbol, ±0.5 %; lock window 4096, on 0.82 / off 0.80 |
| Soft symbols | `SoftQuantizer` over the in-phase then the quadrature value of each symbol | mean magnitude 44, time constant 4096 |

The input rate must be an integer number of samples per second. The output is two soft symbols per channel
symbol, independent of how the input is split (test). `DemodEstimates` are **estimates**: carrier lock and
indicator, carrier offset averaged over the last window (tuning error plus Doppler), timing lock and
indicator, symbol-rate deviation.

**Design choices measured on the reference recording** (2026-11-25):

- Carrier loop **after** the matched filter. Before it (the order of the GOES-R HRIT chain), the loop sees
  the unfiltered noise of 2 samples per symbol: at 0.004 rad/sample 912 frames were valid, and at 0.006 or
  0.008 only 275 (mean Viterbi error rate 9 %). After the filter, 0.004 gives 916 and 0.008 gives 922.
- Bandwidth 0.008 rad/sample: synthetic QPSK at Es/N0 10 dB per component is acquired within 72 000 samples
  (0.5 s) for offsets up to ±3.3 kHz (the largest Doppler shift, LRPT-RX-04, plus margin), where 0.004 needs
  up to 4 s. Larger offsets (tuning error) are not guaranteed: the frequency correction of the receiver
  must keep the offset within ±3.3 kHz plus Doppler.

## Link decoder

`link::LinkDecoder::new(&mode, &LinkConfig)`, `push(&soft, &mut |frame| …)`, `metrics()`. The
synchronization thresholds default to those of the GOES-R HRIT chain (search 8, track 16, confirm 2,
tolerate 4, slip window 2), the same 52-symbol coded marker.

- **Four phases.** `FrameSync` resolves the 180° ambiguity; a second synchronizer works on the stream with a
  90° rotation undone (`(i, q) → (q, −i)` per channel symbol). Frames are taken from the first to lock. When
  the active one misses a marker or loses the lock while the other tracks markers, the other takes over (a
  90° slip of the carrier loop, observed once on the reference recording). In the NRZ-M modes only the
  phase modulo 180° is meaningful.
- **Offset QPSK at 90° and 270°** (task 305). The demodulator re-aligns the components by delaying the
  in-phase one; when its carrier loop settles at 90° or 270° the roles are swapped, the wrong component is
  delayed and the pairs come out a whole symbol apart, `(−q[n−1], i[n])` (up to sign), which no rotation
  undoes. In the OQPSK modes the second synchronizer therefore works on the re-paired stream
  `(im[n−1], −re[n])`, one soft symbol late (the last frame of a stream may be one symbol short and not
  delivered). Which phase the loop settles at depends on the data and the carrier offset: before the fix
  a structured synthetic pass with an offset of 500 Hz or more gave no frame (found by task 291).
- **Correction** is `swr_decoder::correction::ConcatenatedDecoder` configured by
  `protocol::correction_config`: no change to `swr-decoder` was needed ([swr-decoder.md](swr-decoder.md#error-correction)).
  `CorrectedFrame` carries the 892-octet transfer frame, the decoder result (Viterbi corrections,
  Reed-Solomon corrections and failures, valid flag), the synchronization information and the phase. An
  invalid frame's data is never to be used as valid.
- **Metrics** (`LinkMetrics`): lock state of the active synchronizer; phase of the last frame; the decoder
  totals (frames, valid, corrected, uncorrectable, Viterbi corrections and channel symbols, Reed-Solomon
  corrections); Viterbi error rate of the last frame and the mean (`mean_error_rate()`, **estimates**);
  **frames lost**, from the 24-bit frame counter of the valid frames per virtual channel (a step larger
  than the frame slots elapsed plus one is a reset, not counted); the counters of both synchronizers;
  hand-overs.

Input is untrusted: arbitrary values and splits are fuzzed (property test, 24 cases) and give the frames of
the unsplit input. Storage is allocated at construction.

## Packets

`packets::PacketDecoder::new(&PacketConfig)`, `push_frame(data, valid, &mut |packet| …)`, `metrics()`,
`reset()`. The demultiplexer and the packet extractor of [swr-decoder](swr-decoder.md#packets) configured
with the LRPT rows; `swr-decoder` needed no change.

- An invalid frame (`CorrectedFrame::result.valid` false) is counted (`uncorrectable`) and its octets are
  never read. A valid frame goes through the demultiplexer (892 octets, version field 1, rate bound
  8.79 frames/s); its gap is handed to the extractor, which drops the partial packet.
- The **2-octet insert zone** after the primary header is skipped; the remaining 884 octets are the
  `M_PDU` (LRPT-VCDU-02). No CRC; idle APID 2047; packets up to 4 096 octets.
- `LrptPacket { virtual_channel, apid, sequence_count, data, missing_before }`: `data` is the user data
  after the 6-octet primary header (no copy).
- **Losses** are counted on the sequence counter shared by every APID (LRPT-PKT-03): a step of `d` > 1 is
  `d − 1` packets lost, whatever their APIDs. The extractor's per-stream loss figures assume one counter per
  APID and are not reported. `PacketMetrics`: frames, uncorrectable, rejected, lost (frame counter),
  packets, `packets_lost` with `lost_estimate` (frames lost in a number that can hold a full counter
  cycle), idle, invalid headers, boundary errors. All measured.

## MSU-MR decompression

`msumr::SegmentHeader::parse(data)` reads the 14-octet header (LRPT-IMG-02): `is_image()` (LRPT-IMG-03),
`segment_index()` (first block number / 14, refused when not a multiple of 14 below 196), `time_ms()` (day
field × 86 400 000 + ms of day). `msumr::SegmentDecoder::new()` builds the Huffman tables once;
`decode(quality, data, &mut [u8; 896])` decodes the 14 blocks of a segment into 8 rows of 112 pixels
(LRPT-IMG-04, LRPT-IMG-07, LRPT-IMG-08) and allocates nothing.

- Huffman decoding by code length (T.81 F.2.2.3); DC differences chained over the segment from 0; end of
  block and runs of 16 zeros; dequantization in zig-zag order.
- Inverse DCT in `f64`, separable, with `cos(kπ/16)` written out as constants and a fixed order of
  operations, so a segment decodes to the same octets on every platform; +128, rounded, within 0…255.
- Errors (`SegmentError`): `Quality` (outside 1…100), `Truncated` (data ends inside a block), `InvalidCode`,
  `Overflow` (a coefficient or run beyond the 64th). A segment that fails is missing as a whole: nothing of
  it is placed.

**Checked against libjpeg.** `tests/data/meteor-lrpt/tools/make-msumr-vectors.py` encodes ten synthetic
112 × 8 strips (flat, gradients, checkerboards, edges at 0 and 255, noise, cloud-like texture) with libjpeg
at quality factors 25 to 100, checks that the tables libjpeg wrote are those of `protocol.rs`, and records
libjpeg's own decoding (`tests/common/msumr_vectors.rs`). This decoder gives the same pixels within one
level: 111 of 8 960 pixels differ by 1 (libjpeg uses an integer transform), none by more.

## Channel images

`image::ChannelImages::new(&ImageConfig)`, `push(apid, data) -> SegmentOutcome`, `channels()`,
`channel(n)`, `line_blocks()`, `first_time_ms()`, `latest_time_ms()`, `counters()`, `reset()`.

- One `ChannelImage` per MSU-MR channel seen (APIDs 64–69, channels 1–6): 1568 pixels wide, 8-bit
  grayscale, 8 lines per line block, growing during the pass. `coverage()` holds one bit per segment of
  each line block (`FULL_BLOCK` when complete); `received(block, segment)`, `segments_received()`,
  `segments_missing()`.
- **Line blocks** come from the segment time (LRPT-IMG-06), not from the sequence counter: the first
  segment placed is block 0; a later one is the block of the latest new time plus the elapsed time in
  1 231-ms periods, rounded (a jitter of up to ±615 ms stays in its block); the difference is taken within
  ±12 h so a day field that stays 0 crosses midnight. All channels share the blocks: every image of a pass
  has the same size and the same lines, which is what the RGB composition of the Image Manager needs
  ([swr-image](swr-image.md#rgb-composition)); a channel that appears late is created at the common size.
- **Gaps are marked, never filled**: a segment not received or not decodable leaves 0 pixels and a clear
  bit; a block whose time never arrives is a full gap. Nothing is interpolated.
- `SegmentOutcome`: `Placed { channel, block, segment }` (what the stage of task 291 publishes as progress),
  `NotImage` (telemetry APID 70 and others), `Invalid(Header | Tables | Position | Data(SegmentError))`,
  `OutOfRange` (before block 0, or beyond `max_line_blocks`), `Duplicate` (the first copy is kept).
  `ImageCounters` count each.
- `ImageConfig`: `max_line_blocks` (1…8 192, default 1 024: about 21 minutes, longer than any pass; it bounds
  the memory, 12.5 KB per block and channel) and `line_block_period_ms` (100…10 000, default 1 231).

Input is untrusted: arbitrary packets, segments and frames are fuzzed (property tests) and never panic nor
grow the images beyond their bound.

### Constellation

Task 413. `Demodulator::set_constellation(Arc<SymbolSnapshot>)` makes the demodulator offer the complex symbols after the
timing loop (the decisions the soft quantizer takes) to a [`SymbolSnapshot`](swr-core.md#symbol-snapshot), the same
mechanism as the GOES HRIT soft-symbol stage: one atomic load per block while nobody asked, a copy of at most 1 024
symbols after a reader's request and at most every 200 ms, never blocking or allocating; the soft symbols that leave the
stage are identical with or without it (test `link.rs`). `Reports::constellation` is the snapshot,
`DemodFactory::with_constellation` hands it to the stages it builds (and `reset` keeps it). The composition root reads it
([app](app.md)): the points are normalized by the component amplitude `A` so that the ideal points are `(±1, ±1)`, the
lock is the carrier and timing loops both locked, and the MER (calculated, only while locked) decides each point to
`(±A, ±A)` with signal `2A²`; it is the same `pipeline.mer_db` measurement and the `pipelines.constellation` channel
(`modulation: "qpsk"`). Cost (`cargo bench -p swr-plugin-meteor-lrpt --bench constellation`, noise at 180 kS/s):

| Machine | No constellation | Attached, nobody asks | A reader after every block (upper bound) |
|---|---|---|---|
| PC (Windows, x86_64) | 0.90 % of a core | 0.82 % | 0.86 % |
| Raspberry Pi 4 (`pi-station`, app running, `nice` 10) | 2.45 % | 2.45 % (−0.1 %) | 2.46 % (+0.1 %) |
| Raspberry Pi 3 (`pi-station-4`) | 5.2–6.0 % | 5.4–5.9 % | 5.4–5.9 % |

Cases interleaved, best of seven runs of 20 s of signal. The Pi 4 difference is under 0.5 %; on the PC and the Pi 3 the three cases differ by ±9 % and
±4 % in both directions between runs (clock and code placement), so no cost is measurable: the unrequested path is one atomic load per block of 10 000
samples and a copy of 1 024 symbols happens at most every 200 ms.

## Stages

Task 291. `src/stages.rs`: adapters around the library components, no signal processing of their own. Every
stage implements stage contract 1.5, allocates its buffers at build (the image stage grows the channel
images by line block and allocates one part of the packets product per `part_octets` of packets, about once
per pass) and passes the conformance kit of `swr-plugin`.

| Kind | Input → output | Component | Parameters | Report cell, well-known counters |
|---|---|---|---|---|
| `meteor-lrpt.demod` | complex samples → soft symbols (two per channel symbol, 144 000/s) | `Demodulator` | `mode`, `samples_per_symbol` (2–8, even, default 2), `carrier_bandwidth` (rad/sample, default 0.008), `max_offset_hz` (default 8 000) | `DemodEstimates` (**estimates**); `LockLost` while the carrier loop is not locked |
| `meteor-lrpt.link` | soft symbols → transfer frames of 892 octets, valid and uncorrectable (`corrected`), with the Viterbi corrections, the error-rate estimate and the phase as ambiguity index | `LinkDecoder` | `mode`, `search_threshold`, `track_threshold`, `confirm`, `tolerate`, `slip_window` (the defaults of `LinkConfig`) | `LinkMetrics`; frames synchronized, decoding errors, sync losses; `LockLost` when the lock is lost |
| `meteor-lrpt.packets` | transfer frames → whole source packets (channel: virtual channel; application: APID; in-band gap on the shared counter) | `PacketDecoder` | none | `PacketMetrics`; packets received, packets lost |
| `meteor-lrpt.images` | source packets → products (the packets of the pass, then its channel images at the flush) | `ChannelImages` | `part_octets` (1–32 MiB, default 8 MiB) | `ImageProgress`: assembler counters, line blocks, segments received and missing per channel, last segment placed, images written and failed; images received (`ImagesReceived`) |

The `mode` parameter (`qpsk-72k` or `oqpsk-72k`, default `oqpsk-72k`) is filled by the composition root from
the satellite profile of the instance (`crates/app/src/meteor_lrpt.rs`: the `modeReference` of the first
transmission for `meteor-lrpt` goes to the stages `demod` and `link`, unless the instance sets the parameter
itself). A mode the plugin does not have is refused when the parameters are resolved.

**Products of task 291.** The image stage writes the decoded packets of the pass as its original product:
type `lrpt-packets`, the packets as transmitted (primary header and user data, self-delimiting through the
length field) concatenated in reception order, in parts `lrpt-packets-NNN.ccsds` of at most `part_octets`,
written when full and at the end of the stream, each followed by its product record (`swr-product-record/1`:
`product`, `type`, `status` — `incomplete` when packets of the part were lost —, `size`, `lrpt.part`,
`lrpt.packets`, `lrpt.packets_lost`). The channel images are delivered by task 302
([Pass products](#pass-products)).

## Pass products

Task 302. At the end of a pass (the flush of the image stage: the end of the stream, or the operator's stop) the
stage writes, after the last packets part, each channel image of the pass followed by its record, then starts the
next pass with no image (`ChannelImages::reset`). One image per call when the output holds two units; the stage
version is 1.1.0, the plugin's 0.2.0 (capability `image-products`, output `lrpt-image`).

- **Image**: product type `lrpt-image`, name `lrpt-channel-<N>.png` (the store numbers a name already used), a lossless
  8-bit grayscale PNG of `swr_plugin::png` ([swr-plugin.md](swr-plugin.md#png-encoder); moved there from the GOES-R
  HRIT plugin in its own commit, so both plugins share one encoder), 1568 pixels wide, 8 lines per line block of the
  pass; all the images of a pass have the same size. Missing segments are 0 (`image.fill_value=0`), never filled.
  The unit is `complete` when the record's status is. Limit: the raw image plus 0.1 % and 64 KiB, within the 32 MiB
  of a file unit.
- **Record** (`src/pass_image.rs`, `swr-product-record/1`, the keys of the GOES-R HRIT image records that the Image
  Manager reads, [swr-image.md](swr-image.md#incomplete-images)): `product`, `type`, `status`, `reason` (incomplete
  only), `size`, `image.channel` (the MSU-MR channel number), `image.format=png`, `image.columns`, `image.lines`,
  `image.bits_per_pixel`, `image.png_bit_depth`, `image.fill_value`, `image.segments` (line blocks × 14),
  `image.segments_received`, `image.missing_lines` and `image.missing_line_count` (line blocks with no segment, as
  merged ranges, at most 64 then `+N-more-ranges`), `image.missing_areas` (below), `source.apid`,
  `lrpt.instrument=MSU-MR`, `lrpt.line_blocks`, `lrpt.segments_missing_edges`, `lrpt.segments_missing_inside`,
  `lrpt.onboard_time_first_ms` and `lrpt.onboard_time_last_ms` (segment time of the first and the latest line block:
  day field × 86 400 000 + ms of the day).
- **Partial line blocks** (a block with some segments missing, the case of a lost packet): each run of missing
  segments is a rectangle in `image.missing_areas`, `x0-x1:y0-y1` in pixels, inclusive, merged with the same run of
  the block above; at most 40 areas then `+N-more-areas`, so the value stays within the 1 024 characters a stored
  record value keeps. **Decision**: the coverage keys described only whole lines; the received segments of a
  partial block are data and must not be hidden, so the keys were **extended** with this optional key rather than
  marking the whole block missing. A reader that does not know the key ignores it (the record format stays
  `swr-product-record/1`); `swr-image` reads it since this task.
- **Status of a pass image.** A pass is joined and left mid-stream, so the segments missing **before the first** and
  **after the last** received segment (transmission order: line block, then segment) are the **edges** of the pass,
  which are normal; any other missing segment is **inside**. The image is `complete` when nothing is missing inside
  (its edge gaps are still marked as missing areas), `incomplete` otherwise with `reason=segments missing inside the
  pass; left 0`; both counts are in the record. An image with no segment received cannot exist (a channel appears
  with its first segment).
- **No observation time is claimed.** The time scale of the onboard time (UTC or Moscow time) and the date are not
  verified (the day field is 0 on the reference recording, LRPT-IMG-06), so no `image.time_utc` is written: the
  index uses the reception time and flags it (`time_from_reception`). No `image.satellite` either: the image is
  indexed under the satellite of the reception's profile (unknown without one).
- **Encoding on the decoder thread.** The images are encoded at the end of the pass on the thread of the stage, about
  1 MB of pixels per channel on the reference recording; a 15-minute pass is about 9 MB per channel. Measured for the
  reference recording only; task 303 (pass-gated reception) decides whether a long pass needs the encoder thread the
  GOES-R HRIT handler uses (task 298).

**Product catalog** (`catalog/meteor-lrpt.json`, `PRODUCT_CATALOG`, format `swr-product-catalog/1`,
[swr-image.md](swr-image.md#product-catalog)): the kinds `lrpt-image` and `lrpt-packets`, no virtual channel and no
nominal repeat (passes); **no MSU-MR channel** is described: the wavelengths are not in the protocol document and a
value that is not verified is left out. The composition root registers it beside the GOES-R HRIT catalog
(`crates/app/src/plugins.rs`, `catalogs()`).

**End to end** (`crates/app/tests/meteor_lrpt_pass_products.rs`): a synthetic pass through the image stage of the
registry, the product sink, the store with the database and the image index: the gallery lists three images (status,
size, channel, coverage), the reception lists its four products. The reference recording played from the IQ file
source (written as a `SigMF` `ci16_le` copy of its `data` chunk, an instance with no satellite and the mode
`qpsk-72k`) through the instance manager, measured 2026-11-25 on Windows `x86_64`, dev profile (27 s):

| Channel | Status | Size | Segments received / expected | Regions |
|---|---|---|---|---|
| 1 | incomplete | 1568 × 680 | 1 168 / 1 190 | lines 0–7 (the block before the first frame); area 560–1455 × 504–511 (the 8 lost packets) |
| 2 | complete | 1568 × 680 | 1 176 / 1 190 | areas 0–1343 × 0–7 (12 segments before the first frame) and 1344–1567 × 672–679 (2 after the last) |
| 5 | complete | 1568 × 680 | 1 176 / 1 190 | lines 672–679 (the block after the last frame) |

The packets 3 604 with 8 lost and the images received 3, as task 290 measured.

Report cells (`src/report.rs`) hold the last value a stage published, at most once per monitoring interval;
a stage never waits for a reader (a publication is skipped while one holds the cell). No monitoring
measurement reads them. Since task 310 the application reads them for the **link quality summary** of each reception
(`crates/app/src/meteor_link.rs`, [app.md](app.md#pass-gate)): lock fractions, carrier offset range, frame, packet and image counts,
the Viterbi error rate (an estimate) and the coverage of each channel, stored with the reception and carried by the validation report.

## RGB composite

Task 304, [ADR-037](../architecture/decisions/ADR-037-composition-of-pass-images-with-known-gaps.md). The plugin may not depend on
`swr-image-proc`: a composite is made from the **stored** channel images by the RGB composition of the Image Manager
([swr-image.md](swr-image.md#rgb-composition)). The channel images of a pass have no region (and no satellite without a profile): the
three sources belong together because they carry **one reception** identifier, and the scan of a channel image is the originals of its
reception. A channel that is incomplete with every missing part listed (`image.missing_lines`, `image.missing_areas`) composes; the
composite carries the gaps of every source and is stored `incomplete` when one is. Built-in example `meteor-lrpt-2-2-1`
(`swr_image_proc::compose::examples`): channel 2 as red and green, channel 1 as blue, each stretched by 5 % at both ends; an example,
not a calibrated product (the wavelengths of the channels are not verified in the protocol document).

**Reference pass** (`ext_the_reference_pass_from_the_iq_file_source_ends_as_indexed_channel_images`, external, run 2026-11-25 on
Windows `x86_64`, dev profile): the recipe of the example on channels 2, 2 and 1 resolved through the reception (the operator's
resolution finds the three roles) and stored: 1 568 × 680 RGB, indexed `incomplete` (channel 1), coverage known with 4 regions (the
2 areas of channel 2 and the first line block and the lost area of channel 1), 1.7 s for the save. The picture was looked at: a
coast with its barrier islands and cloud bands (it looks like the North Sea coast of the Netherlands; not georeferenced, so not
verified), land yellow-green, water dark blue, clouds white; the lost area of
channel 1 is a yellow band (blue = 0) that the viewer covers. `SWR_COMPOSITE_OUT=<folder>` keeps a copy of the composite.

## Plugin and pipeline

Task 291. `src/plugin.rs`. `MeteorLrptPlugin::new(satellites)` declares the 13 items of the plugin contract:
identifier and protocol `meteor-lrpt`, version 0.2.0 (0.1.0 before task 302), the satellites of the profiles that declare a
transmission for the protocol (given by the composition root), capabilities `demodulation`,
`frame-synchronization`, `error-correction`, `packet-reconstruction`, `image-assembly`, `image-products` (task 302), hardware requirements 144 000 S/s (2 samples per symbol × 72 000) and 108 kHz
(`72 000 × 1.5`, LRPT-RX-03), no plugin parameter, outputs `lrpt-packets`, `lrpt-image` (task 302) and `product-record`, no
dependency, validated platform Windows `x86_64` (the platform the tests ran on). Pipeline
`meteor-lrpt-reception`: source → `engine.convert` → `engine.dc_block` → `engine.frequency_shift` →
`demod` → `link` → `packets` → `images` → product sink, one chain; sample links on the processing queue,
decoded data on the decode queues, products on the product queue. `stage_factories(&Reports)` gives the
four factories; the composition root registers them beside the GOES ones (`crates/app/src/run.rs`).

## Reference recording

Set `meteor-m2-lrpt-iq-72k-third-party` ([catalogue](../../tests/data/meteor-lrpt/README.md)), Meteor-M N2
mode (`QPSK_72K`), 105.4 s at 187 500 S/s. Test
`tests/reference_recording.rs` (ignored by default, external file):

```text
cargo test -p swr-plugin-meteor-lrpt --test reference_recording -- --ignored --nocapture
```

Measured 2026-11-25, Windows `x86_64`, dev profile (about 25 s):

| Figure | Value |
|---|---|
| Frames delivered / valid / uncorrectable | 924 / 922 / 2 (both at the 90° slip at 78 s) |
| Frames lost (counter) | 2; counters 638 822 to 639 745 = 922 valid + 2 lost |
| Reed-Solomon corrections | 50 symbols in 2 frames |
| Mean Viterbi error rate (estimate) | 2.7·10⁻⁴ |
| Phase hand-overs | 1 |
| Carrier offset (estimate) | +1817 Hz at 10.5 s to −455 Hz at 105 s: Doppler of about −24 Hz/s, tracked |
| Transfer frames | AOS version field 1, spacecraft 0, virtual channel 5 (LRPT-VCDU-01) |

The test asserts at least 900 valid frames, at most 4 uncorrectable, a mean error rate below 0.2 % and the
counter continuity. No independent decoder was run on this recording (none is installed on the
development machine); the Reed-Solomon check of every frame and the contiguous frame counter are the
evidence.

**Through the pipeline stages** (task 291, test `ext_meteor_m2_reference_recording_through_the_pipeline_stages`,
measured 2026-11-25, same machine and profile): the four stages built by their factories with mode
`qpsk-72k`, units of the Raspberry Pi 3 block size, give the figures of the library components below:
3 604 packets with 8 lost, 3 520 segments, 85 line blocks, the same segments per channel, one packets part
marked incomplete.

**Channel images** (task 290, test `ext_meteor_m2_reference_recording_decodes_to_channel_images`, measured
2026-11-25, same machine and profile; `SWR_LRPT_IMAGE_DIR=<folder>` writes the images as PGM files):

| Figure | Value |
|---|---|
| Packets | 3 604: APID 64 1 168, 65 1 176, 68 1 176, 70 (telemetry) 84; 8 lost (shared counter), all of APID 64, with the 2 uncorrectable frames; no invalid header, no boundary error |
| Segments | 3 520 placed, 0 invalid, 0 undecodable, 0 duplicate, 0 out of range; quality factors 71 to 100 |
| Images | channels 1, 2 and 5, each 1568 × 680 (85 line blocks) |
| Gaps | channel 1: 22 segments (the first block, sent before the first frame, and the 8 lost packets); channel 2: 14 (12 before the first frame, 2 after the last); channel 5: 14 (the last block, after the last frame) |
| Line blocks | 85 distinct segment times, steps of 1 232 and 1 228 ms only, so each time is its own block |

The images were inspected: coast of the Netherlands and Germany under cloud bands, channel 5 (infrared)
with inverted contrast, the gap of channel 1 a single marked strip. A separate prototype of the decoder
(written for this task in Python with `numpy`, outside the repository, with its own transform) gives the
same images within 2 levels on fewer than 0.5 % of the pixels (it rounds the scaled table and the samples
half to even). It is not an independent decoder; the libjpeg vectors are the independent check of the
decompression. The test pins a fingerprint of each image so that any change of the decoded pixels is seen.

## Tests

| File | What |
|---|---|
| `tests/link.rs` | Synthetic streams of both modes (test transmitter in `tests/common`): four phases, a dropped and a damaged frame (lost and uncorrectable counts), the whole chain from IQ (2.5 samples per symbol, offset 1.5 kHz falling 300 Hz/s, timing offset 0.3, Es/N0 8 dB per component) for QPSK and OQPSK, block-split independence, refusals, fuzzing |
| `tests/msumr.rs` | Decompression against the libjpeg vectors (within one level), the quality scaling, the segment header, malformed segments (quality, truncation, invalid code, overflow), fuzzing of the compressed-data parser (arbitrary data and damaged segments) |
| `tests/images.rs` | Synthetic passes built from the vectors (`tests/common/pass.rs`: packets with the shared counter, telemetry and idle packets, `M_PDU`s and frames with the insert zone): a complete pass with both counters wrapping, lost and uncorrectable frames and a block never sent (exactly the segments of the damaged frames are missing, the rest equal libjpeg's pixels), a pass joined in the middle, growth during the pass, the line-block clock (midnight, range, jitter, a late channel, duplicates, malformed segments), configuration refusals, fuzzing of the frame and segment paths |
| `tests/plugin.rs` | Plugin metadata and registration, hardware requirements, the pipeline chain and its factories, refusal of an unknown mode and of a non-integer rate, the conformance kit for each of the four stages, whole packets and the packets product (parts, record, lost packets), the profile mode selecting the demodulation and coding (a signal decoded only with its own mode, both modes), the four stages chained giving exactly the output of the library components on a synthetic pass (OQPSK), the structured pass in both modes with carrier offsets and a Doppler ramp |
| `src/pass_image.rs` | The record of a pass image: a full pass, gaps at the edges (complete), partial blocks inside (areas, merged downwards; incomplete), nothing received, summarized lists within a stored value, the exact record text |
| `tests/plugin.rs` (task 302) | The image stage writes each channel image equal to the library's pixels (PNG read back, CRC checked) with its record; gaps inside and at the edges of a pass; each pass ends with its own images; the chained stages deliver the library's images |
| `tests/protocol_rows.rs` | Every protocol item cites an existing row |
| `tests/reference_recording.rs` | The reference recording to corrected frames, to channel images, and through the four stages (external, ignored by default) |

The OQPSK mode of Meteor-M N2-3 and N2-4 is verified on synthetic signals only, and the packet and image
rows on Meteor-M N2 only: no recording of N2-3 or N2-4 exists yet (needs the station's own 137 MHz antenna).

**Offset QPSK on a structured pass** (task 305): `a_structured_pass_decodes_in_both_modes_with_carrier_offsets_and_a_doppler_ramp`
(`tests/plugin.rs`) decodes the synthetic pass in both modes at 500 Hz (15 dB), −3 kHz (10 dB) and 1.5 kHz
falling by 300 Hz/s (8 dB); without the re-paired synchronizer the OQPSK cases give 0 of 37 frames.
`tests/link.rs` feeds each phase as the demodulator of the mode delivers it (`common::offset_phase` for OQPSK).

## Errors

`LinkError` (`Configuration`, `Dsp`, `Decoder`); code `meteor_lrpt.invalid_configuration`, also the code
of a stage build refusal (`BuildError`, naming the parameter).
