# swr-monitor

Monitoring (`crates/swr-monitor`), layer 1 ([modules.md](../architecture/modules.md)).

## Purpose

Collects measurements from sources at intervals set by the performance profile, keeps the latest value
and a bounded recent history of each, and offers them to the Web API for the REST resources and the
`monitor.snapshot` WebSocket channel ([swr-api.md](swr-api.md#monitoring)). Individual measurements
(CPU, memory, temperature, storage, processing metrics) are *sources* added by later tasks without any
change to the service.

## Layer and allowed dependencies

Layer 1. May depend on: `swr-core`. The rule is enforced by the manifest and by the test
`crates/app/tests/dependency_direction.rs`. External dependency: `tokio` (already pinned in the
workspace) for the sampling tasks and the change notification; the crate has no logging dependency, so a
failing source is reported through `Monitor::source_status()`.

## Exclusive resource

The system information sources (CPU, memory, temperature, disk).

## Current state

`Available`: the source contract, the sampling service, the history, the registration point, the
general information source (task 031), the CPU, memory and temperature sources (task 032) and the
storage source (task 033).

## Source contract

A `MeasurementSource` declares its measurements once (`specs()`: name, unit, whether a history is kept),
belongs to an `IntervalGroup` and returns `Reading`s from `sample()`.

| Provenance | Meaning | Value |
|---|---|---|
| `measured` | Read from the system or counted | present |
| `calculated` | Computed from measured values | present |
| `estimate` | A guess the application cannot verify; the interface always labels it | present |
| `unavailable` | The source could not provide it, or it was never sampled | none (`null`), never zero |

Names are `<group>.<subject>` in lowercase letters, digits, `_` and `.` (at most 64 characters); they
are a stable contract. Units: `s`, `bytes`, `percent`, `celsius`, `count`, `text`. A measurement that a
`sample()` call does not return is `unavailable`. A source that returns an error or panics is isolated:
all its measurements become `unavailable` for that sample, the failure is counted
(`Monitor::source_status()`), the other sources and the service continue, and the source is sampled
again at the next interval (it recovers by itself).

## Registration point

`Monitor::register(Box<dyn MeasurementSource>)` is called at the composition root
(`build_monitor` in `crates/app/src/run.rs`). Modules provide a source without depending on the
internals of this crate and the service never changes when one is added (injection at the composition
root). A malformed or repeated name, a source without measurements, or more than 256 measurements in
total is refused (`monitor.invalid_source`), so memory does not depend on what is registered.

## Sampling service

`MonitorService` implements `swr_core::Service` and starts before the Web API (so it stops after it).
It starts one Tokio task per interval group that has a source; each sample runs in the blocking pool
(`spawn_blocking`), never on an acquisition thread and never on an asynchronous worker
([threading.md](../architecture/threading.md)). The first sample of every group is taken at once.
`start` must run inside the runtime and `stop` outside a runtime thread, as the composition root does.

| Group | Period at full rate | Used by |
|---|---|---|
| `Fast` | `monitoringIntervalMs` of the profile (1000 ms on the Pi 4) | CPU, memory, processing metrics |
| `Slow` | 6 × `monitoringIntervalMs` | General information, storage |

**Degradation.** The period is multiplied by 4 when the treatment of `OperationalInformation` is
`Reduced` (level `High`) and by 10 when it is `Minimal` (level `Critical`). Sampling never stops, so the
values stay current enough to leave the degraded state. The monitor owns the `DegradationController`:
when a source provides the measurement `cpu.usage_percent` (task 032) with a value, it feeds the
controller; without it the level does not change. Other consumers read the level through
`Monitor::degradation_state()`.

## History

One ring per measurement with `history: true` (numeric measurements). Capacity: the history window of
10 minutes divided by the full-rate period of the group, between 30 and 720 points (600 at 1 s, 720 at
500 ms, 100 for `Slow` at 1 s). The ring is allocated once; memory is independent of uptime. Texts have
no history (capacity 0). The performance profile has no history-size parameter: the size derives from
`monitoringIntervalMs`. The ring is not persisted and is lost at restart (the long history above is). Long-term history of the reception and pipeline measurements is a separate
recorder of the composition root (tasks 226 and 423, [app.md](app.md#quality-history)) over the [store below](#minutes-of-the-quality-history-task-423);
the monitor only offers it `snapshot()` and `next_period()`.

## Metrics history (task 406)

A second, longer history beside the per-measurement ring above, decided in
[ADR-044](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md#5-history-of-the-metrics).
It lives in `series.rs` (the store), `segment.rs` (the files) and `history_service.rs` (the sampler
and the service). **Memory first: nothing is written to the data directory until the configured
interval has passed** (`monitoring.metricsHistory.flushMinutes`, default 10, approved by the owner on 2026-12-24) or the station
stops in order.

**Series.** Every numeric measurement of the monitor whose unit is not a text kind and that is not a
per-core CPU value (`cpu.core*_percent`) becomes a series, at most **96** (the first ones to appear;
measurements declared with `history: true` are placed before the others when more exist). The other
numeric measurements are counted (`dropped_names`) and not kept. Each series has a kind: **gauge**, or
**counter** (`MeasurementSpec::counter()`: a value that only rises; a drop is a reset and counts as a
new start). A moment without a value is a gap (`null`), never zero.

| Tier | Step | Kept | Points | Bytes a point | Written to disk |
|---|---|---|---|---|---|
| `fine` | 5 s | 2 h | 1 440 | 8 (last value) | no |
| `minute` | 1 min | 48 h | 2 880 | 20 (minimum, mean, maximum as `f32`, last as `f64`) | yes |
| `five` | 5 min | 7 d | 2 016 | 20 | yes |

One series takes 109 440 bytes, so 96 take 10.0 MiB, all allocated when the series is first seen:
memory does not grow with uptime. The sampler runs on its own service (`MetricsHistoryService`, name
`swr-metrics-history`), once every 5 s aligned to the wall clock, reads the monitor snapshot in the
blocking pool and never touches an acquisition thread. A clock that goes back is ignored and counted.

**Files.** `<data>/metrics/YYYYMMDD.swm`, one per UTC day. A flush appends **one frame per day** that has
closed minute or five-minute cells since the last flush: `length | version | CRC-32 | data` (the data
list, per series, its name and the cells of both tiers, a gap being NaN), then syncs once. Nothing is
rewritten or renamed. At start the files are read in order; a cut or CRC-failing frame ends the reading
of that file and keeps what came before it. A crash loses at most one interval of the points. A failed
write keeps the cells in memory and tries again at the next interval. Files older than `keepDays` are
deleted. The folder is `0750` and the files `0640` on Linux ([baseline](../security/baseline.md)).
On an orderly stop the open steps are closed and written ("closing flush").

**Queries.** `MetricsStore::query` picks the finest tier that covers the range and holds at most
`maxPoints` points (a bucket is dropped, oldest first, rather than exceeding it); the answer has the
points `[time, min, mean, max, last]`, the summary (`min`, `mean`, `max`, `change`: for a counter the sum
of the increases), the latest value and, with `compare=previous`, the same of the preceding period. The
HTTP resource is in [swr-api.md](swr-api.md#metrics-history-task-406).

**Consumers (task 409).** The base widgets of the dashboard read the list (`GET /api/v1/metrics/series`) once for the page and ask the history of every widget in one batched request for each range (up to 24 names, 360 points, `compare=previous` except for 7 d); they draw the series the station really keeps and show the standard states for `501`, for `enabled: false` and for a name that is not in the list ([dashboard-styles.md](../frontend/dashboard-styles.md#base-widgets-task-409)).

**Series kept by a real station (debug build of 2026-12-24, 96 of 163 numeric measurements;**
`*` is a counter**).**

| Group | Series |
|---|---|
| `cpu`, `memory`, `temperature`, `threads`, `storage`, `database`, `general` | `cpu.usage_percent`, `cpu.process_percent`; `memory.used_bytes`, `available_bytes`, `used_percent`, `process_bytes`, `total_bytes`; `temperature.cpu_celsius`, `throttled`; six `threads.*_cpu_percent`; eight `storage.*` (volume and per-folder bytes); `database.size`, `latency_ms`; `general.uptime` |
| `reception` (9) | `samples_per_second`, `sample_loss*`, `buffer_overruns*`, `buffer_underruns*`, `processing_queue_percent`, `pool_in_use_percent`, `recording_latency_ms`, `buffer_memory`, `devices_streaming` |
| `pipeline` (23) | `input_samples_per_second`, `processing_ratio_percent`, `latency_ms`, `data_errors*`, `packets_received*`, `packets_lost*`, `decoding_errors*`, `files_reconstructed*`, `images_received*`, `frames_synchronized*`, `sync_losses*`, `sync_slips*`, `markers_with_errors*`, `signal_level_dbfs`, `carrier_offset_hz`, `channel_error_rate_percent`, `frames_decoded*`, `rs_octets_corrected*`, `products_stored*`, `mer_db`, `snr_db` (task 424, [app.md](app.md#signal-to-noise-ratio)), `locked`, `running`, `recoveries*` |
| `text_index` (17), `bulletins` (13) | the text search database and the bulletin worker (queues, rows, flushes, drops, duplicates) |
| `quality_history` (3), `images.colour` (5) | rows written to the files, dropped minutes and time of the last write of the quality history; colour products done, skipped, given up, failed, dropped |

**Wanted series.** The series that the default dashboard draws have a place even when the store is full (`MetricsStore::make_room`, called when the service starts, after the files are
read): each one without a place replaces the last series that is not wanted, whose history leaves the memory and which counts as dropped (task 424). Today it gives `pipeline.snr_db`
its place on a station that already had 96 series.

**Choice of the administrator (task 425).** `monitoring.metricsHistory.series` lists names, or prefixes that end with a point
(`pipeline.`). With it, only the selected measurements are recorded and they take their places first; without it, the first 96 to appear are kept, the ones
declared with a history before the others. It is read at every tick, so it applies without a restart. A series that is no longer selected keeps its points
until they age out or a selected one needs its place; the memory never passes the budget. A selection wider than the cap is cut by the cap.
`MetricsHistory::left_out` gives each numeric measurement that is not recorded with its reason (`cap`, `notSelected`), and the observer of
`with_observer` is told once each time that set changes: the composition root writes one `System` log line with the names (this crate has no logging).

**Not kept at 96 (about 67 measurements), without a choice.** The ones that register after the cap: the rest of the GOES
HRIT counters (`files_decoded_only`, the DCS ones), `products.*`, `alerts.*`, `api.rate_limited.*` and
the remaining `pipeline.*` items. The cap is a budget (12 MiB); raising it is a decision of ADR-044, not
an option. The dashboards 409 and 410 that need one of these name it in their task. The
drops are reported by `MetricsHistory::dropped_names()`; they are not written to the log yet (pending in
the task log).

**Measured cost** (the real 96 series, synthetic values, 7 days simulated at the real cadence of one
tick every 5 s and one write every 10 minutes, by `cargo run --release -p swr-monitor --example
series_bench -- --series FILE --dir DIR --days 7 --flush-minutes 10`; the files are the product's own,
only the time passes without waiting):

| Measure | Budget | This PC (i7-7700K, Windows) | Pi 4 (pi-station) | Pi 3 B+ (pi-station-4) |
|---|---|---|---|---|
| Memory of the rings | 12 MiB | 10.02 MiB | 10.02 MiB | 10.02 MiB |
| Resident memory growth of the process | — | 13.7 MB | 13.3 MB | 13.3 MB |
| Tick without a write, mean (p99) | — | 7 µs (16) | 22 µs (48) | 61 µs (159) |
| Sampling, share of one core (one tick per 5 s) | 0.5 % Pi 4, 1 % Pi 3 | 0.0001 % | 0.0004 % | 0.0012 % |
| Tick with a write, mean (p99) | — | 2.0 ms (4.8) | 3.4 ms (5.0) | 36 ms (417) |
| All ticks together, share of one core | 0.5 % / 1 % | 0.000 % | 0.001 % | 0.007 % |
| Disk written a day | 10 MB | 3.65 MB | 3.65 MB | 3.65 MB |
| Writes a day | — | 144 | 144 | 144 |
| Answer, 7 series, 7 days, median (max) | 50 ms Pi 4, 150 ms Pi 3 | 0.13 ms (0.36) | 0.30 ms (0.46) | 1.1 ms (1.3) |
| Same with `compare=previous` | | 0.18 ms | 0.47 ms | 1.5 ms |
| Restore at start, 7 days (1 007 frames, 25.6 MB) | — | 121 ms | 265 ms | 504 ms |

Every budget is met with a wide margin. The disk figure counts the data the store writes (3.65 MB a day,
of 25 KB frames, 144 writes); the block device counters on the boards include the whole machine during
the run (55 MB on the Pi 3 card and 58 MB on the Pi 4 disk for the 7 simulated days, which wrote 25.6 MB
of files plus the file system's own journal and the other programs). Synthetic values are random
walks, so the CRC and the layout are exercised but not the real entropy; the file size does not depend on
the values (fixed-size cells). The Pi 4 was measured while its station program kept running (it was not
stopped); the figures are therefore a little pessimistic there. The `series_bench` binary was cross-built
on WSL (see [cross-build](../development/build.md)), copied to each board and run with a synthetic data
directory, then removed.

A cut or corrupt end of the segment of today or yesterday (a power cut during a write) is **trimmed** when the station starts, and a
write that fails is cut off again (task 423): before, the frames appended after a damaged one were never read again. A whole frame of another
format version, and the files of older days, are left as they are.

## Minutes of the quality history (task 423)

`quality.rs`, `QualityStore`: the per-minute aggregates of the reception quality (minimum, mean, maximum, last value, samples, unavailable
samples), in RAM until the recorder of [app.md](app.md#quality-history) writes them. They share the directory, the frame (length, version, CRC-32), the append and the trimming
of the metrics history, in their own daily files `<data>/metrics/YYYYMMDD.swq`. They are **not** series of the `MetricsStore`: its rings hold neither the counts of samples nor more than
7 days, are limited to 96 series, and follow another retention; the quality history keeps up to 365 days and its own prefixes.

Only the minutes not written yet are in RAM (at most 1 500). A query reads the files of the days of its range, in the blocking pool, and joins the minutes in RAM; a minute
written twice (a restart within it) counts once, with the later values. A minute without a value has none, never zero.

Measured (Windows x86_64, release, 36 series, every value different, a write each ten minutes, `measure_a_month_of_thirty_six_series`): 62 MiB for 30 days
(about 2.1 MiB a day), 0.57 s to read 12 series over 30 days, 0.22 s to read the names at the start. Not measured on a Raspberry Pi. Writes to the database: 60 transactions an hour before, none now;
writes to the files: 6 an hour at the default interval.

## General information source

`GeneralSource` (group `Slow`), fed by values detected at startup and two injected readers (the system
state name and a monotonic uptime):

| Measurement | Unit | Notes |
|---|---|---|
| `general.state` | text | Name of the standard state of the system |
| `general.uptime` | s | Whole seconds since the start, monotonic |
| `general.os` | text | `name version`, or the name alone; `unavailable` when unknown |
| `general.hardware_model` | text | `unavailable` when the platform does not report it; never inferred |
| `general.architecture` | text | `x86_64` or `aarch64` |
| `general.version` | text | `MAJOR.MINOR.PATCH.BUILD` (the build number of ADR-012, task 299) |

The Dashboard general block keeps reading the same facts from `GET /api/v1/system/info` and
`system.status` (task 023); the monitor publishes them as measurements for the System Monitor
(task 157) and for consumers that read only the monitoring channel.

## Host sources (task 032)

`system_sources(profile)` builds the sources of the running system; the composition root registers them.
All are in the `Fast` group. Readers are behind traits (`CpuReader`, `MemoryReader`, `ThermalFs`), so the
logic runs on recorded values in tests.

| Measurement | Unit | Provenance | Source |
|---|---|---|---|
| `cpu.usage_percent` | percent | calculated | `sysinfo`, from two consecutive readings; thresholds `cpuWarningPercent`, `cpuErrorPercent` |
| `cpu.process_percent` | percent | calculated | This process, as a share of the total capacity (the usage of one core divided by the core count) |
| `cpu.core<N>_percent` | percent | calculated | Each core, up to 64; further cores count only in the total |
| `memory.total_bytes` | bytes | measured | Installed memory |
| `memory.available_bytes` | bytes | measured | Memory available without swapping (the reclaimable cache counts as available) |
| `memory.used_bytes` | bytes | calculated | Total minus available |
| `memory.used_percent` | percent | calculated | Used over total; thresholds `memoryWarningPercent`, `memoryErrorPercent` |
| `memory.process_bytes` | bytes | measured | Resident memory of this process |
| `temperature.cpu_celsius` | celsius | measured | See below; thresholds `temperatureWarningCelsius`, `temperatureErrorCelsius` |
| `temperature.throttled` | flag | measured | `1` while the Raspberry Pi firmware reports under-voltage, a capped frequency, throttling or the soft temperature limit; `0` otherwise; `unavailable` elsewhere |

- **CPU warm-up.** Usage is a difference, so the first reading after the start has nothing to compare
  with: the measurements are `unavailable` until the second reading, at least `MINIMUM_CPU_UPDATE_INTERVAL`
  (200 ms) after the first. A reading is never zero for lack of data.
- **Temperature, Linux.** Only local files, no external command. Thermal zones first
  (`/sys/class/thermal/thermal_zone*`, by `type`: `cpu-thermal` of the Raspberry Pi SoC, `x86_pkg_temp`,
  `soc-thermal`, `k10temp`; an `acpitz` zone is not the processor and is not used), then `hwmon`
  (`coretemp` package sensor, `k10temp` `Tctl`, `zenpower` `Tdie`, `cpu_thermal`). Values are in
  thousandths of a degree; a value outside -40 to 150 °C is a faulty sensor and is ignored. The throttling
  word is read from `/sys/devices/platform/soc/soc:firmware/get_throttled` (hexadecimal; bits 0 to 3 mean
  "now", the higher bits mean "it happened" and do not set the flag).
- **Temperature, Windows.** No standard API gives the processor temperature without elevated
  privileges, so the measurements are `unavailable`. Nothing is estimated.
- **Thresholds.** `MeasurementSpec::with_thresholds` carries the warning and error values to the snapshot
  (`thresholds` of each measurement). They come from the performance profile and its overrides
  ([platforms.md](../requirements/platforms.md)); an error value below its warning value is raised to it.
- **Failure behavior.** An absent sensor is not a failure. Zero installed memory reported by the system
  is treated as a failing reader (the memory measurements become `unavailable`).

### Load signal

The monitor feeds `cpu.usage_percent` and `memory.used_percent` (as `LoadSignal.cpu_percent` and
`memory_used_percent`) and the processing load (`processing_queue_fill_percent`, task 059) to the
`DegradationController` after every sample; the load is the highest known input. The processing load
comes through `Monitor::processing_load()`, a `LoadInput` the composition root hands to the device
manager, which measures the fill of the processing queues
([swr-device.md](swr-device.md#backpressure)). Each change of the level is published as a
`DegradationChanged` on `Monitor::level_changes(capacity)`; the composition root logs it (`System`
category: a rise as `Warning`, a fall as `Information`). The level reaches the other modules through `Monitor::degradation_state()` and sets the sampling
period of the monitor itself. Memory counts without the reclaimable cache, so the normal file cache of
Linux does not raise the load.

## Storage (task 033)

`StorageSource` (group `Slow`) reports the volumes that hold the configured directories and the space
used by each data category. Paths come only from the composition root, which takes them from the
configuration; nothing is created or deleted ([FILE-1](../security/baseline.md): every path stays inside
the configured data directories).

| Measurement | Unit | Provenance | Notes |
|---|---|---|---|
| `storage.volume<N>_mount` | text | measured | Mount point of the volume (`/`, `/mnt/data`, `C:\`); `N` is 0 to 3, one slot per distinct volume, further volumes are ignored |
| `storage.volume<N>_total_bytes` | bytes | measured | Size of the volume |
| `storage.volume<N>_available_bytes` | bytes | measured | Space available to the application (not the root-reserved blocks) |
| `storage.volume<N>_used_bytes` | bytes | calculated | Total minus available |
| `storage.volume<N>_used_percent` | percent | calculated | Thresholds `storageWarningPercent`, `storageErrorPercent` |
| `storage.<category>_bytes` | bytes | measured or estimate | `data`, `logs`, `backups`, `database`, `recordings`, `products`; only the categories the composition root gives a directory exist |

- **Volumes.** Each configured directory is resolved to its volume (the longest mount point that is a
  prefix of the canonical path; the Windows verbatim prefix `\\?\` is removed first). The statistics
  come from `sysinfo` (`disk` feature; no new crate, see
  [dependencies.md](../development/dependencies.md)). A directory whose volume the system does not
  report, or that does not exist, gives `unavailable` for its volume.
- **Categories.** Today the composition root registers `data` (the whole data directory, every other
  category included) and `logs`. `backups`, `database`, `recordings` and `products` have no directory
  yet; the tasks that create them (030, 087, 064) register them at `build_monitor` and the source needs
  no change. A category whose directory is missing is `unavailable` and is **not** created.
- **Bounded walk.** Each cycle examines at most 2 000 entries or 50 ms per category (`WalkBudget`), then
  stops and resumes where it was on the next cycle (the open directory iterator and the pending
  directories are kept). A finished walk gives the total as `measured` and the next walk starts after a
  minute. Until the first walk finishes the figure counted so far is an `estimate`; a walk that could not
  read an entry (permissions) is an `estimate` too, since the total is a lower bound. While a later walk
  runs, the result of the last complete walk stays.
- **Symbolic links** are never followed and never counted, so the walk cannot leave a configured root.
- **Low-space notification.** Per volume the level (`normal`, `warning`, `error`) follows the used
  percentage: it rises as soon as a threshold is reached and falls when the value is 2 points below it
  (`STORAGE_HYSTERESIS_PERCENT`), so a volume hovering at a threshold does not repeat the message. Every
  change publishes a `StorageThresholdCrossed` ([swr-core.md](swr-core.md)) on the bus given to the
  source, including the first sample of a volume that already starts above a threshold and the recovery
  to `normal`. The composition root logs each one (`storage-log` service, `System` category: `warn` for
  the warning, `error` for the error, `info` for a recovery) with the mount point and the numbers only.
  The interface shows the same state through the `thresholds` of `storage.volume<N>_used_percent`.
- **Thresholds** are profile parameters like those of task 032 (`processing.profileOverrides`); the
  `monitoring` section stays reserved.
- **Out of scope** (other tasks): deleting anything (171), the file layout (087), the write-time disk
  guard (087), storage benchmarks (134).

## Processing metrics

Task 066 ([data-flow.md](../architecture/data-flow.md#required-metrics)). Two sources of the `Fast` group:

**Threads** (`src/sources/threads.rs`, registered by `system_sources`): the CPU of the threads of the
process by role, percent of one core over the interval, from `/proc/self/task/*/{comm,stat}` (user plus
system ticks at `USER_HZ` 100). The role comes from the thread name of
[threading.md](../architecture/threading.md): `swr-acq-*` acquisition, `swr-sig-*` and `swr-dec-*` DSP,
`swr-storage` storage, `swr-rec-*`, `swr-fft-*`, `swr-img-*` lowered priority, other `swr-*` service,
everything else other. Measurements `threads.acquisition_cpu_percent`, `threads.dsp_cpu_percent`,
`threads.storage_cpu_percent`, `threads.low_priority_cpu_percent`, `threads.service_cpu_percent`,
`threads.other_cpu_percent`; `unavailable` at the first sample and on systems without `/proc` (Windows:
per-thread times need native calls, not taken). A thread that ended takes its ticks with it; the
difference of its role is kept at 0 for that interval.

**Reception** (`crates/app/src/reception_metrics.rs`, registered by the composition root: the monitor
depends on `swr-core` only): read from the device manager's acquisition status and the recorder.

| Measurement | Unit | Provenance | Meaning |
|---|---|---|---|
| `reception.samples_per_second` | samples/s | calculated | Throughput of every device (unavailable during the first snapshot of a stream) |
| `reception.sample_loss` | samples | measured | Lost before any consumer since startup |
| `reception.buffer_overruns` | blocks | measured | Pool empty at a read, or processing or recording queue full |
| `reception.buffer_underruns` | reads | measured | Reads with no sample within the read timeout |
| `reception.processing_queue_percent` | percent | calculated | Load of the most loaded processing queue (thresholds 60 and 90) |
| `reception.pool_in_use_percent` | percent | calculated | Blocks in use over the pools (thresholds 75 and 95) |
| `reception.buffer_memory` | bytes | calculated | Capacity of the pools in their native formats |
| `reception.recording_latency_ms` | ms | calculated | 95th percentile of the acquisition-to-write latency of recorded blocks over the interval; unavailable without recorded blocks |
| `reception.devices_streaming` | devices | measured | Devices whose acquisition stage runs |

They reach `GET /api/v1/monitor/snapshot`, the history and the `monitor` WebSocket channel like every
measurement. DSP block throughput and time per block are measured where blocks run, the pipeline stages
(task 073).

**Pipelines** (`crates/app/src/pipeline_metrics.rs`, task 073, registered by the composition root): read
from the latest metrics snapshot of every pipeline ([swr-pipeline](swr-pipeline.md#metrics)). Per stage and
per link, the snapshots go to the management interface (task 074), not to the monitor.

| Measurement | Unit | Provenance | Meaning |
|---|---|---|---|
| `pipeline.running` | pipelines | measured | Pipelines with a run in progress |
| `pipeline.input_samples_per_second` | samples/s | calculated | Input samples processed per second, every running pipeline together; unavailable without a running pipeline that has a rate |
| `pipeline.processing_ratio_percent` | percent | calculated | Lowest ratio of the processing rate to the sample rate among the running pipelines |
| `pipeline.latency_ms` | ms | calculated | Highest 95th percentile of the latency from acquisition to the last stage among the running pipelines |
| `pipeline.data_errors` | errors | measured | Data errors and oversized refusals of every pipeline since it was created; unavailable without a pipeline |
| `pipeline.recoveries` | restarts | measured | Automatic restarts of every pipeline since it was created |
| `pipeline.packets_received`, `pipeline.packets_lost`, `pipeline.decoding_errors`, `pipeline.files_reconstructed`, `pipeline.images_received`, `pipeline.frames_synchronized`, `pipeline.sync_losses`, `pipeline.sync_slips`, `pipeline.markers_with_errors` | packets, errors, files, images, frames, losses, slips | measured | The well-known counters, summed over the pipelines whose stages declare them; unavailable when none does |

## Errors

Error type `MonitorError` (`src/error.rs`), convertible into `swr_core::Error`.

| Code | Class | Meaning |
|---|---|---|
| `monitor.not_implemented` | `not_implemented` | The feature does not exist in this version |
| `monitor.unknown_measurement` | `not_found` | No source provides a measurement with this name (404 of the history resource) |
| `monitor.invalid_source` | `internal` | A source was refused at registration (programming error at the composition root) |

## Tests

`cargo test -p swr-monitor` (no hardware): provenance and names; ring bounds and order; sampling with
fake sources (a group samples only its sources, a failing or panicking source is isolated and recovers,
a missing reading is unavailable); the interval of each group respected by the running service and the
service stopping; the change notification; the period by group and treatment; a rising CPU load lowers
the sampling rate and a falling one restores it; the processing load (task 059) raises the level alone or
with the CPU, each change is published once and the fall follows the hysteresis; no level change without a
CPU source; memory bounded
after 5 000 samples; registry limits; the general source (real values, absent values never invented).
Task 032: CPU source (declared measurements and thresholds, per-core names, warm-up gives no reading,
clamping, failing reader, more than 64 cores); memory source (used and percentage from total and
available, clamping, zero memory is a failure, thresholds only on the percentage); temperature parsers
and selection on recorded `/sys` samples of a Raspberry Pi 3, 4 and 5, an `x86_64` computer with
`x86_pkg_temp`, `coretemp`, `k10temp` and a nameless `cpu_thermal` sensor, a non-processor zone, a
missing sensor and an implausible value; the throttling word; the load signal (memory pressure, the
highest of CPU and memory); thresholds in the snapshot; profile thresholds and overrides reaching the
sources; real readers on the machine running the tests (sanity checks that tolerate any machine).
**Requires real hardware** (not run): the temperature and throttling values on a Raspberry Pi 3, 4 and 5
and on an `x86_64` Linux computer.
Task 033: names unique and well formed; walks on a temporary tree (total, split over several steps with
the same result, partial counts less, zero time budget, symbolic links to a directory and a file not
followed (Unix), unreadable root counted as skipped); volume selection by longest mount point and the
verbatim prefix; level changes with hysteresis; volume measurements and their thresholds; two
directories on one volume are one slot; an unknown volume is `unavailable`; a failing reader; category
sizes measured when complete; a walk cut by the budget is an `estimate` and resumes to the exact total; a
missing directory is reported and not created; a file is not a category; one event per level change
(rise, same level, error, recovery) and a volume that starts full notifies on the first sample; the real
volume list. In `crates/app`: the text and severity of the log entry.
