# swr-dsp

Signal Processing Engine (`crates/swr-dsp`), layer 2 ([modules.md](../architecture/modules.md)).
Requirements: [../requirements/signal-processing.md](../requirements/signal-processing.md).

## Purpose

See the conceptual contract of the module in [modules.md](../architecture/modules.md#conceptual-contracts):
independent, testable DSP blocks, the FFT engine and spectrum tap, the IQ recorder. They run in the
signal segment, the spectrum tap and the recorder contexts of [threading.md](../architecture/threading.md).

## Layer and allowed dependencies

Layer 2. Depends on `swr-core`, the workspace `thiserror` and `rustfft` (task 047); `proptest` in
tests only. Enforced by
`crates/app/tests/dependency_direction.rs`.

## Current state

`Not Implemented` (module descriptor): format conversion (task 057), the [FFT engine](#fft-engine)
(task 047) and [frequency correction](#frequency-correction) (task 061) exist, but nothing runs them
in the application yet (the spectrum tap and its API are task 048, the pipeline stages tasks
067–070). Filtering (062), resampling (063), DC removal (163) and IQ recording (064) are added by
their tasks.

## Format conversion

Task 057. `src/convert.rs`. Converts native device samples into the working format `cf32` (full
scale 1.0); the sample types and blocks are those of
[swr-core](swr-core.md#sample-blocks-and-block-pool).

| Item | Description |
|---|---|
| `cu8_to_cf32(src, dst)` | Offset-binary 8-bit (RTL-SDR): `(x − 127.5) / 127.5`; 0 → −1.0, 255 → +1.0 (within one unit in the last place, the factor `1 / 127.5` being rounded), no value maps to exactly 0 |
| `cs16_to_cf32(src, dst)` | Signed 16-bit: `x / 32768`; −32768 → −1.0, 32767 → 0.99997. Exact (power-of-two scale) |
| `ToCf32` | Trait implemented by `Cu8`, `Cs16` and `Cf32` (plain copy): `convert(src, dst)` |
| `convert_block(&SharedBlock<S>, &mut WritableBlock<Cf32>)` | Converts a native block into a working-format block: samples, length and metadata (sequence, rates, timestamps, discontinuity flag) |

Rules:

- `dst` must hold at least `src.len()` samples; otherwise `DspError::DestinationTooSmall`
  (`dsp.destination_too_small`, class `internal`) and `dst` is left untouched (`convert_block`
  leaves the destination block empty). Nothing allocates.
- The loops are branch-free over equal-length slices so the compiler vectorizes them (NEON on
  ARM64, SSE2 on `x86_64`); no intrinsics and no `unsafe`.
- 12-bit packed samples are not supported yet: no driver delivers them today. The driver that needs
  them (Airspy, task 041, if it enables packing) adds the conversion with its documented layout.

Benchmark (`cargo bench -p swr-dsp --bench conversion`, release, blocks of 65 536 samples, Windows
`x86_64`, Intel Core i7-7700, Rust 1.99.1, 2026-11-11): `cu8` 1.0 ns per sample (≈ 990 MS/s),
`cs16` 0.30 ns per sample (≈ 3300 MS/s), `cf32` copy 0.23 ns per sample. The highest sample rate of
the supported devices is 10 MS/s. Not yet measured on ARM64 (Phase 13).

## FFT engine

Task 047. `src/fft/` (`mod.rs` engine, `window.rs` windows), public module `swr_dsp::fft`. Library:
`rustfft` 6.4.1 ([dependencies](../development/dependencies.md)), SIMD selected at run time (AVX/SSE
on `x86_64`, NEON on ARM64).

| Item | Description |
|---|---|
| `FftConfig { size, window, overlap, sample_rate, frames_per_second }` | `size` a power of two in [`MIN_SIZE` = 16, `fftMaxSize`]; `overlap` in [0, 0.9]; `frames_per_second` in [1, `fftMaxFramesPerSecond`]; `sample_rate` above 0. `validate(&FftLimits)` |
| `FftLimits::from_profile(&PerformanceProfile)` | `max_size` = `fftMaxSize`, `max_frames_per_second` = `fftMaxFramesPerSecond` (overrides included) |
| `FftEngine::new(config, &limits)` | Builds the plan, the window and every buffer (control side) |
| `FftEngine::process(&input, \|spectrum\| …) -> usize` | Feeds `cf32` samples; calls back once per frame instant in this input; returns the count. Allocates nothing |
| `FftEngine::reconfigure(config, &limits)` | Rebuilds buffers and window; the plan comes from the engine's planner, which keeps every plan it made, so a size used before reuses its plan. Clears the history. Control side only; a refused configuration leaves the engine unchanged |
| `FftEngine::reset()` | Forgets the history and restarts the counters; no allocation |
| `Spectrum { sequence, end_sample, sample_rate, power, dbfs }` | Borrowed for the callback. `power`: normalized linear power per bin (to average); `dbfs`: the same in dB. `bin_width_hz()`, `offset_hz(index)` |
| `Window` | `Rectangular`, `Hann`, `BlackmanHarris` (4-term); `as_str`/`parse` (`rectangular`, `hann`, `blackman_harris`); `coherent_gain()`, `enbw_bins()`, `coefficients(size)` |

Numerical conventions:

- **Windows** are periodic (DFT-even), `w[n] = a0 − a1·cos(2πn/N) + a2·cos(4πn/N) − a3·cos(6πn/N)`.

  | Window | Coefficients | Coherent gain | ENBW (bins) | Highest side lobe |
  |---|---|---|---|---|
  | Rectangular | 1 | 1.0 | 1.0 | −13 dB |
  | Hann | 0.5, 0.5 | 0.5 | 1.5 | −31 dB |
  | Blackman-Harris (4-term) | 0.35875, 0.48829, 0.14128, 0.01168 | 0.35875 | 2.0044 | −92 dB |

  Coefficients and side lobes: F. J. Harris, Proc. IEEE 66(1), 1978. Coherent gain and ENBW are
  computed from the coefficients and checked against the generated windows.
- **dBFS reference:** full scale is the `cf32` amplitude 1.0. `P[k] = |X[k]|² / (Σw)²`, so a complex
  tone `A·e^{jωn}` centered on a bin reads `A²` (`20·log10 A` dBFS) with every window; a real
  full-scale sine (two tones of amplitude 0.5) reads −6.02 dBFS in each of its two bins. White noise
  of total power `σ²` reads `σ²·ENBW/N` per bin, and the sum of all bins of a tone is `A²·ENBW`.
  Levels below −200 dBFS (`DBFS_FLOOR`) read −200 (no `−inf`).
- **DC centered:** output index `i` holds FFT bin `(i + N/2) mod N`: index 0 is −fs/2, index `N/2`
  is 0 Hz, index `N − 1` is `fs/2 − fs/N`. `offset_hz(i) = (i − N/2)·fs/N`.
- **Output rate:** a frame is the most recent `size` samples at a frame instant. Instants are `stride`
  samples apart, `stride = max(ceil(sample_rate / frames_per_second), size − floor(size · overlap))`;
  the first is when `size` samples have arrived. The overlap therefore bounds the frame rate of large
  frames at high requested rates; at low rates frames do not overlap and samples between frames are
  not copied. The result is independent of how the input is split into blocks.

Tolerances verified by the tests: tone level within 0.01 dB (unit) and 0.02 dB (property test over
every size 16–65 536); noise floor within 0.1 dB of `σ²·ENBW/N` (400 averaged frames of 512 bins);
total power within 0.1 % of `A²·ENBW`.

Benchmark (`cargo bench -p swr-dsp --bench fft`, release, Windows `x86_64`, Intel Core i7-7700,
AVX2, Rust 1.99.1, 2026-11-12), time per spectrum including window, FFT, power and dB:

| Size | Rectangular | Hann | Blackman-Harris |
|---|---|---|---|
| 1 024 | 9.3 µs | 9.8 µs | 9.2 µs |
| 4 096 | 36.4 µs | 36.1 µs | 35.5 µs |
| 8 192 | 70.4 µs | 69.7 µs | 73.2 µs |
| 16 384 | 143 µs | 154 µs | 154 µs |
| 65 536 | 650 µs | 610 µs | 635 µs |

A 10 MS/s stream in 65 536-sample blocks, 65 536 bins at 30 spectra per second, costs 2.1 % of one
core (2.1 ns per input sample), dominated by the 30 spectra. Not yet measured on ARM64 (Phase 13);
the Raspberry Pi 3 profile limits the engine to 4 096 bins at 10 spectra per second.

## Frequency correction

Task 061. `src/freq/` (`mod.rs` mixer, `ppm.rs` PPM helper), public module `swr_dsp::freq`.

| Item | Description |
|---|---|
| `Mixer::new(sample_rate, shift_hz)` | NCO mixer: `y[n] = x[n] · e^{j·2π·shift·n/fs}`. `|shift| ≤ fs/2` |
| `Mixer::centering(sample_rate, offset_hz)` | Moves a signal at `offset_hz` to 0 Hz (shift `−offset_hz`), for a receiver tuned with an offset |
| `process(&mut samples)`, `process_into(&input, &mut output)` | Rotate a block in place or into a buffer at least as long (else `dsp.destination_too_small`, nothing written, phase unchanged). Slices in, slices out: the stage adapters of task 069 wrap them |
| `set_shift(hz)` | New shift from the next block; the phase is kept, so the output is continuous. Rewrites the table in place (256 phasors) |
| `applied_shift_hz()`, `phase_turns()`, `reset()` | Shift after quantization; phase of the next sample in turns; restart at phase 0 |
| `PpmCorrection::new(ppm)` | Reference error, ±1000 ppm at most: `tuning_request(F)`, `sample_rate_request(fs)`, `actual_sample_rate(requested)`, `apparent_offset_hz(F, requested)`, `digital_shift_hz(F, requested)` |

Design and numerical conventions:

- **Accumulator:** 64-bit fixed point, one turn = 2^64, wrapping addition: the accumulation is exact
  for any run length (checked over 33.5 M samples). The increment is `round(shift/fs · 2^64)`,
  computed from a double-precision `shift/fs`; that representation (relative error ~10⁻¹⁶) is the only
  source of phase deviation, below 10⁻⁹ turns after 33.5 M samples (about 10⁻⁵ turns per day at
  10 MS/s). This replaces the double-precision accumulator of the task text: same purpose, more
  precision, no `fract` step.
- **Rotation:** every 256 samples (`CHUNK`) the exact phasor of the accumulator is computed in double
  precision, then each sample is multiplied by that phasor times a table entry `e^{j·2π·k·Δ}` (single
  precision). Error per sample below 2·10⁻⁶ of full scale (tested); the inner loop is branch-free over
  equal-length slices and is vectorized by the compiler (SSE2/AVX on `x86_64`, NEON on ARM64), no
  intrinsics and no `unsafe`.
- **Sign:** a positive shift moves the spectrum up. `Mixer::centering(fs, +f)` brings a tone at `+f`
  to the center bin of the [FFT engine](#fft-engine).
- **PPM model:** one reference crystal drives the LO and the sample clock. With `e = ppm·10⁻⁶`, a
  request `R` gives an LO of `R(1+e)` and a rate request `fs` gives `fs(1+e)`; a signal at RF `F` then
  appears, read at the nominal rate, at `F/(1+e) − R`.
- **Policy (which correction is used):** the frequency is corrected **at the device**: the device is
  asked for `tuning_request(F) = F/(1+e)`. What the device cannot apply (whole-hertz tuning, below
  1 Hz; or the whole correction, if the device was tuned without it) is removed **digitally** by a
  mixer of shift `digital_shift_hz(F, requested)`. The **sample-rate** error (`fs·e`, 4.5 S/s at
  3 MS/s and 1.5 ppm) is **not** corrected here: the supported devices list fixed rates, and the
  symbol timing recovery of the demodulator (task 078) or the resampler (task 063) absorbs it.

Benchmark (`cargo bench -p swr-dsp --bench freq`, release, Windows `x86_64`, Intel Core i7-7700,
Rust 1.99.1, 2026-11-12, blocks of 65 536 samples): 0.67 ns per sample into a buffer (≈ 1500 MS/s),
0.64 ns per sample in place; 10 MS/s costs under 0.7 % of one core. Not yet measured on ARM64
(Phase 13).

## Errors

Error type `DspError` (`src/error.rs`), convertible into `swr_core::Error`; codes in `ERROR_CODES`.

| Code | Class | When |
|---|---|---|
| `dsp.destination_too_small` | `internal` | A conversion destination shorter than its source |
| `dsp.fft_size_not_allowed` | `resource_limit_exceeded` | FFT size not a power of two in [16, `fftMaxSize`] |
| `dsp.fft_rate_not_allowed` | `resource_limit_exceeded` | Spectrum rate 0 or above `fftMaxFramesPerSecond` |
| `dsp.fft_parameter_invalid` | `invalid_input` | Overlap outside [0, 0.9] or sample rate 0 |
| `dsp.invalid_parameter` | `invalid_input` | A parameter of another block out of range (mixer sample rate or shift, PPM value); carries the block and parameter names |

## Tests

Frequency correction (task 061): `src/freq/tests.rs` (a tone at four offsets moved to the center bin
at its level and matching the exact result; continuity across blocks of 1 to 4096 samples; a shift
change at a block boundary against the exact piecewise phase; exact accumulation and bounded phase
deviation over 33.5 M samples; quantization below 1 µHz; validation and the short-destination
refusal); `src/freq/ppm.rs` (device and digital corrections agreeing, rate requests, range).

FFT engine (task 047): `src/fft/tests.rs` (tone bin and level per window, no leakage of a
bin-centered tone with the rectangular window, white-noise floor per window against the theory, DC
centering, output rate decimation across blocks, the overlap bound on the stride, block-split
independence, nothing before a full frame, silence at the floor, validation against the limits, plan
reuse on reconfiguration, limits from a profile); `src/fft/window.rs` (identifiers, coherent gain and
ENBW from the coefficients); `tests/allocation.rs` (counting allocator: no allocation while
processing and resetting the FFT engine, nor while mixing and changing the mixer shift); `tests/fft_properties.rs` (`proptest` over every size, window, bin and
amplitude: peak bin, level and total power).

`cargo test -p swr-dsp`: descriptor; error code, class and conversion; `cu8` and `cs16` against the
reference formula for every possible value, extremes and zero; `cf32` copy; a short destination is
refused and left untouched; block conversion carries samples and metadata, and an oversized source
leaves the destination block empty.
