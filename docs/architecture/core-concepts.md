# Architecture — `swr-core` concepts

Concepts that `swr-core` (layer 0) defines for every module. Conceptual level: responsibilities and
data, not signatures. The implementation is documented in `docs/modules/swr-core.md` by the tasks
that build it (011, 014, 016, 025, 036, 153). Placement rationale:
[ADR-013](decisions/ADR-013-runtime-agnostic-core.md).

`swr-core` knows no HTTP, no SQLite, no driver and no asynchronous runtime.

## Error model

Every error that leaves a module converts into one common error, with:

| Field | Content |
|---|---|
| Code | Stable machine-readable text `<module>.<snake_case_name>` (for example `config.invalid_value`); never reused for another meaning |
| Class | One of the classes below; the only thing the API maps to a status |
| Safe message | English text that can be shown to the operator: no paths, internal identifiers or secrets |
| Detail | Internal detail and cause chain, for the log only |
| Module | Module of origin |
| Fields | Optional list of `{field, code, message}` for input validation |

Classes: `invalid_input`, `not_found`, `conflict`, `not_permitted`, `not_authenticated`,
`not_implemented`, `unsupported`, `temporarily_unavailable`, `resource_limit_exceeded`,
`internal`. Each module has its own error type, converted into the common error at its public
boundary. A redaction wrapper for sensitive values guarantees they never reach a message, a detail
or a debug representation. Mapping to HTTP: [api-conventions.md](api-conventions.md#errors).

## Standard states

The eight states of [../frontend/navigation.md](../frontend/navigation.md#standard-states):
`Available`, `Running`, `Stopped`, `Initializing`, `Warning`, `Error`, `Not Implemented`,
`Unsupported`. A **state report** carries: component identifier, state, reason (code and safe
message, mandatory for `Warning` and `Error`), and the time of the last change.

Component identifiers are namespaced text: `module:<crate-without-swr>` (for example
`module:config`), `device:<device-id>`, `pipeline:<pipeline-id>`, `service:<name>`. A component
changes state only through its owner; every change is published on the event bus.

## Event bus

- Typed topics, each with a fixed per-subscriber queue capacity. A topic is an `EventBus<T>` of one
  event type; the bus of the Web API channels carries `ChannelEvent` (task 025, implemented:
  [../modules/swr-core.md](../modules/swr-core.md#event-bus)); a module with a topic of its own adds
  its bus and documents it in its module document.
- Publishing never blocks and never waits for a subscriber; it is allowed from any context except
  the acquisition context's per-block path.
- When a subscriber's queue is full, its **oldest** event is dropped and a per-subscriber drop
  counter is incremented; the subscriber learns how many it lost on its next receive.
- Subscribers receive from a dedicated thread (blocking or polling) or from a Tokio task
  (asynchronous) — same bus.
- Initial topics: state changes, configuration changed (section name), device attached/detached,
  product completed, log alert, spectrum frame. A module adds topics for its own events and
  documents them in its module document.

The event bus carries notifications, not samples and not commands.

## Metrics registry

Named counters and gauges (`<module>.<metric>`, for example `device.sample_loss`), each updated
with atomic operations (no lock, no allocation after registration). Owners register at startup and
update in place; `swr-monitor` reads snapshots at its own interval. The required metrics of
[data-flow.md](data-flow.md#required-metrics) are registered here.

## Sample path primitives

- **Sample block:** fixed-capacity buffer of complex samples of one format, with metadata:
  sequence number, sample count, format, sample rate, center frequency, monotonic timestamp and
  wall-clock timestamp of the first sample, and a gap flag (samples lost before this block).
  Acquisition fills blocks in the driver's native format (`cu8`, `cs16`); the signal segment
  converts them into the working format `cf32` (`swr-dsp`).
- **Block pool:** pre-allocated blocks of one size, created at stream start from profile values;
  blocks return automatically when released. An empty pool is a counted `Buffer Overrun`.
  Implementation: [../modules/swr-core.md](../modules/swr-core.md#sample-blocks-and-block-pool).
- **Bounded queues:** single-producer queue for acquisition (non-blocking push, counted drop);
  blocking queue for backpressure between segments; lossy broadcast for taps. All with fixed
  capacity.

## Product descriptor

Neutral description of a completed product handed from decoding to storage and indexing: product
kind, source (satellite, channel, protocol), times, size, temporary location, completeness and
metadata pairs. It lets `swr-pipeline`, plugins, `swr-storage` and `swr-image` exchange products
without referencing each other.

## Platform and profile identification

- **Platform description** (read-only, detected once at startup): operating system name and
  version, architecture, hardware model, logical and physical cores, total memory, SIMD features,
  storage class of the data directory. A value that cannot be determined is absent, never guessed.
- **Performance profile:** identifier (`raspberry_pi_3`, `raspberry_pi_4`, `raspberry_pi_5`,
  `linux_computer`, `windows_computer`; the fallback uses the `raspberry_pi_3` values and is flagged)
  and the values listed in [threading.md](threading.md#profile-parameters), catalog in
  [../requirements/platforms.md](../requirements/platforms.md#profile-catalog). Overrides come from the
  configuration and are applied by the composition root.
- **Degradation level:** the current level of the [degradation order](data-flow.md#controlled-degradation),
  readable by any module; consumers apply it in their own tasks.

## Service lifecycle

A long-running service is started with a shutdown signal it observes, reports its state through a
state report, and signals when it has stopped. The composition root starts services in dependency
order and stops them in reverse ([threading.md](threading.md#shutdown-order), task 014).
