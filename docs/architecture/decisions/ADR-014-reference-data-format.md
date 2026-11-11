# ADR-014 — Reference data format: SigMF recordings plus a set manifest

- **Status:** Accepted
- **Date:** 2026-11-10

## Context

IQ recordings and reference data sets are used for development, regression and algorithm
comparison ([../../requirements/signal-processing.md](../../requirements/signal-processing.md)).
Their format is a stable contract ([../modules.md](../modules.md#stable-contracts)): the IQ file
driver, the IQ recorder (task 064), the playback (task 065) and the test suites all depend on it.
Sample blocks carry the driver's native format ([ADR-013](ADR-013-runtime-agnostic-core.md)).

## Decision

- **IQ recordings use SigMF** (Signal Metadata Format, specification v1.2.6, read at
  <https://sigmf.org/index.html> on 2026-11-10): a `.sigmf-meta` JSON file plus a `.sigmf-data`
  file with interleaved samples in the **native format of the driver** (`cu8` for RTL-SDR,
  `ci16_le` for Airspy and PlutoSDR). Optional `.sigmf` tar archive for transport.
- Project fields go in an `swr` SigMF extension declared in `core:extensions`; the core fields
  required by the project are listed in
  [../../development/reference-data.md](../../development/reference-data.md).
- **A reference data set** is a directory `tests/data/<set-id>/` with a `manifest.json` in a project
  format (versioned by `format_version`), the small inputs, and the expected results.
- **Large recordings stay outside Git** and are identified in the manifest by size and SHA-256;
  tests that need them are marked and do not run in CI by default.
- Expected results are compared **exactly** (SHA-256) for deterministic outputs (packets, frames,
  LRIT/HRIT files, images) and by **metric bounds** for numeric DSP outputs.

## Consequences

- Recordings are readable by existing tools (SigMF libraries, Inspectrum, GNU Radio, SatDump).
- No conversion at record time; the reader handles each native datatype through the same
  conversion stage as live samples.
- A change to the manifest or to the `swr` extension is a contract change (new `format_version`).
- The external storage location of large recordings is decided in task 077.

## Alternatives considered

- Raw files with the format in the file name (`.cu8`, `.cs16`): no place for capture metadata,
  checksum or provenance.
- WAV with I/Q channels: limited metadata, 4 GiB size limit, no standard frequency field.
- Git LFS for large recordings: bandwidth quotas and coupling of the history with the storage
  provider.
