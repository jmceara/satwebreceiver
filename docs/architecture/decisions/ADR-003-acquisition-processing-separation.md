# ADR-003 — IQ acquisition separated from processing

- **Status:** Accepted
- **Date:** 2026-11-10

## Context

An SDR receiver delivers samples at a fixed rate. If the consumer falls behind, the driver loses
samples and decoding loses synchronization. Processing, disk and interface have variable latency,
especially on limited hardware.

## Decision

- Acquisition runs on a dedicated thread, outside the asynchronous runtime, and only copies blocks
  into pre-allocated buffers from a pool and enqueues them.
- Every queue has a bounded capacity. A full processing queue results in a **counted** drop
  (measured sample loss), never in blocking the driver or in memory growth.
- From the processing queue onward, the stages apply backpressure to each other.
- Visualization (FFT, waterfall) and WebSocket clients are lossy subscribers.
- Under load, degradation follows the priority order of
  [../data-flow.md](../data-flow.md#controlled-degradation).

## Consequences

- Sample loss becomes a visible number, not a silent side effect.
- It requires discipline in the critical paths: no allocation, no I/O and no contended locks in
  acquisition.
- Recorded IQ files enter through the same entry point, allowing reproducible tests.

## Alternatives considered

- Processing in the driver callback: simpler, but any delay becomes sample loss.
- Unbounded queues: they hide the problem until memory runs out.
