# Requirements — signal processing

Modular signal processing engine. Each stage is independent and testable.

## Planned components

IQ Acquisition, DC Offset Removal, Filtering, Frequency Correction, Resampling, FFT, Demodulation,
Symbol Synchronization, Frame Synchronization, Error Correction, Packet Decoding, Stream
Reconstruction.

## Rules

- Block-based processing.
- Reuse buffers whenever possible.
- Avoid unnecessary allocations on critical paths.
- Acquisition separated from processing, with reusable buffers, bounded queues, backpressure,
  sample loss monitoring, concurrency control, failure recovery, and isolation of critical
  operations; no unbounded memory growth
  ([../architecture/data-flow.md](../architecture/data-flow.md)).

## Metrics to monitor

Buffer Overruns, Buffer Underruns, Sample Loss, Processing Latency, Throughput, CPU Utilization,
Memory Usage.

## Reproducible processing

- Support for recorded IQ files, which make it possible to replay a previous reception.
- Purposes: development, debugging, testing, algorithm comparison, performance validation, and
  regression.
- Reference data sets with metadata and expected results.
- The software does not depend exclusively on real transmissions to be tested.

Reference data policy: [../development/testing.md](../development/testing.md#reference-data).
