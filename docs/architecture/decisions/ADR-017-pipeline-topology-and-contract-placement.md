# ADR-017 — Pipeline topology and contract placement

- **Status:** Accepted
- **Date:** 2026-11-12

## Context

The Pipeline Engine must run any protocol without knowing it
([../../requirements/plugins-satellites.md](../../requirements/plugins-satellites.md)). Phase 7 fills it in
eight tasks (067–074, 164), and Phase 8 adds the first protocol. The module table
([../modules.md](../modules.md)) lets plugin crates depend on `core`, `dsp`, `decoder` and `plugin` only, and
`swr-pipeline` on `core`, `dsp` and `plugin`. The shape of a pipeline and the crate of each contract must be
fixed before the tasks start, so that they fill in one structure.

## Decision

- A pipeline is a **directed acyclic graph** of stages with typed ports and bounded links, fed by **one
  source**: a subscriber of the processing queue of one device (native IQ blocks). Products leave through a
  **sink trait** injected by the composition root.
- **Contract version 1 executes linear chains only**; other valid shapes are rejected as `Unsupported`.
  One active pipeline per sample source.
- Every link has a bounded capacity: a class mapped to a performance-profile parameter, or a fixed count.
- **Placement:** definition types and the stage contract in `swr-plugin`; data-unit types and the product
  descriptor in `swr-core`; graph model, validator, stage management, execution, states, errors and metrics
  in `swr-pipeline`; the management interface in `swr-api` and the frontend.
- `swr-pipeline` contains no protocol-specific symbol and never depends on storage, image, monitoring or
  API crates.

Details, vocabulary and the owner table: [../pipelines.md](../pipelines.md).

## Consequences

- Plugins depend on `swr-plugin` for both the definition and the stage contract; the engine validates and
  runs whatever a plugin declares, so a new protocol is a new crate only.
- The linear restriction keeps the first execution model simple (one chain per segment) while the model
  already describes taps and fan-out for a later contract version.
- Data units live in the lowest layer so that `swr-dsp`, `swr-decoder`, plugins and `swr-pipeline` share them
  without depending on each other.

## Alternatives considered

- Definitions and stage contract in `swr-pipeline`: plugin crates cannot depend on it (module table).
- A fixed sequence of stage slots (demodulator, synchronizer, decoder…): simpler, but ties the engine to the
  shape of LRIT/HRIT and would not fit APT or GRB.
- General DAG execution from the start: more threads and queue policies to test before any protocol needs
  them.
