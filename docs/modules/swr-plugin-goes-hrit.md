# swr-plugin-goes-hrit

GOES-R HRIT plugin (`crates/swr-plugin-goes-hrit`), layer 3, a protocol plugin crate
([modules.md](../architecture/modules.md#dependency-rules)). Protocol: [goes-hrit.md](../protocols/goes-hrit.md);
component decisions: [goestools-analysis.md](../protocols/goestools-analysis.md#component-decisions);
requirement: [goes-hrit.md](../requirements/goes-hrit.md).

## Purpose and state

Delivered (task 078): the typed protocol parameter set of the physical layer and the demodulator as six
pipeline stages, IQ to soft symbols. **Not registered**: no plugin metadata exists yet and
`crates/app/src/plugins.rs` does not register the crate, so the application, the Plugin Manager screen and
the API do not know it. Frame synchronization (task 079), decoding (tasks 080–083), the plugin metadata, its
pipeline definition and the registration (task 168) come later.

## Layer and allowed dependencies

Layer 3. `swr-core`, `swr-dsp` and `swr-plugin` (and `swr-decoder` once it exists); enforced by
`crates/app/tests/dependency_direction.rs`. Feature `test-support` (tests and benchmarks only, never in the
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

`HritSignal::GOES_R` groups them; the factories take a `HritSignal`, so nothing else in the crate carries a
protocol value. Nothing differs between GOES-16, GOES-18 and GOES-19 at this layer.

## Demodulator

`src/demod/` (`mod.rs` kinds, parameters, defaults; `stage.rs` adapters; `telemetry.rs` estimates).
`demod::factories(&signal, &telemetry)` gives the six `StageFactory` values, in chain order, preceded in a
pipeline by `engine.convert` (native IQ to `cf32`). Each stage wraps one block of
[swr-dsp](swr-dsp.md#demodulation) and does no signal processing of its own.

| Kind | Block | Ports | Parameters (default) |
|---|---|---|---|
| `goes-hrit.rate` | `ResamplerChain` of the rate planner (task 063) to `samples_per_symbol × symbol_rate` | `complex` → `complex` | `samples_per_symbol` 2–4 (2), `attenuation_db` 40–100 (60) |
| `goes-hrit.agc` | `Agc` | `complex` → `complex` | `attack_s`, `decay_s` 1e-4–1 s (0.01) |
| `goes-hrit.carrier` | `CostasLoop` (BPSK) | `complex` → `complex` | `loop_bandwidth` 1e-4–0.05 rad/sample (0.004), `damping` 0.1–4 (0.707), `max_offset_hz` 0–400 kHz (120 kHz) |
| `goes-hrit.matched_filter` | `root_raised_cosine` + `Fir` (task 062) | `complex` → `complex` | `roll_off` 0.1–1 (`ROLL_OFF`, 0.3), `span_symbols` 4–64 (16: 33 taps at 2 samples per symbol) |
| `goes-hrit.timing` | `SymbolSync`: Mueller & Müller, 8-tap 128-phase MMSE interpolator designed over ±0.4 cycles/sample | `complex` → `complex`, one per symbol | `loop_bandwidth` 1e-4–0.05 rad/symbol (0.001), `damping` (0.707), `max_deviation` 1e-4–0.05 (`SYMBOL_RATE_TOLERANCE`, 0.002) |
| `goes-hrit.soft_symbols` | `SoftQuantizer` | `complex` → `soft_symbols` | `target_mean_abs` 8–100 (44), `time_constant_symbols` 64–1 048 576 (4 096) |

No parameter is live: the loops and filters are designed at build, a change needs a restart. Description
keys follow `stage.<kind>.<key>`; their texts are added with the registration (task 168).

**Order and rates.** The order is that of the reception chain of the protocol document: gain control, carrier
recovery, matched filter, timing. The rate stage refuses an input below `samples_per_symbol × symbol_rate`
(and below HRIT-MOD-07); the working rate is never above the input rate, so every port is bounded by the
profile's `blockSizeSamples` plus `BLOCK_MARGIN` (64); a longer unit is a data error. The matched filter needs
a whole number of samples per symbol (it refuses to build otherwise). Output rates: the working rate after
`goes-hrit.rate`, the symbol rate after `goes-hrit.timing`.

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
| Unit size | as produced from one input unit: at most `blockSizeSamples + 64` symbols, usually about half of an input unit at 2 samples per symbol; no frame alignment |
| Rate | `SampleUnit::rate` = 927 000 (nominal symbol rate) |
| Header | `sequence` per stage from 0, `time` of the input unit, `discontinuity` carried from the input |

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

Spectrum-based SNR and signal quality are task 055; the estimates reach the API with task 168.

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
gives the higher signal-to-noise ratio, as a matched filter should; the default stays 0.3 and the final
comparison by bit error rate needs the decoder (task 080).

**Throughput.** In the test, file read included: 3.0× real time (Windows x86_64, Intel Core i7-7700).
`cargo bench -p swr-plugin-goes-hrit --features test-support --bench demodulator` (synthetic signal at
3 MS/s, release, Rust 1.99.1, 2026-11-13): 94 ns per input sample, 3.5× real time, 28 % of one core, with
the Raspberry Pi 3 (16 384) and the computer (65 536) block sizes alike. Not measured on ARM64: on a
Raspberry Pi the cost has to be measured (tasks 127–129) and reduced (task 132) before live use; the
resampler (39 ns per input sample) and the carrier loop are the largest parts.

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
