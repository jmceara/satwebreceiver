# swr-plugin-meteor-lrpt

Meteor-M LRPT plugin (`crates/swr-plugin-meteor-lrpt`), layer 3 ([modules.md](../architecture/modules.md)).
Epic 182; protocol: [meteor-lrpt.md](../protocols/meteor-lrpt.md).

## Purpose and state

Reception of the LRPT downlink of the Meteor-M satellites. Delivered by task 289: the protocol parameter
set of the link, the demodulator (IQ to soft symbols) and the link decoder (soft symbols to corrected
frames with quality metrics). Delivered by task 290: the packet decoder (corrected frames to source
packets), the MSU-MR segment decompression and the channel images of a pass with marked gaps. All are
library components with tests. Not yet delivered (task 291): the stage adapters for the pipeline engine,
the plugin metadata, satellite profiles, pass-based reception, storing and indexing the images (with which
the RGB composition of the Image Manager applies) and registration in the application. Until then the plugin
does not run in the application and is not listed by the Plugin Manager.

## Layer and allowed dependencies

Layer 3: `swr-core`, `swr-dsp`, `swr-decoder` (and `swr-plugin`, which joins with the stage adapters of
task 291); `proptest` in tests only. Enforced by `crates/app/tests/dependency_direction.rs`.

## Protocol parameter set

`src/protocol.rs` is the only place where a protocol value is written; every constant and type cites its
row of [meteor-lrpt.md](../protocols/meteor-lrpt.md) (`tests/protocol_rows.rs` fails otherwise).

| Item | Rows |
|---|---|
| `SYMBOL_RATE`, `ROLL_OFF` | LRPT-MOD-02, LRPT-MOD-03 |
| `Modulation` (`Qpsk`, `Oqpsk`), `LrptMode::QPSK_72K`, `LrptMode::OQPSK_72K` | LRPT-MOD-01, LRPT-MODE-01, LRPT-FEC-02 |
| `code()`: K = 7, polynomials `1111001` and `1011011` (newest bit most significant), second output inverted | LRPT-FEC-01, LRPT-FEC-03 |
| `sync_pattern(mode)`: the coded marker, 52 symbols at offset 12 | LRPT-SYNC-01, LRPT-SYNC-02 |
| `correction_config(mode)`: 1020-octet block, CCSDS randomizer, RS(255,223) × 4 in the conventional basis | LRPT-FRM-01, LRPT-RAND-01, LRPT-RS-01/02/03 |
| `TRANSFER_FRAME_OCTETS`, `FRAME_VERSION`, `INSERT_ZONE_OCTETS`, `MPDU_OCTETS`, `NO_HEADER_POINTER`, `MAX_FRAME_RATE` | LRPT-VCDU-01/02/03 |
| `PACKET_VERSION`, `PACKET_TYPE`, `IDLE_APID`, `MAX_PACKET_OCTETS`, `SEQUENCE_CYCLE`, `FIRST_IMAGE_APID`, `IMAGE_CHANNELS` | LRPT-PKT-01/02/03 |
| `SEGMENTS_PER_LINE`, `BLOCKS_PER_SEGMENT`, `BLOCK_SIDE`, `SEGMENT_WIDTH`, `IMAGE_WIDTH`, `SEGMENT_HEADER_OCTETS`, `SEGMENT_QFM`, `DAY_MS`, `LINE_BLOCK_PERIOD_MS` | LRPT-IMG-01/02/03/06 |
| `BASE_QUANTIZATION`, `DC_CODE_COUNTS`, `DC_SYMBOLS`, `AC_CODE_COUNTS`, `AC_SYMBOLS`, `ZIGZAG`, `quantization_table(q)` | LRPT-IMG-04/07/08 |

A satellite profile (task 291) selects a mode; the values of a mode are not repeated in profiles.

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
| `tests/protocol_rows.rs` | Every protocol item cites an existing row |
| `tests/reference_recording.rs` | The reference recording to corrected frames and to channel images (external, ignored by default) |

The OQPSK mode of Meteor-M N2-3 and N2-4 is verified on synthetic signals only, and the packet and image
rows on Meteor-M N2 only: no recording of N2-3 or N2-4 exists yet (needs the station's own 137 MHz antenna).

## Errors

`LinkError` (`Configuration`, `Dsp`, `Decoder`); code `meteor_lrpt.invalid_configuration`.
