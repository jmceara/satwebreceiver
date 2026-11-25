# swr-plugin-meteor-lrpt

Meteor-M LRPT plugin (`crates/swr-plugin-meteor-lrpt`), layer 3 ([modules.md](../architecture/modules.md)).
Epic 182; protocol: [meteor-lrpt.md](../protocols/meteor-lrpt.md).

## Purpose and state

Reception of the LRPT downlink of the Meteor-M satellites. Delivered by task 289: the protocol parameter
set of the link, the demodulator (IQ to soft symbols) and the link decoder (soft symbols to corrected
frames with quality metrics), as library components with tests. Not yet delivered: packets and images
(task 290); the stage adapters for the pipeline engine, the plugin metadata, satellite profiles,
pass-based reception and registration in the application (task 291). Until then the plugin does not run in
the application and is not listed by the Plugin Manager.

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

## Tests

| File | What |
|---|---|
| `tests/link.rs` | Synthetic streams of both modes (test transmitter in `tests/common`): four phases, a dropped and a damaged frame (lost and uncorrectable counts), the whole chain from IQ (2.5 samples per symbol, offset 1.5 kHz falling 300 Hz/s, timing offset 0.3, Es/N0 8 dB per component) for QPSK and OQPSK, block-split independence, refusals, fuzzing |
| `tests/protocol_rows.rs` | Every protocol item cites an existing row |
| `tests/reference_recording.rs` | The reference recording (external, ignored by default) |

The OQPSK mode of Meteor-M N2-3 and N2-4 is verified on synthetic signals only: no recording of it exists
yet (needs the station's own 137 MHz antenna).

## Errors

`LinkError` (`Configuration`, `Dsp`, `Decoder`); code `meteor_lrpt.invalid_configuration`.
