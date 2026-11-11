# ADR-013 — Runtime-agnostic core with shared real-time primitives

- **Status:** Accepted
- **Date:** 2026-11-10

## Context

The sample path crosses `swr-sdr-hal`/`swr-device` (layer 2), `swr-dsp` (layer 2) and
`swr-pipeline` plus protocol plugins (layer 3). These crates may not all reference each other
([../modules.md](../modules.md)), yet they must exchange sample blocks without copying. Monitoring
(layer 1) must read counters produced by layers 2 and 3, and the Web API must receive events from
every layer. Acquisition and DSP run on dedicated threads, the API on Tokio
([../threading.md](../threading.md)).

## Decision

- `swr-core` owns the primitives shared by the sample path and by cross-layer observation: the
  sample block and its pool, the bounded queues between threads, the event bus, the metrics
  registry and the product descriptor ([../core-concepts.md](../core-concepts.md)).
- `swr-core` does not depend on the Tokio runtime. Its primitives offer a blocking or non-blocking
  side for dedicated threads and an asynchronous side for Tokio tasks, built on a runtime-agnostic
  channel library (`async-channel`, pinned in
  [../../development/dependencies.md](../../development/dependencies.md)).
- Sample blocks carry samples in the **native format of the driver** (for example unsigned 8-bit
  for RTL-SDR, signed 16-bit or 32-bit float for Airspy), tagged with the format. Conversion to
  the processing format is the first stage of the signal segment, not work of the acquisition
  context. IQ recordings store the native format.
- Lower layers report upward only through these primitives (events and metrics) or through
  interfaces injected by the composition root; never by referencing an upper-layer crate.

## Consequences

- Acquisition does only a copy per block, independent of the processing format; native-format
  recordings are lossless and smaller.
- Every DSP entry point handles the supported native formats through one conversion stage.
- `swr-core` grows beyond plain types; its primitives are critical-path code and need tests and
  benchmarks of their own.

## Alternatives considered

- A separate layer-0 crate for buffers and queues: one more crate with the same dependency
  position as `swr-core`, without a gain in isolation.
- `swr-dsp` and `swr-pipeline` depending on `swr-sdr-hal` for the block type: couples processing to
  the hardware layer and to driver features.
- Converting to 32-bit float in the acquisition context: simpler downstream, but extra CPU work on
  the thread that must never fall behind and up to four times more memory per block.
- Tokio channels in `swr-core`: would force a runtime dependency on dedicated threads and on tests
  of pure DSP blocks.
