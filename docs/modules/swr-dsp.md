# swr-dsp

Signal Processing Engine (`crates/swr-dsp`), layer 2 ([modules.md](../architecture/modules.md)).
Requirements: [../requirements/signal-processing.md](../requirements/signal-processing.md).

## Purpose

See the conceptual contract of the module in [modules.md](../architecture/modules.md#conceptual-contracts):
independent, testable DSP blocks, the FFT engine and spectrum tap, the IQ recorder. They run in the
signal segment, the spectrum tap and the recorder contexts of [threading.md](../architecture/threading.md).

## Layer and allowed dependencies

Layer 2. Depends on `swr-core`, the workspace `thiserror` and `rustfft` (task 047), `serde_json`,
`sha2` and `time` for IQ recording (task 064); `proptest` in tests only. Enforced by
`crates/app/tests/dependency_direction.rs`. Feature `test-support` (task 078): the synthetic signals of
`demod::testing` for the tests of this crate and of the protocol plugins; never enabled in the binary.

## Current state

`Not Implemented` (module descriptor): format conversion (task 057), the [FFT engine](#fft-engine)
(task 047), [frequency correction](#frequency-correction) (task 061), [filtering](#filtering) (task
062) and [resampling](#resampling) (task 063) exist, but nothing runs them in a pipeline yet
(the pipeline stages are tasks 067–070); the [spectrum service](#spectrum-service) (task 048) runs the FFT engine
on the acquisition stream of a watched device. [DC offset
removal](#dc-offset-removal) (task 163) and the [demodulation](#demodulation) blocks (task 078) exist too, and the [DVB-S2 receiver](#dvb-s2-receiver) (task 372). [IQ recording](#iq-recording) (task 064) runs in
the application: started through the API or at startup, written by its own thread.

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
  neither converted nor copied: `process` takes the native format of the device (`cu8`, `cs16`, `cf32`) and converts only the
  samples of a frame. The result is independent of how the input is split into blocks.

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

The FFT work of the tap of a watched 3 MS/s `cs16` receiver (2 048 bins, 15 spectra per second, blocks of 32 768 samples from a pool larger than the
caches; same benchmark, same PC, 2026-12-25): 0.21 % of one core when every block was converted first, 0.05 % converting only
the frames. Not measured on ARM64.

## Spectrum service

Task 048. `src/spectrum/` (`mod.rs` service, `tap.rs` tap thread, `frame.rs` frame and reduction, `average.rs` averaging and noise floor), public
module `swr_dsp::spectrum`. A tap on the acquisition stream of a device that runs the [FFT engine](#fft-engine)
and publishes compact quantized frames, **one computation shared by every consumer**. The service knows no
device and no transport: the composition root injects how to open a subscription
(`crates/app/src/spectrum.rs`), and the WebSocket channel of `swr-api`
([swr-api.md](swr-api.md#spectrum)) is the consumer.

| Item | Description |
|---|---|
| `Spectrum::new(source, FftLimits, ThreadManager)` | The service. `SpectrumSource` opens a `spectrum` subscription to a device (class `spectrum`, `DropOldest`, 4 blocks) and starts its stream when it is not running; tap threads are created by the `ThreadManager` (role `low_priority`, `swr-spec-<n>`). Cloning shares it |
| `acquire(device) -> SpectrumLease` | Takes a lease on the tap of a device, starting the tap with the first one (it may wait for the device's worker: call it from a thread that may block). The tap runs while a lease exists; dropping the last one asks the thread to stop (it never waits) and the thread releases its subscription within 50 ms |
| `subscribe(capacity)` | The frames of every device, on a bounded lossy event bus: a consumer that falls behind loses frames of its own queue (`dropped_total`), never the tap's time |
| `config(device)` / `configure(device, SpectrumConfig)` | `SpectrumConfig { fft_size, window, frames_per_second, average }`, validated by the FFT engine's rules against `FftLimits::from_profile` (`dsp.fft_size_not_allowed`, `dsp.fft_rate_not_allowed`) and the averaging against its limits (`dsp.invalid_parameter`, [below](#spectrum-service)). Default 2 048 bins, Hann, 15 frames per second, reduced to the limits of a low profile. A running tap applies the change at its next block (history cleared, so the first frame follows one FFT of samples later, flagged as a break). Memory only: not persisted. At most 64 devices hold a configuration |
| `status(device) -> SpectrumStatus` | `running`, `consumers`, `sample_rate_hz`, `center_frequency_hz`, `frames_published`, `blocks_lost` (its own queue), `discontinuities` (reported by acquisition) |
| `stop_all()` | Stops and joins every tap (application shutdown) |
| `SpectrumFrame` | `device`, `sequence`, `time`, `instant`, `center_frequency_hz`, `span_hz` (the sample rate), `discontinuity`, `noise_floor_db` (task 052), `bins` (quantized, ascending frequency, DC-centered) |
| `quantize_db`, `dequantize_db`, `reduce_max` | The quantization and the resolution reduction |

- **The tap never disturbs acquisition.** It reads its own `spectrum` subscription, feeds each native block to
  the engine, which converts only the samples of a frame (no allocation in `process`), and publishes. A tap that cannot keep
  up loses blocks of its own queue, counted (`blocks_lost`, and `Received::lost` flags the gap); the acquisition
  thread only offers a block to a bounded queue and goes on
  ([data-flow.md](../architecture/data-flow.md#consumer-classes)). Under load the fan-out gives the tap one block
  in 2 or 4 (`reduced`, `minimal`), so the work of the tap drops first; the per-client rate follows the same
  levels in the API. The thread allocates one frame (the bins and the `Arc`) per published frame, outside the
  acquisition path.
- **Breaks.** A gap reported by acquisition (lost blocks, discontinuity flag), a retune (a different center
  frequency) or a change of the sample rate resets the engine's history, so samples of different stretches never
  share a spectrum, and the next frame carries `discontinuity`. A change of the sample rate rebuilds the engine
  for the new rate.
- **Quantization.** Linear in dB, one byte per bin: `dBFS = FLOOR_DB + value · STEP_DB`, `FLOOR_DB` = −120 and
  `STEP_DB` = 0.5, so 0 is −120 dBFS, 240 is 0 dBFS (a full-scale complex tone) and 255 is +7.5 dBFS. Levels
  outside the range clamp; the worst error inside it is a quarter of a dB. The scale travels in every frame header
  of the binary format, so it can change without changing the layout.
- **Reduction.** `reduce_max(source, out)` gives output bin `j` the maximum of the source bins
  `⌊j·N/W⌋ … ⌊(j+1)·N/W⌋`: every source bin belongs to exactly one output bin, so a narrow carrier survives any
  width (property tested at every position). The reduction is done per width in `swr-api`, not here.
- **Averaging and the noise floor (task 052).** `AverageConfig { mode, count, time_constant_ms }` is part of the
  configuration; the tap owns one `Averager` whose buffers are sized when the FFT size is known and reused (a frame
  allocates only its quantized bins). Averaging is on the **linear power** of each bin (`Spectrum::power`) at the
  full FFT resolution, and the result is converted to dBFS once; averaging dB values would bias the noise low.
  The modes: `off` (every spectrum published); `block` (the mean of `count` spectra, 2 to 256, published once per
  block, so the frame rate falls by `count` and the variance of a noise bin by the same factor); `exponential`
  (`avg += a * (power - avg)`, `a = 1 - exp(-dt / tau)`, `tau` 10 ms to 60 s, `dt` the hop of the engine, so it
  follows the signal time and not the wall clock; one frame per spectrum; the first spectrum after a reset starts the
  average). The averaging restarts, like the engine, at every break (lost blocks, retune, sample rate) and at every
  change of the configuration, and the frame after it is flagged. The **noise floor** is the median of the bins
  of the published (averaged) spectrum, found with a selection on a reused scratch buffer: a minority of carriers
  does not move it (tested with tones and with a signal over 40 % of the bins). For noise alone the median of one
  spectrum is about 1.6 dB under the mean power (the power of a bin is exponentially distributed); with 8
  averaged spectra the difference is about 0.2 dB and under 0.1 dB from 16; the tests hold the estimate within 0.2 dB
  of the theory unaveraged and 0.15 dB with 32 spectra, and the averaged variance of noise within 15 % of `1/N`.
  The tap sets the field `noise_floor_db` in each frame; reading it needs no work in the consumers.

### Signal quality

Task 055. `src/spectrum/quality.rs` measures a **band** of the averaged spectrum and publishes the result with each
frame. Every value is **calculated from the spectrum** (provenance `calculated`, method `spectrum-band-snr`): none is
a hardware measurement, and none says whether a decoder will lock (decoder quality comes from the pipeline metrics).

- **Band.** `QualityBand { center_hz, bandwidth_hz }` in absolute frequencies, so it follows a retune. The service
  keeps one per device in memory (`set_quality_band`, `quality_band`); a running tap reads it at each frame, so
  changing it does not restart the FFT or the averaging. The band takes the bins of the full-resolution spectrum
  whose center lies inside it, cut to the span; fewer than 3 bins (`MIN_BAND_BINS`) is not measured and the frame
  carries no quality.
- **Levels and bandwidth correction.** The levels are those of the FFT engine (`P[k] = |X[k]|² / (Σw)²`): a tone of
  amplitude `A` reads `A²` in its bin, the sum of the bins of a tone is `A²·ENBW` and white noise of total power
  `σ²` reads `σ²·ENBW/N` per bin, with `ENBW` the equivalent noise bandwidth of the window in bins. Therefore
  channel power `C = Σ_band P / ENBW`, in dBFS (signal plus noise inside the band).
- **Noise.** `n̄`, the mean power of the noise bins, is taken from the bins **outside** the band (at a regular stride,
  at most 4 096 of them; the whole spectrum when fewer than 16 bins lie outside), keeping the bins no more than
  10 dB (`NOISE_CUT_DB`) above the median of the same bins, so carriers and other signals do not count. The cut
  biases the mean of unaveraged noise by about 0.03 dB. Noise density `N₀ = n̄ / (ENBW · bin width)` in dBFS per
  hertz; noise power in the band `N = n_band · n̄ / ENBW`.
- **SNR.** `SNR = (C − N) / N`, in dB: the signal power over the noise power **in the bandwidth of the band**
  (a wider band holds more noise, so the same signal reads a lower SNR). A band with no signal has an estimate
  around zero and reads a value far under the weak threshold; the value is limited to −40…99 dB.
- **Smoothing over time** (owner review 2026-11-21). The measurement a tap publishes is averaged over time by
  `QualitySmoother`: an exponential average of the linear channel and noise powers with a time constant of 2 s
  (`QUALITY_SMOOTHING_S`), from which the SNR, the indicator and the noise density follow, so the SNR read while turning
  an antenna follows a change within a few seconds instead of jumping with the noise of each frame. A measurement of
  another band, a gap, a retune or a reconfiguration starts the average over. No allocation.
- **Occupied bandwidth.** The width that holds 99 % (`OCCUPIED_FRACTION`) of the signal power: the bins of the band
  at least twice (3 dB over) `n̄` count with their excess over `n̄`, and 0.5 % of that power is left out on each
  edge. Reported from 3 dB of SNR (`OCCUPIED_MIN_SNR_DB`); under it the noise decides the edges and it is absent.
  Its resolution is one FFT bin.
- **Indicator.** `QualityLevel` from the SNR: `none` under 3 dB, `weak` from 3, `usable` from 8, `good` from 15
  (`WEAK_SNR_DB`, `USABLE_SNR_DB`, `GOOD_SNR_DB`). They are general thresholds for a spectrum-only reading, not a
  prediction for any decoder; the interface labels them an estimate.
- **Limits of the estimate.** A single unaveraged frame fluctuates by a few tenths of a dB over a band of hundreds of
  bins; the averaging of task 052 steadies it. A band that covers most of the span leaves little noise outside it
  (the noise is then read from the bins of the whole spectrum under the 10 dB cut, so a strong wide signal biases
  the noise up and the SNR down). Overload (clipping) and the receiver's own noise are inside the numbers.
- **Publication.** The tap measures once per published frame (`SpectrumFrame::quality`), keeps the latest as a
  `QualityReading { quality, time, sequence }` (`Spectrum::quality`, `None` while the tap does not run) and the
  frames carry it in the spectrum header (frame format version 3,
  [swr-api.md](swr-api.md#spectrum-frames)); the REST resource shows the same reading.
- **Lifecycle.** The tap ends by itself when its subscription closes (the device was released) and is replaced by
  a new tap at the next `acquire`; a lease of an ended tap reports `is_live() == false`. At most four taps run
  at once (`dsp.spectrum_limit`).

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

## DC offset removal

Task 163. `src/dc/` (`mod.rs` blocker, `imbalance.rs` estimator), public module `swr_dsp::dc`.

| Item | Description |
|---|---|
| `DcBlocker::new(sample_rate, time_constant_s)` | Single-pole DC blocker on I and Q. `time_constant_s × fs ≥ 1` |
| `process(&mut samples)`, `process_into(&input, &mut output)` | Remove the offset in place or into a buffer at least as long (else `dsp.destination_too_small`, nothing written, state unchanged). Slices in, slices out: the stage adapters of task 069 wrap them |
| `process_flagged(&mut samples, discontinuity)` | As `process`, resetting first when the block follows a discontinuity (the block metadata flag) |
| `set_time_constant(s)`, `reset()` | New constant from the next sample, state kept; forget the state |
| `dc()` | **Metric:** current DC estimate (`DcLevel { i, q }`, full scale 1.0, `magnitude()`) |
| `cutoff_hz()`, `settling_time_s(fraction)`, `response_magnitude(f)` | Documented response: −3 dB frequency, settling time, exact magnitude at a frequency |
| `ImbalanceEstimator` | **Metric:** `update(&samples)` accumulates the second moments of I and Q; `estimate()` returns `ImbalanceEstimate { gain_db, phase_deg }` once `MIN_SAMPLES` (1024) samples are in the window; `reset()` starts a new window |

Design and numerical conventions:

- **Filter:** a running mean `m[n] = m[n−1] + α(x[n] − m[n−1])` is subtracted, `y = x − m`, so
  `H(z) = (1−α)(1−z⁻¹) / (1−(1−α)z⁻¹)`: an exact zero at 0 Hz, unit gain well away from it.
  `α = 1 − e^{−1/(τ·fs)}`.
- **Documented response:** −3 dB at `fc ≈ 1/(2πτ)`; a DC step falls to 1 % in `4.6·τ`
  (`settling_time_s(0.01)`), to 0.1 % in `6.9·τ`. A tone at 10·fc or higher passes within 1 % (tested at
  1 kHz with τ = 10 ms, fc ≈ 16 Hz). Choose τ per use: a long constant (≥ 100 ms) for the
  narrow-band GOES channels, shorter for wideband spectrum views.
- **State:** the mean is double precision (no drift: checked over 10 M samples) and survives block
  boundaries (bit-identical output for any split). The first sample after a reset seeds the mean, so
  a stream start or a discontinuity shows no step; a retune changes the offset and should be flagged
  as a discontinuity by the caller.
- **Imbalance:** with `i = A cos θ`, `q = gA sin(θ+φ)`: `gain_db = 10·log10(E[q²]/E[i²]) = 20·log10 g`
  and `φ = asin(E[iq]/√(E[i²]E[q²]))`. Run it on the blocker's **output**: a residual DC offset would
  bias the second moments. It is a **measurement only**; IQ imbalance correction is out of scope (a
  future task, if measurements justify it). Valid for signals that are symmetric in I and Q when
  balanced (noise, tones, modulated carriers); an asymmetric signal reads as imbalance. Window sums
  are double precision; callers `reset()` once per reporting interval.
- **No allocation** in `process`, `process_into`, `process_flagged`, `reset`, `set_time_constant` or
  `update` (counting allocator test).

Benchmark (`cargo bench -p swr-dsp --bench dc`, release, Windows `x86_64`, Intel Core i7-7700,
Rust 1.99.1, 2026-11-12, blocks of 65 536 samples): blocker 3.1 ns per sample (≈ 320 MS/s; the
double-precision recursion is serial), imbalance estimator 1.0 ns per sample (≈ 1000 MS/s). At 3 MS/s
(Airspy Mini) the blocker uses about 1 % of one core. Not yet measured on ARM64 (Phase 13).

## Filtering

Task 062. `src/filter/` (`design.rs` designs, `mod.rs` direct and decimating FIR, `fftfir.rs`
overlap-save), public module `swr_dsp::filter`.

| Item | Description |
|---|---|
| `lowpass(&LowpassSpec)` → `Vec<f32>` | Kaiser-windowed sinc. `LowpassSpec { sample_rate, passband_hz, transition_hz, attenuation_db }` (21–150 dB, passband + transition ≤ fs/2); cutoff at the middle of the transition band |
| `bandpass(&LowpassSpec, center_hz)` → `Vec<Cf32>` | The low-pass prototype moved to `center_hz` (complex taps, one side of the spectrum): passband `center ± passband_hz` |
| `root_raised_cosine(sps, roll_off, span)` → `Vec<f32>` | RRC for matched filtering (task 078): integer samples per symbol ≥ 2, roll-off in (0, 1], span ≥ 2 symbols, `span·sps + 1` taps (odd) |
| `kaiser_beta`, `kaiser_taps`, `kaiser_window` | Kaiser's formulas: β from attenuation; taps `(A − 7.95)/(14.36·Δf) + 1` rounded up to odd; window by the I0 power series |
| `Fir<f32>`, `Fir<Cf32>` | Streaming FIR on complex samples with real or complex taps; `process(&in, &mut out)`, `process_in_place`, `delay()`, `reset()`. History carried across blocks |
| `DecimatingFir<T>` | FIR and decimation by an integer factor: computes only the kept outputs; `outputs_for(n)`, `process` returns the count. Phase carried across blocks |
| `FftFir` | Overlap-save FIR for long filters, real or complex taps: FFT size the smallest power of two ≥ max(4N, 512); fixed **latency** `L − N + 1` samples (`latency()`), in addition to the group delay of the taps |

Design conventions:

- Deterministic designs, computed in double precision and rounded once to `f32`; linear phase (odd,
  symmetric) with group delay `(N − 1)/2`, up to 4095 taps.
- **Normalization:** low-pass unit DC gain (taps sum to 1); band-pass unit gain at its center; RRC
  unit energy (Σh² = 1), so RRC ∗ RRC has a peak of 1 and zero crossings at whole symbols.
- **Margin:** Kaiser's formulas are approximate (a 40 dB design measured a passband ripple 14 % above
  `δ = 10^(−A/20)`), so the window and the length are computed for `A + 2` dB (`DESIGN_MARGIN_DB`).
  With it, every tested design meets both its passband ripple `20·log10(1 + δ)` and its stopband
  `−A` (within 0.5 dB of grid measurement).
- **Kernels (task 239):** the history is a buffer of the last `N − 1` samples followed by a piece of
  up to 1024 input samples, with the real and imaginary parts in **separate arrays**
  (`SampleWindow`): the window of each output is one slice of each, every sample is stored before
  any window is read, and the vector loads take whole vectors of one component. Real taps use the
  explicit SIMD kernels of [SIMD kernels](#simd-kernels); the taps are padded with zeros on the
  oldest side to a multiple of 4 (exact zeros added). `Fir<f32>` computes **eight consecutive
  outputs at a time** (each loaded vector feeds several outputs, the taps stay in registers); the
  outputs outside a block of eight are computed one by one in the same order of additions, so
  streaming in any split is **bit-identical** to one-shot filtering. `DecimatingFir` and complex
  taps compute each kept output alone (`Tap::dot`); the decimating filter's outputs equal every
  M-th output of the full-rate filter within rounding (10⁻⁶; another order of additions) and are
  bit-identical across splits. Agreement with a double-precision convolution: within 10⁻⁶ of full
  scale. Overlap-save agrees with the direct filter within 2·10⁻⁵ and is itself
  bit-identical across splits (blocks are cut by sample count).
- No allocation in `process` (checked); construction allocates.

**FFT-based filtering (scope item 4), evaluated by benchmark** (`cargo bench -p swr-dsp --bench
filter`, release, Windows `x86_64`, Intel Core i7-7700, Rust 1.99.1, 2026-11-12, blocks of 65 536
samples, ns per sample):

| Taps | Direct, real taps | `FftFir` | Ratio |
|---|---|---|---|
| 31 | 19.1 | 2.9 | 6.7× |
| 63 | 32.2 | 3.1 | 10× |
| 127 | 54.2 | 3.5 | 15× |
| 255 | 93.7 | 4.4 | 21× |
| 511 | 179 | 4.3 | 41× |
| 1023 | 349 | 5.7 | 61× |

Complex taps, direct: 38 ns (31 taps), 154 ns (127 taps). Decimating, per input sample: 14.6 ns
(127 taps, factor 4), 13.2 ns (255 taps, factor 8). The direct form keeps the interleaved sample
layout, which limits its vectorization to about 0.17 ns per multiply-add (measured before task 239
changed the layout); overlap-save wins from 31 taps on this host, so `FftFir` was implemented. **Choice:** `FftFir` for filters of 31 taps or more
at full rate when its latency (one block) is acceptable; `Fir` for short filters, zero latency or
sample-by-sample control loops; `DecimatingFir` when decimating (it computes only the kept
outputs). Not yet measured on Raspberry Pi (Phase 13): the crossover there is recorded by that
measurement.

## Resampling

Task 063. `src/resample/` (`mod.rs` resamplers, `plan.rs` planner and chain), public module
`swr_dsp::resample`.

| Item | Description |
|---|---|
| `ResamplerSpec { attenuation_db, passband_fraction, transition_aliasing }` | Default 60 dB, 0.8, `false`: passband up to 80 % of the Nyquist frequency of the lower rate, stopband from that Nyquist frequency. With `transition_aliasing` (task 239) the stopband starts at `lower rate − passband edge`: aliases or images may fall into the transition band, never into the passband (the rule of the planner's decimating stages); about half the taps at 0.8. For a signal whose band ends at the passband edge and whose consumer removes the rest (a demodulator before its matched filter) |
| `RationalResampler::new(L, M, &spec)` | Output rate = input × L/M (reduced; each ≤ 1024, task 239; was 256). Polyphase bank of a Kaiser low-pass designed at `L·fs` with gain `L`; `outputs_for(n)` exact, `process(&in, &mut out) -> count`, `delay_input_samples()`, `factors()`, `reset()` |
| `ArbitraryResampler::new(ratio, &spec)` | Ratio in [1/4096, 64]: 64-branch bank (plus the shifted first branch) with linear interpolation between the two branches around each output time; `applied_ratio()` |
| `plan(input_rate, output_rate, &spec) -> RatePlan` | Stages and cost (`macs_per_input_sample`, `macs_per_second()`); configuration time only |
| `ResamplerChain::new(&plan, max_block)` | Runs a plan with intermediate buffers sized for `max_block`; `process`, `outputs_for` (exact), `process_block(&SharedBlock, &mut WritableBlock)` with metadata, `delay_input_samples()`, `reset()` |

Design:

- **Streaming form:** after each input sample, every output whose time lies before the next input
  is computed from the last `K` inputs with the branch of its fractional position. Rational time is an
  exact integer phase (units of `1/L` input sample), so the output count after `n` inputs is exactly
  `ceil(n·L/M)` from a fresh start (checked over 786 432 inputs for five ratios). Arbitrary time is
  24.40 fixed point: the step is quantized to 2⁻⁴⁰ input samples (relative ratio error below 10⁻¹²);
  the accumulation itself is exact, so the timing drift is that quantization only (under one sample
  in 10¹² outputs at ratio 1); the output count after 2.1 M inputs is within one sample of the ideal.
- **Rational loop (task 239):** a loop over the outputs, not the inputs: each output takes its
  window and branch, then moves by the input advance of its slot (`⌊((s·M mod L) + M)/L⌋`,
  precomputed; the pattern repeats every `L` outputs), so no branch depends on the irregular number
  of outputs per input. The bank is stored **in the order the outputs use it** (output `k` uses
  branch `k·M mod L`, at slot `k mod L`): a bank larger than the data cache (309 branches of 32 taps
  for 3 → 1.854 MS/s, 40 KiB, against the 32 KiB of the Cortex-A72) is read sequentially instead of
  with a stride of `M mod L` branches. The history is the split layout of the filters
  ([Filtering](#filtering)); the branches are padded to a multiple of 4 taps.
- **Arbitrary branches:** branch `b` holds `h[b + k·64]`; the extra branch 64 is branch 0 one input
  later, built from the same window (it omits the newest prototype tap `h[0]`, a window edge value
  whose effect is below the 55 dB tested floor).
- **Planner:** with `f_p = passband_fraction × min(in, out)/2`: (1) when decimating, an integer
  pre-decimation `D` — the largest `D ≤ floor(in/out)` whose prime factors are at most 7, split into
  stages of factor 2–8, largest first; each stage is a `DecimatingFir` with passband `f_p` and stopband
  `fs_stage_out − f_p` (aliases land only above `f_p`, where the last stage removes them); (2) the
  remaining ratio `out·D/in`, reduced: a rational stage when both factors are at most 1024 and the
  design fits, else an arbitrary stage (with the limit at 1024, 3 → 1.854 MS/s is the rational
  309/500 and 10 → 1.854 MS/s decimate 5 + rational 927/1000; at 256 both were arbitrary). Cost: 2·taps/D per decimating stage (scaled to the input
  rate), 2·K per output for rational, 4·K per output for arbitrary (two branches), in real
  multiply-adds per complex input sample. The pipeline compares `macs_per_second` with the profile's
  DSP budget at configuration time (task 067).
- **Metadata (`process_block`):** sample rate set to the output rate; sequence, center frequency and
  discontinuity copied; monotonic and wall times set to the **signal instant** of the first output
  sample: the input time, plus `(m·in/out − n)/in` for output index `m` and input index `n` (exact
  integer arithmetic), minus the total group delay of the chain. Checked to 10 ns.
- Spectral tolerances (tested at 60 dB): the tone level within 0.1 dB (0.15 dB through a chain);
  aliases, images and spurious components at least 59 dB below the tone for rational stages, 55 dB
  for arbitrary stages and chains (the interpolation between branches costs a few dB).

Planner choices for the priority devices to a working rate of 1.854 MS/s (two samples per symbol of
a 927 kbaud signal) and benchmark (`cargo bench -p swr-dsp --bench resample`, release, Windows
`x86_64`, Intel Core i7-7700, Rust 1.99.1, 2026-11-12):

| Input | Plan | ns per input sample | One core | Planned cost |
|---|---|---|---|---|
| 10 MS/s (Airspy Mini) | decimate 5 (75 taps) + arbitrary 0.927 (42 taps/branch) | 16.1 | 16.1 % | 611 MMAC/s |
| 6 MS/s (Airspy Mini) | decimate 3 (45 taps) + arbitrary 0.927 | 23.1 | 13.9 % | 491 MMAC/s |
| 3 MS/s (Airspy Mini) | arbitrary 0.618 (62 taps/branch) | 39.3 | 11.8 % | 460 MMAC/s |
| 2.4 MS/s (RTL-SDR) | arbitrary 0.7725 (50 taps/branch) | 39.4 | 9.5 % | 371 MMAC/s |
| 2.048 MS/s (RTL-SDR) | arbitrary 0.905 (43 taps/branch) | 42.2 | 8.6 % | 319 MMAC/s |

Other plans checked by test: 10 MS/s → 1 MS/s = decimate 5 + 2; 6 → 3 MS/s = decimate 2; 3 → 2.4 MS/s =
rational 4/5; 2.4 → 1 MS/s = decimate 2 + rational 5/6. Rational 4/5 alone: 19 ns per input sample.
The table above predates task 239 (arbitrary stages, interleaved kernel). Raspberry Pi 4 (Cortex-A72
1.8 GHz, release, Rust 1.100.0, 2026-11-15, default spec, after task 239): 3 MS/s → rational 309/500
(64 taps/branch) 39.7 ns per input sample; with `transition_aliasing` (the GOES HRIT working-rate
stage) 31 taps/branch and 24.2 ns per input sample in the demodulator benchmark
([swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#demodulator)).

## Demodulation

Task 078. `src/demod/` (`mod.rs` loop gains and lock decision, `agc.rs`, `costas.rs`, `qpsk.rs` (task 289),
`interp.rs`, `timing.rs`, `soft.rs`), public module `swr_dsp::demod`. Generic blocks: every value is an argument (the
protocol plugin holds the protocol's parameter set, [swr-plugin-goes-hrit](swr-plugin-goes-hrit.md));
`tests/protocol_independence.rs` fails when a source of the module names a protocol. Algorithms follow the
component decisions of task 075 ([goestools-analysis.md](../protocols/goestools-analysis.md#component-decisions)):
reimplemented from the published algorithms, no code ported.

| Item | Description |
|---|---|
| `LoopGains::new(bandwidth, damping)` | Second-order loop: proportional `4ζω/d`, integral `4ω²/d`, `d = 1 + 2ζω + ω²`, `ω` in radians per update |
| `LockDetector::new(on, off)` | Decision with hysteresis over an indicator measured per window: `update(metric)`, `locked()`, `metric()`, `reset()` |
| `Agc::new(fs, &AgcConfig)` | Level `L += a·(m − L)` once per group of 8 samples, `m` the mean magnitude of the group, `a` from the attack or decay time constant by direction; gain `target/L` bounded to `[min_gain, max_gain]`, the same for the 8 samples of the next group (defaults: target 1.0, 10 ms and 10 ms, ±60 dB). `process`, `process_into`, `level()` (estimate), `gain()`, `reset()` |
| `CostasLoop::new(fs, &CostasConfig)` | BPSK: `y = x·e^{−jφ}`, error `clip(Re y·Im y, ±1)`, `f ← clip(f + K_i·e, ±f_max)`, `φ ← φ + f + K_p·e`; while locked, updated once per group of 8 samples (below). `frequency_hz()`, `mean_frequency_hz()` (window mean), `phase()` (at the start of the current group), `lock_metric()` = `(ΣRe² − ΣIm²)/(ΣRe² + ΣIm²)` per window, `locked()`, `reset()` |
| `QpskCostasLoop::new(fs, &CostasConfig)` | QPSK (task 289): `y = x·e^{−jφ}`, error `clip(sgn(Re y)·Im y − sgn(Im y)·Re y, ±1)` (zero on the diagonals, at the four phases), the same loop filter as `CostasLoop`, updated per sample (no group update: it serves rates of a few hundred kS/s). `lock_metric()` = `−Re(Σy⁴)/Σ|y|⁴` per window (1 locked on the diagonals, near 0 for noise); `frequency_hz()`, `mean_frequency_hz()`, `phase()`, `locked()`, `reset()`. Synthetic QPSK at 2 samples per symbol, Es/N0 10 dB per component, 0.008 rad/sample: ±3.3 kHz at 144 kS/s acquired within 72 000 samples |
| `InPhaseDelay::new(delay)` | Delays the real part by 1 to 64 samples, the imaginary part unchanged (task 289): half a symbol re-aligns the components of offset QPSK; state kept across calls |
| `MmseInterpolator::new(taps, phases, band)` | Fractional delay: per phase `μ = p/phases`, the taps minimizing `∫_{−B}^{B}|H(f) − e^{−j2πf(d+μ)}|² df` (normal equations with `R(t) = 2B·sinc(2Bt)`, solved in double precision at construction); `d = taps/2 − 1`; `interpolate(window, μ)`, `phase_taps(μ)` |
| `SymbolSync::new(&SymbolSyncConfig, max_block)` | Mueller & Müller on complex symbols, decisions `sgn Re + j·sgn Im`: `e = clip(Re[(y_k − y_{k−2})c*_{k−1} − (c_k − c_{k−2})y*_{k−1}], ±1)`; `ω` bounded to `ω₀(1 ± δ)`; position advanced by `ω + K_p·e`; updated once per group of 4 symbols (below). `process(&in, &mut out) -> count`, `max_outputs(n)`, `samples_per_symbol()`, `rate_deviation()`, `lock_metric()` = `(mean|y|)²/mean|y|²` per window, `locked()`, `reset_history(full)`, `reset()` |
| `SoftQuantizer::new(&SoftConfig)` | `s = clip(round(Re y · target / L), −127, 127)`, `L` the mean `|Re y|` (time constant in symbols), updated once per group of 8 symbols; `process(&symbols, &mut i8)`, `level()` |
| `testing` (feature `test-support`) | Synthetic signals for tests only: seeded generator, continuous RRC pulse, BPSK with carrier, phase, timing and rate offsets at a stated `Es/N0`, `qpsk_signal` (QPSK or offset QPSK from two BPSK components, `Es/N0` per component; task 289), `bpsk_ser` (theory), `compare_symbols` (alignment, ambiguity and error count) |

Conventions:

- **State and splits.** Every block keeps its state across calls; the output is bit-identical for any split
  of the input (property test, 24 cases over the four blocks in chain). `SymbolSync` processes pieces of
  `max_block` samples through one buffer of `max_block + taps`; nothing allocates after construction
  (counting allocator test).
- **Carrier loop update in groups (task 239).** Per sample, the loop waits for the sine and cosine
  of the previous update: a chain of dependent operations that bounds it on any processor. While the
  lock indicator reports lock, the loop is updated once per **group of 8 samples** (`G = 8`): the
  samples of a group are rotated by the phase predicted from the group start (`φ + k·f`, independent
  of each other, one vector sine and cosine), then `f ← clip(f + K_i·Σe_k, ±f_max)` and
  `φ ← φ + G·f + K_p·Σe_k + K_i·Σ(G − k)·e_k`, the phase and frequency the per-sample loop reaches
  after the same errors; a correction acts up to 7 samples later. Until lock the group has one
  sample: with groups of 4 the pull-in at large offsets
  failed (−100 kHz at 1.854 MS/s settled on a false frequency, −25.6 kHz), the per-sample loop
  acquires it. The group size is decided at the group start and the group position is kept across
  calls (bit-identical for any split). **Credit:** updating the Costas loop once per four samples is
  the approach of the Costas loop of Goestools (`src/goesrecv/costas.cc`, Pieter Noordhuis,
  BSD-2-Clause, studied, no code copied); the error weighting that keeps the per-sample loop's
  update and the per-sample loop before lock are this project's. The sine and cosine come from
  `simd::sin_cos` (polynomial, error below 10⁻⁶, no branch).
- **Group updates of the other loops (task 239).** The gain control (8 samples), the symbol timing
  loop (4 symbols: the symbols of a group are interpolated at the positions predicted from the group
  start, `μ + k·ω`, then `ω ← clip(ω + K_i·Σe_k, ω₀(1 ± δ))` and the position advances by
  `G·ω + K_p·Σe_k + K_i·Σ(G − k)·e_k`) and the soft quantizer (8 symbols) follow the same rule: the
  division, the square root and the loop update happen once per group, the samples of a group are
  independent and computed with vector instructions ([SIMD kernels](#simd-kernels)). The time
  constants are thousands of samples, so a correction that acts a few samples later changes nothing
  measurable (figures on a recorded reception: [swr-plugin-goes-hrit](swr-plugin-goes-hrit.md#demodulator)).
  Groups are counted from the stream start and a partial group waits for the next call: the output
  is bit-identical for any split. The timing loop holds back at most 3 symbols at the end of a
  stream.
- **Acquisition of the carrier loop** (synthetic BPSK at 2 samples per symbol, 1.854 MS/s, Es/N0 10 dB,
  bandwidth 0.004 rad/sample, damping 0.707): within 1 % + 500 Hz of the offset after at most 10 000 samples
  for 0 and 2 kHz, 40 000 for 20 kHz, 250 000 (0.13 s) for 50 kHz, 1 000 000 (0.54 s) for 100 kHz; the time
  grows with the square of the offset. Frequency jitter at 10 dB: about ±200 Hz. The frequency never goes
  past `max_offset_hz`; noise alone gives an indicator below 0.1.
- **Interpolator accuracy** (8 taps, 128 phases, band 0.4): worst error over `μ` for a unit tone 0.0038 at
  0.05 cycles/sample, 0.0116 at 0.15, 0.0205 at 0.25, 0.0346 at 0.325 (the least-squares design spreads its
  error over the band; the phase step adds at most `2π·f/256`). Tests allow the measured value + 20 %.
- **Symbol timing** on a clean matched-filtered signal: no symbol error for timing offsets 0 to 0.77 symbol
  and symbol-rate errors from −10⁻³ to +10⁻⁴; the rate estimate within 2·10⁻⁴; one symbol per period
  (100 000 symbols within 20).
- **Chain tolerance** (AGC, Costas, RRC 33 taps, timing, synthetic: carrier +10 kHz, phase 2 rad, timing
  0.37, rate +50 ppm, 300 000 symbols): the symbol error rate lies between the theoretical BPSK rate at
  `Es/N0 + 0.3 dB` and at `Es/N0 − 1 dB` (implementation loss at most 1 dB), checked at 4 and 6 dB.

Benchmark before task 239 (`cargo bench -p swr-dsp --features test-support --bench demod`, release, Windows
`x86_64`, Intel Core i7-7700, Rust 1.99.1, 2026-11-13, synthetic signal at 1.854 MS/s, blocks of 16 384
samples):

| Block | ns per input sample | One core at 1.854 MS/s |
|---|---|---|
| `Agc` | 7.2 | 1.3 % |
| `CostasLoop` | 32.8 | 6.1 % |
| RRC `Fir`, 33 taps | 20.7 | 3.8 % |
| `SymbolSync` | 23.3 | 4.3 % |
| `SoftQuantizer` (per symbol) | 5.2 | 1.0 % |
| The chain | 79.6 | 14.8 % |

The carrier loop's per-sample `sin_cos` and the serial recursions dominate. Raspberry Pi 4 measurements
before and after task 239: [SIMD kernels](#simd-kernels).

## DVB-S2 receiver

Task 372. `src/dvbs2/`, public module `swr_dsp::dvbs2`: samples of a DVB-S2 carrier to the soft bits of its frames
(ETSI EN 302 307-1 V1.4.1 clauses 5.4 to 5.6). The error correction is in [swr-decoder](swr-decoder.md#dvb-s2). It does not
use the loops above: rate 3/5 works at 2.2 dB, where a loop that follows decided symbols slips.

| Item | Description |
|---|---|
| `Receiver::new(ReceiverConfig)` | Sample rate (2 to 8 samples per symbol), symbol rate, roll-off and largest carrier offset. `process(samples, sink)` gives a `SoftFrame` per frame: header, 64 800 soft bits (a coded 0 positive, eight steps per unit of the likelihood ratio), whether frames are missing before it, Es/N0. `discontinuity()`, `status()` |
| `ReceiverState` | `Searching`, `Settling` (frames followed, the carrier frequency not yet good enough), `Locked`, `Unsupported` |
| `Header` | MODCOD, frame size, pilots; `Display` names it (`QPSK 3/5, normal frames, pilots`) |
| `testing` (feature `test-support`) | Modulator and channel: offset, drift, phase noise, delay, clock error, inversion, Gaussian noise |

How it works:

1. **Coarse frequency** (`coarse.rs`): 128 averaged spectra of 1 024 bins; the band as wide as the symbol rate with the most
   power. Measured again after three frames' time without a header, or when the offset left over passes 4 % of the symbol rate.
2. **Timing** (`timing.rs`): a bank of 128 root-raised-cosine filters is matched filter and interpolator in one; a Gardner
   detector, which does not need the carrier phase, drives a second-order loop (0.001 rad per symbol, ±500 ppm).
3. **Frames** (`sync.rs`): products of successive symbols find a header whatever the phase; the 90 symbols must then fit one of
   the 128 headers. The sign of the same products tells an inverted spectrum. Five expected headers missing in a row are a loss.
4. **Frequency.** Between two pilot blocks (1 476 symbols) the phase is known only up to a turn, so the frequency is first
   averaged inside the blocks over 14 frames; then the phases keep it.
5. **Phase, noise and soft bits.** The phase runs on a line between the known blocks of the frame and the next header, so a
   frame is given when the header after it has arrived.

Soft bits are given for QPSK frames of 64 800 bits with pilots. Every other mode is followed and reported by name as
`Unsupported`.

Result (`cargo bench -p swr-decoder --bench dvbs2_link -- 6`, release, Windows `x86_64`, Intel Core i7-7700K, Rust 1.100.0,
2026-12-23; synthetic carrier of 2 586 148 symbols/s at 6 MS/s, random offset up to ±35 % of the symbol rate, clock error up to
±50 ppm, phase noise, half of the runs inverted; 6 runs of 60 frames):

| Es/N0 (dB) | Frames lost of 264 |
|---|---|
| 2.2 | 241 |
| 2.3 | 77 |
| 2.4 | 3 |
| 2.5 to 10 | 0 |

That is about 0.1 dB more than the decoder alone needs. The first frame came 208 ms after the start in every run. The receiver
took 44 to 57 ns per sample, 26 to 34 % of one core at 6 MS/s, without the decoder. **No real DVB-S2 signal was ever
received with it**, and no other platform was measured.

## SIMD kernels

Task 239. `src/simd.rs`, public module `swr_dsp::simd`: the hot kernels with explicit SIMD and a
portable scalar version (the reference of the tests and the fallback on other targets).

| Kernel | Use |
|---|---|
| `dot_real_split(taps, re, im)` | One output, real taps, samples as separate parts: resamplers, decimating filter |
| `fir_real_split(taps, re, im, out)` | FIR with real taps over a block: eight consecutive outputs at a time, taps four at a time with lane-indexed multiply-adds (NEON); the outputs outside a block of eight in the same order of additions |
| `dot_real_complex(taps, window)` | One output from interleaved samples (`Cf32`): the 8-tap interpolator of the symbol timing loop |
| `sin_cos(x)` | Polynomial sine and cosine (reduction to ±π/4, degree 7 and 8, sign and swap by bit operations): the carrier loop |
| `gain_group(x, gain, y)` | Eight samples multiplied by one gain, their magnitudes returned: the gain control |
| `rotate_group(…)`, `rotation_sums(…)` | Eight samples rotated by eight predicted phases (vector `sin_cos`), the loop errors and the lock sums: the carrier loop while locked |
| `dot_paired(paired, window)`, `timing_errors(y)` | The interpolator on interleaved samples with the taps stored twice (no shuffle), the four timing errors of a group: the symbol timing loop |
| `soft_group(y, scale, out)` | Eight symbols scaled, rounded and saturated to `i8`: the soft quantizer |

- **Group kernels:** NEON on ARM64; the other targets run the scalar versions, which give the same
  bits (`fused` is a fused multiply-add on both, the sums are taken in the same order; tests
  `the_*_bit_for_bit`). SSE2 versions are left to task 132. The suite of this crate, with the scalar paths that
  `x86_64` runs for these kernels and the SSE2 dot-product kernels, passes on `x86_64` (Windows, Intel Core
  i7-7700K, debug and release, 162 tests, task 239 session 5).
- **Targets:** NEON on ARM64 and SSE2 on `x86_64` are part of the base architectures (every
  Raspberry Pi 3/4/5 with a 64-bit system, every 64-bit Windows or Linux computer): used without
  run-time detection. Other targets use the scalar version. AVX2/FMA with run-time detection on
  `x86_64` is left to task 132 (the computer has the margin). The GPU is not used: the carrier and
  timing loops are sample-by-sample recursions, and the transfers of a 3 MS/s stream to a GPU cost
  more than the arithmetic left to move.
- **`unsafe`:** only inside the NEON and SSE2 functions (intrinsics and pointer loads), each with a
  `SAFETY` comment on the bounds; callers see safe functions. Tests compare every kernel with its
  scalar version or a double-precision reference (10⁻⁶ relative), and check that each FIR output is
  the same in a block or alone.
- **What bounds the Cortex-A72** (Raspberry Pi 4, measured 2026-11-15): one 128-bit load per cycle, one
  128-bit multiply-add per cycle (latency about 3 cycles). A dot product per output reads two vectors
  per multiply-add and is bound by loads (about 1 ns per tap); eight outputs together read half a
  vector per multiply-add. Loops whose next sample waits for the previous one (carrier, timing, gain
  control) are bound by the latency of that chain, not by arithmetic; a branch on data (an angle
  quadrant, outputs per input of a resampler) costs a misprediction each time the pattern changes.

Demodulator of the GOES HRIT plugin on the Raspberry Pi 4 (`cargo bench -p swr-plugin-goes-hrit
--features test-support --bench demodulator`, 3 MS/s synthetic, release, Rust 1.100.0, 2026-11-15), ns
per input sample:

| Stage | Before task 239 | After |
|---|---|---|
| Working rate (resampler) | 94.2 | 24.2 |
| Gain control | 19.2 | 13.3 |
| Carrier recovery | 38.0 | 15.8 |
| Matched filter (33 taps) | 27.5 | 11.0 |
| Symbol timing | 29.0 | 27.9 |
| Soft symbols | 3.5 | 3.5 |
| Total (share of one core at 3 MS/s) | 215.4 (64.6 %) | 99.6 (29.9 %) |

The gain of the resampler comes from the design (`transition_aliasing`: 31 instead of 61 taps per
branch; rational 309/500: one branch per output instead of two) and from the loop and bank order;
the matched filter from the eight-output kernel; the carrier loop from the groups. The table is the
state after the first session of task 239; the group updates of the gain control, the timing loop and
the soft quantizer came after it and are measured on a recorded reception, with units that fit the
cache: [swr-plugin-goes-hrit](swr-plugin-goes-hrit.md#demodulator).

## IQ recording

Task 064. `src/recording/` (`mod.rs` manager, `sigmf.rs` metadata, `writer.rs` writer thread). Format:
SigMF ([ADR-014](../architecture/decisions/ADR-014-reference-data-format.md),
[reference-data.md](../development/reference-data.md#iq-recordings-sigmf)); operator guide:
[../user-guide/iq-recording.md](../user-guide/iq-recording.md).

| Item | Meaning |
|---|---|
| `Recordings::new(dir, limits, opener, free_space, threads, recorder)` | The recordings of `dir`. `SourceOpener` (a subscription to a device and its `RecordingInfo`) and `FreeSpace` are injected by the composition root; the writers are created by the `ThreadManager` (role `low_priority`, `swr-rec-<n>`, [threading.md](../architecture/threading.md)). Cloning shares it |
| `start(device, limits)` / `stop(id)` / `list()` / `stop_all()` | Start (limits default when `None`), stop and finalize, list newest first (at most 1 000), stop everything at shutdown |
| `RecordingLimits { max_bytes, max_duration, min_free_bytes }` | Defaults 4 GiB, 1 h, 512 MiB; a request may set 1 MiB to 1 TiB and 1 s to 24 h (`check()`) |
| `RecordingSummary` | `id`, `device`, `state` (`recording`, `complete`, `incomplete`), `started`, `datatype`, `sample_rate`, `samples`, `bytes`, `losses`, `stop_reason` |
| `StopReason` | `requested`, `shutdown`, `size_limit`, `duration_limit`, `low_space`, `source_ended` (device released), `format_changed`, `rate_changed`, `write_failed` |
| `RecordingInfo` | `device`, `hardware` (`core:hw`), `gain` (`swr:gain`), `bias_tee` (`swr:bias_tee`) |

- **Samples unchanged.** Each block is written in its native format as little-endian bytes (`cu8`,
  `ci16_le`, `cf32_le`); nothing is converted (ADR-014, which decides the "options" of the task: the
  native format only). The SHA-512 of the data file is computed while writing.
- **Writer.** One thread per recording reads its subscription (class `recording`, `DropNewest`, queue sized
  like the processing queue) and appends through a 1 MiB buffer; at the end it flushes, syncs the data file
  and writes the final metadata. A slow disk fills the queue: the drops are counted by the queue and
  annotated, and acquisition is never affected ([data-flow.md](../architecture/data-flow.md#consumer-classes)).
- **Metadata.** Written atomically (temporary file, then rename) at start, again at the first block
  (datatype, rate, first capture) and at the end (hash, `swr:state` `complete`, stop reason, sample count).
  A recording interrupted by a crash keeps its data file (whole samples written up to the last buffer
  flush) and a metadata file in state `recording`, listed as `incomplete`.
- **Losses.** A gap of the recorder's queue (`Received::lost`) or a block flagged as a discontinuity by
  acquisition adds an annotation `swr:sample-loss` at the first sample after the gap (`swr:cause` `queue`
  or `acquisition`, `swr:lost_blocks` and `swr:lost_samples_estimate` when known). At most 10 000
  annotations and 1 000 captures; beyond them only a count is kept.
- **Retune.** A change of center frequency opens a new capture at the current sample index. A change of
  sample rate or format ends the recording (one SigMF recording has one rate and one datatype).
- **Limits.** The data file never exceeds `max_bytes` (a block that would cross it is not written); the
  recording ends once `max_duration` of samples is written; the free space of the volume is checked before
  the start (refused with `dsp.recording_low_space`) and every second (ended with `low_space`). An unknown
  free space skips the check.
- **Location and names.** The composition root places the recordings in `<data>/recordings`
  (`RECORDINGS_DIR`). Names are generated, `iq-<YYYYMMDD>t<HHMMSS>z-<n>` in UTC, never taken from a request;
  the data file is created with `create_new`, so nothing is overwritten; the listing reads only files with
  that shape ([security baseline](../security/baseline.md)).
- At most 4 recordings at once, one per device.

## Errors

Error type `DspError` (`src/error.rs`), convertible into `swr_core::Error`; codes in `ERROR_CODES`.

| Code | Class | When |
|---|---|---|
| `dsp.destination_too_small` | `internal` | A conversion destination shorter than its source |
| `dsp.fft_size_not_allowed` | `resource_limit_exceeded` | FFT size not a power of two in [16, `fftMaxSize`] |
| `dsp.fft_rate_not_allowed` | `resource_limit_exceeded` | Spectrum rate 0 or above `fftMaxFramesPerSecond` |
| `dsp.fft_parameter_invalid` | `invalid_input` | Overlap outside [0, 0.9] or sample rate 0 |
| `dsp.recording_busy` | `conflict` | The device is being recorded already |
| `dsp.recording_limit` | `resource_limit_exceeded` | Four recordings run already |
| `dsp.recording_not_found` | `not_found` | No running recording has the identifier |
| `dsp.recording_low_space` | `resource_limit_exceeded` | Less free space than `min_free_bytes` at the start |
| `dsp.recording_invalid_limit` | `invalid_input` | A limit outside its range |
| `dsp.recording_io` | `internal` | The directory or a file could not be written (detail in the log only) |
| `dsp.recording_stop_timeout` | `temporarily_unavailable` | `stop` asked the writer to end and it did not within `STOP_TIMEOUT` (10 s): a saturated or stalled machine. The writer finishes the files by itself; the recording is listed with its final state afterwards. No summary is invented (task 199) |
| `dsp.spectrum_limit` | `resource_limit_exceeded` | Four spectrum taps run already, or 64 devices hold a spectrum configuration |
| `dsp.spectrum_unavailable` | `temporarily_unavailable` | The thread of a spectrum tap could not be created (detail in the log only) |
| `dsp.invalid_parameter` | `invalid_input` | A parameter of another block out of range (mixer sample rate or shift, DC blocker sample rate or time constant, PPM value, filter design values, taps count, decimation factor, resampler factors, ratio, rates, chain block size; demodulation blocks `loop`, `lock_detector`, `agc`, `costas`, `interpolator`, `symbol_sync`, `soft_quantizer`); carries the block and parameter names |

## Tests

Demodulation (task 078): `src/demod/tests.rs` (synthetic signals generated in the test: loop gains; lock
hysteresis; gain control reaching its target from −60 to −1 dBFS, attack and decay against their time
constants, bounded gain and silence; interpolator impulse at `μ = 0` and 1 and tone accuracy; carrier
acquisition at five offsets with its lock indicator, frequency bound, no lock on noise; timing on a clean
signal for four offsets and three rate errors; one symbol per period; chain symbol error rate within 1 dB of
theory at 4 and 6 dB; theory helpers against reference values; soft-symbol scale, clipping and sign;
refusals; property test of block-split independence); `tests/allocation.rs` (the demodulation blocks
allocate nothing, resets included); `tests/protocol_independence.rs`.

Signal quality (task 055): `src/spectrum/quality.rs` (spectra built from exponential noise of known power averaged over 1, 8 and 32 spectra plus a flat-topped signal of known power: SNR within 1 dB and channel power within 0.5 dB of the exact values at 29 dB; SNR within 0.8 dB at 5, 10 and 20 dB and the indicator that follows; noise density within 0.3 dB and noise power within 0.5 dB of the theory; a band with no signal reads under the weak threshold and no bandwidth; occupied bandwidth within two bins of 99 % of the width for 50, 150 and 400 kHz signals; the band cut to the span and to whole bins, refused when outside, under three bins or not valid; a carrier outside the band moving the noise by under 0.05 dB; a band covering the whole span; the threshold mapping, the level codes and the band validation) and `src/spectrum/tests.rs` (a full-scale tone through a real tap reads 0 dBFS channel power within 0.3 dB, a band applied and cleared on a running tap without a break, a band away from the tone, a band refused when not valid and kept when the FFT configuration changes).

Averaging (task 052): `src/spectrum/average.rs` (off passes the power through in dBFS; the block mean is linear and published once per block; the variance of exponential noise falls by `1/N` for N = 4 and 16 within 15 %; the exponential step response covers `1 - 1/e` after one time constant; start and reset; the noise floor ignores tones and a wide signal over 40 % of the bins; its bias on noise unaveraged and averaged; limits and parameter names) and `src/spectrum/tests.rs` (a tap with block and exponential averaging keeping a steady tone at 0 dBFS, a noise floor in every frame, a change applied to a running tap and flagged).

Spectrum service (task 048): `src/spectrum/frame.rs` (quantization linear, clamped and invertible within half a
step; reduction keeping the maximum of each group, a copy at the same width, nothing written for a wider output,
a single carrier kept at six positions and nine widths); `src/spectrum/tests.rs` (synthetic source, no device: a
tone in its bin at 0 dBFS with the stream's center frequency and span, frame numbers consecutive and the first
frame flagged; the tap starts with the first lease, is shared by the second and stops with the last, then starts
anew; a device that cannot be opened reports its own error; configuration refused outside the profile and applied
to a running tap with the new bin count and a flagged frame; defaults within a low profile; a consumer that never
reads costs the tap nothing and its losses are counted; a block flagged by acquisition and a retune flag the next
frame; at most four taps; `stop_all`; error codes).

IQ recording (task 064): unit tests of the limits, identifiers, codes, datatypes, RFC 3339 times, the
metadata fields and their bounds. `tests/recording.rs` (synthetic sources): bit-exact content and SHA-512
with every required metadata field; each native format written unchanged; a burst into a one-block queue
loses blocks that are annotated (`queue`) while the producer never waits; an acquisition loss and a retune;
the size and duration limits; free space before and during; rate and format changes and a released device;
a recording interrupted by a crash readable with whole samples and listed `incomplete`; the manager's
refusals, the limit of four and the listing. `crates/app/tests/recording.rs`: with the simulated driver,
the recording holds exactly the bytes another consumer of the device received.
`crates/app/tests/hw_recording.rs` (`#[ignore = "hardware: …"]`): the GOES HRIT band with an Airspy Mini
at 3 MS/s, complete and lossless; not executed yet (no unit connected).

DC offset removal (task 163): `src/dc/tests.rs` (a DC step on I and Q removed within the 1 %
settling time `4.6·τ` and to under 10⁻³ later; no step at stream start; a 1 kHz tone preserved to 1 %;
tones at 2, 8, 16 and 50 Hz against the exact response, −3 dB at the cutoff, exact zero at DC; reset
on discontinuity; bit-identical block splits; `process_into` equal to in place and the short-destination
refusal; stability over 10 M samples; the imbalance estimate on balanced signals, on four gain and
phase combinations of a tone within 0.02 dB and 0.2°, and on noise after DC removal; refusals);
`tests/allocation.rs` (no allocation in the blocker and the estimator).

Resampling (task 063): `src/resample/tests.rs` (rational 5/6 keeping a tone and removing an alias;
rational 3/1 removing images; arbitrary ratios down and up keeping the tone and rejecting images;
streaming equal to one-shot for both, bit for bit; exact rational counts over long runs; arbitrary
quantization and count drift; planner choices for the priority device rates and refusals; a planned
chain at five device rates keeping a tone at 1.854 MS/s; block metadata; refusals).

Filtering (task 062): `src/filter/design.rs` (Bessel I0 and Kaiser β against reference values; four
low-pass specifications meeting passband ripple and stopband on a dense grid, symmetry and unit DC
gain; complex band-pass passing its band and rejecting the mirror and DC; RRC unit energy and
cascade without intersymbol interference (< 5·10⁻³) for four (sps, β, span); the RRC singular points;
invalid specifications); `src/filter/tests.rs` (impulse response equals the taps, step settles at the
DC gain; agreement with a double-precision convolution; bit-identical splits for seven lengths and
five block sizes, in place too; passband and stopband tones; complex taps selecting one side;
decimation equals every M-th full-rate output for six factors and four block sizes; overlap-save
equals the direct filter delayed by its latency for real and complex taps, split independence and
reset; refusals).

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
processing and resetting the FFT engine, nor while mixing and changing the mixer shift, nor in the
direct, complex, decimating and overlap-save filters, nor in the resamplers and a planned chain); `tests/fft_properties.rs` (`proptest` over every size, window, bin and
amplitude: peak bin, level and total power).

`src/dvbs2/tests.rs` and `src/dvbs2/physical.rs` (task 372): header words and symbols against values worked by hand, the
scrambling against its recurrences, frame lengths and names; synthetic carriers clean, at 2.5 dB with every defect,
offsets of ±30 % of the symbol rate, inverted, three rates and clock errors, drift with phase noise, each with the wrong bits
bounded by an ideal receiver 0.25 to 0.4 dB lower; independence of the division of the samples; an interruption; noise
alone; modes without soft bits; refused parameters. `swr-decoder` tests both layers together (`tests/dvbs2_link.rs`: packets
bit exact at 2.83 dB, nothing delivered at 1.2 dB; `tests/allocation.rs`: no allocation).

`cargo test -p swr-dsp`: descriptor; error code, class and conversion; `cu8` and `cs16` against the
reference formula for every possible value, extremes and zero; `cf32` copy; a short destination is
refused and left untouched; block conversion carries samples and metadata, and an oversized source
leaves the destination block empty.
