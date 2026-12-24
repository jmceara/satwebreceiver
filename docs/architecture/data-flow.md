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
STORAGE (files + database index)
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
   records the error, exposes the state and tries to recover
   ([../modules/swr-pipeline.md](../modules/swr-pipeline.md#error-management)).
9. **One owner per device.** The Device Manager centralizes access; there is no concurrent reading
   of the same SDR. A setting changed while a pipeline receives (gain, AGC, Bias-T,
   [ADR-029](decisions/ADR-029-live-gain-of-a-pipeline-owned-device.md)) goes through the device's command worker, bounded by the command
   timeout; the acquisition thread never waits for it.
10. **Derived products are made on events and never delay reception.** The rules of automatic enhanced products
    ([ADR-027](decisions/ADR-027-automatic-derived-products.md), [../modules/swr-image.md](../modules/swr-image.md#automatic-enhanced-products-task-249);
    task 252 started them as an easy mode) run from the events of the image index, after the product is stored and indexed, and on a
    back-fill the operator asks for, never from the reception path. They run on a low-priority thread of their own behind a bounded
    subscription and the bounded enhancement queue; a full queue **drops the job and counts it**, a scan waiting for the other channels
    of a rule is bounded in number (16) and in time (the wait of the rule), a back-fill does one product between two looks at the live
    events, and a producer never blocks. Acquisition, storage and the interface do not depend on them.
11. **What will not be stored is dropped at the earliest safe point.** When the station does not keep a kind of product
    (`storage.keepOnlyImages`, task 255), the plugin drops it where it can first tell, with no new queue: a virtual channel that
    carries only such kinds is not reassembled into packets (its frames are counted), and a file of such a class is discarded
    right after its headers are read, before any fill, decompression, decoding, record or database work
    ([../modules/swr-plugin-goes-hrit.md](../modules/swr-plugin-goes-hrit.md#images-only-reception)). Acquisition,
    demodulation and frame decoding are unchanged; the drop is a branch that costs less than the work it removes.
    The same rule covers an image that did not arrive whole (`images.discardIncomplete`, task 256): the image handler decides when
    the image closes, before it is encoded, so a discarded image costs no encoding, no write and no downstream work; the log of it
    goes through a bounded hand-over drained by the monitoring side, never from the data path.
12. **A pass gate only starts and stops.** An instance gated on the passes of its satellite (task 303,
    [../modules/app.md](../modules/app.md#pass-gate)) is started and stopped by a thread of its own through the instance manager,
    as the operator would; the prediction runs on that thread, never on the acquisition or DSP threads, and the sample path does
    not know whether the instance it feeds was gated.

## Controlled degradation

Under high load, preserve in this order (the lowest one yields first):

1. SDR sample acquisition.
2. Preservation of the reception buffers.
3. Processing and decoding.
4. Storage of the received data.
5. Update of operational information.
6. Secondary visual updates.
7. **The text index is written from memory, later, and never makes reception wait.** Received text (EMWIN bulletins, DCS messages) is also
    recorded in a search database ([ADR-042](decisions/ADR-042-text-search-database.md), [../modules/text-index.md](../modules/text-index.md)): the worker
    pushes each record to a bounded memory buffer without waiting; a full buffer drops its oldest record and counts it; one writer thread writes the
    buffer in a single transaction after a configured interval and at shutdown. A power failure loses at most one interval of index records; the
    original files are unaffected.

Non-essential features reduce their update frequency. The interface never compromises reception.

### Level contract

Defined in `swr-core` (task 153, [../modules/swr-core.md](../modules/swr-core.md#degradation-levels));
each consumer applies the treatment of its priority in its own task.

- **Load signal:** the highest of the known inputs, in percent: system CPU utilization and memory in use
  (monitoring, tasks 031–032) and the load of the most loaded processing queue (task 059,
  [consumer classes](#consumer-classes)). With no known input the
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

## Consumer classes

Task 059. Every consumer of the acquisition declares a class
([../modules/swr-device.md](../modules/swr-device.md#backpressure)); the class gives its priority in the
degradation order, its default overflow policy and what degradation may do to it. Decisions are made by
the device worker from the counters of the queues, never on the acquisition thread.

| Class | Priority | Default policy | A full queue | Degradation (`full` / `reduced` / `minimal`) | Load signal |
|---|---|---|---|---|---|
| `processing` (pipelines) | 3 Processing | `DropNewest` | Reception data lost: counted, consumer state `Warning` (`device.consumer_overloaded`), logged once | Every block, always | Its occupancy is the processing load |
| `recording` (IQ recorder) | 4 Storage | `DropNewest` | Reception data lost: counted, `Warning`, logged once | Every block, always | — |
| `diagnostics` | 5 Operational information | `DropOldest` | Its own loss, counted | 1 / 2 / 4: one block offered every `stride` | — |
| `spectrum` (FFT tap, [spectrum service](../modules/swr-dsp.md#spectrum-service)) | 6 Secondary visuals | `DropOldest` | Its own loss, counted (`blocks_lost`) | 1 / 2 / 4 | — |

- **Overload detector.** At every status snapshot (1 s) the worker feeds each subscriber's window (5 s by
  default) with its queue's occupancy and whether it lost blocks. A subscriber's load is the mean
  occupancy over the window, or 100 % when it lost a block within it. The processing load of a device is
  the highest load of its processing subscribers; the highest over every device goes to the load signal
  (`LoadSignal::processing_queue_fill_percent`), combined with CPU and memory by the monitor.
- **Actions.** The level of the controller sets each tap's stride; skipped blocks are counted per
  subscriber (`skipped`), not as losses. Processing and recording are never thinned out: under overload
  they keep every block they can take and their drops are counted and shown. The monitor stretches its own
  sampling (operational information); the interface update rate and the image workers follow the level in
  their own tasks (images, M3). The spectrum channel does it (task 048): at `reduced` every second frame of a
  client is sent, at `minimal` every fourth ([swr-api.md](../modules/swr-api.md#spectrum)), on top of the
  tap's own thinning.
- **Recovery.** Drops age out of the window once the consumer catches up, the load falls, and the
  controller lowers the level 5 points below each threshold (hysteresis); the strides return to 1 at the
  next assessment.
- **Events.** Each level change is a `DegradationChanged` event of the monitor, logged by the composition
  root; a processing or recording consumer that starts or stops dropping is logged once by the device
  worker (`Acquisition` category). Counters for task 066: each subscriber's `QueueStats`, `skipped`,
  `load_percent` and the device's `processing_load` in the acquisition status.

## Marking of images for the public gallery

Task 397 ([ADR-043](decisions/ADR-043-watermark.md#serving-rules-marked-views-and-back-fill-task-397)). Downstream of reception and
never in its path: the products of the stored area are the input; one low-priority thread of `swr-image` (the marking thread)
reads them after they are indexed, through a bounded queue of 64 that drops and counts when full, plus a scan newest first at
most 30 a minute for those that exist, and writes the marked copies to the cache area. It takes no lock the receiver takes, stops
on a cancel after the product it is making and resumes from the files on the disk; a full queue or a slow disk delays only the
marked copies (the public gallery shows a product when its copy is ready), never a sample, a decoder or a product write.

## Required metrics

Buffer Overruns, Buffer Underruns, Sample Loss, Processing Latency, Throughput, CPU Utilization and
Memory Usage — real measurements, exposed to Monitoring and to the interface. Task 066 publishes them
as monitoring measurements ([../modules/swr-monitor.md](../modules/swr-monitor.md#processing-metrics)),
read on the monitoring side from atomic counters the data path updates:

| Metric | Measurement | What it counts |
|---|---|---|
| Buffer Overruns | `reception.buffer_overruns` | Blocks dropped because a buffer was full: the pool empty at a read, or a processing or recording queue full |
| Buffer Underruns | `reception.buffer_underruns` | Reads that found the input empty within the read timeout |
| Sample Loss | `reception.sample_loss` | Samples lost before any consumer: reported by the driver, discarded on an empty pool, missing by timing |
| Processing Latency | `reception.recording_latency_ms`, `pipeline.latency_ms` (task 073) | 95th percentile, over the interval, from a block's acquisition time to its write by the recorder, and to the exit of the last stage of a pipeline; per stage, the time per batch ([../modules/swr-pipeline.md](../modules/swr-pipeline.md#metrics)) |
| Throughput | `reception.samples_per_second`, `pipeline.input_samples_per_second` (task 073) | Samples per second acquired, every device together; input samples processed per second by the pipelines, and per stage units and elements per second |
| CPU Utilization | `cpu.usage_percent` (task 032) and `threads.<role>_cpu_percent` | System CPU; CPU of the threads of each role, percent of one core (Linux) |
| Memory Usage | `memory.*` (task 032) and `reception.buffer_memory` | Memory of the system and of the process; bytes of the sample pools |

Queue occupancy and pool usage are `reception.processing_queue_percent` and
`reception.pool_in_use_percent`.

**Signal chain counters (task 413).** What entered, passed, was lost and was dropped on purpose at each stage of a reception (`chain.*` measurements and the `pipelines.chain` channel) is derived on the monitoring side from the relaxed atomics the stages and the engine already add once per batch ([swr-pipeline](../modules/swr-pipeline.md#signal-chain)): no lock, no allocation and no new instruction on the data path, a read never makes a stage wait, and a counter that does not exist is absent, never zero. The constellation feed copies at most 1 024 symbols every 200 ms and only after a subscriber asked; with nobody listening the cost is one atomic load per block.

The metrics history (task 406) is a consumer of these measurements outside the reception path: its own service samples the monitor snapshot every 5 seconds in the blocking pool, keeps the series in a bounded block of memory, and writes to the disk only after the configured interval (10 minutes by default). It never touches an acquisition thread, a pool or a queue of the data path, and a slow or failing disk only keeps the points in memory ([swr-monitor](../modules/swr-monitor.md#metrics-history-task-406)).

## Reproducibility

A recorded IQ file enters at the same point as the SDR (alternative sample source of the SDR-HAL, the IQ
file source of task 065, [../modules/swr-sdr-hal.md](../modules/swr-sdr-hal.md#iq-file-source)), so that
the entire later path is exercised identically in tests. Played in real time it behaves as a receiver;
played as fast as possible it is the one producer that waits: before each block the acquisition stage
waits until the processing and recording queues and the pool have room, so nothing is dropped and a
replay is deterministic
([../development/testing.md](../development/testing.md#reference-data)).

Thread map, priorities and use of the Tokio runtime: [threading.md](threading.md). Pipeline model from the
processing queue onward (source, stages, links, product sink): [pipelines.md](pipelines.md).
