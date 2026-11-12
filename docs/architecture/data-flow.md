# Architecture — data flow

Mandatory rule: IQ acquisition is separated from later processing
([ADR-003](decisions/ADR-003-acquisition-processing-separation.md)).

## Sample path

```
SDR
 │  driver callback/read (dedicated acquisition thread)
 v
IQ ACQUISITION ──────────────► sample loss counters
 │  pre-allocated, reused blocks
 v
BUFFER MANAGEMENT (block pool)
 │  bounded queue
 v
PROCESSING QUEUE ─────┬──────► FFT tap (lossy subscriber)
 │                    └──────► IQ recording (optional)
 v
SIGNAL PROCESSING (filter, frequency correction, resampling, demodulation)
 v
DECODING (synchronization, error correction, packets)
 v
DATA RECONSTRUCTION (LRIT/HRIT files, images, messages)
 v
STORAGE (files + SQLite index)
 v
WEB INTERFACE (REST for queries, WebSocket for real time)
```

## Rules

1. **Acquisition never blocks.** The acquisition thread only copies the block into a pool buffer and
   enqueues it. It does no disk I/O, takes no contended locks, does not allocate, does not log per
   block.
2. **Queues are always bounded.** Every queue between stages has a fixed capacity, defined by the
   hardware profile. No structure grows without limit. The primitives are the bounded queues of
   `swr-core` (task 058, [../modules/swr-core.md](../modules/swr-core.md#bounded-queues)): a push
   never blocks and applies the queue's overflow policy; every lost item is counted and reported
   with the next delivered one.
3. **Full queue = counted drop.** If the processing queue fills up, the block is dropped and the
   loss goes into the `Sample Loss` and `Buffer Overrun` counters. The driver is never delayed.
4. **Backpressure from processing onward.** Between stages after the processing queue, the slow
   stage holds back the previous one (backpressure), never the SDR.
5. **Visualization is a lossy subscriber.** Spectrum and waterfall receive decimated copies; if the
   consumer falls behind, frames are dropped. The FFT is computed in the backend; the frontend
   receives only the values needed for drawing, with a limited and configurable update rate. Full IQ
   samples are not sent continuously to the browser.
6. **Per-client WebSocket with a bounded queue.** A slow client loses updates; it does not
   accumulate memory or delay the others.
7. **Block processing, reused buffers.** No per-sample or per-block allocation in the critical
   paths. Blocks come from fixed-size pools allocated at stream start; a block is written once by
   its producer, then shared read-only and returned when its last holder releases it; an empty
   pool is an error that is counted, never an allocation
   ([../modules/swr-core.md](../modules/swr-core.md#sample-blocks-and-block-pool)).
8. **Isolated failure.** An error in a later stage does not bring down acquisition; the pipeline
   records the error, exposes the state and tries to recover.
9. **One owner per device.** The Device Manager centralizes access; there is no concurrent reading
   of the same SDR.

## Controlled degradation

Under high load, preserve in this order (the lowest one yields first):

1. SDR sample acquisition.
2. Preservation of the reception buffers.
3. Processing and decoding.
4. Storage of the received data.
5. Update of operational information.
6. Secondary visual updates.

Non-essential features reduce their update frequency. The interface never compromises reception.

### Level contract

Defined in `swr-core` (task 153, [../modules/swr-core.md](../modules/swr-core.md#degradation-levels));
each consumer applies the treatment of its priority in its own task.

- **Load signal:** the highest of the known inputs, in percent: system CPU utilization (monitoring,
  task 031) and the fill of the most loaded processing queue (tasks 059, 073). With no known input the
  level does not change.
- **Levels** from the thresholds of the performance profile
  ([../requirements/platforms.md](../requirements/platforms.md#profile-catalog)); a level is entered as
  soon as the load reaches its threshold and left once the load is 5 points below it (hysteresis).
- **Treatments** (`full`, `reduced`: lower rate and optional work deferred, `minimal`: only what keeps
  the consumer correct). Received data is never discarded by a treatment.

| Level | 1 Acquisition | 2 Buffers | 3 Processing | 4 Storage | 5 Operational information | 6 Secondary visuals |
|---|---|---|---|---|---|---|
| `normal` | full | full | full | full | full | full |
| `elevated` | full | full | full | full | full | reduced |
| `high` | full | full | full | full | reduced | minimal |
| `critical` | full | full | reduced | reduced | minimal | minimal |

One controller owns the level (created by the composition root once a load signal exists, task 031);
consumers read it through a shared state (one atomic load, allowed in every context). The acquisition
context does not read it: acquisition is never degraded.

## Required metrics

Buffer Overruns, Buffer Underruns, Sample Loss, Processing Latency, Throughput, CPU Utilization and
Memory Usage — real measurements, exposed to Monitoring and to the interface.

## Reproducibility

A recorded IQ file enters at the same point as the SDR (alternative sample source of the SDR-HAL),
so that the entire later path is exercised identically in tests
([../development/testing.md](../development/testing.md#reference-data)).

Thread map, priorities and use of the Tokio runtime: [threading.md](threading.md). Pipeline model from the
processing queue onward (source, stages, links, product sink): [pipelines.md](pipelines.md).
