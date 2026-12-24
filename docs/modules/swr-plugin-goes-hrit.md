# swr-plugin-goes-hrit

GOES-R HRIT plugin (`crates/swr-plugin-goes-hrit`), layer 3, a protocol plugin crate
([modules.md](../architecture/modules.md#dependency-rules)). Protocol: [goes-hrit.md](../protocols/goes-hrit.md);
component decisions: [goestools-analysis.md](../protocols/goestools-analysis.md#component-decisions);
requirement: [goes-hrit.md](../requirements/goes-hrit.md).

## Purpose and state

Delivered: the typed protocol parameter set, the demodulator as six pipeline stages, IQ to soft symbols
(task 078), frame synchronization, soft symbols to aligned frames with the lock state (task 079), error
correction, frames to corrected VCDUs with their statistics (task 080), frame decoding by virtual channel
(task 081), packet reconstruction (task 082), LRIT/HRIT file reconstruction with the product handler
contract (task 083), EMWIN processing with the shared product output (task 084), message and text processing
with the raw delivery of the kinds whose content format is not documented (task 169,
[Message and text processing](#message-and-text-processing)), and the plugin metadata, its
reception pipeline and the registration in the application (task 168, [Plugin and pipeline](#plugin-and-pipeline)):
the plugin is listed by the Plugin Manager and its pipeline runs from the Pipeline Manager. Rice-compressed image
files are decompressed (task 202, [File reconstruction](#file-reconstruction)) and assembled into images, delivered as
lossless PNG with their metadata, incomplete ones filled and marked (task 085, [Image processing](#image-processing)).

## Layer and allowed dependencies

Layer 3. `swr-core`, `swr-dsp`, `swr-decoder` and `swr-plugin`; enforced by
`crates/app/tests/dependency_direction.rs`. External: `miniz_oxide` (raw DEFLATE of the EMWIN archives, task 084, and
the zlib stream of the PNG images, task 085, [dependencies.md](../development/dependencies.md); the PNG encoder itself is
`swr_plugin::png` since task 302, re-exported as `png`). Feature `test-support` (tests and benchmarks only, never in the
binary): `demod::testing::StageChain`, a driver that runs the six stages the way an execution unit does.

## Protocol parameter set

`src/protocol.rs`: the only place where a protocol value of the demodulator is written. Each constant cites
its row of [goes-hrit.md](../protocols/goes-hrit.md) in its documentation; `tests/protocol_rows.rs` fails when
a constant cites no row or a row the document does not have, and when another source file of the crate
writes one of the values.

| Item | Value | Row | Status of the row |
|---|---|---|---|
| `Modulation::Bpsk` | BPSK | HRIT-MOD-01 | confirmed |
| `SYMBOL_RATE` | 927 000 symbols/s | HRIT-MOD-02 | confirmed |
| `PulseShape::RootRaisedCosine` | square-root raised cosine | HRIT-MOD-04 | confirmed |
| `ROLL_OFF` | 0.3 (matched filter default) | HRIT-MOD-05 | divergent (D1) |
| `ROLL_OFF_IMPLEMENTATIONS` | 0.5 (Goestools, SatDump) | HRIT-MOD-05 | divergent (D1) |
| `MIN_SAMPLES_PER_SYMBOL` | 2 | HRIT-MOD-07 | derived |
| `SYMBOL_RATE_TOLERANCE` | ±0.2 % (timing loop bound default) | O1 | open item |
| `SoftSource::InPhase` | real part of the recovered symbol | HRIT-MOD-08 | implementation only |
| `SYNC_MARKER` | `0x1ACFFC1D` | HRIT-SYNC-01 | confirmed |
| `SYMBOLS_PER_BIT` | 2 (rate 1/2) | HRIT-FEC-01 | confirmed |
| `CONSTRAINT_LENGTH` | 7 | HRIT-FEC-02 | confirmed |
| `POLYNOMIAL_G1`, `POLYNOMIAL_G2` | `1111001`, `1011011` (newest bit on the most significant coefficient) | HRIT-FEC-03, HRIT-FEC-04 | implementation only, verified by HRIT-SYNC-04 |
| `CADU_BITS` | 8 192 | HRIT-FRAME-01 | confirmed |
| `PHASE_AMBIGUITIES` | 2 | HRIT-SYNC-03 | implementation only |
| `CODED_SYNC_SKIP`, `coded_sync_pattern()`, `frame_symbols()` | coded symbols 12–63 of the marker; 16 384 symbols per frame | HRIT-SYNC-04 (with HRIT-FEC-07), HRIT-FRAME-01 | implementation only, verified on the recordings |
| `DIFFERENTIAL` | NRZ-M decoding after Viterbi | HRIT-FEC-07 | implementation only, verified end to end (task 080) |
| `CVCDU_OCTETS`, `VCDU_OCTETS` | 1 020 octets after the marker; 892 after Reed-Solomon | HRIT-FRAME-02, HRIT-VCDU-07 | confirmed |
| `PN_POLYNOMIAL`, `PN_INITIAL_STATE` | x⁸ + x⁷ + x⁵ + x³ + 1, all ones; over the whole CVCDU, restarted per frame | HRIT-RAND-01, HRIT-RAND-02 (HRIT-RAND-03) | confirmed |
| `RS_N`, `RS_K`, `RS_INTERLEAVE_DEPTH` | 255, 223, 4 (octet `j` in codeword `j mod 4`) | HRIT-RS-01, HRIT-RS-03 (HRIT-RS-10) | confirmed; order implementation only, verified |
| `RS_FIRST_ROOT`, `RS_ROOT_SPACING` | 112, 11 | HRIT-RS-05, HRIT-RS-06 | confirmed |
| `RS_FIELD_POLYNOMIAL`, `RS_DUAL_BASIS_EXPONENT` | x⁸ + x⁷ + x² + x + 1; dual basis of `{γ^i}`, `γ = α^117` | HRIT-RS-09 | implementation only, verified on the recordings (task 080) |
| `VCDU_VERSION`, `FILL_VIRTUAL_CHANNEL` | 1; virtual channel 63 | HRIT-VCDU-01, HRIT-VCDU-03 | confirmed |
| `VCDU_SPARE_MUST_BE_ZERO` | false: the 7 signalling bits are not a validity check | HRIT-VCDU-06 | divergent (D7) |
| `MPDU_OCTETS`, `NO_HEADER_POINTER` | 886 octets; first-header pointer 2047 = no header in the zone | HRIT-MPDU-01, HRIT-MPDU-03 | confirmed |
| `PACKET_VERSION`, `PACKET_TYPE`, `PACKET_HEADER_OCTETS`, `IDLE_APID`, `MAX_PACKET_OCTETS` | 0, 0, 6 octets, APID 2047, 6 + 8 192 octets | HRIT-PKT-01–03, HRIT-PKT-05, HRIT-PKT-08 | confirmed |
| `CRC_POLYNOMIAL`, `CRC_INITIAL`, `CRC_OCTETS` | 0x1021, 0xFFFF, last 2 octets of the user data | HRIT-XPORT-01 | confirmed |
| `TRANSPORT_HEADER_OCTETS` | 10 (file counter, file length in bits) | HRIT-XPORT-03 | confirmed |

`HritSignal::GOES_R` groups the physical-layer values and `HritCoding::GOES_R` the channel coding; the
factories take them, so nothing else in the crate carries a protocol value. The LRIT values (file types, record
types, NOAA product identifiers) are in `src/lrit.rs`, each citing its row of [lrit.md](../protocols/lrit.md),
checked the same way by `tests/protocol_rows.rs`. Nothing differs between GOES-16,
GOES-18 and GOES-19 at these layers.

## Demodulator

`src/demod/` (`mod.rs` kinds, parameters, defaults; `stage.rs` adapters; `telemetry.rs` estimates).
`demod::factories(&signal, &telemetry)` gives the six `StageFactory` values, in chain order, preceded in a
pipeline by `engine.convert` (native IQ to `cf32`). Each stage wraps one block of
[swr-dsp](swr-dsp.md#demodulation) and does no signal processing of its own.

| Kind | Block | Ports | Parameters (default) |
|---|---|---|---|
| `goes-hrit.rate` | `ResamplerChain` of the rate planner (task 063) to `samples_per_symbol × symbol_rate`, with `transition_aliasing` (task 239: aliases only above 80 % of the working Nyquist frequency, which the matched filter removes) | `complex` → `complex` | `samples_per_symbol` 2–4 (2), `attenuation_db` 40–100 (60) |
| `goes-hrit.agc` | `Agc` | `complex` → `complex` | `attack_s`, `decay_s` 1e-4–1 s (0.01) |
| `goes-hrit.carrier` | `CostasLoop` (BPSK) | `complex` → `complex` | `loop_bandwidth` 1e-4–0.05 rad/sample (0.004), `damping` 0.1–4 (0.707), `max_offset_hz` 0–400 kHz (120 kHz) |
| `goes-hrit.matched_filter` | `root_raised_cosine` + `Fir` (task 062) | `complex` → `complex` | `roll_off` 0.1–1 (`ROLL_OFF`, 0.3), `span_symbols` 4–64 (16: 33 taps at 2 samples per symbol) |
| `goes-hrit.timing` | `SymbolSync`: Mueller & Müller, 8-tap 128-phase MMSE interpolator designed over ±0.4 cycles/sample | `complex` → `complex`, one per symbol | `loop_bandwidth` 1e-4–0.05 rad/symbol (0.001), `damping` (0.707), `max_deviation` 1e-4–0.05 (`SYMBOL_RATE_TOLERANCE`, 0.002) |
| `goes-hrit.soft_symbols` | `SoftQuantizer` | `complex` → `soft_symbols` | `target_mean_abs` 8–100 (44), `time_constant_symbols` 64–1 048 576 (4 096) |

No parameter is live: the loops and filters are designed at build, a change needs a restart. Description
keys follow `stage.<kind>.<key>`; their texts are in the translation catalog of the interface.

**Order and rates.** The order is that of the reception chain of the protocol document: gain control, carrier
recovery, matched filter, timing. The rate stage refuses an input below `samples_per_symbol × symbol_rate`
(and below HRIT-MOD-07); the working rate is never above the input rate, so every port is bounded by the
profile's `blockSizeSamples` plus `BLOCK_MARGIN` (64); a longer unit is a data error. The matched filter needs
a whole number of samples per symbol (it refuses to build otherwise). Output rates: the working rate after
`goes-hrit.rate`, the symbol rate after `goes-hrit.timing`.

**Cost and quality on a recorded reception (task 239).** `cargo bench -p swr-plugin-goes-hrit --features
test-support --bench reception` with `SWR_IQ_FILE` naming a `cf32_le` recording at 3 MS/s (optional
`SWR_IQ_SECONDS`, `SWR_IQ_BLOCK`, `SWR_SOFT_OUT`) runs the demodulator, frame synchronization and error
correction over it and prints the cost per stage and the quality. Raspberry Pi 4 (Cortex-A72 at 1.8 GHz,
Rust 1.100.0, 2026-11-15), 150 s of GOES-19 received on the owner's station (Airspy Mini, 450 002 944
samples, not in the repository), ns per input sample and share of one core in real time:

| Stage | After session 1 of task 239, units of 32 768 | Final, units of 4 096 |
|---|---|---|
| `goes-hrit.rate` | 26.1 | 22.5 |
| `goes-hrit.agc` | 15.9 | 4.6 |
| `goes-hrit.carrier` | 17.8 | 8.6 |
| `goes-hrit.matched_filter` | 12.4 | 10.9 |
| `goes-hrit.timing` | 24.6 | 13.3 |
| `goes-hrit.soft_symbols` | 3.6 | 1.2 |
| Demodulator | 105.3 (31.6 %) | 62.6 (18.8 %) |
| Error correction | 64.2 (19.3 %) | 12.3 (3.7 %) |
| Frames, valid | 8 486, 8 486 | 8 486, 8 486 |
| Viterbi channel error rate | 1.8007 % | 1.8012 % |
| Reed-Solomon symbols corrected | 24 | 25 |

The gains: one loop update per group of samples in the gain control, the carrier loop, the timing loop
and the soft quantizer ([swr-dsp](swr-dsp.md#demodulation)); units that fit the processor's cache
([engine catalog](swr-pipeline.md#engine-catalog)); the vector Viterbi decoder
([swr-decoder](swr-decoder.md#error-correction)). The quality is unchanged: the same frames, the error
rate within 0.0005 percentage point. Live on the owner's Raspberry Pi 4 (10 min each, back to back): the
whole process used 51.3 % of one core (signal unit 25.7 %, decode unit 8.4 %) against Goestools' 71.1 %
(goesrecv demodulator 35.3 %, decoder 19.8 %), with no sample loss and a lower channel error rate
([../hardware/airspy.md](../hardware/airspy.md), task 239).

**Loop defaults, chosen on the recordings.** With the timing loop at 0.005 rad/symbol and the carrier loop at
0.008 rad/sample, the nominal recording showed 99 symbol slips in 60 s and the marginal one 273 in 20 s;
0.002/0.008 removed every slip; 0.001/0.004 (Goestools' timing bandwidth) gave the highest agreement with
goesrecv on both (below). The narrower carrier loop acquires large offsets more slowly
([swr-dsp](swr-dsp.md#demodulation): 50 kHz in 0.13 s, 100 kHz in 0.54 s at Es/N0 10 dB), well within the
offsets of the station (2.1 kHz measured on GOES-19 with the Airspy Mini).

**Lock thresholds** (constants of `demod`): carrier on 0.25 / off 0.15 over 4 096-sample windows; timing on
0.82 / off 0.80 over 8 192-symbol windows. Indicators measured on the recordings:

| Recording | Carrier indicator | Timing indicator | Locked |
|---|---|---|---|
| nominal | 0.53 | 0.86 | both |
| marginal (nominal + noise σ 25) | 0.44 | 0.84 | both |
| degraded (no usable signal) | −0.04 | 0.72 | neither |
| noise (LNA unpowered) | 0.00 | 0.77 | neither |

The timing indicator separates less (π/4 ≈ 0.785 for white noise), hence the longer window.

**Discontinuity.** A unit marked as following a gap resets what depends on sample continuity (resampler and
matched-filter histories, the symbol position) and keeps the tracking estimates (level, carrier frequency,
symbol rate), from which the loops re-acquire; the marker is carried to the next output.

**Loss of lock** is a condition, not an error: `goes-hrit.carrier` and `goes-hrit.timing` report
`StageStatus::LockLost` while their indicator says unlocked (after the first window), the engine derives the
`Warning` state from it ([swr-pipeline](swr-pipeline.md#states)), and the stages keep producing one soft
symbol per symbol period.

### Soft-symbol units

The contract consumed by tasks 079 and 080 (link kind `soft_symbols`, unit `SoftBitsUnit` of
[swr-core](swr-core.md)):

| Property | Value |
|---|---|
| Element | `i8`, one per channel symbol (a coded bit of the rate-1/2 code), in time order |
| Value | `clip(round(Re y · 44 / L), −127, 127)`, `L` the mean `|Re y|` over about 4 096 symbols: mean magnitude 44 (goesrecv's own scale on the nominal recording: 44.4), −128 never produced |
| Sign | the sign of the in-phase component. The 0°/180° ambiguity is not resolved here: which sign means bit 1 is decided by frame synchronization (task 079, HRIT-SYNC-03) |
| Unit size | gathered from the short units of the signal unit ([engine catalog](swr-pipeline.md#engine-catalog)) until another input of the same size would pass `blockSizeSamples + 64` symbols (the bound); written earlier at a discontinuity and at the end of the stream; no frame alignment |
| Rate | `SampleUnit::rate` = 927 000 (nominal symbol rate) |
| Header | `sequence` per stage from 0, `time` of the first input unit gathered, `discontinuity` carried from the input: on the unit that starts at the gap and, as the stage contract asks for the next output, on the unit gathered before it (a marker one unit early makes frame synchronization re-acquire once more) |

### Estimates

`Telemetry` (one cell per set of stages, created by the caller with the reporting interval: the profile's
monitoring interval in task 168). Each stage counts its input samples and stores its estimates once per
interval, with relaxed atomic stores: never per unit, no lock, no allocation, no log. `snapshot()` gives
`DemodulatorEstimates`; **every value is an estimate** and must be labeled so wherever it is shown; a value
not yet measured is `None`.

| Field | Stage | Meaning |
|---|---|---|
| `signal_level_dbfs`, `gain_db` | agc | Mean input magnitude before gain control (dBFS) and the gain applied |
| `carrier_offset_hz` | carrier | Loop frequency averaged over the last lock window |
| `carrier_lock_indicator`, `carrier_locked` | carrier | Indicator of the last window; decision with hysteresis |
| `symbol_rate_offset_ppm` | timing | Symbols out per sample in over the interval, relative to nominal (resolution 1/(symbol rate × interval): 1.1 ppm at 1 s) |
| `timing_lock_indicator`, `timing_locked` | timing | As for the carrier |
| `soft_symbol_level` | soft_symbols | `L` above |
| `updates` | all | Publications since the cell was created |

Spectrum-based SNR and signal quality are task 055; the level and the carrier offset are monitoring
measurements ([Plugin and pipeline](#plugin-and-pipeline)).

**Constellation (task 228).** The cell also holds a `SymbolSnapshot` ([swr-core](swr-core.md#symbol-snapshot)),
reached with `Telemetry::constellation()`. The `soft_symbols` stage offers it each complex input unit
before quantization (one call; no port, no stage, no change to the pipeline graph, ADR-017 unchanged): a
copy of at most 1 024 symbols is made only after a reader's request and at most every 200 ms, never
blocking or allocating. `Telemetry::clear` forgets the frame. The reader is the composition root
(`crates/app/src/constellation.rs`): on each poll it takes the frame and asks for the next one, while a
GOES HRIT pipeline exists (since task 413 the same reader also serves the Meteor LRPT demodulator, [swr-plugin-meteor-lrpt](swr-plugin-meteor-lrpt.md#constellation)). From a frame it computes, for BPSK, the amplitude `A` (mean `|re|`), the points
normalized by `A`, the lock state (carrier and timing both locked) and, only while locked, the
**modulation error ratio** `MER = 10·log10(Σ|ideal|² / Σ|point − ideal|²)` with each point decided to
`±A` on the real axis. MER is published as the measurement `pipeline.mer_db` (dB, provenance
`calculated`, with history; unavailable without a pipeline, without a recent frame (3 s) or while
unlocked) and with the frame on the `pipelines.constellation` channel
([swr-api](swr-api.md#channels)). The monitor polls once per sample of its fast group and the channel
every 200 ms while a client is subscribed; both share the newest frame. On the nominal reference
recording: 150 frames, MER median 3.1 dB against an Es/N0 of 2.94 dB estimated from the soft symbols by
moments (the recording is a low-SNR one), the two clusters overlapping but distinct (in-phase density near
±1 about 3.5 times the density near 0), soft symbols bit-exact with a chain without the view, and the
same processing time (15.0 s and 15.1 s).

## Validation with the reference recordings

`crates/app/tests/goes_hrit_demodulation.rs` (external data, `#[ignore]`; [testing.md](../development/testing.md)):
each recording of [tests/data/goes-hrit](../../tests/data/goes-hrit/README.md) is read through the IQ file
source of the SDR-HAL (3 MS/s `ci16_le`), converted like `engine.convert` and run through the six stages with
their defaults (Raspberry Pi 4 profile, 32 768-sample units).

```
cargo test -p satwebreceiver --release --test goes_hrit_demodulation -- --ignored --nocapture
```

**Comparison with goesrecv.** The expected vectors are goesrecv's soft bits of the nominal recording
(`goes19-hrit-softbits-nominal`) and the frames it decoded (`frames.csv`). For each decoded frame the two
streams are aligned (offset searched over ±60 000 symbols for the first frame, then ±48 around the previous
one, both polarities) and the share of equal hard decisions over its 16 384 symbols is measured. Two
demodulators never agree exactly on a noisy signal (goesrecv's own channel symbol error rate here is about
2.7 %: Viterbi corrections median 436 per frame); the tolerance is set on that agreement:

| Set | Tolerance | Measured (2026-11-13) |
|---|---|---|
| nominal | every decoded frame inside our stream; ≥ 99.9 % of frames agree at ≥ 98 %; median ≥ 98.5 %; at most 2 alignment changes; both locks at the end | 3 371 / 3 371 frames, min 98.68 %, 5th percentile 98.97 %, median 99.13 %, no alignment change |
| marginal (`nominal-awgn25`, first 20 s of nominal plus noise; reference: goesrecv on nominal) | ≥ 1 000 frames; ≥ 99.9 % at ≥ 95 %; median ≥ 96 %; at most 2 alignment changes; both locks | 1 116 frames, min 96.07 %, median 96.63 %, none |
| degraded, noise | carrier unlocked and reported `LockLost` (noise: both stages) | as required |
| all four | soft-symbol count within the manifest bounds (927 000/s ± 0.2 %), no data error | nominal 55 620 016 (goesrecv 55 620 018), marginal 18 540 003, degraded 27 813 754, noise 9 275 070 |

Estimates at the end of the nominal recording: carrier offset +2.09 kHz, symbol rate within the 11 ppm
resolution of a 100 ms interval, signal −54.7 dBFS. Es/N0 estimated from the soft symbols (second and fourth
moments): 2.9 dB nominal, 1.7 dB marginal.

**Roll-off (divergence D1).** The same recording with the matched filter at 0.3 and at 0.5: Es/N0 estimate
2.92 dB and 2.81 dB; agreement with goesrecv (which uses 0.5) median 99.13 % and 99.37 %. The official 0.3
gives the higher signal-to-noise ratio, as a matched filter should. Task 080 measured the channel error rate
after decoding ([Error correction](#error-correction)): 2.380 % with 0.3 against 2.522 % with 0.5 on the nominal
recording, 4.194 % against 4.390 % on the marginal one, every frame decoded with both; the default stays 0.3.

**Throughput.** In the test, file read included: 3.0× real time (Windows x86_64, Intel Core i7-7700).
`cargo bench -p swr-plugin-goes-hrit --features test-support --bench demodulator` (synthetic signal at
3 MS/s, release; it prints the time of each stage): before task 239, 94 ns per input sample on the
computer (Rust 1.99.1, 2026-11-13) and 215 ns, 64.6 % of one core, on a Raspberry Pi 4 (Rust 1.100.0,
2026-11-15), where the live signal unit used about 80 % of one core and a lowered ARM clock lost samples
(task 238). After task 239 on the Raspberry Pi 4: **95 ns per input sample, 3.5× real time, 28.5 % of one
core** (working rate 24, gain control 13.5, carrier 15.8, matched filter 11, timing 22, soft symbols 3.5);
per-stage figures and the changes in [swr-dsp.md](swr-dsp.md#simd-kernels). The live comparison with
Goestools on the same station is recorded in [../hardware/airspy.md](../hardware/airspy.md).

**Image encoding and the decode queue.** An ABI image is encoded to PNG when it closes; on a Raspberry Pi 4 a
full-disk image takes 5–6 s. Done in the decode unit, the link from the signal unit filled, the processing queue
reached 100 % and acquisition dropped blocks each time an image closed (task 238, then measured again on a Pi 4
fed by SpyServer, task 298); every dropped block left a segment missing, and the full-disk images (so the false
colour product, which needs channels 2 and 13 complete) were discarded as incomplete. Since task 298 the encoding
runs on its own thread (`swr-img-encode`, see the image handler below); the decode unit only hands the
samples over. Raising `decodeQueueCapacity` in `processing.profileOverrides` stays a valid margin for other
stalls.

## Frame synchronization

Task 079. `src/frame_sync.rs`: the stage `goes-hrit.frame_sync` wraps the generic synchronizer of
[swr-decoder](swr-decoder.md#frame-synchronization) with the parameter set: the coded sync pattern
(`coded_sync_pattern()`, row HRIT-SYNC-04: the marker HRIT-SYNC-01 NRZ-M encoded and convolutionally encoded
with HRIT-FEC-02/03/04; symbols 12–63, 52 symbols), frames of `frame_symbols()` = 8 192 bits × 2 = 16 384
symbols (HRIT-FRAME-01, HRIT-FEC-01) starting at the first symbol of the coded marker, both polarities
resolved (HRIT-SYNC-03). `tests/frame_sync.rs` checks that the computed pattern is the one written in the
protocol document.

**Position in the chain.** The protocol document puts frame synchronization on the coded stream (HRIT-SYNC-02):
the stage takes the soft symbols of task 078 and needs nothing of task 080 before it; the boundary stays where
the document puts it.

| Port | Kind | Unit |
|---|---|---|
| input | `soft_symbols` | `SoftBitsUnit` of task 078, at most `blockSizeSamples + 64` symbols |
| output | `frames` (attribute `unit_size` 16 384) | `FrameUnit` |

**Frame units** (consumed by task 080): 16 384 bytes, each an `i8` soft symbol, from the first symbol of the
coded marker; negated when the marker was found inverted, so every frame carries the canonical pattern (the
NRZ-M state before the marker becomes 0 in every frame); `sync_errors` = marker distance of the frame as
delivered (0–52; above the track threshold for a frame delivered on a tolerated miss); `ambiguity` =
`Some(0)` as received or `Some(1)` inverted; `header.quality.error_rate` = distance / 52; `header.time` of the
input unit; the first frame after a re-acquisition, and the first after an input discontinuity, carry
`discontinuity` (frames are missing before them). A frame not complete at the end of the stream is not
delivered.

**Parameters** (restart; no live change):

| Key | Range | Default | Why the default (measured, `crates/app/tests/goes_hrit_synchronization.rs`) |
|---|---|---|---|
| `search_threshold` | 0–51 symbols | 8 | Marker distances of the delivered frames: nominal 0–6, marginal 0–9 (one frame at 9, five at 7). On noise a candidate occurs with probability 2·P(Bin(52, ½) ≤ 8) = 4.0·10⁻⁷ per symbol (0.37 per second; measured 3 in 10 s on the noise recording, 9 in 30 s on the degraded one, 9 in 30 M synthetic symbols); a false lock needs a second one exactly one frame later: 1.5·10⁻⁷ per second, one per 77 days of noise. At 10 the same rate would be 6.6 per day |
| `track_threshold` | 0–51 | 16 | Accepts any marker seen on the recordings with a wide margin once the position is known; a random word passes it with probability 0.8 % per position, which matters only when the true marker is destroyed |
| `confirm` | 1–4 frames | 2 | One candidate and one confirmation, as above |
| `tolerate` | 0–64 frames | 4 | No marker was missed on the recordings; four misses (71 ms) bridge a short fade, the fifth declares the loss within 88 ms |
| `slip_window` | 0–64 symbols | 2 | No slip on the recordings; the timing loop slips by one symbol at a time (synthetic slips of ±1 and +2 are followed) |

**Reporting.** Lock state reaches the engine as the stage status: `Nominal` while `Locked`, `LockLost` while
`Searching` or `Lost`, so the pipeline shows `Running` when locked and `Warning` with the reason
`pipelines.reason.lockLost` otherwise (after the engine's hysteresis, [swr-pipeline](swr-pipeline.md#states)); no
new state. Counters are the well-known counters of stage contract 1.4: `frames_synchronized`, `sync_losses`,
`sync_slips`, `markers_with_errors` (summed per pipeline by the engine, shown by the monitor as
`pipeline.frames_synchronized`, …). `SyncReport` (one cell per stage, created by the caller with the reporting
interval) holds `FrameSyncStatus`: state, distance of the last marker, frames, markers with errors, missed,
slips, acquisitions, losses, candidates refused (measured values, stored once per interval and at each change of
state), and `events()`, an `EventBus<FrameSyncEvent>` with exactly one event (`transition` and wall-clock
`time`) per change of state; publishing never blocks the stage. The dashboard shows the well-known counters
and the lock through the pipeline state.

**Validation.**

| Data | Result (2026-11-13) |
|---|---|
| `softbits-1340-40.s8` (in the repository: goesrecv's soft symbols of frames 1340–1379) | 40 / 40 frames at their positions, both polarities present, content equal to the received symbols with the polarity corrected, `sync_errors` equal to the marker distance of each delivered frame (at most 12); the same stream negated gives the same frames with the ambiguity swapped |
| goesrecv's soft bits of the whole nominal recording (external) | 3 391 frames delivered, every one of the 3 371 frames goesrecv decoded at goesrecv's position; one acquisition, no loss, no slip; polarities 1 819 / 1 572 |
| IQ nominal → task 078 stages → this stage | 3 394 frames (goesrecv found 3 394), one acquisition, no loss, no slip, no miss; marker distances 0: 1 052, 1: 1 181, 2: 736, 3: 292, 4: 107, 5: 23, 6: 3 |
| IQ marginal (`nominal-awgn25`) | 1 131 frames (goesrecv found 1 124 and decoded 914), one acquisition, no loss; distances up to 9 |
| IQ degraded, IQ noise | no lock, no frame; stage `LockLost` |
| Synthetic: 24 coded frames modulated at 3 MS/s, Es/N0 6 dB, demodulated by task 078 | ≥ 22 frames, one acquisition, distances ≤ 6 |

```
cargo test -p satwebreceiver --release --test goes_hrit_synchronization -- --ignored --nocapture
```

Cost: the synchronizer's 3.5 ns per symbol while searching ([swr-decoder](swr-decoder.md#frame-synchronization))
plus one 16 KiB copy per frame; under 0.5 % of a core at the symbol rate on the development computer.

## Error correction

Task 080. `src/error_correction.rs`: the stage `goes-hrit.error_correction` wraps the concatenated decoder of
[swr-decoder](swr-decoder.md#error-correction), configured by `correction_config(&HritCoding)` from the
parameter set: Viterbi rate 1/2 K = 7 (HRIT-FEC-01–04) starting in the known state after the 32-bit marker
(HRIT-SYNC-01, NRZ-M encoded from state 0: the frame comes in the canonical polarity), NRZ-M decoding
(HRIT-FEC-07), marker removal, de-randomization of the 1 020 octets (HRIT-RAND-01–03), Reed-Solomon (255,223)
interleaved to 4 with dual-basis symbols (HRIT-RS-01–10). Decision of task 075 applied: Rust reimplementation,
no library and no copied code; libcorrect stays the fallback only if the Raspberry Pi 3 misses its budget
(measured in Phase 13, tasks 127, 128 and 132; Raspberry Pi 5: not tested).

| Port | Kind | Unit |
|---|---|---|
| input | `frames` (attribute `unit_size` 16 384) | `FrameUnit` of [frame synchronization](#frame-synchronization) |
| output | `frames` (attribute `unit_size` 892) | `FrameUnit`: the VCDU (6-octet header + 886-octet M_PDU) |

**Output frames** (consumed by task 081): only frames that passed Reed-Solomon, `corrected = Some(true)`;
`header.quality.corrected` = octets Reed-Solomon corrected; `header.quality.error_rate` = Viterbi corrections per
channel symbol of the frame (an **estimate** of the channel symbol error rate); `sync_errors`, `ambiguity`,
`header.time` and `snr_db` carried from the input; `sequence` per stage from 0; an input `discontinuity` is
carried to the next output. A frame Reed-Solomon cannot correct is **not forwarded** (its data is never repaired
by guessing): the stage returns `DataError` (weak signals produce data errors: counters, not incidents,
[swr-pipeline](swr-pipeline.md#states)) and counts it as the well-known counter `decoding_errors` (the "decoding
errors" of the dashboard). A missing frame shows downstream as a gap of the VCDU counter (HRIT-VCDU-04), not as a
discontinuity. No parameter.

**Lock** (HRIT-LOCK-01): the stage status is `Nominal` while the last frame passed Reed-Solomon and `LockLost`
otherwise (also before the first frame), so the engine derives `Warning` when decoding fails. SatDump's BER
threshold is not used: the error rate estimate is published instead.

**Statistics.** `CorrectionReport` (one cell per stage, created with the reporting interval; the interval is
counted in frames of signal, 16 384 / 927 000 s each): `snapshot()` gives `CorrectionStatus` with `totals`
(`CorrectionCounters`: frames, valid, corrected, uncorrectable, Viterbi corrections, channel symbols, RS
corrections, refused), `last_interval` (`IntervalStatistics`: frames, frames corrected, frames uncorrectable, RS
octets corrected, Viterbi symbols corrected, `channel_error_rate_estimate`, labeled an estimate, `None` without
frames) and `locked`. Stored with relaxed atomics once per interval and at each change of lock; nothing per
frame is logged or allocated. The totals and the estimate of the last interval are monitoring measurements
([Plugin and pipeline](#plugin-and-pipeline)).

**Validation.**

| Data | Result (2026-11-13) |
|---|---|
| `softbits-1340-40.s8` (in the repository) through frame synchronization and this stage | 40 / 40 frames valid; the 38 VCDUs goesrecv decoded are bit-exact; frames 1360 and 1361, which goesrecv lost, fit their virtual channel's VCDU counter sequence; Reed-Solomon corrected 69 octets where goesrecv corrected 202 |
| goesrecv's soft bits of the whole nominal recording (external) | 3 391 frames, 3 388 valid, 3 uncorrectable; every one of goesrecv's 3 371 VCDUs bit-exact and in order, 17 more; no frame goesrecv decoded fails here; Reed-Solomon octets on the frames both decoded: 475 here, 22 794 in goesrecv (its Viterbi output carries more residual errors); channel error rate estimate 2.50 %; decoding 16.8× real time |
| IQ nominal → tasks 078, 079 → this stage | 3 394 frames, 3 394 valid (goesrecv: 3 371 of 3 394), goesrecv's VCDUs bit-exact and in order; channel error rate estimate 2.380 % (roll-off 0.3), 2.522 % (0.5) |
| IQ marginal (`nominal-awgn25`) | 1 131 frames, 1 131 valid (goesrecv: 914 of 1 124); estimate 4.194 % (0.3), 4.390 % (0.5) |
| IQ degraded, IQ noise | no frame; stage `LockLost` |

The end-to-end Reed-Solomon check closes open items O2 (NRZ-M after Viterbi) and O3 (dual basis, derived from
its definition, and interleave order) of the protocol document, and the decoder comparison of D1.

```
cargo test -p satwebreceiver --release --test goes_hrit_error_correction -- --ignored --nocapture --test-threads 1
```

Cost: 1.05 ms per frame on the development computer (5.9 % of one core at the symbol rate,
[swr-decoder](swr-decoder.md#error-correction)) plus one 16 KiB copy per frame.

## Frame decoding

Task 081. `src/frame_decoding.rs`: the stage `goes-hrit.frame_decoding` runs the demultiplexer of
[swr-decoder](swr-decoder.md#transfer-frames-and-virtual-channels), configured by `demux_config(&HritSignal,
max_channels)`: 892-octet VCDUs, version 1, fill channel 63, the link frame rate 927 000 / 16 384 frames/s for
the reset rule, half the counter cycle as the reset threshold without time, the signalling spare accepted (D7).

| Port | Kind | Unit |
|---|---|---|
| input | `frames` (`unit_size` 892) | VCDUs of [error correction](#error-correction); a frame with `corrected = Some(false)` is counted as uncorrectable, not parsed |
| output | `frames` (`unit_size` 892) | the VCDUs of the data channels, unchanged, in order, one port for every channel (the virtual channel is in the header) |

**In-band marker of a channel.** `UnitHeader::gap` (stage contract 1.5) with `discontinuity`: on the first frame
of a channel (`missing: None`), on the first frame after a counter gap (`missing` = the estimated number of lost
frames, `estimate` when the elapsed time allows a full 2²⁴ cycle) and after a counter reset (`missing: None`). A
link discontinuity on the input is counted and carried to the next output as the contract requires; it does not
say that channel lost frames, its counter does. Fill VCDUs, duplicates (same counter as the channel's previous
frame), malformed frames (length, version) and frames of channels beyond `max_channels` are discarded and counted;
the last two return `DataError`. No code path depends on the spacecraft identifier: it is reported as data.

**Parameter.** `max_channels` (1–64, default 32, channels; restart): the channel table is allocated at build.

**Statistics.** `FrameReport` (`Published<FrameStatus>`, `src/report.rs`: the stage stores a copy once per
reporting interval of stream time — or every interval × frame rate frames when units carry no time — with
`try_lock`, so the frame path never waits; reused buffers, nothing allocated per frame or logged):
`FrameStatus { link: DemuxCounters, channels: Vec<ChannelCounters> }` with the definitions of
[swr-decoder](swr-decoder.md#transfer-frames-and-virtual-channels). No well-known counter (lost frames are not
one of the keys of contract 1.5).

**Validation** (`tests/frame_decoding.rs`, data in the repository): the 3 371 VCDUs of `goes19-hrit-vcdu-nominal`
give channels 20, 22 and 32 with 60, 11 and 134 frames, the streams of channels 20 and 22 byte for byte equal to
the goespackets files `vcid-20.raw` and `vcid-22.raw`; 3 166 fill frames; spacecraft identifier 0; no gap. The 12
frames `goes19-hrit-vcdu-dropped` removes, removed in memory with frame times at the link rate: 11 reported
in-band on the right frames with their exact count (the twelfth is the last frame of channel 32, undetectable at
the end of the stream), none labeled an estimate.

## Packet reconstruction

Task 082. `src/packet_reconstruction.rs`: the stage `goes-hrit.packet_reconstruction` runs the extractor of
[swr-decoder](swr-decoder.md#packets), configured by `extractor_config(max_channels, max_streams)`: 886-octet
M_PDUs, pointer 2047, packet version 0 and type 0, idle APID 2047, packets of at most 6 + 8 192 octets, the CRC
of HRIT-XPORT-01 on every packet.

| Port | Kind | Unit |
|---|---|---|
| input | `frames` (`unit_size` 892) | VCDUs of [frame decoding](#frame-decoding), each channel's marker in `UnitHeader::gap` |
| output | `packets` (`max_unit` 8 198) | `PacketUnit`: `channel` = virtual channel, `application` = APID, payload = the whole packet as transmitted (header, user data, CRC octets) |

A packet is forwarded only complete and with a valid CRC. **Markers**: a gap in a packet stream (virtual
channel, APID) is carried on its next packet (`gap.missing` = packets missing, `estimate` when frames were lost
on the channel in a number that can hold a full 16 384-count cycle of packets, or in an unknown number); a packet
of a known stream failing its CRC with the next count becomes a **loss marker**: a `PacketUnit` with an empty
payload, its `channel` and `application`, `gap.missing = 1`. A frame marker drops the partial packet of its
channel; extraction resumes at the next first-header pointer (O5: a disagreement between the pointer and the
packet in progress is counted as a boundary error and the pointer wins; a cut fill packet counts as idle).
`max_outputs_per_input` is 128 (126 smallest packets per zone, the one completed from the previous zone, one
marker); the stage asks for that much room.

**Parameters** (restart): `max_channels` (1–64, default 32) and `max_streams` (1–4 096, default 256). Memory:
one reassembly buffer of 8 198 octets per channel seen, reserved at first sight.

**Statistics.** `PacketReport` (`Published<PacketStatus>`): `totals` (`PacketCounters`) and `streams`
(`StreamCounters` per virtual channel and APID). Well-known counters: `packets_received` = valid packets
forwarded; `packets_lost` = packets missing from the sequence of their stream plus packets of a known stream
dropped for their CRC (each counted once; `lost_estimate` labels an estimate). Partial packets, idle packets,
CRC failures, invalid headers, boundary errors and duplicates are separate counters, defined in
[swr-decoder](swr-decoder.md#packets), for tasks 166 and 168 to map without reinterpretation.

**Validation** (`tests/packet_reconstruction.rs`): the packets of the nominal VCDUs, joined as the transport
layer joins them, give the 44 LRIT files goeslrit wrote, byte for byte; 44 packets (each file is one packet on
this recording), 4 streams (APIDs 641 and 642 on channel 20, 707 on 22, 1 025 on 32), 27 idle packets, no loss,
no CRC failure, no boundary error. The dropped-frames case: 8 packets lost and reported, 5 partial packets
discarded, every packet forwarded passes its CRC, and the 35 files the rest forms are goeslrit files.

## File reconstruction

Task 083. `src/file_reconstruction.rs` (stage) and `src/lrit.rs` (GOES-specific records, classification,
reconstructed file, recovery rule, handler contract). The stage `goes-hrit.file_reconstruction` assembles the
files with [swr-decoder](swr-decoder.md#file-assembly-and-lrit-headers) (`assembler_config`: 6-octet packet
header, 2 CRC octets, 10-octet transport header) and parses their headers.

| Port | Kind | Unit |
|---|---|---|
| input | `packets` (`max_unit` 8 198) | packets and loss markers of [packet reconstruction](#packet-reconstruction) |
| output | `products` (`max_unit` = the larger of `max_file_kib` and the handlers' `max_unit()`: 32 MiB with the image handler, task 229) | `FileUnit` of each file of a kind without a handler: name = the annotation (LRIT-CLS-04; characters outside letters, digits, `.`, `_`, `-` replaced by `_`; `vc<channel>-apid<apid>-file<counter>.lrit` without one; goeslrit appends `_<segment>` to the name of a segmented image, this stage does not), type `lrit-<kind>`, content = the LRIT file as transmitted (headers and data field), or its decompressed copy for a Rice-compressed image, `complete` |

**Reconstructed file** (`ReconstructedFile`, what a handler receives): `channel`, `apid`, `file_counter`, `bytes`
(the file as transmitted, unmodified; recovered fill inserted where packets are missing in an uncompressed file; a
compressed file keeps its received data, without fill), `decompressed` (the decompressed copy of a Rice-compressed
file: the header records, unchanged but for the primary header's data field length (LRIT-FILE-04), then the
decompressed data field with any fill; `None` otherwise), `compressed`, `kind`, `name`, `complete`, `missing`
(offsets in the received data and packet counts), `filled` (octet ranges of `content()` that are fill),
`first_time`, `last_time`; `headers()` parses `bytes` again (borrowed), `data_field()` (of `bytes`), `content()`
(the decompressed copy when there is one, else `bytes`).

**Classification** (`classify`, LRIT-CLS-01/05/08, never from the virtual channel or APID): NOAA `product_id` 9 →
`emwin`; product 8 or file type 130 → `dcs`; file type 0 → `image`; file types 1 and 2 → `text`; anything else
`other`. GOES records: segment identification (128), NOAA header (129), Rice compression (131); type 130 (O8) and
unknown types are kept and counted (`unknown_records`), never an error.

**Handler contract** (`ProductHandler`): `kind()`, `max_outputs()` (units per file), `handle(&ReconstructedFile,
&mut Output) -> usize`, `reset()`; task 085 added `set_profile`, `tick`, `flush`, `pending` and `images_received`,
task 229 `max_unit`, with defaults that hold nothing ([Image processing](#image-processing)). Registered with `FileReconstructionFactory::with_handler(builder)` (one per
kind; the stage builds one per instance); tasks 084 (EMWIN), 169 (text) and 085 (images) add theirs. A file of a
kind without a handler is forwarded as a file unit and counted in `unhandled`.

**Recovery rule** (`recovery`; LRIT-SEG-05: an option, **off by default**, parameter `fill_missing`): an
incomplete file (a loss marker inside it, or closed before its last packet by a new file on its stream, the
timeout, eviction or the end of the stream) is recovered only when its headers arrived (a file whose first packet
is lost never opens: its packets are orphans), it is an uncompressed image (file type 0, compression flag 0, no
Rice record) and the size of each hole is determined: the primary header's data field length gives the total
missing; one hole takes it all; several take `packets × segment size` each when every received segment but the
first and last has the same size and the sum matches. The hole is filled with zero octets (`FILL_OCTET`, black),
listed in `filled`, and the file is marked incomplete. Otherwise the file is discarded and counted. Differences
from Goestools (which repeats the last line, or black): zero fill, so that a filled line is never mistaken for
data; text, EMWIN and DCS files with a hole are discarded, as Goestools does. Rice-compressed images follow the
rule of **Decompression** below.

**Parameters** (restart): `max_open_files` (0–256, default 0 = from the performance profile: Raspberry Pi 3: 8,
Raspberry Pi 4 and 5: 16, computers: 32); `max_file_kib` (64–1 048 576, default 8 192); `timeout_s` (1–86 400,
default 300: a file without a packet for that long, in stream time, is closed incomplete; never without time);
`fill_missing` (default false). Memory: at most `max_open_files × max_file_kib` of file data; a declared length
beyond the maximum is refused before anything grows; when the table is full the least recently used file is
closed (`evictions`).

**Statistics.** `FileReport` (`Published<FileStatus>`): `assembly` (`AssemblerCounters`: packets, files closed
complete and incomplete, orphan packets, files refused, timeouts, evictions), `files_reconstructed` (complete
files delivered), `files_recovered`, `files_discarded`, `header_errors`, `by_kind` and `unhandled` (per kind, in
the order image, EMWIN, text, DCS, other), `not_decompressed` (compressed files delivered without decompression),
`decompression_failures`, `length_mismatches` (complete uncompressed files whose transport header length differs
from their size, and decompressed files whose data differs from the size of their image structure),
`files_decompressed` (Rice-compressed files delivered decompressed), `unknown_records`, `open_files`. Well-known counter `files_reconstructed` = complete plus
recovered files delivered (the "reconstructed files" of [dashboard.md](../requirements/dashboard.md)).

**Validation** (`tests/file_reconstruction.rs`, in the repository): the nominal VCDUs give the 44 files of
`goes19-hrit-lrit-nominal` byte for byte, with goeslrit names (30 `lrit-emwin`, 14 `lrit-dcs`), every transport
length equal to the file size; the dropped-frames and truncated cases rebuilt in memory give goeslrit's 35 and 31
files, all equal to its files; a handler of EMWIN receives the 30 EMWIN files; a synthetic uncompressed image with
a lost packet is discarded by default and recovered with the 500-octet hole zero-filled when `fill_missing` is
on; a text file with a hole and a file without its first packet are discarded; twelve files interleaved in a
table of eight evict four; an oversize file is refused; the timeout closes an abandoned file.

External data (`crates/app/tests/goes_hrit_transport.rs`, results of 2026-11-13):

| Data | Frames (lost) | Packets (lost, partial, CRC failed) | Files | Result |
|---|---|---|---|---|
| `goes19-hrit-vcdu-dropped` (12 data VCDUs removed) | 193 data, 11 lost in 9 gaps | 35 (8, 5, 0) | 35 | goeslrit's 35 files, by SHA-256 |
| `goes19-hrit-vcdu-corrupted` (40 bits flipped in 12 data VCDUs) | 205, none lost | 34 (5, 1, 9; 1 boundary error) | 34 | goeslrit's 34 files, by SHA-256 |
| `goes19-hrit-vcdu-truncated` (first 1 700 VCDUs) | 135, none lost | 31 (0, 0, 0) | 31 | goeslrit's 31 files, by SHA-256 |
| IQ nominal → tasks 078–080 → the three stages | 3 394 decoded, 210 data, none lost | 45 (0, 0, 0) | 45 | the 44 files of goeslrit byte for byte, plus `pH-26315233952-A.lrit` (DCS, complete), assembled from frames goesrecv lost at the start of the recording |

```
cargo test -p satwebreceiver --release --test goes_hrit_transport -- --ignored --nocapture --test-threads 1
```

**Decompression** (task 202; `src/decompression.rs` on the decoder of
[swr-decoder](swr-decoder.md#rice-decoding), [ADR-020](../architecture/decisions/ADR-020-rice-decoder-reimplementation.md)).
`compression(headers, max_octets)` decides from the headers (LRIT-FILE-06, LRIT-CMP-01–08): not compressed;
**Rice** when the image structure's compression flag is set (or a Rice record is present) on an image file that
carries the Rice record, or whose NOAA header names Rice (1) or is absent, with the record's parameters or its
defaults (flags 49, 16 pixels per block, 1 line per packet; LRIT-CMP-06); otherwise compressed but **not
decompressed** (NOAA compression 5: the NWS GIF images; parameters out of range; a decompressed size beyond
`max_file_kib`), delivered as received and counted in `not_decompressed`. Parameters: bits per pixel and columns
of the image structure, `pixels_per_block`, `flags` bit 32 → preprocessing and bit 16 → most significant octet
first (O11, the libaec `szip` mapping), one line = one reference sample interval padded to whole blocks
(LRIT-CMP-08).

`decompress` decodes each packet's data after the headers independently into `min(scan_lines_per_packet, lines
left)` lines (LRIT-CMP-02); a packet that does not decode into exactly that is a failure
(`decompression_failures`, counted per packet). Memory: the decompressed copy is reserved once at the headers
plus `columns × lines × octets per pixel` and never grows beyond. **Recovery** (option `fill_missing`, off by
default): missing packets and failed packets are holes of `packets × scan_lines_per_packet` lines; at most one
hole of unknown size (a missing tail, an unknown count) takes the lines the image structure leaves; the holes are
zero lines (`FILL_OCTET`), listed in `filled`, the file marked incomplete. With recovery off, or when the sizes
exceed the image structure or two holes have unknown sizes, the file is discarded (`files_discarded`). The
corrected data field length is the size of the decompressed data (fill included).

Validation (results of 2026-11-14): the 40-minute capture of task 200 (`goes19-hrit-vcdu-long`, 135 782 VCDUs)
through the three stages gives goeslrit's 1 721 files (196 images, 912 EMWIN, 613 DCS; one file cut at the end of
the capture discarded); the 190 Rice-compressed ABI images decompress with no failure and no length mismatch, and
the 34 of them that the image sets keep (mesoscale 1 channels 7 and 13, 500 × 500; GOES-19 and GOES-18 full disk
channel 13, 16 segments of 5 424 × 339) are equal to goeslrit's files by SHA-256; the 6 NWS images (GIF) are
delivered as received. About 5 s for the whole capture in release on the development computer.

```
cargo test -p satwebreceiver --release --test goes_hrit_transport -- --ignored --nocapture ext_long
```

In the repository (`tests/file_reconstruction.rs`, synthetic images from the test-only encoder): images with the
GOES parameters, without a Rice record (defaults), with three lines per packet and without preprocessing
decompress to the expected file; the handler receives the received and the decompressed copy; a lost packet is
discarded by default and recovered as one zero line when asked; a missing tail takes the lines left; a packet
that does not decompress is a counted failure and a hole; a GIF image and a Rice record out of range are
delivered as received; property test: hostile coded data never panics and never exceeds the image size. Fuzz
target `rice` ([testing.md](../development/testing.md#rust-test-conventions)).

## EMWIN processing

Task 084. `src/emwin.rs` (handler, names, ZIP reader) and `src/product.rs` (the product output shared by the
product handlers). Format, identifiers and sources: [emwin.md](../protocols/emwin.md); every constant cites its
row (`tests/protocol_rows.rs`). Registered with
`FileReconstructionFactory::with_handler(EmwinHandler::builder(limits, report))` by `stage_factories`
([Plugin and pipeline](#plugin-and-pipeline)). A
pure transformation inside the file reconstruction stage, which runs behind the bounded queues of the pipeline,
never on the sample path; no disk or network I/O.

**Hand-off of the text products (task 212).** `emwin::BulletinTap` is an optional, shared sink
(`Reports::bulletins`, `EmwinHandler::builder_tapped`). For each *complete* text product the handler delivers (the
kind is kept by the selection) it calls the sink with the product name and bytes; without a sink nothing happens.
The sink must return at once: the application's one parses the bulletin and offers it to a bounded queue that drops and
counts when full ([app.md](app.md#weather-bulletin-retention)). Incomplete text products and graphics are never
offered. Test: `tests/emwin.rs` (`the_handler_offers_complete_text_products_to_the_tap_without_waiting`, with a sink
that is full after one product: the handler still delivers every product).

**Identification.** The stage gives the handler every file classified EMWIN (NOAA `product_id` 9, LRIT-CLS-08).
The NOAA header's `noaa_specific_compression` decides (EMWIN-ID-06): 0 — the data field is the product; 10 — it is
a ZIP archive whose entries are the products; any other value — delivered raw as `unknown`, `not-extracted`.

**Kinds** (`EmwinKind`, unit type `emwin-<kind>`):

| Kind | Uncompressed file | Archive entry |
|---|---|---|
| `text` | file type 2 and no graphic signature | extension `TXT` |
| `graphic` | GIF, PNG or JPEG signature (EMWIN-KIND-04) | extension `GIF`, `PNG`, `JPG`, `JPEG` |
| `unknown` | anything else (extension `BIN`); data starting with a ZIP signature (nested archive, `ZIS`) | other extensions; `ZIS`, `ZIP` or ZIP content (nested archive, **never expanded**) |

Graphics are not in the reference data (EMWIN-OPEN-01): their recognition is verified on synthetic files only.

**Names.** A product name is never taken from the stream: it is the stage's file name (the annotation, already
restricted to letters, digits, `.`, `_`, `-`) without `.lrit`, at most 224 octets, plus `.<EXT>` with a validated
extension (1–8 letters or digits; `BIN` otherwise); the entries after the first of a multi-entry archive get
`-<index>`. The entry name is kept only as escaped metadata (`emwin.entry.name`); a name with `/`, `\`, `:`, `..`,
a leading dot or a control character is counted (`unsafe_entry_names`) and marked (`emwin.entry.name_unsafe`).
The name fields (EMWIN-NAME-01 to -06) are parsed into the record; a name that does not follow the convention is
counted (`unparsed_names`) and its product still delivered.

**Limits** (`EmwinLimits`, checked before anything is allocated or expanded): at most **8 entries** per archive
(an archive with more is not read), **4 MiB** per expanded entry, **8 MiB** expanded per archive (the entries past
it are refused). DEFLATE expands at most to the entry's declared size (a stream that would expand further is
refused, so a bomb costs no more than the declared size); the declared size, the CRC-32, the local header
signature and every offset are verified; entries must lie before the central directory; multi-disk and ZIP64
archives, encrypted entries and methods other than stored and deflated are refused. Memory per file: the LRIT file
plus at most 8 MiB; time: linear in the input and the expanded size.

**Damage and completeness** (`ProductStatus`; `FileUnit::complete` is true only for `complete`):

| Case | Delivered | Status | Counted in |
|---|---|---|---|
| Archive whose structure cannot be read (no end record, bad signature, truncated) | the archive, raw, `<stem>.ZIS`, `unknown` | `not-extracted`, with the reason | `damaged_files`, `products_rejected` |
| Archive refused by the entry-count limit | the archive, raw | `not-extracted` | `limit_refusals`, `products_rejected` |
| Entry damaged (DEFLATE error, size or CRC-32 mismatch), unsupported or over a size limit | the good entries, then the archive raw once | `complete`, then `not-extracted` | `products_rejected` (per entry), `limit_refusals` |
| Text file with a hole (only if the stage delivers one: today the recovery rule discards incomplete EMWIN files, LRIT-SEG-05) | the data field with its fill | `incomplete` | `products_incomplete` |
| Archive with a hole | the archive, raw | `not-extracted` | `products_rejected` |
| Headers that do not parse | the whole file, raw, `<stem>.BIN` | `not-extracted` | `damaged_files` |

**Product output** (`src/product.rs`, the shape tasks 169 and 085 reuse). Each product leaves as two file units:
the product (name, type `emwin-<kind>`, the original bytes, `complete`), then its **product record** (name
`<product>.record`, type `product-record`): text, first line `format=swr-product-record/1`, then one `key=value`
per line; values escape `\` as `\\` and every octet outside printable ASCII as `\xHH`, so a value from the stream
can never add a line or a key. Keys:

| Key | Content |
|---|---|
| `product`, `type`, `status`, `reason`, `size` | product name, unit type, `complete`/`incomplete`/`not-extracted`, why (when not complete), octets |
| `source.file`, `source.channel`, `source.apid`, `source.counter` | the originating LRIT file and its transport identifiers |
| `received.stream_s` | stream time of the file's last packet, in seconds (absent when the units carry no time); the wall-clock reception time is stamped by the sink (task 168) |
| `transmitted`, `transmitted.zone` | the name's time stamp in RFC 3339, and `UTC (assumed, EMWIN-NAME-05)` |
| `emwin.pflag`, `emwin.identifier`, `emwin.ttaaii`, `emwin.cccc`, `emwin.yygggg`, `emwin.bbb`, `emwin.originator`, `emwin.sequence`, `emwin.priority`, `emwin.awips` | name fields (absent when they do not parse; `emwin.name=not parsed` when the name does not follow the convention) |
| `emwin.compression` | `noaa_specific_compression` |
| `emwin.entry.index`, `emwin.entry.name`, `emwin.entry.name_unsafe`, `emwin.entry.method`, `emwin.entry.crc32` | archive entries only |

Duplicates (priority 1 and 2 products are broadcast twice, EMWIN-ID-07) are delivered as received.

**Statistics** (`EmwinReport` = `Published<EmwinStatus>`, published after each file and on reset): `files` (EMWIN
files received), `archives` (archives read), `products` per kind (text, graphic, unknown — the unknown kinds),
`products_incomplete`, `products_rejected`, `damaged_files`, `limit_refusals`, `nested_archives`,
`unsafe_entry_names`, `unparsed_names`, `output_failures`. The handler writes at most `2 × (max_entries + 1)` units
per file.

**Divergences from Goestools** (EMWIN-OPEN-05): Goestools ignores EMWIN files whose type is not 2, whose name does
not parse, or whose archive does not have exactly one entry, and does not check the CRC-32; this handler delivers
and counts each case. Otherwise the products are the same: `<stem>.TXT` for uncompressed text, the entry's
extension for archives, identical bytes.

**Validation** (`tests/emwin.rs`, in the repository): the 30 EMWIN files of `goes19-hrit-lrit-nominal` (28
uncompressed, 2 ZIP archives) give the 30 products goesproc wrote, by name and byte for byte, all `text` and
`complete`, every name parsed; the known VCDUs through the frame, packet and file stages with the handler
registered give the same 30 products, each followed by its record, plus the 14 DCS files unhandled; counters
`files` 30, `archives` 2, `products` [30, 0, 0], nothing rejected. Error cases on synthetic archives: truncation at
five points, damaged DEFLATE data, a wrong CRC-32 beside a good entry, bad signature, encryption, unknown method,
each limit, 64 MiB of zeros declared as 100 octets, seven hostile entry names, nested archives, unknown
extensions, graphics by signature, unknown file type and compression, damaged headers, incomplete text and
archive. Property tests (proptest, 256 cases each) on arbitrary archives, mutated reference archives and arbitrary
files: no panic, expansion within the limits. Fuzz target `fuzz/fuzz_targets/emwin.rs`.

## Weather bulletin classification

Task 216 ([ADR-019](../architecture/decisions/ADR-019-weather-bulletin-triage.md)). `src/bulletin.rs`
turns the bytes of one EMWIN text product into a `Bulletin`: WMO heading and `BBB` revision, AWIPS
identifier, class, segments (UGC strings, P-VTEC strings, `LAT...LON` polygons, headlines), stations or
airports of the reports, retention keys and the list of lines that looked structured and did not parse.
`bulletin::parse(&[u8])` is a pure function that never panics; UGC ranges are stored as ranges, a
malformed line is listed and the rest is parsed, and a bulletin that is not of NWS origin is
`NotParsed` (classified by heading only). Retention and storage of the classified bulletins (task 212) are in `swr_storage::bulletins`
([swr-storage.md](swr-storage.md#weather-bulletins)); the bridge is `crates/app/src/bulletins.rs`. Not wired into
the EMWIN stage yet. Place
data (213) and alerts (186, 215) consume it. Every rule, its source and status, the category table and
the results on the real bulletins are in [weather-bulletins.md](../protocols/weather-bulletins.md).

**Validation:** `tests/bulletin.rs` (repository): the 30 bulletins of `goes19-hrit-lrit-nominal` against the
independent count of `tests/data/goes-hrit/tools/bulletin-counts.py` (19 UGC strings naming 21 numbers, 1
VTEC string, 1 polygon), UGC ranges and expiry, every VTEC action, several segments, wrapped strings,
amended and corrected headings, stations, bulletins of other origin, malformed lines, and property tests
(arbitrary bytes, mutated reference bulletins, arbitrary structured lines) that never panic.
`tests/bulletin_long.rs` (external data, `--ignored`): the 847 real bulletins, all counts equal to the
independent count; results in the protocol document.

## Message and text processing

Task 169. `src/text.rs` (the text handler) and `src/unhandled.rs` (the raw delivery of the kinds that are not
decoded); the shared parts (`stem`, `source_record`, `Product::build`) moved into `src/product.rs` and EMWIN uses
them. Kinds, identifying fields, content format and encoding, each with its source and status:
[lrit.md](../protocols/lrit.md#non-image-non-emwin-products) (rows LRIT-PRD-01 to -08; every constant of
`src/text.rs` cites its row, `tests/protocol_rows.rs`). Both handlers are registered by `stage_factories` beside
EMWIN, are pure transformations inside the file reconstruction stage (behind the bounded queues, never on the
sample path) and do no disk or network I/O.

**What the reference data can and cannot verify.** The recording of task 077 carries no GTS, text or
administrative file (30 EMWIN and 14 DCS files only, [lrit.md](../protocols/lrit.md) CLS-08), so no expected
text exists for these kinds. The text handler is verified on **synthetic** LRIT files built in
`tests/text.rs` (labelled so there); its identifiers rest on the rows' sources (Goestools handlers, **implementation
only**) and are unconfirmed against a real broadcast. A capture that holds NWS or administrative text is needed to
confirm them (task 210, after the capture of task 200).

Task 210 result: the 40-minute capture has no GTS, `product_id` 1 or non-EMWIN administrative file either. Its 847
NWS bulletins are EMWIN files (`product_id` 9), outside this handler's classification. The rendition and the original
bytes were checked on its 606 uncompressed bulletins (`tests/text_real.rs`): original bytes equal to the data field,
no replaced octet, only 0x1E as an extra control octet (82 files), no time stamp record. `text_kind` now classifies `product_id` 9 as an NWS product (confirmed); the stage still routes EMWIN files to the
EMWIN handler. The `product_id` 6 and 1 rules and the GTS and administrative kinds stay unconfirmed.

Task 210, second capture (2026-11-14 21:55–22:35 UTC, set `goes19-hrit-text-admin`): one **real administrative
message**, `GOES_EAST_Admin_message_updated_2025.04.07.lrit` (virtual channel 0, file type 2, `product_id` 1, no time
stamp record). `tests/text_admin.rs`: its three VCDUs through the frame, packet and file stages give goeslrit's file
byte for byte, claimed once by this handler as `text-admin`; the original bytes equal goesproc's text output (which
goesproc writes only for a copy with a parseable annotation, compatibility D-12); the rendition is the text in UTF-8,
nothing replaced. The message is **UTF-8** (seven en dashes, `E2 80 93`), which the 7-bit ASCII rendition of task 169
replaced: the rendition rules were corrected (LRIT-PRD-01). Still no GTS file and no GOES-N NWS text.

**Text handler** (`TextHandler`, registered for `ProductKind::Text`: file types 1 and 2 that are not EMWIN).
`text_kind` decides from the headers, never from the virtual channel or the APID: file type 1 gives `gts`; file type 2
with NOAA `product_id` 6, or 1 with an annotation that starts with `NWS`, gives `nws`; any other text gives `admin`.
Each message leaves as up to four units:

| Product | Type | Name | Content |
|---|---|---|---|
| Original | `text-<kind>` | `<stem>.raw` | The **data field as received, byte for byte** |
| Rendition | `text-rendition` | `<stem>.txt` | The decoded text, UTF-8, **plain text** |
| Records | `product-record` | `<name>.record` | One for each of the two ([EMWIN processing](#emwin-processing) describes the shape) |

The stem is the stage's file name restricted to letters, digits, `.`, `_`, `-` (`product::stem`); a name, title or
annotation from the stream is metadata and never a path. **Rendition rules** (`render`): the source encoding is
UTF-8, of which 7-bit ASCII is a subset (LRIT-PRD-01: observed on the real administrative message, task 210; the
document obtained does not state it); CR LF, CR and LF become one LF; the tab stays; every other C0 control and DEL
becomes its control picture (U+2400 + code, U+2421) and is counted; a valid UTF-8 sequence becomes its character,
except the C1 controls, the bidirectional formatting characters (U+200E, U+200F, U+202A–U+202E, U+2066–U+2069) and
the byte order mark, which become U+FFFD and are counted as controls; every octet that does not form a valid sequence
becomes U+FFFD and is counted. Nothing is dropped: one character per ASCII or invalid octet and per multi-octet
sequence, less one per CR LF pair. **For the
interface tasks: the rendition is plain text and must be shown as text, never interpreted as markup.**

Record fields beyond those of [EMWIN processing](#emwin-processing) (`product`, `type`, `status`, `reason`, `size`,
`source.*`, `received.stream_s`): `text.kind`, `lrit.file_type`, `noaa.agency`, `noaa.product_id`,
`noaa.product_sub_id`, `noaa.parameter`, `noaa.compression`, `annotation` (the identifier of the message when
present), `ancillary` (at most 256 octets), `transmitted`, `transmitted.zone` (`UTC`) and `transmitted.source`
(only when the file has a time stamp record, type 5; the time inside the annotation has no documented format and is not
decoded; the wall-clock reception time is stamped by the sink), `text.octets`, `text.replaced`, `text.controls`,
`text.title` (the first non-blank line of the rendition, at most 80 characters), `text.rendition` on the original;
`rendition.of`, `rendition.format`, `rendition.source_encoding`, `rendition.replaced`, `rendition.controls`,
`rendition.lines` on the rendition.

**Limits and damage** (`TextLimits`, checked before anything is decoded): a data field over **1 MiB** is delivered
as its original bytes only, `not-extracted` (`reason=message over the size limit`), without a rendition; an
**empty** data field delivers nothing (the product store refuses an empty product) and is counted; headers that do not
parse deliver the whole file raw, `not-extracted`; an incomplete message (the recovery rule discards them today)
would leave both products `incomplete`. Memory per file: the LRIT file, the original and the rendition.

**Kinds delivered raw** (`UnhandledHandler`, registered for `dcs` and `other`): the file as transmitted (headers and
data field, unmodified), name = the stage's file name, type `unhandled-<kind>`, with its record: `unhandled.kind`,
`unhandled.reason=content format not documented`, `lrit.file_type`, `lrit.data_field_bits`, `lrit.records` (the types
of the header records, in order), `noaa.*`, `annotation`. Never decoded, never an error or a panic; each file is
counted. The record names the kind by what the classification says.

<a id="dcs-files"></a>
**DCS files** (task 377, `dcs.rs`, `dcs_hub.rs`). The handler registered for `dcs` is `DcsHandler`: it delivers the file
exactly as above (`unhandled-dcs`, kept or dropped by the storage choices) and then decodes the data field with the
`DCSH` parser ([goes-dcs.md](../protocols/goes-dcs.md)) and gives the messages to the `DcsHub` (`Reports::dcs`).
The hub applies the **platform filter**, hands each kept message to a sink the application sets (the memory buffer of the
search database, [text-index.md](text-index.md#dcs-messages)) and keeps the counters. The filter is a file of eight-digit
hexadecimal addresses (`#` comments, blank lines, any case; an invalid line is counted and noted once), used when
`all_platforms` is off; its path and the option are read at each file from `storage.textIndexDcsFilterFile` and
`storage.textIndexDcsAllPlatforms`; the file is looked at at most once a second and read again when its modification
time or size changes; a missing file keeps no platform and says so once; it is limited to 1 MiB and 100 000 addresses.
The data path does that `stat` and, on a change, that read of a small file; it never waits for the database.
`DcsStatus`: `files`, `unparsed` (not the `DCSH` format: the old format that ended in 2019, garbage),
`messages` (decoded), `missed` (blocks of missed messages), `kept`, `skipped_by_filter`, `crc_errors` (message blocks),
`file_crc_errors`, `bad_blocks`, `truncated_files`, `last_file`, `platforms_48h` and `recent_platforms` (the ten most
recently heard, newest first), `filter_entries`, `filter_invalid_lines`. *Heard* counts every decoded message, kept or
not. The monitor shows them as `pipeline.dcs_*` readings (unavailable until the first DCS file, never a made-up zero),
so they appear in the Processing metrics of the System Monitor. Tests: `dcs.rs` (every field and limit, the
damage table, random and damaged input), `dcs_hub.rs` (filter file, reload, 48 hours with an injected clock),
`tests/dcs.rs` (the handler), `crates/app/src/text_index/tests.rs` (to the database through the buffer) and the ignored
`tests/dcs_real.rs` (real files, run by hand).

**Statistics.** `TextReport` (`Published<TextStatus>`, after each message and on reset): `messages`, `by_kind` (nws,
gts, admin), `renditions`, `products_incomplete`, `products_rejected` (over the limit or damaged headers), `oversize`,
`damaged_files`, `empty`, `replaced_octets`, `neutralized_controls`, `output_failures`. `UnhandledReport` (one cell
for DCS and one for the other kinds): `files`, `octets`, `incomplete`, `output_failures`. The measurement
`pipeline.files_unhandled` is the files with no handler at all (none since the image handler, task 085) plus the files delivered raw by these cells.

**Coverage statement.** Every kind of the product inventory of
[goestools-analysis.md](../protocols/goestools-analysis.md#product-inventory) has an owner; none is unassigned:

| Product | Owner | State |
|---|---|---|
| ABI imagery | task 085 (Rice decompression: task 202) | implemented: `image-abi` PNG ([Image processing](#image-processing)) |
| False-color composite | Phase 10 (tasks 096–105) | not implemented: RGB composition is enhancement |
| NWS images (charts) | task 085: an image file (file type 0) is classified `image` (LRIT-CLS-01, LRIT-PRD-08) | implemented: `image-nws`, the GIF as received |
| EMWIN | task 084 | implemented |
| NWS text products (`text-nws`) | **169** | implemented; verified on synthetic files and, for `product_id` 9, on the 606 real EMWIN bulletins (task 210) |
| Administrative messages (`text-admin`) | **169** | implemented; verified on one real message (task 210) and synthetic files |
| GTS messages (`text-gts`) | **169** | implemented; verified on synthetic files only; the framing octets are kept, not interpreted |
| DCS | **169** (raw delivery), **377** (decoding) | implemented: raw `unhandled-dcs` as before, and each message decoded into the search database ([DCS files](#dcs-files)); verified on 312 real files, 14 915 messages |
| Other file types (key messages, reserved, unknown mission-specific) | **169** (raw delivery) | **Not Implemented**: `unhandled-other` |
| GOES-18 images relayed in the GOES-19 stream | image files, task 085 (satellite and index: task 243) | implemented and verified on the real full disk of the capture (virtual channel 17, `product_id` 18, one image, 16 segments): `image-abi`, `image.satellite` `GOES-18`, named `GOES18_...`; the index lists it under `goes-18` and the API says `relayedVia` `goes-19` ([swr-image.md](swr-image.md#extraction)). The plugin never sees the reception profile: the cause of their absence from the gallery was not in the decoder or the plugin |
| Himawari-9 full disks relayed in the GOES-18 stream (virtual channel 60) | image files, task 344 | implemented from public sources ([LRIT-IMG-16 to -19](../protocols/lrit.md#image-products)), **not verified on a received relay**: GOES-19 does not transmit it. `product_id` 43 gives `image.satellite` `HIMAWARI-9`; the file name gives the band as JMA writes it (`IR1`), the region and the time (`HIMAWARI9_FD_IR1_20261223T150000Z.png`). The segments are numbered from 1 and placed by their number; band and time belong to the key of an open image, so two bands never share one. The kind is `image-other` |
| Images of an origin the plugin does not name | image files, task 085 | `image-other`, with the raw identifiers, **no `image.satellite`** and `image.origin=not-identified`: the index then leaves the satellite unknown instead of taking the satellite received (task 344; synthetic file only) |
| Fill packets (APID 2047) | task 082 | dropped in the transport layer |

**Validation** (`tests/text.rs`, `cargo test -p swr-plugin-goes-hrit --test text`): the 44 files of the reference VCDUs plus six
synthetic files (NWS text, GTS, administrative text with an invalid octet and a time stamp, DCS, a key message, an image)
through the file stage with every handler: 50 files, by kind image 1, EMWIN 30, text 3, DCS 15, other 1; each file is
claimed by exactly one handler or counted as unhandled (the image), the sum of the handler counters equals the files
reconstructed. Cases (all synthetic): rendition of line ends, controls, DEL, invalid octets and the empty message;
the time stamp from the 1958 epoch (including a leap day); the kind from each combination of header fields; the
two products and their records field by field; a hostile annotation, ancillary text and file name (no path, no extra
record line); title cut at 80 characters; empty, oversize (at and over the limit), incomplete and damaged files;
handler output and counters, full output; the raw delivery of DCS and other kinds, an unparsable file and a name too
long. Property tests (proptest, 256 cases each): arbitrary data fields and files never panic, names stay valid,
records stay one `key=value` per line, the original is the data field, the rendition keeps one character per octet
less one per CR LF pair and no control character but the line feed and tab. Fuzz target `fuzz/fuzz_targets/text.rs`
(compiled; **not run**: it needs the nightly toolchain with libFuzzer). The application tests
(`crates/app/tests/goes_hrit_plugin.rs`) store the 14 DCS files as `unhandled-dcs` with their record and keep the
`plugins.goesHritStoreLritFiles` behavior (off: counted and skipped, record included).

## Image processing

Task 085. `src/image.rs` (the image handler: grouping, placement, closing, metadata, counters) and the lossless encoder
(`swr_plugin::png`, [swr-plugin.md](swr-plugin.md#png-encoder); `src/png.rs` until task 302 moved it, unchanged, for the Meteor LRPT plugin). The handler of the `image` kind (file type 0, LRIT-CLS-01): the ABI imagery of the
satellites and the NWS charts. The `goesproc` equivalent for the basic products: one image per channel, region and
time of every image product the broadcast carries, at the bit depth transmitted, with **no adjustment**.

**Description** (`describe`, rows of [lrit.md](../protocols/lrit.md#image-products)): satellite from the NOAA
`product_id` 16–19 (`GOES-19`, LRIT-IMG-07); product from the file name (`CMIP`, LRIT-IMG-06; `NWS` for product 6);
region `FD`, `M1`, `M2` (LRIT-IMG-04); channel 1–16 (LRIT-IMG-05; the Level 2+ products of virtual channel 25 have
`Channel = N/A` and **no channel**: the record has no `image.channel`, LRIT-IMG-11, task 242); time `Time of frame start` (LRIT-IMG-08,
checked digit by digit). A value no documented rule gives stays the raw header value in the record and is never
mapped by guess; the raw NOAA fields, annotation and ancillary text are always in the record.

**Grouping and placement.** Segments (record 128) of one image share `(product_id, image_identifier)`
(LRIT-SEG-02); a file without record 128 is a whole image. Each file is placed at its `segment_start_line` and
`segment_start_column` (LRIT-IMG-02), its samples unpacked MSB first without gaps (LRIT-SEG-04); segments arrive in
any order. Before any allocation the geometry is checked: `max_column` and `max_line` against the limits, the
segment number against `max_segment` (base 0, LRIT-IMG-01), the segment inside the image, the data field long
enough, the geometry equal to the open image's; a failing file is rejected and counted, never placed. A segment
number already received is a duplicate: the first is kept.

**Closing rules.** An image is closed, encoded and delivered:

| Rule | When | Status |
|---|---|---|
| `complete` | every segment arrived (a single-file image at once) | `complete`, or `incomplete` when lines of a recovered file are fill |
| `superseded` | a segment of a newer image of the same product (`product_id`, product, region, channel) arrives; a segment of an older image than the open one is refused and counted (`late`), so a late segment never reopens a closed image | `incomplete` |
| `timeout` | no segment for 15 minutes of stream time (checked at every packet that carries a time) | `incomplete` |
| `evicted` | a new image needs room under the open-image limit: the least recently updated one is closed | `incomplete` |
| `end-of-stream` | the stage is flushed | `incomplete` |

**Incomplete images.** Missing segments and lines are fill: value 0 (`FILL_VALUE`, the recovery fill of the file
stage; black). The image is delivered with status `incomplete` and the reason (`segments missing; filled`,
`lines missing; filled`, `lines lost in transmission; filled`) and its unit `complete` flag false, with the list of
missing parts: `image.missing_segments` (segment numbers), `image.missing_lines` (line ranges from 0, at most 64
ranges then `+N-more-ranges`) and `image.missing_line_count`; lines that a recovered file carries as fill
(`fill_missing`, [File reconstruction](#file-reconstruction)) are `image.filled_lines` and
`image.filled_line_count`. An image is complete only when every segment arrived and every line is received.
Goestools writes no image at all for an incomplete segmented image (task 200).

**Output** (each with its record, [product output](#emwin-processing)):

| Unit type | Content | Name |
|---|---|---|
| `image-abi` | ABI imagery (`product_id` 16–19): PNG | `GOES19_FD_CH13_20261114T170020Z.png` (goesproc's naming) when satellite, region, channel and time are known; otherwise the file name stem |
| `image-nws` | NWS charts (`product_id` 6): the GIF data field as received (LRIT-CMP-07; GIF is lossless, it is not re-encoded) | the file name stem, `.gif` |
| `image-other` | any other `product_id`: PNG | as `image-abi` |
| `lrit-image` | every image file, forwarded unchanged as before this handler (the LRIT file, decompressed for a Rice-compressed image), no record | the file name |

The original files stay untouched and still reach the sink, where `plugins.goesHritStoreLritFiles` decides whether
they are stored ([app.md](app.md#product-output)). A compressed file that is neither Rice nor GIF is only forwarded
(`not_decoded`).

**Record** (after the fields of every product): the organization keys of
[image-manager.md](../requirements/image-manager.md) `image.satellite`, `image.product`, `image.region`,
`image.channel`, `image.date`, `image.time`, `image.time_utc`, `image.format` (`png`, `gif`), the reception status
(`status`, `reason`); then `image.columns`, `image.lines`, `image.bits_per_pixel`, `image.png_bit_depth`,
`image.fill_value`, `image.closed`, `image.segments`, `image.segments_received`, the missing and filled parts,
`image.recovered_files`, `image.sources` (the originating files in segment order), `source.channel`,
`source.apid`, `received.stream_s` (also in the record of a GIF chart, since task 086), `lrit.headers_from_segment`, and the headers of the lowest segment received,
**verbatim**: `lrit.file_type`, `lrit.compression_flag`, `noaa.*`, `annotation`, `transmitted` (time stamp record),
`lrit.segment.*`, `lrit.navigation.projection`, `.column_scaling`, `.line_scaling`, `.column_offset`, `.line_offset`
(signed, D6; of that segment: the line offset of the full image is it plus `lrit.segment.start_line`),
`lrit.ancillary`, `lrit.data_function` (the calibration table, escaped). Calibration and navigation are stored,
never applied.

**Consumers of the missing-part keys.** The Image Manager reads `image.columns`, `image.lines`, `image.segments`, `image.segments_received`, `image.missing_segments`, `image.missing_lines`, `image.missing_line_count`, `image.filled_lines`, `image.filled_line_count`, `image.closed` and `reason` from the stored record to mark what was not received (task 094, [swr-image.md](swr-image.md#incomplete-images)); the keys and their value formats (`a-b,c,+N-more-ranges`, comma-separated segment numbers) are a contract with that consumer: a change is versioned and documented. No key was added by task 094.

**Not applied (deferred to Phase 10, tasks 096–105).** goesproc's fixed mapping of every GOES-R image (runs of 255
at both ends of each line set to 0, LRIT-IMG-10); its optional `remap`, `lut`, `gradient`, false color, crop and map
overlays. The reference comparison applies the fixed mapping to SatWebReceiver's pixels only to compare them with
goesproc's.

**Encoding** (`swr_plugin::png`): PNG written from the PNG specification over the DEFLATE of `miniz_oxide` (already a
dependency, task 084; no new crate) and the CRC-32 of PNG chunks (`swr_plugin::png::crc32`, which `emwin::crc32` calls). Grayscale; 1, 2 and 4 bits per pixel keep
their PNG depth, 3 and 5–8 are 8-bit, 9–16 are 16-bit, with an `sBIT` chunk giving the bit depth transmitted when
it is not a PNG depth; values are never scaled. Adaptive filter per line (the smallest sum of absolute residuals of
the five filters), DEFLATE level 6, one IDAT chunk. The image is compressed line by line into an output sized once
for half the samples; no filtered copy is made. An encoding beyond `max_encoded_octets` stops and the image is not
delivered (`encoding_failures`; the original files were forwarded). Since task 229 the limit is the file unit bound,
32 MiB ([ADR-022](../architecture/decisions/ADR-022-file-unit-bound.md)), which every image within the documented
maxima fits whatever its content: an incompressible 5 424 × 5 424 8-bit image (white noise) encodes to 29 429 898
octets (88 %); the largest image of the 40-minute capture, the channel 2 full disk at local noon, to 14 927 327. Not adopted: the `png` and `image`
crates (a larger graph for a 250-line writer that only needs grayscale) and OpenCV (task 075).

**Limits** (`ImageLimits`):

| Limit | Default | Behavior |
|---|---|---|
| `max_open` | from the profile: Raspberry Pi 3: 3, Raspberry Pi 4 and 5: 4, others: 6 | the least recently updated image is closed `evicted` |
| `max_columns`, `max_lines` | 5 424 each (the largest image of the broadcast, LRIT-IMG-09) | a larger image is refused before allocation (`beyond_limits`) |
| `timeout` | 15 minutes of stream time | closed `timeout` |
| `max_encoded_octets` | 32 MiB, the file unit bound (`MAX_FILE_UNIT_BOUND`, task 229) | not delivered (`encoding_failures`); unreachable for images within `max_columns` × `max_lines` at 8 bits |

Memory: the sample buffers of at most `max_open` images (8-bit full disk 28.1 MiB each; at most 3 × 28.1 MiB on a
Raspberry Pi 3), plus, while one image is closed, its encoded output (sized for half the samples) and the
compressor (under 1 MiB). Measured on the GOES-19 full disk (`tests/image_memory.rs`, counting allocator, release
build, Windows x86_64): **peak 46 349 074 octets (44.2 MiB)** above the input files while its 16 segments are
assembled, encoded (8 466 863 octets of PNG) and delivered; 2.1 s for all of it on the development machine (Intel
Core i7-7700). The handler runs inside the file reconstruction stage; the encoding itself runs on the `swr-img-encode` thread
(task 298): a closed image moves, without a copy, through a queue of two images, the thread encodes it, and the
handler delivers the product from `handle`, `tick` or `flush` (`pending()` stays true while an image is encoding,
and `flush` waits for it). With the queue full, or without the thread, the image is encoded inline, as before.
Up to three more images of samples are therefore alive besides the `max_open` in assembly. On a Raspberry Pi 4 the
encoding of a full-disk image takes 5–6 s (measured, task 298). Worst case (task 229, `tests/image_memory.rs`, the
incompressible 5 424 × 5 424 image): **peak 75 884 626 octets (72.4 MiB)**: the samples, the encoder output grown from
half the samples to the 29.4 MB PNG (counted as a moving reallocation) and one forwarded segment; 1.4 s in release.

**Counters** (`ImageStatus`, published in `ImageReport`, `Reports.images`): `files`, `segments_received`,
`segments_discarded` (`duplicates`, `inconsistent`, `beyond_limits`, `late`, `unsupported`), `not_decoded`,
`images_complete`, `images_incomplete`, `superseded`, `timed_out`, `evicted`, `closed_at_end`,
`encoding_failures`, `originals_forwarded`, `output_failures`, `open_images`, `open_octets`, `peak_open_octets`.
The stage publishes the well-known counter `images_received` (complete plus incomplete images delivered), the
dashboard's "Images received", only when an image handler is registered.

**Handler contract additions** (`ProductHandler`, `src/lrit.rs`): `set_profile(ProfileId)` (once at build, before
`max_outputs`), `tick(now, output)` (the stream time, once per timed packet; at most `max_outputs` units),
`flush(output)` and `pending()` (end of stream, as far as the output has room: the stage answers `OutputFull` while
a handler still holds products, so the engine drains and calls again), `images_received()`; task 229 added
`max_unit()` (the largest unit the handler writes: the image limit, the largest EMWIN entry, three times the largest
text message for its rendition; 0 for a handler whose units are no larger than their file). Every method has a
default that holds nothing, so the handlers of tasks 084 and 169 are unchanged; the trait is internal to the plugin
crate (no REST, WebSocket, JSON or SQLite change). The stage's `max_outputs_per_input` adds each handler's
`max_outputs` for its tick. The image handler writes at most 9 units per file or tick: the original, three images with
their records (one superseded, one evicted, its own) and one image finished by the encoder thread.

**Validation** (`tests/image.rs`; reference pixels from `tests/data/goes-hrit/tools/image-pixel-reference.py`:
goesproc of Goestools `80ece1a`, PNG output without map overlay, decoded, checked equal to the transmitted pixels
after its fixed mapping, both matrices' SHA-256 recorded in the manifests):

| Data | Result |
|---|---|
| `goes19-hrit-image-mesoscale` (in the repository) | Mesoscale 1 channels 7 and 13, 500 × 500: the transmitted pixels identical (SHA-256 of the matrix) and, after goesproc's fixed mapping, identical to goesproc's; goesproc's names; complete; record values checked |
| `goes19-hrit-image-fulldisk` (external, segments given in reverse order) | 5 424 × 5 424 from 16 segments: identical as above; PNG 8 466 863 octets |
| `goes18-hrit-image-fulldisk` (external) | 2 712 × 2 712 from 16 segments of unequal height: identical as above; satellite GOES-18; PNG 2 617 064 octets |
| `goes19-hrit-image-incomplete` (external) | 14 of 16 segments: delivered `incomplete`, `missing_segments` 5,6, `missing_lines` 1695–2372 (678 lines) of fill; the other lines identical to the transmitted ones (SHA-256 of the whole matrix); goesproc writes none |
| Independent decoder | The four PNG files decoded by Pillow 12.3.0 give the same matrices (SHA-256) |
| `goes19-hrit-vcdu-long` through the frame, packet and file stages with the handler (`crates/app/tests/goes_hrit_transport.rs`, external) | The 196 image files (190 ABI, 6 NWS) give 30 images: 28 complete (16 full disks or mesoscale sectors of GOES-19, the GOES-18 full disk, 12 mesoscale images, 6 NWS GIF charts) and 2 incomplete (channel 2 full disk of 16:30, whose first segments passed before the capture started, closed `superseded` by the next one, 12 of 16 segments; channel 14 full disk of 17:00, cut by the end of the capture, 6 of 16); the four images of the sets byte for byte those made from goeslrit's files; nothing discarded, no encoding failure; largest PNG 14 927 327 octets (channel 2 full disk at 17:00 UTC, local noon under the satellite); `peak_open_octets` 58 839 552 (two full disks at once); 31.6 s for both capture tests (release) |

Synthetic cases (in every run): missing first, middle, last and two segments (fill, status, lists); lines lost inside
a segment (`filled_lines`); duplicate segment; a newer image superseding an older one and a late segment refused;
more open images than the limit; dimensions beyond the maxima (nothing allocated); four kinds of inconsistent
segment; the timeout; the flush with too little room; 1, 4, 10 and 12 bits per pixel; every bit depth 1–16 through
the encoder; an NWS GIF; an undecoded compressed file; the stage publishing `images_received` only with the
handler. Property tests (proptest): any arrival order of a complete set gives the same PNG and record (48 cases);
arbitrary headers and data, whole and truncated, never panic and stay within the limits (256 cases). Fuzz target
`fuzz/fuzz_targets/image.rs` (built; not run under libFuzzer, which needs the nightly toolchain).

```
cargo test -p swr-plugin-goes-hrit --test image
cargo test -p swr-plugin-goes-hrit --release --test image --test image_memory -- --ignored --nocapture
cargo test -p satwebreceiver --release --test goes_hrit_transport -- --ignored --nocapture ext_long_capture_gives
```

**Not verified:** a Raspberry Pi (time and memory), live reception, GOES-16, a CONUS region, real images of a bit
depth other than 8 (none on the broadcast; synthetic only), a channel value that is not a number on real data.

## Images-only reception

Task 255. `src/selection.rs`. The station stores the satellite images only unless the configuration says otherwise
(`storage.keepOnlyImages`, default `true`, and the Advanced choices of kinds, [configuration.md](../operations/configuration.md#options)).
What is not kept is **dropped at the earliest safe point of the reception, before it is decoded** (except the EMWIN text and the DCS while the search database is on: [Text decoded for the search database](#text-decoded-for-the-search-database)), never stored and
removed later. The plugin receives the choice as a `Selection` (the images always, plus the kinds chosen) through a
`SelectionSource` that its packet and file reconstruction stages read **when they are built**: the composition root
gives one that reads the configuration ([app.md](app.md#reception)), so a change applies at the next instance start.
`stage_factories` (no selection) keeps every kind; `stage_factories_with` takes the source. The plugin contract gains
nothing: the metadata keeps its one parameter, `store_lrit_files`.

**Kinds** (`StoredKind`, the list a person chooses from) and the product types of each, the table
`PRODUCT_TYPES` (pure; a type it does not know has no kind and is never stored while a kind is dropped):

| Kind | Product types | Kept with images only |
|---|---|---|
| Satellite images | `image-abi`, `image-nws`, `image-other` | always (not removable) |
| Original image files | `lrit-image` | no |
| EMWIN text | `emwin-text` | no |
| EMWIN graphics | `emwin-graphic` (weather charts, not satellite images) | no |
| Text messages | `text-nws`, `text-gts`, `text-admin`, `text-rendition`, `lrit-text` | no |
| DCS | `unhandled-dcs`, `lrit-dcs` | no |
| Other files | `unhandled-other`, `emwin-unknown`, `lrit-emwin`, `lrit-other` | no |

The `lrit-<class>` types other than `lrit-image` exist only for a class with no handler registered, which never
happens with the handlers of the plugin. The derived products the image tasks make (thumbnails, renditions, tiles,
enhanced, false colour and composed versions) are not reception products and are not affected.

**Where each kind is dropped.**

1. **Virtual channel** (`CHANNELS`, packet reconstruction): channels that carry only non-image data in the
   operational table of [goes-hrit.md](../protocols/goes-hrit.md#virtual-channels-of-the-goes-r-hrit-broadcast), each
   row checked on the recordings: 0 (text messages), 20, 21 and 22 (EMWIN: text, graphics, unknown kinds), 32 (DCS).
   When the selection keeps none of a channel's kinds, its VCDUs are counted (`PacketStatus::vcdus_skipped`) and given
   to no extractor: no packet, no file, no memory. Channel 30 (DCS administration, in no recording) and every channel
   no table lists are never skipped; nor are the image channels (1–17, 25, 60) or 24 (NHC charts, delivered as
   `image-nws`).
2. **File class** (`FILE_CLASSES`, file reconstruction): right after the headers of a closed file are read, its
   class ([`classify`](#file-reconstruction): NOAA product id, then file type code) decides. A class whose kinds are all
   dropped is counted (`FileStatus::not_stored`, per class) and discarded: no fill of missing parts, no Rice
   decompression, no EMWIN parsing, no ZIP extraction, no text decoding, no rendition, no product record, nothing
   reaches the sink, the store or the database. A class the classification does not name (`Other`) is **not** an
   image: dropped with images only. A file whose headers parse only once the fill is in place is judged there, still
   before any handler.
3. **Inside a handler**, only for what the class cannot tell: the image handler does not forward the original file
   when `OriginalImages` is not kept (`ImageStatus::originals_not_stored`, never copied); the EMWIN handler, when only
   some EMWIN kinds are kept (Advanced mode), delivers those and counts the others (`EmwinStatus::not_stored`, per
   EMWIN kind).
4. **Sink** (composition root): the product type is checked once more with `Selection::keeps_type`; with the plugin's
   drops in place nothing reaches it (the counter `skipped` stays 0 in every test).

The image path (the image channels, the image class, decompression, assembly) is untouched, and a drop is a branch in
the existing path: no queue, no allocation. Acquisition, demodulation, synchronization, error correction and frame
decoding are unchanged ([data-flow.md](../architecture/data-flow.md#rules), rule 11).

**Counters, not losses.** Measurements of the composition root (`crates/app/src/goes_hrit.rs`):
`pipeline.products_skipped.emwin` (EMWIN files dropped by class plus EMWIN products not delivered),
`pipeline.products_skipped.text`, `pipeline.products_skipped.dcs`, `pipeline.products_skipped.unknown` (files of the
unnamed class), `pipeline.products_skipped.original_images`, `pipeline.vcdus_skipped` and `pipeline.files_decoded_only` (files whose text was decoded for the search database although the raw file is not stored; they are also in the `products_skipped` counts of their class). None is an error or part of
`pipeline.products_lost`; the Dashboard shows their sum as *Not stored (images only)*. A dropped file is not counted
in `files_reconstructed`; the packets of a skipped channel are not in `packets_received`. The log says once per
reception start what is stored.

### Text decoded for the search database

Task 386. `Selection` has a second set, the kinds **decoded without being stored** (`Selection::decoding`, only
`EmwinText` and `Dcs`, the table `DECODABLE`). `keeps`, `keeps_type` and `images_only` still say what is stored, so
the sink and the product store are unchanged; `decodes_class` (the class table, formerly `keeps_class`) and
`skips_channel` use the union, so the EMWIN channels 20 to 22 and the DCS channel 32 are reassembled and their files
reach the handlers, while the text-message and other classes are still dropped before any decoding. The composition
root adds the decode-only kinds when `storage.textIndexEnabled` is on (`goes_hrit::selection_with_text_index`), read
when an instance is built. In the file stage a file whose class stores nothing is counted in `not_stored` as before
and also in `decoded_only` (`pipeline.files_decoded_only`); it goes to the handler, and with no handler it is
dropped. The DCS handler delivers the raw file only when DCS is stored and always decodes it into the hub; the EMWIN
handler delivers products only for the stored kinds and offers the complete text products to the index-only sink of
the tap (`EmwinStatus::text_decoded_only`). Nothing is copied: the bytes are those of the reconstructed file the
stage frees after the handler returns, and no unit is emitted for a file that is not stored. The work added with the
index on and images only is the reassembly of the four low-rate channels and the decoding of their files (ZIP entries
within the EMWIN limits, DCS blocks within the decoder limits); it was not measured on a Raspberry Pi 3.
With the index off the selection is the plain one. The bulletin side is described in
[text-index.md](text-index.md#text-without-raw-files).

**Nothing is held for the automatic products.** The automatic colour images (task 252) and the compositions (task 104)
start from the image index, whose rows of media *image* are the `image-*` products; no image runner reads an EMWIN file,
a text, a DCS file or an original LRIT file (`swr-image` names none of those types outside a test of the index), so the
dropped kinds are discarded at once. Checked on the capture: with images only, the automatic false colour is made
(4 versions) from the stored channel images (`ext_the_automatic_false_colour_is_made_from_an_images_only_store`).

**Measured on the 40-minute capture** (`goes19-hrit-vcdu-long`, 135 782 VCDUs, frame decoding, packet and file
reconstruction on one thread, release build, Windows x86_64):

| Run | Products stored | By type | Time in the stages |
|---|---|---|---|
| Every kind (`keepOnlyImages` off) | 1 751 | `emwin-text` 847, `emwin-graphic` 65, `unhandled-dcs` 613, `lrit-image` 196, `image-abi` 24, `image-nws` 6 | 29.30 s |
| Images only (default) | 30 | `image-abi` 24, `image-nws` 6 | 24.96 s |

With images only: 19 235 VCDUs not reassembled (channels 20, 21, 22, 32), 196 original image files not copied,
no file left to drop by class, 1 721 products and their records not written; the 30 images are those of the run with
every kind, byte for byte. With every kind the 912 EMWIN products equal goesproc's by name and SHA-256 (as before the
task). Most of the remaining time is the decoding of the images, which both runs do.

Tests: `src/selection.rs` (the tables: every delivered type has a kind, an unknown type is not an image, images only,
everything, partial choices, images not removable); `crates/app/tests/goes_hrit_images_only.rs` (in CI: the
known VCDUs with images only reach neither the sink nor the store, its write hook or its database; the same VCDUs
moved to unlisted channels are dropped file by file and the counts per class equal the files of the run with every
kind; EMWIN graphics only; every kind stores the same bytes as the stages without a selection. External: the
measurement above and the automatic false colour); `crates/app/src/goes_hrit.rs` (the configured kinds become the
selection; a saved change is read by the next build).

### Discarding incomplete images (task 256)

An image that does not arrive whole is delivered `incomplete` by default, with the missing segments and lines filled and
listed (difference D-07 of [goes-hrit-compatibility.md](../protocols/goes-hrit-compatibility.md)). The option
`images.discardIncomplete` (default `false`) turns that into a discard, with `images.minimumCompletePercent` (1 to 100, default
100) as the floor. The floor travels in the `Selection` that the stages read when an instance is built, beside the kinds
stored: `Selection::discarding_incomplete_below(Option<u8>)` and `Selection::incomplete_floor()` (the choice is not part of the
equality of the kinds: `images_only()` and `keeps_type()` compare the kinds alone). The composition root builds it from
`Images::incomplete_floor()` (`goes_hrit::selection_source`), so a saved change applies at the next start of a pipeline and a
reception that is running keeps what it does.

**Where.** In `ImageHandler::close`, the one place every image leaves the assembly (all segments seen, superseded by a newer
image of the product, evicted, closed by the timeout, closed at the end of the stream), before the image is encoded.
`ImageHandler::discards` decides from the accounting the assembly already keeps (the segments received and the state of every
line), with the pure function `image::keeps_image(floor, complete, segments)`:

| Case | Decision |
|---|---|
| Switch off (`floor` is `None`) | kept: today's behaviour, byte for byte |
| Complete image (every segment, no missing or lost line) | kept, whatever the floor |
| Incomplete, floor 100 | discarded, even when every segment arrived and lines were lost in transmission |
| Incomplete, floor below 100, segmented | kept when `received × 100 ≥ floor × total` (14 of 16 is 87.5 percent: kept at 85, discarded at 88) |
| Incomplete, no segment count (a single-file image with lost lines) | discarded whatever the floor: no share is made up for it |

An image still being received is never judged: only the closing of the image decides. A discarded image is not encoded, not
delivered, so no PNG, no record, no store row, no thumbnail, no rendition and no derived work exist for it. It is counted in
`ImageStatus::discarded_incomplete` (published as `pipeline.images_discarded_incomplete`), never in `images_incomplete`,
`images_received`, any loss or any error; the reason it closed is still counted (`closed_at_end`, `timed_out`, `superseded`,
`evicted`). The original LRIT files of the segments (`lrit-image`) are forwarded as each file arrives, before it is known
whether the image will be whole, so they follow `storage.keepOriginalImageFiles` alone (off with the default *Keep only images*).

**Log.** The plugin has no logging dependency and the reception does not wait on a log sink, so a discarded image leaves a
`DiscardedImage` (satellite, product, channel, region, time, segments received and total, floor) in a bounded hand-over
(`DiscardNotes`, at most `MAX_DISCARD_NOTES` = 32, the oldest dropped beyond it; the counter counts every image). The
composition root drains it when the plugin's measurements are sampled (`goes_hrit::log_discarded_images`) and writes **one
`Pipeline` line at `info` per image**, which names what was discarded and why.

Tests: `src/selection.rs` (the floor is a choice apart from the kinds); `tests/image.rs` (the decision for complete,
14 of 16, unknown count and the floors 1, 50, 85 and 100; switch on and off, off equal to today's output byte for byte;
a complete image unaffected; an image being received never judged; the timeout; a single-file image with lost lines; the
bounded notes; the originals); external, on the real set `goes19-hrit-image-incomplete` (14 of 16 segments): discarded at 100
and 88 with one note of 14 of 16, kept at 85 with segments 5 and 6 listed, and the reference results of task 086 unchanged.

## Product catalog

Task 218. `catalog/goes-r-hrit.json` (format `swr-product-catalog/1`, the contract is in [swr-image.md](swr-image.md#product-catalog)) describes what
this plugin produces; `pub const PRODUCT_CATALOG` exports it (`include_str!`; this crate does not depend on `swr-image`) and the composition root
registers it. It is data, not code: each entry carries its `source` and `verifiedOn`.

**Product kinds**: one per product type of the output formats (`emwin-text`, `emwin-graphic`, `emwin-unknown`, `text-nws`, `text-gts`,
`text-admin`, `text-rendition`, `image-abi`, `image-nws`, `image-other`, `unhandled-dcs`, `unhandled-other`, `lrit-image`; the sidecar `product-record` is
not a product). Virtual channels and the nominal repeat come from the virtual channel table of [goes-hrit.md](../protocols/goes-hrit.md): `image-abi`
VC 1, 2, 7, 8, 9, 13, 14, 15, 16 and 17 with 30 minutes (the full-disk bands; the mesoscale scenes repeat every 15), `text-admin` VC 0 with 60,
`emwin-text` VC 20 and 22, `emwin-graphic` VC 21, `image-nws` VC 24, `image-other` VC 25 and 60, `unhandled-dcs` VC 32; the others are left empty
because the table does not assign them, and a continuous or variable product has `null`.

**Channels**: the 16 ABI bands, `id` the band number as the image records carry it (`image.channel`, `"13"`). Wavelengths and nicknames were checked on
2026-11-16 against the ABI band table (reproduced on en.wikipedia.org/wiki/Advanced_Baseline_Imager; the NOAA NESDIS ABI page gives the
visible, near-infrared and infrared groups). Two starting values of the task differed and were corrected to the table: band 3 is 0.865 µm (not 0.86),
band 11 is 8.5 µm (not 8.4); the others were written with their table precision (1.378, 1.61, 2.25, 3.90, 6.19, 6.95, 7.34, 9.61, 10.35). The
bands in the HRIT broadcast (`transmissions` contains `hrit`) are 2, 7, 8, 9, 13, 14 and 15 (virtual channel table); every band is in `grb`. The
texts in English and Brazilian Portuguese are the project's summaries of what each band shows and is used for; the primary NOAA CIRA quick
guides could not be fetched in this session, so the `shows` and `uses` texts rest on the band table and the NESDIS page and should be re-read
against the quick guides at the next review.

## Plugin and pipeline

Task 168. `src/plugin.rs`: the plugin value `GoesHritPlugin` (registered in `crates/app/src/plugins.rs`), its
pipeline definition and `stage_factories(&Reports)`, the factories of the 11 stage kinds `goes-hrit.*`, which
the composition root registers beside the engine catalog ([app.md](app.md#reception)). The crate still depends
only on `swr-core`, `swr-dsp`, `swr-decoder` and `swr-plugin`: the satellite profile, the configuration, the
sample source and the product output are injected.

**Metadata** (the 13 items of [plugins-satellites.md](../requirements/plugins-satellites.md)):

| Item | Value |
|---|---|
| `id`, `name`, `version` | `goes-hrit`, GOES-R HRIT, 0.1.0 |
| `protocol` | `goes-hrit`, the `plugin` of a profile's transmission |
| `supportedSatellites` | Given to `GoesHritPlugin::new` by the composition root: the built-in profiles that declare a transmission for the protocol (`crates/app/src/plugins.rs`, `satellites_of`; today `goes-16`, `goes-18`, `goes-19`). The crate names no satellite (`crates/swr-satellite/tests/goes_profiles.rs` enforces it) |
| `capabilities` | `demodulation`, `frame-synchronization`, `error-correction`, `frame-decoding`, `packet-reconstruction`, `file-reconstruction`, `emwin-products`, `text-messages`, `incomplete-file-recovery`, `rice-decompression`, `image-products` |
| `hardwareRequirements` | From the parameter set: `min_sample_rate` = `MIN_SAMPLES_PER_SYMBOL × SYMBOL_RATE` (1 854 000 samples/s), `min_bandwidth_hz` = `SYMBOL_RATE × (1 + ROLL_OFF)` (1 205 100 Hz); no platform constraint |
| `configurationParameters` | `store_lrit_files` (boolean, default true): the `plugins.goesHritStoreLritFiles` option, since task 255 the compatibility alias of three choices of the kinds stored ([configuration.md](../operations/configuration.md), [Images-only reception](#images-only-reception)) |
| `availablePipelines` | `goes-hrit-reception` |
| `outputFormats` | `emwin-text`, `emwin-graphic`, `emwin-unknown`, `text-nws`, `text-gts`, `text-admin`, `text-rendition`, `image-abi`, `image-nws`, `image-other`, `unhandled-dcs`, `unhandled-other`, `lrit-image`, `product-record` |
| `dependencies` | none |
| `compatibility` | Plugin contract 1.0, pipeline contract 1, stage contract 1.5; validated on `windows-x86_64` (the tests below; no other platform is declared) |

**Capabilities not implemented.** DCS files are decoded since task 377 (the messages go to the search database, not
to a product); the files of unknown kinds are delivered as received with their
header metadata (`unhandled-<kind>`, [Message and text processing](#message-and-text-processing)). It is not
**declared** as a capability, and the description of the plugin says so. The plugin contract of task 164 has no per-capability state, so a
capability cannot be listed as `Not Implemented`; the Plugin Manager shows only what works.

**Pipeline `goes-hrit-reception`**: one chain of 14 stages, from the sample source to the product sink.

| # | Stage id | Kind | In → out | Role |
|---|---|---|---|---|
| 1 | `convert` | `engine.convert` | `iq` → `complex` | Native samples to `cf32` |
| 2 | `dc` | `engine.dc_block` | `complex` | Input conditioning: DC offset removal |
| 3 | `shift` | `engine.frequency_shift` | `complex` | Input conditioning: frequency correction (`shift_hz`, live, default 0; the carrier loop follows ±120 kHz by itself) |
| 4 | `rate` | `goes-hrit.rate` | `complex` | Input conditioning: filtering and resampling to the working rate |
| 5–9 | `agc`, `carrier`, `matched-filter`, `timing`, `soft-symbols` | `goes-hrit.*` | `complex` → `soft_symbols` | [Demodulator](#demodulator) |
| 10 | `frame-sync` | `goes-hrit.frame_sync` | `soft_symbols` → `frames` | [Frame synchronization](#frame-synchronization) |
| 11 | `error-correction` | `goes-hrit.error_correction` | `frames` | [Error correction](#error-correction) |
| 12 | `frame-decoding` | `goes-hrit.frame_decoding` | `frames` | [Frame decoding](#frame-decoding) |
| 13 | `packets` | `goes-hrit.packet_reconstruction` | `frames` → `packets` | [Packet reconstruction](#packet-reconstruction) |
| 14 | `files` | `goes-hrit.file_reconstruction` | `packets` → `products` | [File reconstruction](#file-reconstruction) with the [EMWIN](#emwin-processing), [text](#message-and-text-processing) and [image](#image-processing) handlers and the raw delivery |

Link capacities are classes: `processing` for sample links, `decode` for decoded data, `product` for the
link to the sink. The parameters of every stage are those of its section, changed per instance
(`pipelines.instances.<name>.parameters.<stage id>.<key>`); their description texts are in the translation
catalog (`stage.goes-hrit.<stage>.<key>`, English and Brazilian Portuguese). Nothing in the pipeline is
satellite-specific: the frequency and the identity (profile identifier, used for the storage path and the
records) come from the profile selected for the instance.

**Features of the requirement** ([goes-hrit.md](../requirements/goes-hrit.md)): reception (tuning from the
profile, device or file source, [app.md](app.md#reception)) and storage (minimal,
[swr-storage.md](swr-storage.md#product-store)) are completed here; demodulation, synchronization, error
correction, decoding, packet reconstruction, LRIT/HRIT reconstruction, EMWIN processing, text message processing
image processing and the recovery of incomplete files are integrated; DCS decoding is implemented (task 377, [DCS files](#dcs-files)).

**Reports and measurements.** `Reports::new(interval)` creates the cells the stages publish into
(`Telemetry`, `SyncReport`, `CorrectionReport`, `FrameReport`, `PacketReport`, `FileReport`, `EmwinReport`,
`TextReport`, `ImageReport`, and `UnhandledReport` for DCS and for the other kinds).
One set serves the registered factories: with two instances of the plugin the values are those of the instance
that published last (one receiver per station is the supported case). The composition root reads them on the
monitoring side (`crates/app/src/goes_hrit.rs`), only while a pipeline of the plugin exists:

| Measurement | Source | Provenance |
|---|---|---|
| `pipeline.signal_level_dbfs`, `pipeline.carrier_offset_hz` | `Telemetry` | **estimate** |
| `pipeline.channel_error_rate_percent` | `CorrectionReport`, last interval; unavailable once that interval is older than three reporting intervals (at least 10 s, `last_interval_age`), since no new interval is stored while no frame arrives (task 301) | **estimate** |
| `pipeline.frames_decoded`, `pipeline.rs_octets_corrected` | `CorrectionReport` totals | measured |
| `pipeline.files_unhandled` | `FileReport`, sum of `unhandled` (no handler; none since task 085), plus the files of the two `UnhandledReport` cells (DCS and other kinds delivered raw) | measured |
| `pipeline.emwin_products` | `EmwinReport`, sum of `products` | measured |
| `pipeline.spacecraft_id` | `FrameReport`, last valid frame | measured |
| `pipeline.mer_db` | `Telemetry::constellation()`, last frame while locked (`crates/app/src/constellation.rs`, task 228; [Estimates](#estimates)) | calculated |

A value no stage published yet is unavailable, never zero. The fields of the dashboard processing block
([dashboard.md](../requirements/dashboard.md)) map as follows, with nothing derived:

| Field | Source |
|---|---|
| Selected satellite, active pipeline | The instance (`satellite`, `plugin` / `pipeline`) and its state |
| Processing rate | `pipeline.input_samples_per_second`, measured by the engine |
| Packets received, packets lost | Well-known counters of [packet reconstruction](#packet-reconstruction) |
| Decoding errors | Well-known counter of [error correction](#error-correction) |
| Reconstructed files | Well-known counter of [file reconstruction](#file-reconstruction) |
| Images received | Well-known counter `images_received` of [file reconstruction](#file-reconstruction), from the [image handler](#image-processing): images delivered, complete or incomplete |
| Last reception | `pipeline.last_reception`: when the last product was stored ([app.md](app.md#product-output)) |

**Spacecraft identifier.** The identifier of the frames (HRIT-VCDU-02) is reported as data and logged when it
changes (`Decoder` category). The satellite profiles of task 167 carry no spacecraft identifier, so the
warning "identifier differs from the profile" of task 168 is **not implemented**: there is nothing verified to
compare with. The reference recording of GOES-19 carries identifier 0.

**Validation** (`crates/app/tests/goes_hrit_plugin.rs`, Windows x86_64, 2026-11-13):

| Test | Data | Result |
|---|---|---|
| Stored products from the known VCDUs | `goes19-hrit-vcdu-nominal` (in the repository) through stages 12–14 built from the application's stage registry, the product sink and the product store | 44 products stored: the 30 EMWIN products of goesproc by name and byte for byte, each with its record stamped `plugin`, `satellite`, `received`; the 14 DCS files of goeslrit stored as received, type `unhandled-dcs`, with the record of the raw delivery (task 169; before it: `lrit-dcs` with a record built by the sink); counters: packets received 44, lost 0, files reconstructed 44, images received absent; EMWIN files 30, archives 2; files with no handler 0, DCS delivered raw 14. With `store_lrit_files` off: 30 stored, 14 skipped (products and records) |
| Product sink against a slow and a failing store | The same products, a store taking 50 ms per product with a queue of 2, then a store whose directory cannot be created | The sink refuses instead of waiting (no call as long as one write), every product is stored once the store catches up, none lost; with the failing store the sink refuses at once and the failure is counted |
| Pipeline on a simulated receiver | Simulated driver, 2 MS/s, real-time pacing, no HRIT signal | The receiver is tuned from 137.1 MHz to the profile's 1 694.1 MHz at start; the 14 stages run (`Running` or `Warning`, lock lost; never `Error`); the plugin is `Running`; acquisition goes on; estimates published and labeled; stop frees the source, restart runs again; an unknown satellite is refused before the receiver is touched; a 500 kHz bandwidth and a 1 MS/s rate are refused as `Unsupported` with `pipeline.hardware_insufficient`; a disconnected source ends or recovers the run and the instance still stops; no product is made up |
| IQ file to stored products (external data, `--ignored`) | `goes19-hrit-iq-nominal` (60 s, 3 MS/s) played by the IQ file source through the instance manager | 45 products stored: the 30 EMWIN products byte for byte, the 14 DCS files of goeslrit and `pH-26315233952-A.lrit` (the file of [File reconstruction](#file-reconstruction)); frames synchronized 3 394, decoding errors 0, packets received 45, lost 0, files reconstructed 45, images received absent; 210 data frames, 3 184 fill frames; graceful stop, nothing discarded; 19.6 s for the 60 s recording (3.1× real time, release build, Intel Core i7-7700). Recorded before task 169 and not repeated since: the DCS files are now stored as `unhandled-dcs` with a record (the test source was updated and not executed, the recording being absent from this checkout) |

```
cargo test -p satwebreceiver --test goes_hrit_plugin
cargo test -p satwebreceiver --release --test goes_hrit_plugin -- --ignored --nocapture
```

Since task 085 the image handler is registered: the known VCDUs and the nominal recording carry no image file, so
`images_received` is 0 where the table says absent (checked for the known VCDUs; the IQ run was not repeated).

The second command reports "Not executed" with the reason when the external recording is absent
([tests/data/goes-hrit](../../tests/data/goes-hrit/README.md)). The DC removal and frequency shift stages
added before the demodulator leave the result of the reference recording unchanged (same 3 394 frames and 45
files as tasks 080 and 083). **Not executed:** live reception with a receiver and an antenna (real hardware),
and any run on Linux or ARM64.

## Errors

`ERROR_CODES`: `goes_hrit.stage_build_failed` (a factory could not build its stage: input rate unknown or
too low, rate not a whole number of samples per symbol for the matched filter, a value the block refuses;
the message names the parameter). Parameter values outside the descriptors are refused before the factory
with the codes of [swr-plugin](swr-plugin.md#stage-factories-and-parameters).

## Tests

`cargo test -p swr-plugin-goes-hrit` (synthetic signals generated in the test, fixed seeds, labeled
synthetic): `tests/demodulator.rs` (every stage passes the conformance kit; kinds, rates, bounds and defaults
from the parameter set; the six stages from 3 MS/s with carrier +20 kHz, timing offset 0.61, symbol rate
+20 ppm at Es/N0 6 dB within 1 dB of the theoretical symbol error rate, one soft symbol per symbol within
0.01 %, mean magnitude 44, the estimates; noise reported as lock lost on the carrier and timing stages while
processing goes on; a gap of 100 000 samples bridged by re-acquisition; build refusals; no live parameter;
property test: soft symbols bit-identical for any split of the input, 12 cases); `tests/allocation.rs` (no
allocation in steady state, discontinuity included); `tests/protocol_rows.rs` (every constant cites an
existing row, no protocol value elsewhere); `src/demod/telemetry.rs` (absent values, never zero).
Constellation (task 228): `tests/demodulator.rs` (soft symbols bit-exact with and without a frame requested
before every piece; the last frame, of locked loops, in two clusters at ±A); `tests/allocation.rs` (steady
state with a frame requested: still no allocation, and a frame copied); `crates/app/src/constellation.rs`
(MER of synthetic BPSK at 12, 18 and 25 dB within 0.5 dB, normalization by A; unlocked ring, unknown lock,
too few points and zero amplitude give no MER; lock needs both loops); `crates/app/tests/goes_hrit_demodulation.rs`
(`--ignored`, external data: the nominal recording with the view, see [Estimates](#estimates)).
Frame synchronization (task 079): `tests/frame_sync.rs` (the coded pattern equals the protocol document's;
the 40 reference frames aligned, oriented and tagged, and the same stream negated; conformance kit; state,
counters and one event per change through `SyncReport`, the discontinuity marker after a re-acquisition; 30 M
synthetic noise symbols without lock; a synthetic signal through the demodulator and the synchronizer);
`tests/allocation.rs` (the stage allocates nothing in steady state).
Error correction (task 080): `tests/error_correction.rs` (the channel coding against the protocol document: the
sequence `FF 48 0E C0 9A`, the frame and VCDU lengths, the documented basis; the 40 reference frames corrected
bit-exact, the two goesrecv lost checked by their VCDU counters, per-frame counts against goesrecv's; the
conformance kit; two frames replaced by noise: not forwarded, `DataError`, `decoding_errors` 2, `LockLost` while
failing, the discontinuity carried, a wrong unit refused, reset; the interval statistics);
`tests/protocol_rows.rs` (the new constants cite their rows; their values appear nowhere else);
`tests/allocation.rs` (the stage allocates nothing in steady state, an uncorrectable frame included).
Frames, packets and files (tasks 081–083): `tests/frame_decoding.rs`, `tests/packet_reconstruction.rs` and
`tests/file_reconstruction.rs` (results above; the conformance kit for each stage; uncorrectable and malformed
frames; a corrupted packet becomes a loss marker); `tests/protocol_rows.rs` (the new constants of
`src/protocol.rs` and `src/lrit.rs` cite rows of goes-hrit.md and lrit.md).
Rice decompression (task 202): `tests/file_reconstruction.rs` (results in [File reconstruction](#file-reconstruction),
Decompression); `tests/protocol_rows.rs` (the constants of `src/decompression.rs` cite rows of lrit.md);
`tests/plugin.rs` (`rice-decompression` declared).
EMWIN (task 084): `tests/emwin.rs` (results in [EMWIN processing](#emwin-processing)); `tests/protocol_rows.rs`
(the constants of `src/emwin.rs` cite rows of emwin.md).
Weather bulletin classification (task 216): `tests/bulletin.rs` and `tests/bulletin_long.rs` (results in [Weather bulletin classification](#weather-bulletin-classification)).
Image processing (task 085): `tests/image.rs` and `tests/image_memory.rs` (results in [Image processing](#image-processing));
`tests/protocol_rows.rs` (the constants of `src/image.rs` cite rows of lrit.md); `tests/plugin.rs` (`image-products` and
the image types declared).
Text and message processing (task 169): `tests/text.rs` (results in
[Message and text processing](#message-and-text-processing)); `tests/protocol_rows.rs` (the constants of
`src/text.rs` cite rows of lrit.md).
Compatibility with Goestools (task 086): the results per validation class, the matrix and the classified
differences are in [goes-hrit-compatibility.md](../protocols/goes-hrit-compatibility.md); `tests/emwin_long.rs`
(external) compares the 912 EMWIN products of the 40-minute capture with goesproc's by name and SHA-256, and
`crates/app/tests/goes_hrit_inventory.rs` checks that every virtual channel ends as a stored product.
Plugin (task 168): `tests/plugin.rs` (the 13 metadata items declared and valid, registration, the hardware
requirements from the parameter set, the pipeline one chain from source to sink with a factory for every kind
it names); the registration with the engine's validator, the wiring and the end-to-end runs are in `crates/app`
([Plugin and pipeline](#plugin-and-pipeline)).
