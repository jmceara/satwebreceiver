# ADR-020 — Rice decompression reimplemented in Rust

- **Status:** Accepted
- **Date:** 2026-11-14 (task 202)

## Context

GOES-R HRIT image files are compressed with the lossless Rice coding of CCSDS 121.0, applied per
packet ([lrit.md](../../protocols/lrit.md#compression)). The component decision of task 075
([goestools-analysis.md](../../protocols/goestools-analysis.md#component-decisions)) was "integrate
libaec through a native library", with a Rust reimplementation as the later replacement once a test
corpus proved bit-exact output. Task 083 could not apply it: the only binding found (`libaec-sys`
0.1.3) builds libaec with CMake and generates its bindings with bindgen (libclang); neither is
installed on the development computer, both would be needed on Linux ARM64, Linux x86_64 and Windows
x86_64 (and in the Raspberry Pi builds of Phase 13), and there was no compressed image to validate
anything. Task 200 then provided the corpus: 190 Rice-compressed ABI images in a 40-minute capture,
34 of them with Goestools' decompressed files.

## Decision

- **Own implementation.** The Rice decoder is written in Rust from the CCSDS 121.0 standard (option
  identifiers, zero-block runs with "remainder of segment", second extension, split-sample, no
  compression, unit-delay preprocessing and its inverse mapping), not from libaec's code. It lives in
  `swr-decoder` (`swr_decoder::rice`), generic over its parameters; the GOES-specific parameters
  (the Rice record, its defaults, the `flags` bits, the `szip` line convention) are applied by the
  plugin (`swr_plugin_goes_hrit::decompression`).
- **Validated against Goestools**, which uses libaec: the decompressed files must be equal to
  goeslrit's, byte for byte; on the capture of task 200 all 34 are.
- **No new dependency.** No native library, no build tool beyond the Rust toolchain on the three
  targets. A test-only encoder (feature `test-support`) gives round trips for every option.

## Consequences

- The decision row of goestools-analysis.md is changed from "integrate through a native library" to
  "reimplement in Rust"; libaec stays out of the third-party inventory.
- Hostile coded data is handled in safe code with explicit bounds (fuzz target `rice`, property
  tests), and memory is bounded by the image structure and the file maximum.
- Performance is the project's responsibility: the 40-minute capture (135 782 VCDUs, 190 images)
  runs through frames, packets, files and decompression in about 5 s on the development computer;
  the Raspberry Pi measurement belongs to Phase 13.
- The `flags` mapping follows libaec's `szip` interface (open item O11): bit 32 preprocessing,
  bit 16 most significant octet first, the others ignored; if the official table, once recovered,
  says otherwise, only the plugin's mapping changes.

## Alternatives considered

- **libaec through `libaec-sys`:** the reference implementation and BSD-2-Clause, but CMake and
  libclang on every build machine and cross build, and C in a parser of over-the-air data.
- **A binding with pre-generated bindings and a `cc` build of libaec's sources:** avoids CMake and
  libclang, but keeps C in the processing path and adds a vendored source tree to maintain and audit.
- **An existing pure-Rust crate:** none was found that implements the `szip` line convention used by
  Goestools; a crate would still need the same validation, for a decoder of a few hundred lines.
