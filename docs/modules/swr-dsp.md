# swr-dsp

Signal Processing Engine (`crates/swr-dsp`), layer 2 ([modules.md](../architecture/modules.md)).
Requirements: [../requirements/signal-processing.md](../requirements/signal-processing.md).

## Purpose

See the conceptual contract of the module in [modules.md](../architecture/modules.md#conceptual-contracts):
independent, testable DSP blocks, the FFT engine and spectrum tap, the IQ recorder. They run in the
signal segment, the spectrum tap and the recorder contexts of [threading.md](../architecture/threading.md).

## Layer and allowed dependencies

Layer 2. Depends on `swr-core` and the workspace `thiserror`. Enforced by
`crates/app/tests/dependency_direction.rs`.

## Current state

`Not Implemented` (module descriptor): format conversion exists (task 057), but no signal processing
block runs yet. FFT (047), frequency correction (061), filtering (062), resampling (063), DC removal
(163) and IQ recording (064) are added by their tasks.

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

## Errors

Error type `DspError` (`src/error.rs`), convertible into `swr_core::Error`; codes in `ERROR_CODES`.

## Tests

`cargo test -p swr-dsp`: descriptor; error code, class and conversion; `cu8` and `cs16` against the
reference formula for every possible value, extremes and zero; `cf32` copy; a short destination is
refused and left untouched; block conversion carries samples and metadata, and an oversized source
leaves the destination block empty.
