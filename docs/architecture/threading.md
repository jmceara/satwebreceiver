# Architecture — threading model

Where each stage of the [data flow](data-flow.md) runs, with which priority, and how the execution
contexts talk to each other. Basis: [ADR-003](decisions/ADR-003-acquisition-processing-separation.md),
[ADR-004](decisions/ADR-004-technology-stack.md) and
[ADR-013](decisions/ADR-013-runtime-agnostic-core.md). Sizing values come from the performance
profile ([../requirements/platforms.md](../requirements/platforms.md#profile-catalog), task 153).

## Thread map

| Context | Count | Owner | Runs | Never does |
|---|---|---|---|---|
| **Acquisition** | 1 per streaming device | `swr-device` (thread, [acquisition](../modules/swr-device.md#acquisition)), `swr-sdr-hal` (driver code) | Driver read loop or driver callback; read into a pool block; offer it to each subscriber's bounded queue; update loss counters | Allocate, log per block, disk or network I/O, take a lock shared with another context, wait for a consumer |
| **Signal segment** | 1 per running pipeline | `swr-pipeline` | Format conversion, DC removal, frequency correction, filtering, resampling, demodulation, symbol synchronization | Disk or network I/O, wait on the Tokio runtime |
| **Decode segment** | 1 per running pipeline | `swr-pipeline` (stages from plugins) | Frame synchronization, error correction, packet decoding, LRIT/HRIT reconstruction in memory | Disk or network I/O (products leave through the product queue) |
| **Pipeline supervisor** | 1 per pipeline | `swr-pipeline` (task 070) | The start, stop and restart commands of its pipeline, one at a time from a bounded queue; joins the segments' threads; notices a run that ended by itself | Process samples, wait on the Tokio runtime |
| **Spectrum tap** | 1 per device with spectrum subscribers (at most 4) | `swr-dsp` ([spectrum service](../modules/swr-dsp.md#spectrum-service)) | Its own `spectrum` subscription (one block in 1, 2 or 4 by the degradation level) → `cf32` → FFT → quantized frames on a bounded lossy bus; started by the first consumer, stopped with the last | Hold a block the pool needs (its queue is 4 blocks, oldest dropped and counted); publish faster than the configured rate; wait for a consumer |
| **IQ recorder** | 1 per active recording | `swr-dsp` | Write received blocks to the recording file | Delay acquisition (it is a lossy subscriber with its own counter) |
| **Device discovery** | 1, plus 1 enumeration worker per enumerable driver | `swr-device` | Periodic and requested scans; each driver's Discovery on its worker, bounded by the scan time limit | Open a device, enumerate a driver whose unit streams when the driver does not declare it safe, run on the acquisition thread or a runtime worker |
| **Device worker** | 1 per connected device | `swr-device` | Every control call of its device in command order (bounded queue), status probe and snapshots, reconnection attempts, the bounded-rate log of the acquisition losses | Read the stream (the acquisition thread holds the lease), wait for another device, log or allocate per block |
| **Storage writer** | 1 | `swr-storage` | Product files (temporary + rename) | Run code of other modules |
| **Reception recorder** | 1 | `crates/app` ([recorder](#reception-history-recorder), task 170) | Looks at the instance manager when it is told something changed and every 2 s, opens, checkpoints and closes the records of the reception history (blocking writes through the database threads), samples the signal indicator | Touch the sample path, wait for a pipeline, block a producer of notices (its queues are bounded and drop the oldest, counted) |
| **Pass gate** | 1 (`swr-pass-gate`) | `crates/app` ([pass gate](../modules/app.md#pass-gate), task 303) | Every second: reads the gated instances of the configuration, at most every minute the stored orbital elements (a blocking read through the database threads), predicts the passes of the next day (milliseconds of CPU), and starts or stops an instance through the instance manager | Touch the sample path or a pipeline segment, run on a runtime worker, start a pass on stale orbital data |
| **Quality history** | 2 (`swr-quality`, `swr-quality-wr`), lowered priority | `crates/app` ([quality history](../modules/app.md#quality-history), task 226) | The first reads the monitor snapshot every fast monitoring period and folds it into the minute in progress; the second writes what waits in memory each `metricsHistory.flushMinutes` (task 423) and deletes the old minutes once a day | Block sampling or the reception path (beyond 1 500 waiting minutes the oldest are dropped and counted) |
| **Alert history** | 1 (`swr-alerts`), lowered priority | `crates/app` ([alerts](../modules/app.md#alerts), task 313) | Takes the alert records from its bounded queue and writes them in the database; the evaluation itself is a task of the runtime |
| **Product encoder** | 1 per running pipeline that makes large images (`swr-img-encode`, `swr-hc-products`) | the plugin ([GOES HRIT](../modules/swr-plugin-goes-hrit.md), [HimawariCast](../modules/swr-plugin-himawaricast.md#stages)) | Decompresses and encodes the images from a bounded queue, so that the decode segment goes on | Touch the acquisition; keep a product after its pipeline is reset |
| **Database writer** | 1 | `swr-storage` ([database](../modules/swr-storage.md#database), task 154) | Every write of the database on its single write connection (migrations, repository writes, integrity checks), one request at a time from a bounded queue | Run on a runtime worker or a reception thread; let its queue grow (a full queue answers *busy*) |
| **Database readers** | profile value (`databaseReadConnections`) | `swr-storage` | Queries, exports and snapshots, one read connection each, from a shared bounded queue | Write |
| **Image workers** | profile value (≥ 1) | `swr-image` | Thumbnails and renditions from a bounded job queue (`swr-image-thumbs`, one worker up to 1 GiB of memory, otherwise two) | Modify originals |
| **Enhancement worker** | 1 (`swr-image-enhance`), low priority | `swr-image` ([enhancement](../modules/swr-image.md#enhancement), task 096) | Runs the operation chains of `swr-image-proc` for the previews and the derived versions, one image at a time, from a queue of 8 jobs (a full queue is refused at once) | Modify originals, run on a runtime worker or a reception thread, hold more than one decoded original |
| **Log writer** | 1 | `swr-logging` | Format and write log records, rotation | Block a producer (full queue = counted drop) |
| **Tokio runtime** | profile value | `crates/app` (created), all async modules | HTTP, WebSocket, configuration I/O, monitoring sampling, timers, event fan-out to clients | CPU-heavy work, blocking calls outside `spawn_blocking` |
| **Tokio blocking pool** | bounded, profile value | Tokio | Short blocking calls: file reads, OS queries, SDR control commands (database calls never: they go to the database threads) | Long-running loops (those get a dedicated thread) |

When a driver library owns the streaming thread and delivers samples by callback (libairspy,
librtlsdr asynchronous mode), that callback **is** the acquisition context and follows the same
rules. librtlsdr's read loop blocks the thread that calls it, so the RTL-SDR driver starts that thread
itself (`swr-rtlsdr-rx`, one per streaming unit) and the callback runs on it
([../hardware/rtl-sdr.md](../hardware/rtl-sdr.md#thread-safety)). Only one of the two forms exists per
device.

Splitting a pipeline into a signal segment and a decode segment is the default. A profile may merge
both segments into one thread (limited hardware) or a plugin may declare more segments; the total is
capped by the profile's DSP worker count. Stages inside a segment run sequentially on the same block.
The segments are the execution units of task 070; the placement policy of each profile (Raspberry Pi 3:
one thread; other profiles: signal and decode, one thread when `dspWorkerCount` is 1) is in
[../modules/swr-pipeline.md](../modules/swr-pipeline.md#placement-per-profile).

## Priorities

Priorities follow the [degradation order](data-flow.md#controlled-degradation):

1. Acquisition — requests an elevated OS priority, best effort. Failure to obtain it is logged once
   as `Warning` and reception continues. Mapping per system and the Linux privilege note:
   [../modules/swr-core.md](../modules/swr-core.md#thread-management) (task 060). The service is not given extra privileges for this by
   default ([../security/baseline.md](../security/baseline.md), least privilege).
2. Signal and decode segments, pipeline supervisors — normal priority (role `Dsp` for the segments,
   `Service` for the supervisors).
3. Storage writer — normal priority.
4. Tokio runtime, log writer, device discovery — normal priority.
5. Spectrum tap, IQ recorder, image workers — lowered priority where the OS allows it without
   privileges.

No thread is pinned to a CPU by default. A profile may enable pinning of the acquisition thread
after a measurement shows a gain (Phase 13); the mechanism exists (`ThreadSpec::core`, task 060).

Dedicated threads are created through `swr_core::ThreadManager` (task 060): a panic or error of a
thread body is caught at the thread boundary, published as an event with the role and handled by
the thread's restart policy, so a failing stage never takes down acquisition or the process; the
coordinated shutdown waits a bounded time and names the threads that did not stop.

## Communication between contexts

| From → To | Mechanism | When full |
|---|---|---|
| Acquisition → signal segment | Bounded single-producer queue of pool blocks (`swr_core::bounded`, `DropNewest`, [swr-core.md](../modules/swr-core.md#bounded-queues)) | Block dropped; `Sample Loss` and `Buffer Overrun` incremented; next delivered block flagged with a gap (`Received::lost`) |
| Acquisition → spectrum tap, IQ recorder | Bounded lossy queue per subscriber (attached and detached at run time through `ConnectionManager::subscribe`, [swr-device.md](../modules/swr-device.md#subscribers); `DropOldest` for the spectrum tap) | Block skipped for that subscriber; its own counter incremented |
| Signal → decode segment | Bounded queue of `swr_core::bounded` whose producer waits for room (`Sender::wait_room`, parked, woken by the consumer's pops), with a return queue that brings consumed units back as spares (task 070) | Signal segment waits (backpressure); nothing is dropped on the link |
| Decode segment → storage writer | Bounded product queue | Decode segment waits (backpressure); acquisition keeps dropping only if the backlog reaches the processing queue |
| Any context → Tokio | `swr-core` event bus (publish never blocks) | Oldest event dropped per subscriber and counted |
| Tokio → dedicated thread | Bounded command queue owned by the thread; reply through a one-shot channel (pipeline commands: `async-channel`, awaited without blocking a runtime thread) | Command refused with the `temporarily unavailable` error class |
| Any context → database threads | Bounded `async-channel` request queues (one for the writer, one shared by the readers; `databaseQueueCapacity`), reply awaited asynchronously | Refused at once with `storage.database_busy` |
| Any context → Monitoring | `swr-core` metrics registry (atomic counters and gauges) | Not applicable (no queue) |

Rules:

- Pool blocks return to the pool when the last holder releases them; a consumer that keeps a block
  reduces the free count and shows as `Buffer Underrun` pressure, never as an allocation.
- A dedicated thread never calls into the Tokio runtime and waits (no `block_on`). A Tokio task
  never waits on a blocking queue; it uses the asynchronous side of the primitive or
  `spawn_blocking`.
- SDR control commands (frequency, gain, Bias-T) run outside the acquisition context, serialized
  per device by `swr-device`. The acquisition context does not take the lock that serializes them.
- Every thread is named (`swr-acq-<n>`, `swr-sig-<pipeline>`, `swr-dec-<pipeline>`, `swr-plc-<pipeline>`
  (supervisor), `swr-u<n>-<pipeline>` (one unit per stage, diagnostics),
  `swr-fft-<device>`, `swr-rec-<device>`, `swr-discovery`, `swr-disc-<driver>`, `swr-dev-<n>`,
  `swr-dev-startup`, `swr-net-<n>` (reader of a remote source's socket), `swr-resolve` (bounded name lookup of a remote source), `swr-storage`, `swr-db-write`, `swr-db-read-<n>`, `swr-db-connect` (retries an unreachable server),
  `swr-img-<n>`, `swr-log`, `swr-tokio-<n>`) so that monitoring and diagnostics can attribute CPU time.

## Tokio runtime

Created by the composition root (task 014) after the platform detection: multi-threaded runtime whose
worker threads and blocking pool limit are the profile parameters `runtimeWorkerThreads` and
`runtimeBlockingThreads` (task 153; values per profile in
[../requirements/platforms.md](../requirements/platforms.md#profile-catalog), estimates until Phase 13
measures them).

## Profile parameters

Defined per profile by task 153 and overridable within hard limits (`processing.profileOverrides`):
block size (`blockSizeSamples`) and pool block count (`poolBlockCount`); capacity of the queues in the
table above (`processingQueueCapacity`, `tapQueueCapacity`, `decodeQueueCapacity`,
`productQueueCapacity`); whether the pipeline segments are merged (`mergePipelineSegments`); DSP worker
count (`dspWorkerCount`); FFT size limit and frame rate (`fftMaxSize`, `fftMaxFramesPerSecond`); image
worker count (`imageWorkerCount`); Tokio worker threads and blocking pool limit
(`runtimeWorkerThreads`, `runtimeBlockingThreads`); per-client WebSocket queue capacity
(`wsClientQueueCapacity`); database read connections and request queue capacity
(`databaseReadConnections`, `databaseQueueCapacity`); monitoring and interface update intervals (`monitoringIntervalMs`,
`interfaceUpdateIntervalMs`); degradation thresholds. Values, units and justifications:
[../requirements/platforms.md](../requirements/platforms.md#profile-catalog). The owner of each context
reads its values from `PerformanceProfile`, never from a constant of its own.

## Reception history recorder

Task 170. The recorder is a thread of the composition root (`swr-receptions`, role `Storage`), outside the reception path. It owns no pipeline and
no device: it subscribes to the instance changes and the state transitions the instance manager publishes (bounded queues; a full queue drops the oldest
notice and counts it), and on each notice, and at least every 2 s, reads what each instance is doing now (the state, from the manager) and acts on the
difference: an instance that reached `Running` opens a record, one that stopped, failed or whose source ended closes it, a new run of a running
instance (its run number changed) closes the old record and opens another. A dropped notice therefore only delays the detection. While a reception
runs it samples the signal indicator every 2 s and writes the statistics at the **checkpoint interval**: ten monitoring intervals of the profile, kept
between 10 and 120 s, never per block or per packet. Writes go through the blocking operations of
[swr-storage](../modules/swr-storage.md#reception-history); a database that does not answer is logged (the first failure and one in a hundred) and
never stops a reception. Since task 262 it also drains a bounded subscription (64) to the device events: each `SettingsChanged` of a device that an
open reception reads writes the gain, AGC or Bias-T that changed ([swr-storage](../modules/swr-storage.md#reception-setting-changes)), with the
time it was drained (within the 200 ms loop); a dropped event is counted and logged once. At shutdown it writes one last checkpoint for the receptions still open and leaves them open: the next start closes them as
`interrupted` with those values. It is listed before the pipeline service, so that it stops after the pipelines and records how they ended, and after the
database service, so that it stops before the database.

## Shutdown order

Reverse of the data flow, within the timeout of task 014: stop accepting API requests → close
WebSocket clients → stop acquisition (drivers stop streaming) → drain and stop the pipeline segments
(the pipeline service of the composition root, each pipeline within its stop deadline, task 070) → flush
and stop the storage writer → stop image workers → serve the queued database requests, mark the
store closed and join the database threads → stop the Tokio runtime → flush the log
writer last.
