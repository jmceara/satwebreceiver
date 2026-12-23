# Architecture — modules

The 18 modules, their responsibilities, what they may depend on and their conceptual contracts.
Signatures are defined by the implementation tasks and maintained in `docs/modules/`.

## Modules and crates

Crate names are confirmed. Each module crate lives in `crates/<crate>`; the binary crate lives in
`crates/app`.

| # | Module | Crate | Layer | Responsibility | May depend on |
|---|---|---|---|---|---|
| 1 | Application Core | `swr-core` | 0 | Shared types, errors, standard states, event bus, metrics, sample path primitives, platform identification | — |
| 2 | SDR Hardware Abstraction Layer | `swr-sdr-hal` | 2 | Single SDR device contract, per-device drivers and IQ file source (playback) | core |
| 3 | Device Manager | `swr-device` | 2 | Discovery, exclusive device ownership, acquisition thread, reconnection, state | core, sdr-hal, config |
| 4 | Signal Processing Engine | `swr-dsp` | 2 | Independent, testable DSP blocks; FFT; IQ recording | core |
| 5 | Satellite Manager | `swr-satellite` | 3 | Versioned satellite profiles and their selection | core, config |
| 6 | Plugin Manager | `swr-plugin` | 3 | Registry of internal plugins and their metadata; the PNG encoder of the plugins' image products | core |
| 7 | Pipeline Engine | `swr-pipeline` | 3 | Assembly, execution, states and metrics of pipelines, independent of protocol | core, dsp, plugin |
| 8 | Decoder Engine | `swr-decoder` | 3 | Frame synchronization, error correction, packets, LRIT/HRIT reconstruction | core, dsp |
| 9 | Image Processing Engine | `swr-image-proc` | 3 | Enhancement and composition operations; always produces derived versions | core |
| 10 | Image Manager | `swr-image` | 3 | Index, organization and querying of images and products | core, storage, image-proc (`swr-config` in tests only) |
| 11 | Storage Manager | `swr-storage` | 1 | File layout, database (SQLite by default, ADR-024), retention, safe writing | core, config |
| 12 | Configuration Manager | `swr-config` | 1 | `satwebreceiver.json`: schema, validation, migration, atomic write, backup | core |
| 13 | Web API | `swr-api` | 4 | REST and WebSocket; serves the frontend | layers 0–3, auth |
| 14 | Monitoring | `swr-monitor` | 1 | CPU, memory, temperature, disk, processing metrics | core |
| 15 | Logging | `swr-logging` | 1 | Centralized logs by category, rotation, querying | core |
| 16 | Authentication and Authorization | `swr-auth` | 4 | Users, sessions, permissions, credentials | core, config, storage |
| 17 | Frontend | `frontend/` | — | Web interface; consumes only the Web API | — |
| 18 | Alert Engine | `swr-alert` | 3 | Alert rules as evaluated, their evaluation and the message texts; no I/O ([ADR-039](decisions/ADR-039-alert-subsystem.md)) | core, config |

Composition root: binary crate `satwebreceiver` (`crates/app`), the only place that knows all the
modules and connects them at startup. The scheduled export and the hooks belong here too
([ADR-040](decisions/ADR-040-export-and-integration-hooks.md), tasks 354 to 356), which need several modules; no crate and no dependency was added for them.

## Dependency rules

- Only downward or within the same layer, and only according to the "May depend on" column.
  A new dependency requires updating this table in the same change.
- Communication between modules that cannot reference each other happens through `swr-core`
  primitives (events, metrics, queues, product descriptor) or through interfaces injected by the
  composition root ([ADR-013](decisions/ADR-013-runtime-agnostic-core.md)).
- Only `swr-sdr-hal` contains SDR driver FFI. Only `swr-device` opens devices.
- Only `swr-storage` opens the database (and links a database driver, holds SQL or names an engine, besides the `database` section of `swr-config`; checked by `crates/app/tests/database_boundary.rs`) and decides file locations. Only `swr-config` reads
  and writes the configuration JSON.
- Only `swr-api` knows HTTP and WebSocket.
- Modules emit log records through the `tracing` facade (a library, not a module dependency);
  `swr-logging` installs the subscriber that stores them.
- Protocol plugins live in their own crates (`swr-plugin-<protocol>`, first: `swr-plugin-goes-hrit`; then `swr-plugin-meteor-lrpt`, task 289, and `swr-plugin-himawaricast`, task 369),
  depend on `core`, `dsp`, `decoder` and `plugin`, and are registered in the composition root.

## Conceptual contracts

For each module: what it **provides**, what it **receives** and the **events** it publishes. All
modules expose a state report per component and register their metrics
([core-concepts.md](core-concepts.md)). Threads: [threading.md](threading.md).

**`swr-core`** — Provides the concepts of [core-concepts.md](core-concepts.md). Receives nothing.

**`swr-config`** — Provides: load at startup (with recovery from an invalid file and backup), the
validated typed configuration by section, validated replacement of a section (atomic write, schema
version, migration), defaults, backup and restore. The schema of every section is plain data
defined here, so that `swr-config` depends on no other module. Receives: file path from the
composition root; section changes from `swr-api`. Events: configuration changed (section).

**`swr-storage`** — Provides: data directory layout and path allocation (confined to the data
directories), safe file writing (temporary + rename) through the storage writer thread, the
database (backend-neutral store contract, migrations, one writer thread, reader threads), retention execution, free-space
information, and the repository of the reception history (task 170: `receptions`, with the identifier of the reception on each stored file). Receives: data directory from the composition root, retention section from
`swr-config`, product descriptors through the product queue. Events: product stored, retention
applied, storage warning. The **recorder** of the reception history is not in this crate: it needs the
states and metrics of `swr-pipeline` and the devices of `swr-device`, which `swr-storage` may not depend on, so it
lives in the composition root and writes through the repository (decision of task 170; `swr-pipeline`
and the plugins gain no dependency on storage).

**`swr-logging`** — Provides: log subscriber with the categories of
[../requirements/logging.md](../requirements/logging.md), levels, rotation with size limits, query
of recent records by category, level and time. Receives: logging section of the configuration.
Events: log alert (records at `Warning` or `Error`).

**`swr-monitor`** — Provides: periodic snapshots of CPU (total and per named thread when the OS
allows it), memory, temperature when available, disk usage of the data directory, and of the
metrics registry; bounded history for charts. Receives: interval from the profile, data directory
path from the composition root. Events: metrics snapshot, threshold warnings.

**`swr-sdr-hal`** — Provides: the device contract (operations of
[../requirements/sdr-hal.md](../requirements/sdr-hal.md)), real capabilities per device, drivers
behind build features (native, simulated, IQ file playback). A driver writes samples into pool
blocks handed to it and never allocates per block. Receives: commands from `swr-device` only.
Events: none (it reports to `swr-device`).

**`swr-device`** — Provides: discovery, the device list with identity, capabilities and state,
exclusive opening, configuration commands serialized per device, the acquisition thread with its
block pool and output queue, loss counters, reconnection. Receives: device sections of the
configuration; commands from `swr-api`. Output: the acquisition queue and taps, connected by the
composition root. Events: device attached/detached, device state.

**`swr-dsp`** — Provides: blocks with a common shape (configure, process one block into a reused
output buffer, reset), format conversion from each native format, DC removal, frequency
correction, filters, resampling, demodulators, symbol synchronization; FFT engine and spectrum tap;
IQ recorder writing to a destination allocated by `swr-storage` and injected by the composition
root. Receives: sample blocks. Events: spectrum frame; recording started/stopped.

**`swr-decoder`** — Provides: protocol-independent decoding blocks (frame synchronization, error
correction, packet layers, LRIT/HRIT file reconstruction) used by plugins; parsers validate every
size and limit of data from the air ([../security/baseline.md](../security/baseline.md)). Receives:
symbol or bit streams from DSP stages. Events: none directly (the pipeline publishes).

**`swr-plugin`** — Provides: the pipeline definition types a plugin declares (task 067), the stage
contract and its factory (task 068), and the registry of internal plugins with the versioned plugin
contract of 13 mandatory fields, validated at startup, looked up by identifier and protocol, each plugin
with its state (task 164; [swr-plugin.md](../modules/swr-plugin.md#plugin-contract))
([pipelines.md](pipelines.md#crate-placement)), and the lossless PNG encoder of the plugins' image products
(task 302; [swr-plugin.md](../modules/swr-plugin.md#png-encoder)). Receives: registrations from the composition root, the
pipeline validator and the pipeline activity injected by it. Events: none.

**`swr-satellite`** — Provides: versioned satellite profiles (frequencies, protocol, plugin,
default parameters) and the active selection. Receives: profile files and the satellite section of
the configuration. Events: active satellite changed.

**`swr-pipeline`** — Provides: the pipeline graph model and the definition validator (task 067),
assembly of a pipeline from a satellite profile and a plugin's stages, execution on the signal and
decode segments, start/stop, states, per-stage metrics, error isolation and restart, product output
as product descriptors through the injected product sink ([pipelines.md](pipelines.md)), the instance
manager that starts, stops and parameterizes the configured pipelines (task 074). Receives: a
subscription to the acquisition of a device (the processing queue) and the selected profile,
injected by the composition root. Events: pipeline state, product completed.

**`swr-image-proc`** — Provides: enhancement and composition operations that read an original and
write a derived version with its parameters recorded; image worker jobs. Receives: jobs from
`swr-image` and `swr-api`. Events: job finished.

**`swr-image`** — Provides: index of images and products (from stored product descriptors), query
by satellite, channel, time and completeness; thumbnails; access to originals and derived
versions; the automatic enhanced products (task 249): rules read from the configuration through a
settings source the composition root gives (the crate does not depend on `swr-config`), run on its
own index events and on back-fills ([ADR-027](decisions/ADR-027-automatic-derived-products.md)).
Receives: product stored events. Events: image indexed; enhanced product events (made, given up,
dropped, failed, back-fill ended) for the Image log category.

**`swr-alert`** — Provides: the alert rules as evaluated, built from the `alerts` section, and their pure
evaluation with noise control; the contract of the delivery channels (filter, message, allowed addresses, retries). Receives: the configuration, events and
metric samples, and the time, handed over by the composition root, which owns the subscriptions, the evaluator task
and the outbound transports ([ADR-039](decisions/ADR-039-alert-subsystem.md)). Events: none yet (alert records,
task 313).

**`swr-auth`** — Provides: users, password hashing, sessions, permission checks (milestone M4).
Receives: credential storage from `swr-storage`, policy from `swr-config`. Events: security
events (sign-in, failure, lockout) for the Security log category.

**`swr-api`** — Provides: REST endpoints and WebSocket channels following
[api-conventions.md](api-conventions.md); serves the embedded frontend. Receives: references to the
service interfaces of layers 0–3 and `swr-auth`, injected by the composition root; subscribes to
the event bus to feed channels. Events: none of its own besides connection counters.

**Frontend** — Consumes only the Web API ([api-conventions.md](api-conventions.md)).

Modules of Phases 4 onward are described here only to the level needed by Phases 1–3 and by the
thread map; their tasks refine them in `docs/modules/`.

## Stable contracts

The following are contracts and follow versioning and consumer assessment before changing: public
traits of the crates, REST/WebSocket API, `satwebreceiver.json` schema, database schema, plugin
metadata and the format of the reference data sets.
