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

`Available`: the source contract, the sampling service, the history, the registration point and the
general information source (task 031). No CPU, memory, temperature or storage source exists yet
(tasks 032 and 033); the dashboard still shows those blocks as `Not Implemented`.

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
`monitoringIntervalMs`. Long-term persistence of measurements is **not** provided and not required for
1.0; the history is lost at restart.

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
| `general.version` | text | `MAJOR.MINOR.PATCH` |

The Dashboard general block keeps reading the same facts from `GET /api/v1/system/info` and
`system.status` (task 023); the monitor publishes them as measurements for the System Monitor
(task 157) and for consumers that read only the monitoring channel.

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
the sampling rate and a falling one restores it; no level change without a CPU source; memory bounded
after 5 000 samples; registry limits; the general source (real values, absent values never invented).
