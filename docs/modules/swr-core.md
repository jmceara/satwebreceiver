# swr-core

Layer 0 crate (`crates/swr-core`). Shared foundation of the workspace; it depends on no other
workspace crate ([modules.md](../architecture/modules.md)).

## Purpose

Holds what every other crate needs and nothing else: shared types, errors, standard states, event
bus, metrics and platform identification, each added by the task that owns it.

## What exists

| Item | Description |
|---|---|
| `APP_NAME` | Product name, `SatWebReceiver` |
| `StandardState`, `StateReason` | The eight standard states (`Available`, `Running`, `Stopped`, `Initializing`, `Warning`, `Error`, `Not Implemented`, `Unsupported`) with their exact names; `Warning` and `Error` carry a reason (code and message) |
| `ModuleDescriptor`, `descriptor()` | Identifier, display name, layer and state of a module; `swr-core` reports `Available` |
| `Error`, `ErrorClass`, `FieldError`, `is_valid_code` | Common error model: stable code `<module>.<snake_case_name>`, class, safe operator message, internal detail and cause chain (log only), module of origin, optional field problems and an optional `retry_after_seconds` (task 024; the Web API sends it as `Retry-After`). `Display` is the safe message only; `log_detail()` carries the rest. The ten classes are `invalid_input`, `not_found`, `conflict`, `not_permitted`, `not_authenticated`, `not_implemented`, `unsupported`, `temporarily_unavailable`, `resource_limit_exceeded`, `internal`; `swr-core` does not know HTTP |
| `Sensitive<T>`, `REDACTED` | Wrapper whose `Display` and `Debug` print `[redacted]` |
| `Service`, `ServiceError` | Lifecycle contract of long-running services: `start` with the shutdown signal, blocking `stop` |
| `ShutdownSignal` | Shared, runtime-agnostic shutdown signal (`async-channel`): `trigger`, `is_triggered`, `wait_blocking`, `wait().await` |
| `APP_VERSION` | Version from the workspace package metadata at compile time; the binary prints it, so the version is written in one place only (`[workspace.package]` in the root `Cargo.toml`) |
| `PlatformInfo` | Read-only identification of the platform (task 024): operating system name and version, architecture of the binary (compile-time), hardware model. `PlatformInfo::detect()` reads the operating system (`sysinfo`; on Linux the hardware model comes from `/sys/firmware/devicetree/base/model`, then `/sys/class/dmi/id/product_name`, and vendor placeholders such as `To Be Filled By O.E.M.` count as absent). Every value that cannot be determined is `None`; nothing is inferred from the architecture. Called once at startup, never from a request handler |
| `Platform`, `PlatformDescription`, `PerformanceProfile`, degradation types | Platform description, profile catalog, selection, overrides and degradation levels (task 153), described in [Platform and performance profile](#platform-and-performance-profile) |
| `confine` (`is_plain_relative`, `resolve_in`, `open_regular`, `confined_in`, `create_private_temp`), `permissions` (`check`, `restrict`) | The single path-confinement helper and the permission checks of task 122 (control FILE-1, OPS-2): plain-path grammar with Windows device names and encoded separators, no symbolic link followed, owner-only temporary files, file mode checks on Linux. Every crate that turns an external or stored path into a file path uses it ([file-protection](../security/file-protection.md)) |
| `Cidr` | IP network in CIDR notation (`192.168.0.0/16`, `fc00::/7`) with `contains`, for access rules and the configuration (the `networkList` field kind). IPv4-mapped IPv6 addresses are compared as IPv4 |
| `EventBus`, `Subscription`, `Delivery`, `ChannelEvent` | The event bus (task 025), described in [Event bus](#event-bus) |
| `ConfigurationChanged` | Event published by the configuration manager on its own `EventBus<ConfigurationChanged>` when a new document is applied (task 027): `revision()`, `sections()` (changed section keys in schema order), `touches(section)`, `restart_pending()`. Carries no value; subscribers read the new snapshot from the manager ([swr-config](swr-config.md#manager)) |
| `Sample`, `SampleFormat`, `Cu8`, `Cs16`, `Cf32`, `BlockMetadata`, `BlockPool`, `WritableBlock`, `SharedBlock`, `BlockWriter`, `BlockReader`, `PoolStats`, `BlockError` | Sample path primitives (task 057): sample formats, sample blocks and the fixed-size block pool, described in [Sample blocks and block pool](#sample-blocks-and-block-pool) |
| `bounded`, `fan_out`, `Sender`, `Receiver`, `FanOutSender`, `OverflowPolicy`, `Pushed`, `Received`, `QueueStats`, `FanOutPushed`, `TryPopError`, `PopTimeoutError`, `QueueError` | Bounded queues of the sample path (task 058), described in [Bounded queues](#bounded-queues) |
| `ThreadManager`, `ThreadSpec`, `ThreadRole`, `ThreadHandle`, `StopToken`, `RestartPolicy`, `ThreadInfo`, `ThreadEvent`, `ShutdownReport` and related types | Dedicated threads of the reception path (task 060), described in [Thread management](#thread-management) |
| `SymbolSnapshot`, `SNAPSHOT_CAPACITY`, `SNAPSHOT_MIN_INTERVAL` | A frame of complex symbols copied from the sample path on a reader's request (task 228), described in [Symbol snapshot](#symbol-snapshot) |
| `recovery` (module) | Recovery after an unexpected shutdown (task 158): the participant contracts `IncompleteFiles` (a module's incomplete files: received data kept and listed, only its own temporary files removed) and `OperatingState` (restores an intended state, refusing what the configuration no longer allows), and the report types (`RecoveryReport`, `Check`, `HandledFile`, `StateRestore`, `ResumeDecision`, `PreviousRun`) with their stable names. No path of the station in them: files are relative to the data directory. The sequence: [recovery](../operations/recovery.md#unexpected-shutdown) |
| `BuildInfo`, `BuildKind` | Build identity (ADR-012): semantic version, build number, short revision, kind (`ci` or `local`) and local host tag; `version()` is `MAJOR.MINOR.PATCH.BUILD`, `display()` adds the revision and kind. The instance is generated by `crates/app/build.rs`; `swr-core` only defines and formats it |

## Event bus

Task 025. `crates/swr-core/src/event_bus.rs`; design in
[core-concepts.md](../architecture/core-concepts.md#event-bus). Runtime-agnostic
([ADR-013](../architecture/decisions/ADR-013-runtime-agnostic-core.md)), built on `async-channel`.

| Item | Description |
|---|---|
| `EventBus<T>` | A bus of events of one type (`T: Clone`, cheap to clone: handles or `Arc`s). Cloning shares the bus. `publish(event)` never blocks and never waits for a subscriber; `subscribe(capacity)` returns a `Subscription<T>`; `close()` ends every subscription after it drained; `subscriber_count()`, `published()` |
| `Subscription<T>` | One bounded queue (`capacity`, at least 1). Receives from an asynchronous task (`recv().await`), from a dedicated thread (`recv_blocking()`) or by polling (`try_recv()`); `None` once the bus is closed and the queue empty. Dropping it unsubscribes (the bus forgets it at the next publication) |
| `Delivery<T>` | An event with `dropped`, the number of events this subscription lost since its previous delivery |
| `ChannelEvent` | The event of the Web API channels: channel name, publication time and `data`, the JSON text of the channel's data **rendered once by the producer** (`Arc<str>`), so any number of clients share one rendering. Cloning copies two pointers. The producer owns the data shape of its channel (documented with the channel in [swr-api.md](swr-api.md#channels)); the bus and `swr-core` do not parse it |

Behavior:

- **Bounded and lossy per subscriber.** When a subscriber's queue is full, publishing replaces its
  **oldest** event (`force_send`), increments its counters and goes on. The other subscribers are not
  affected. Memory per subscriber is `capacity` events whatever the publishers do.
- **Publishing is cheap.** One short mutex-protected pass over the subscribers (a list of a few
  entries), one clone per subscriber, no allocation besides the clone. It is allowed from any context
  except the per-block path of the acquisition thread ([threading.md](../architecture/threading.md)).
- **Drop accounting.** `Delivery::dropped` reports the loss with the next event received;
  `Subscription::dropped_total()` is the total since the subscription was made.
- The bus carries notifications, not samples and not commands.

First subscriber: the WebSocket hub of `swr-api`. First producer: the publisher of `system.status`
(also in `swr-api`, since it reads the state and clock of the API context). Later producers (state
changes of modules, log alerts, spectrum frames) publish `ChannelEvent`s of their own channels and need
no knowledge of WebSocket.

## Sample blocks and block pool

Task 057. `crates/swr-core/src/iq/`; concepts in
[core-concepts.md](../architecture/core-concepts.md#sample-path-primitives), rules in
[data-flow.md](../architecture/data-flow.md#rules). Conversion between formats lives in
[swr-dsp](swr-dsp.md#format-conversion). The SDR device contract (task 036) uses the same
`SampleFormat` and sample types for its stream formats and read buffers
([swr-sdr-hal](swr-sdr-hal.md#device-contract)), so `swr-dsp` never depends on `swr-sdr-hal`.

| Item | Description |
|---|---|
| `SampleFormat`, `Sample` | `cu8` (offset binary 8-bit, RTL-SDR), `cs16` (signed 16-bit, Airspy and PlutoSDR), `cf32` (32-bit float, full scale 1.0: the working format of signal processing); `name()`, `bytes_per_sample()`. A sample type implements `Sample` with its `FORMAT` |
| `Cu8`, `Cs16`, `Cf32` | `#[repr(C)]` complex samples (`i`/`q`, or `re`/`im`), laid out as the interleaved device buffers |
| `BlockMetadata` | Plain `Copy` data: `sequence`, `sample_rate_hz`, `center_frequency_hz`, `monotonic_time` and `wall_time` of the first sample (optional), `discontinuity` (samples lost before this block) |
| `BlockPool<T>` | `new(block_count, block_len)` or `from_profile(&profile)` (`poolBlockCount` blocks of `blockSizeSamples` samples) allocates every block; `try_acquire()` lends a block or returns `BlockError::Exhausted`; `capacity()`, `block_len()`, `available()`, `stats()`. Cloning shares the pool |
| `WritableBlock<T>` | The only handle to a lent block. `write()` gives a `BlockWriter` (`buffer_mut()` over the whole capacity, `set_len`, `copy_from`, `samples`, `metadata`, `metadata_mut`); `freeze()` turns it into a `SharedBlock`; dropping it returns the block. A re-lent block starts with length 0 and default metadata |
| `SharedBlock<T>` | Read-only handle: `read()` gives a `BlockReader` (`samples`, `metadata`); `metadata()`, `len()`, `format()`, `holders()`. `Clone` adds a holder without allocating; the block returns to the pool when the last holder drops it. No method gives write access |
| `IqBlock` | A `SharedBlock` tagged with its native format (`Cu8`, `Cs16`, `Cf32` variants; `From` each `SharedBlock`): what the acquisition stage publishes (task 056). `format()`, `metadata()`, `len()`, `is_empty()`, `holders()`; cloning adds a holder |
| `PoolStats` | `capacity`, `block_len`, `in_use`, `high_water`, `acquired`, `exhausted`, read from atomic counters at any time: the hook of the processing metrics (task 066), which maps `exhausted` to `Buffer Overrun` |
| `BlockError` | `InvalidSize` (zero blocks, zero samples or a size beyond the address space), `Exhausted`, `LengthExceedsCapacity`. Plain values, never allocated |

One pool holds one format. A device pool holds the native format of its driver (`BlockPool<Cu8>` for
RTL-SDR); the signal segment converts each block into a block of its own `BlockPool<Cf32>`. The
`blockSizeSamples × poolBlockCount` memory budget of the profile is computed at 8 bytes per sample
(`cf32`), so a native pool of the same size uses less.

Design of the fast path (no allocation, no blocking, `unsafe`-free):

- **Free list:** a bitmap of `AtomicU64` words, one bit per block. Acquiring claims a bit with a
  compare-and-swap, starting at the word of the last success; releasing sets it with one `fetch_or`.
  Lock-free; a pool of up to 1024 blocks scans at most 16 words. No ABA problem: a bit is the block.
- **Sharing:** each block has a holder count. `freeze` sets it to 1, `clone` increments it, the
  drop that brings it to 0 returns the block (release/acquire ordering, so every holder's reads
  happen before the block is lent again).
- **Sample storage:** each block's buffer sits behind a `std::sync::RwLock`. The handle protocol
  (one writer before `freeze`, readers only after) means the lock is never contended, so taking it
  is one atomic operation on the uncontended path, without a system call. This is the "short
  uncontended section" the task allows; it gives shared mutability without `unsafe`, which was
  therefore not needed. A poisoned lock (a panic while writing) is recovered, not propagated.

Benchmark (`cargo bench -p swr-core --bench iq_pool`, release, Windows `x86_64`, Intel Core i7-7700,
Rust 1.99.1, 2026-11-11; pool of 64 blocks of 32 768 `cf32` samples): 107 ns per
acquire/write/freeze/clone/release cycle on one thread; 354 ns per block from a producer thread to a
consumer thread through a bounded channel, with no exhaustion. At the smallest profile block (16 384
samples) the cycle costs under 0.01 ns per sample. Not yet measured on ARM64 (Phase 13).

## Data units

Task 068. `src/units.rs`; mapping to the link data kinds in
[pipelines.md](../architecture/pipelines.md#data-units-and-the-stage-contract). Protocol-neutral.

| Item | Description |
|---|---|
| `UnitHeader` | `sequence`, `time` (stream time of the first element), `discontinuity`, `gap` (`Option<Gap>`, stage contract 1.5, task 081: units of this unit's own stream missing just before it — `Gap { missing: Option<u64>, estimate }`, `missing: None` when it cannot be estimated; set by the producer with `discontinuity`, never propagated by other stages), `quality` (`Quality`: `snr_db`, `corrected`, `error_rate`, each optional, never invented) |
| `SampleUnit<T>` (`ComplexUnit`, `RealUnit`, `SoftBitsUnit`) | `with_bound(n)` allocates once; `extend` (never grows past the bound), `data`, `rate`, `center_frequency_hz`, `clear` |
| `BitsUnit` | Packed bits, `push`, `bit(i)`, `len`, `bytes` |
| `FrameUnit` | `set`, `data_mut` (correction in place), `sync_errors`, `ambiguity` (the phase ambiguity the synchronizer corrected, index in its set; `None` when none is resolved; task 079, an added field), `corrected` |
| `PacketUnit` | `extend`, `payload`, opaque `channel` and `application` |
| `FileUnit` | `with_bound(n)` up to `MAX_FILE_UNIT_BOUND` (32 MiB, [ADR-022](../architecture/decisions/ADR-022-file-unit-bound.md), task 229: the largest image of the broadcast fits whatever its content; allocated at the exact size of the product), `set_name(name, type)` (letters, digits, `.`, `_`, `-`, not starting with `.`: no path reaches the sink), `extend`, `take_content` (hand-off of the owned buffer), `complete` |
| `Unit`, `UnitKind` | Any unit (`Iq` holds the Phase 6 `IqBlock`); `kind`, `header`, `header_mut` (`None` for an IQ block), `len`, `clear` |
| `UnitError` | `TooLarge { requested, bound }`, `InvalidBound` (0 or above `MAX_UNIT_BOUND`, 16 Mi, for every unit but a file unit; above `MAX_FILE_UNIT_BOUND`, 32 MiB, for a file unit), `InvalidName` |

## Metrics

Task 066. `src/metrics.rs`. Updating is atomic operations only, allowed on every thread including
acquisition; reading happens on the monitoring side ([data-flow.md](../architecture/data-flow.md#required-metrics)).

| Item | Description |
|---|---|
| `Counter` | `add(n)`, `get()`: a count that only grows |
| `Gauge` | `set(v)`, `get()` |
| `LatencyHistogram` | `record(duration)` into the fixed buckets `LATENCY_BUCKETS_US` (100 µs to 1 s, then an overflow bucket) plus count, sum and maximum; `snapshot()` |
| `HistogramSnapshot` | `buckets`, `count`, `sum_us`, `max_us`; `mean_us()`, `percentile_us(p)` (the upper bound of the bucket that holds it, the maximum in the overflow bucket), `since(earlier)` (the values of an interval) |

## Bounded queues

Task 058. `crates/swr-core/src/queue/` (`mod.rs` single queue, `fanout.rs`); rules in
[data-flow.md](../architecture/data-flow.md#rules) and
[threading.md](../architecture/threading.md#communication-between-contexts). Lock-free ring:
`concurrent-queue` 2.5.0 (smol-rs, already in the graph through `async-channel`; evaluation in
[dependencies.md](../development/dependencies.md)).

| Item | Description |
|---|---|
| `bounded(capacity, policy) -> (Sender<T>, Receiver<T>)` | One producer, one consumer, fixed capacity (from the profile: `processingQueueCapacity`, `tapQueueCapacity`, …); capacity 0 is `QueueError::InvalidCapacity` |
| `fan_out(&[(capacity, policy)]) -> (FanOutSender<T>, Vec<Receiver<T>>)` | One producer, one bounded queue per output with its own capacity and policy; `push(&item)` queues a clone in each open output (`SharedBlock` clones add a holder, no copy) and returns a `FanOutPushed` count (`queued`, `lost`, `closed`). The outputs are fixed at construction; a dropped receiver closes its output, which is skipped from then on |
| `OverflowPolicy` | `DropNewest` (the new item is dropped: the processing queue keeps contiguous runs), `DropOldest` (the oldest queued item is dropped: a tap keeps the newest data), `Reject` (the item is handed back to the producer). Identifiers `drop_newest`, `drop_oldest`, `reject` |
| `Sender::push(item) -> Pushed<T>` | Never blocks: `Accepted`, `DroppedOldest`, `DroppedNewest`, `Rejected(item)`, or `Closed(item)` once either end closed (not counted) |
| `Sender::wait_room(d) -> Room` | Task 070. Waits up to `d` until the queue has room for one item (`Available`), stays full (`Timeout`) or is closed (`Closed`); never pushes. For a producer that must wait instead of losing (the links between pipeline threads): with one producer, room seen is still there at its next push. Woken by the consumer's pops and by a close |
| `Receiver::try_pop()`, `Receiver::pop_timeout(d)` | Oldest item as `Received { item, lost }`; `lost` is the number of items offered after the previous delivered one and never delivered, `discontinuity()` is `lost > 0`. Errors `Empty`/`Timeout` and `Closed` (closed and drained) |
| `close()` on either end, or dropping it | Shutdown: later pushes return `Closed`; the consumer drains what is queued, then sees `Closed`. Dropping the receiver also drops the queued items at once on its thread (a detached consumer's pool blocks return to the pool immediately, task 056) |
| `QueueMonitor<T>` (`monitor()` on either end) | Read-only view: `stats()`, `is_closed()`, `policy()`; keeps the queue's memory alive, not its items, so a supervisor reads a queue whose ends live on other threads (subscriber status of the acquisition, task 056) |
| `QueueStats` (`stats()` on either end, `FanOutSender::stats(i)`) | `capacity`, `len`, `high_water`, `offered`, `delivered`, `dropped_newest`, `dropped_oldest`, `rejected`; `lost()`, `fill_percent()`. Atomic counters, readable at any time: the hook of the processing metrics (task 066) and of the load signal (task 059) |

Design:

- **Gap placement.** The producer numbers every offered item (`Closed` pushes excepted); each slot
  carries its number and the consumer compares it with the number it expects. The gap is therefore
  reported on the first item delivered after it, whatever the policy: after the queued items for
  `DropNewest`, on the new oldest item for `DropOldest`. A rejected item is a gap even if the producer
  pushes it again (the retry is a new item). Items lost after the last delivered one are only in
  the counters.
- **No lock, no allocation.** Push and pop are operations of the lock-free bounded ring
  (`push`, `force_push` for `DropOldest`, `pop`) plus relaxed counters. A consumer waiting in
  `pop_timeout` parks its thread: it raises a `waiting` flag, issues a sequentially consistent fence
  and checks the ring once more before parking; the producer, after its push and a fence, unparks the
  consumer only if the flag is raised. One side always sees the other, so no wake-up is lost, and the
  producer never takes a lock. The first blocking pop binds the consumer thread (`OnceLock`); a
  blocking pop from another thread still works by polling every millisecond.
- **Waiting for room** (task 070) is the mirror image: the producer raises `producer_waiting`,
  fences and checks for room once more before parking; every delivered item and every close fence
  and unpark the producer only if the flag is raised. The cost on the consumer side is one fence and
  one load per pop. Pushes are unchanged: a producer that does not call `wait_room` never waits.
- A dropped item is dropped on the producer's thread: a `SharedBlock` returns to its pool there (one
  atomic operation).
- No `unsafe`: the lock-free core is `concurrent-queue`, itself verified with loom upstream; this
  module adds only atomics and parking, covered by the stress tests below instead of loom.

Benchmark (`cargo bench -p swr-core --bench queue`, release, Windows `x86_64`, Intel Core i7-7700,
Rust 1.99.1, 2026-11-12): push and pop on one thread 37.5 ns per item; pool blocks from a producer
thread to a consumer blocked in `pop_timeout`, capacity 32, two million offers without pacing: 300–325
ns per offered block for each policy (the unpaced producer outruns the consumer, so 5–7 % of the offers
are dropped and counted, with exact accounting). At the largest profile rate (10 MS/s in 16 384-sample
blocks, about 610 blocks per second) the queue costs well under 0.1 % of a core. Not yet measured on
ARM64 (Phase 13).

## Symbol snapshot

Task 228. `crates/swr-core/src/snapshot.rs`. A view of a processing path (the constellation of a
demodulator) without a graph branch: the stage offers each block, and the snapshot copies one only when a
reader asked for it. Rules of the sample path: [data-flow.md](../architecture/data-flow.md#rules).

| Item | Description |
|---|---|
| `SymbolSnapshot::new()`, `with_interval(d)` | One buffer of `SNAPSHOT_CAPACITY` (1 024) `Cf32` points, allocated at creation; at most one copy per `SNAPSHOT_MIN_INTERVAL` (200 ms) or `d` |
| `offer(&self, &[Cf32]) -> bool` | Writer (the stage, on the sample path). Returns after one atomic load unless a frame is requested; then, once the interval since the last copy has passed, takes the frame lock with `try_lock`, copies at most the capacity, clears the request. A busy lock (a reader is copying out) skips the block. Never blocks, never allocates |
| `request(&self)` | Reader: asks for the next frame (an atomic flag). The first copy after creation or `clear` is not delayed |
| `take(&self, &mut Vec<Cf32>) -> bool` | Reader: copies the frame written since the last take into the vector (which keeps its capacity) and returns `true`; `false` when there is none |
| `clear(&self)` | Forgets the frame, the request and the interval (a new run) |

The cost on the sample path is one relaxed load per block without a reader, and one copy of at most
8 KiB per 200 ms with one.

## Thread management

Task 060. `crates/swr-core/src/threads/` (`mod.rs` manager, `stop.rs` stop token, `os.rs` system
calls); model in [threading.md](../architecture/threading.md). Acquisition and DSP threads are created
only through `ThreadManager::spawn`.

| Item | Description |
|---|---|
| `ThreadSpec::new(name, role)` | Name (`swr-<context>[-<instance>]`; Linux shows the first 15 bytes), role, and the builders `stack_size(bytes)`, `core(index)` (affinity, none by default) and `restart(policy)` (`Never` by default) |
| `ThreadRole` | `Acquisition` (elevated), `Dsp`, `Storage`, `Service` (normal), `LowPriority` (lowered: spectrum tap, recorder, image workers); `priority()`, `as_str()` |
| `ThreadManager::spawn(spec, body)` | Starts a named thread that applies the role's priority and the core, then runs `body(&StopToken) -> Result<(), String>` under `catch_unwind`. Returns a `ThreadHandle` (`stop`, `join_timeout`, `info`). `SpawnError::ShuttingDown` after shutdown, `SpawnError::Os` if the system refuses the thread |
| `RestartPolicy::Limited { max_restarts, initial_backoff, max_backoff }` | After a panic or an `Err`, the body runs again after a wait that doubles from `initial_backoff` up to `max_backoff`; a stop request ends the wait. Without restarts left the thread ends `Failed` |
| `StopToken` | Per-thread stop request: `is_stopped()` (one atomic load, usable in any loop), `wait_timeout(d)` (not for the per-block path), `stop()` |
| `ThreadManager::events(capacity)` | `ThreadEvent { id, name, role, kind }` on an event bus: `Started { priority, affinity }`, `PriorityDenied` (once per role and manager: the composition root logs it once as `Warning`), `Panicked`, `Failed`, `Restarting { attempt, backoff }`, `GaveUp`, `Finished`. `swr-core` itself does not log |
| `ThreadManager::threads()`, `reap()` | Registry for diagnostics: `ThreadInfo { id, name, role, state (Running, Restarting, Finished, Failed), priority, affinity (NotRequested, Applied, Denied(reason)), restarts, last_failure, started }`; `reap` joins and forgets ended threads |
| `ThreadManager::shutdown(timeout)` | Refuses new threads, stops every token, waits up to `timeout` in all; joins the threads that ended and returns `ShutdownReport { stopped, stragglers }`; stragglers are detached and named |

Priority and affinity per system (`os.rs`, the only `unsafe` of `swr-core` outside tests, one call per
block with its `SAFETY` comment):

| Level | Linux | Windows | Other systems |
|---|---|---|---|
| Elevated | nice −10 for the thread (`setpriority(PRIO_PROCESS, tid, −10)`); needs `CAP_SYS_NICE` or an `RLIMIT_NICE` of at least 30, so an unprivileged service is normally **denied** and runs at nice 0 | `SetThreadPriority(THREAD_PRIORITY_HIGHEST)`: allowed without privileges | Denied (not supported) |
| Normal | Nothing requested | Nothing requested | — |
| Lowered | nice +10 (always allowed) | `THREAD_PRIORITY_BELOW_NORMAL` | Denied (not supported) |
| Core | `sched_setaffinity` of the thread | `SetThreadAffinityMask` | Denied (not supported) |

No real-time scheduling class (`SCHED_FIFO`) is requested: it needs privileges the service does not
have ([security baseline](../security/baseline.md), OPS-1). An operator who wants the elevation on
Linux grants `LimitNICE=-10` or `AmbientCapabilities=CAP_SYS_NICE` in the service unit
([hardening](../security/hardening.md#thread-priority)); nothing else changes. The composition root
logs the denial once per role with that advice (`app/thread_log.rs`; the once-per-role rule is tested in
`threads/tests.rs`). `permissions::create_data_dirs` is the one way to create a directory of the data
tree (`0750` on Unix whatever the umask; an existing directory is not changed). No profile
pins a thread yet: a profile parameter for the acquisition core is added after the Phase 13
measurement ([threading.md](../architecture/threading.md#priorities)).

## Platform and performance profile

Task 153. `crates/swr-core/src/platform/`; requirements, catalog values and selection table in
[platforms.md](../requirements/platforms.md#performance-profiles).

| Item | Description |
|---|---|
| `PlatformSources`, `SystemSources`, `OsFamily`, `OsCounts` | What detection reads, behind a trait: family, architecture, bounded file reads (1 MiB), canonical paths, the SIMD probe and operating system counts. `SystemSources` is the running system; tests give recorded samples (`tests/data/platform/`) and a fixed SIMD answer |
| `PlatformDescription` | `detect(data_dir)` / `from_sources(info, sources, data_dir)`: the `PlatformInfo`, family, `Board`, logical and physical cores, installed memory, `SimdFeatures`, `StorageClass` of the data directory. Every unreadable value is `None`/`Unknown`; detection never fails. `from_identification` plus `with_*` build a description from known values |
| `Board` | `raspberry_pi_3`, `raspberry_pi_4`, `raspberry_pi_5`, `other`, `unknown`, from the device tree `model` and the board entries of `compatible` |
| `SimdFeatures` | NEON, SSE4.2, AVX2, AVX-512F detected at run time (`probe()`), `names()` in a fixed order |
| `StorageClass` | `sd_card`, `usb`, `ssd`, `hdd`, `unknown`, from `/proc/self/mountinfo` and the bus of the block device |
| `ProfileId`, `SelectionReason` | The five profiles; why one was selected (`board`, `operating_system`, `unknown_arm64_board`, `unsupported_platform`); `is_fallback()` for the last two |
| `Parameter`, `ParameterKind`, `LimitError` | The 27 sizing parameters: `key()` (the configuration and API key), kind (number or flag), `unit()`, hard `minimum()`/`maximum()`, `power_of_two()`, `check(value)` |
| `ProfileOverrides` | Validated overrides (`set` refuses a value outside the hard limits), ordered by parameter |
| `PerformanceProfile` | `select(&description)`, `catalog(id, reason, logical_cores)`, `with_overrides`; `value`, `profile_value`, `count`, `flag`, `duration`, `is_overridden`, `is_estimate` (true for every value until Phase 13). Immutable after startup |
| `Platform` | Description plus selected profile with the overrides applied: `Platform::detect(data_dir, overrides)`, called once by the composition root and shared with the consumers |

Rules: detection reads only local files and operating system calls (no external command, no network);
an unknown ARM64 board gets the Raspberry Pi 3 values, never those of a larger board; consumers read
their sizing from the profile and keep no constant of their own.

### Degradation levels

| Item | Description |
|---|---|
| `Priority` | The six priorities of the specification, preserved longest first: `acquisition`, `reception_buffers`, `processing`, `storage`, `operational_information`, `secondary_visuals` |
| `DegradationLevel`, `Treatment` | `normal`, `elevated`, `high`, `critical`; `level.treatment(priority)` is `full`, `reduced` or `minimal` (table in [data-flow.md](../architecture/data-flow.md#level-contract)). Acquisition and buffers are always `full` |
| `DegradationThresholds` | Load percent from which each level applies, `from_profile` |
| `StorageLevel`, `StorageThresholdCrossed` | Task 033. The low-space notification published on an `EventBus<StorageThresholdCrossed>` when the used space of a volume crosses a threshold: mount point, level before and after, used percentage, available bytes; `worsened()` tells a rise from a recovery |
| `LoadSignal` | CPU utilization, memory in use (task 032) and processing queue fill, in percent; the load is the highest known input |
| `DegradationController`, `DegradationState`, `HYSTERESIS_PERCENT` | The controller turns signals into the level (rises at once, falls 5 points below the threshold) and stores it in the shared `DegradationState`, which consumers read with one atomic load |
| `LoadInput` | Task 059. A load input measured outside the controller's owner, shared by cloning: `set(Option<u8>)` (capped at 100) and `get()`, one atomic operation each. The device manager writes the fill of its processing queues into it and the monitor reads it into `processing_queue_fill_percent` |
| `DegradationChanged` | Task 059. `from`, `to` and the `LoadSignal` that caused a change of the level, published by the controller's owner (the monitor) |

The controller is owned by the monitor (task 031), which feeds it CPU, memory and the processing load at
every sample ([swr-monitor.md](swr-monitor.md#load-signal)); the backpressure policy of the reception path
is in [data-flow.md](../architecture/data-flow.md#consumer-classes).

## Planned

Further shared types and the metrics registry, per [modules.md](../architecture/modules.md). Not
implemented yet.

## Error model decisions

- Code uniqueness is checked by `crates/app/tests/error_codes.rs`, which collects the `ERROR_CODES`
  of every module crate; a new crate must be added to that test.
- `Error::new` asserts the code format in debug builds.
- `ServiceError` stays a separate minimal type for service start failures; it may be converted to
  `Error` when a service task needs it.

## Tests

Unit tests check the name, that the version equals the package version, the error model, the shutdown signal, the CIDR parsing and matching, the event bus (events reach every subscriber in order; a full queue loses its oldest event and reports the loss; a subscriber that never reads neither blocks 100 000 publications nor grows past its capacity; a slow subscriber does not change what another receives; dropped subscriptions are removed; closing drains then ends; blocking and asynchronous receivers are woken from other threads; four publishing threads keep the queue bounded) and the platform identification rules (`cargo test -p swr-core`). The values `PlatformInfo::detect()` returns depend on the host and are only checked for consistency.

Task 058 adds (`src/queue/tests.rs`): a zero capacity refused; the capacity never exceeded for
every policy and capacity; each policy (kept and dropped items, gap on the right item, counters);
`Reject` handing the item back and a retry still reporting the gap; pool blocks dropped by a queue
returning to the pool; close draining then `Closed`, from either end; timeout; a parked consumer
woken by a push and by a close; a consumer moved to another thread; fan-out isolation of a slow
consumer and skipping of a dropped one; fill percent; and two stress tests on two to four threads
(200 000 items per policy, 100 000 items to three outputs with a slow one) checking that every item is
delivered once and in order or counted exactly once. Task 056 adds: dropping the receiver releases the
queued items at once; a monitor reads the counters after both ends are gone; `IqBlock` tags and holders. `tests/queue_allocation.rs`: no allocation on
push and pop with each policy, on fan-out, nor in a blocking pop woken from another thread (both
threads counted).

Task 228 adds (`src/snapshot.rs`): `offer` without a request copies nothing; a request copies at most the
capacity once; the interval is respected and `clear` lifts it; `offer` returns at once, without copying
and keeping the request, while a reader holds the frame. `tests/snapshot_allocation.rs`: no allocation in
`offer` without a request, with one, within the interval and against a held lock.

Task 060 adds (`src/threads/`): each role's priority level and the thread name; a denied priority
recorded, reported once per role and not fatal (mocked system); affinity requested only when set, and
a refusal recorded; a panicking worker ending `Failed` while an acquisition thread keeps running; a
limited restart policy with doubling, capped backoff then `GaveUp`; a restart that succeeds; a stop
ending a long backoff; shutdown stopping cooperative threads within the bound and naming a stuck
one; the registry and `reap`; the real system calls (lowering always applied on Linux and Windows,
core 0 accepted, an absurd core refused, elevation applied or denied with a reason); the stop token.

Task 153 adds: parsers of `/proc/cpuinfo`, `/proc/meminfo`, `mountinfo` (escapes, longest mount point by
component) and device tree texts; board identification for every family and the SoC-only case; the
catalog (every value inside its hard limits for 1 to 256 cores, smaller boards never larger, ordered
thresholds), limits and overrides; the degradation table (monotonic, acquisition and buffers always
full), thresholds and hysteresis. `tests/platform_detection.rs` runs detection and selection on the
recorded samples of `tests/data/platform/` (Raspberry Pi 3, 4 and 5, an unprofiled ARM64 board, two
`x86_64` machines, a restricted Pi 4, an ARM64 system with no readable source, garbled sources) with
the SIMD answer of each sample, plus Windows and unsupported systems. `tests/hw_platform.rs` is the
level 2 test (`hw_`, run on the machine itself, see its header); it prints the description and a
capture in the sample format, and its runs are recorded in
[platform-detection.md](../hardware/platform-detection.md).

Task 057 adds: unit tests of the pool (unusable sizes refused, acquire/release cycles, exhaustion
returns an error and is counted, pools larger than one bitmap word, samples and metadata seen by
every consumer, a shared block returns exactly once after its last holder, a re-lent block starts
empty, lengths beyond capacity refused, sizing from the profile); `tests/iq_pool_concurrency.rs`
(four producers and three consumers exchange 80 000 blocks through a 16-block pool: no block is
overwritten while shared, none is lost, every exhaustion is counted; eight threads acquiring
concurrently never get the same block); `tests/iq_pool_allocation.rs` (a counting global allocator,
per thread, shows zero allocations over 10 000 steady-state cycles and over 1 000 refused
acquisitions, and that it does see the allocations of pool creation). The counting allocator is the
only `unsafe` code of the crate: test-only, forwarding to the system allocator, with its
`// SAFETY:` comment.
