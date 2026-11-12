# swr-pipeline

Pipeline Engine (`crates/swr-pipeline`), layer 3 ([modules.md](../architecture/modules.md)). Model and
rules: [pipelines.md](../architecture/pipelines.md); decision:
[ADR-017](../architecture/decisions/ADR-017-pipeline-topology-and-contract-placement.md). Requirement:
Pipeline Engine in [plugins-satellites.md](../requirements/plugins-satellites.md).

## Purpose and state

State `Not Implemented`: the crate holds the pipeline graph model and the definition validator (task 067),
stage management with the engine catalog (task 069) and execution control (task 070): a built instance runs
on worker threads under its supervisor. No pipeline is created by the application yet: the satellite
integration (task 168) and the management interface (task 074) create them; states (071), error handling
(072) and metrics (073) are added by their tasks ([owner table](../architecture/pipelines.md#crate-placement)).

## Layer and allowed dependencies

Layer 3. `swr-core`, `swr-dsp` (the catalog adapters) and `swr-plugin` only, plus `async-channel` (the
answer of a command, runtime-agnostic, [dependencies.md](../development/dependencies.md)); enforced by the manifest
and `crates/app/tests/dependency_direction.rs`. It holds no protocol name, constant or satellite fact:
`tests/protocol_independence.rs` fails when a source file names a protocol or a satellite family. Never
depends on `swr-storage`, `swr-image`, `swr-monitor` or `swr-api`.

## Contract

| Item | Meaning |
|---|---|
| `validate(&PipelineDescriptor) -> Result<PipelineGraph, DefinitionError>` | Checks a definition declared with the types of [swr-plugin](swr-plugin.md). Never panics; reports every issue found, not the first |
| `PipelineGraph` | `id()`, `name()`, `version()`, `stages()` in execution order, `links()` in chain order (source link first), `source_link()`, `sink_link()` (when the chain ends at the sink), `stage(id)`, `capacities(&profile)` (each link's capacity on this machine) |
| `Stage`, `Port` | Checked identifiers (`id`, `kind`, port `name`) and port `kind` (`DataKind`) |
| `Link`, `Node` | A resolved link: `from`, `to` (`Source`, `Sink`, or `Stage { stage, port }` with indexes valid in the graph), `kind`, `capacity` (`LinkCapacity`) |
| `Identifier` | 1 to 64 bytes of `a-z`, `0-9`, `-`, `_`, `.`, starting with a letter or digit; `parse`, `as_str` |
| `DefinitionError` | `issues()` (at least one), `code()` (`pipeline.invalid_definition`, or `pipeline.unsupported_definition` when every issue is `Unsupported`), `class()`; converts into `swr_core::Error` with one field per issue (`field` = location, `code`, safe message) |
| `Issue` | One problem: `code()`, `class()`, `location()` (`pipeline`, `stages.<id>`, `stages.<id>.<port>`, `links[<index>]`), safe `Display` |
| `MAX_STAGES` (64), `MAX_LINKS` (128), `MAX_NAME_CHARS` (128) | Limits of a definition |

## Validation rules

| Check | Issue (code `pipeline.*`) | Class |
|---|---|---|
| Contract version is `swr_plugin::CONTRACT_VERSION` (1); otherwise nothing else is checked | `unsupported_contract` | `unsupported` |
| At most 64 stages and 128 links; otherwise nothing else is checked | `too_large` | `invalid_input` |
| Pipeline identifier, stage identifiers, stage kinds, port names are identifiers | `invalid_identifier` | `invalid_input` |
| Name: 1 to 128 characters, not blank, no control character | `invalid_name` | `invalid_input` |
| At least one stage | `no_stages` | `invalid_input` |
| Stage identifiers unique; port names unique within a stage | `duplicate_stage`, `duplicate_port` | `invalid_input` |
| A link starts at the source or an output, ends at the sink or an input | `invalid_endpoint`, `unknown_stage`, `unknown_port` | `invalid_input` |
| Kinds equal at both ends (the source gives `iq`, the sink takes `products`) | `kind_mismatch` | `invalid_input` |
| Format attributes (sample format, unit size) equal when both ends declare them (task 068); one side only is checked at run time | `attribute_mismatch` | `invalid_input` |
| Capacity present; a fixed capacity from 1 to 1 024 | `missing_capacity`, `invalid_capacity` | `invalid_input` |
| Every input fed by exactly one link; every output feeds at least one | `input_linked_twice`, `unconnected_input`, `unconnected_output` | `invalid_input` |
| A link starts at the source | `no_source` | `invalid_input` |
| No cycle (the issue names a stage on it); every stage reachable from the source | `cycle`, `unreachable_stage` | `invalid_input` |
| Contract version 1: one link from the source, at most one to the sink, each stage with at most one input and one output, no output feeding two links. Checked only when nothing is invalid | `non_linear` (`SourceFanOut`, `OutputFanOut`, `MultipleInputs`, `MultipleOutputs`, `MultipleSinks`) | `unsupported` |

A link whose ends exist counts for the topology even when its kind or capacity is wrong, so one mistake is
reported once. A link to a stage that is declared but invalid is not reported again as unknown.

The accepted graph is ordered from the source: stages in chain order whatever the declaration order,
links in chain order, node indexes remapped to that order.

## Stage management

Task 069. `src/build.rs`.

| Item | Meaning |
|---|---|
| `StageRegistry` | `new`, `with_catalog` (the engine catalog), `register(factory)` (`RegistryError`: `Duplicate`, or `Invalid` kind or descriptors), `factory(kind)`, `kinds()` |
| `build(&BuildRequest, &registry)` | `BuildRequest { graph, values, profile, source_rate }`: values already resolved by the caller (the builder never reads the configuration). Returns an `Instance` or a `BuildFailure` naming the stage |
| `BuildFailure` | `NotImplemented` (no factory: never replaced by a pass-through; class `not_implemented`), `Unsupported` (a requirement above the profile), `UnknownStage` (values for a stage not in the graph), `Parameters` (every issue), `Contract` (incompatible stage contract), `Ports` (the built stage's ports or kind differ from the definition), `Factory` (the factory failed) |
| `Instance` | Stages in execution order (`stages_mut`, `len`), `control()`, `set_running(bool)`, `apply_pending()` (applies the queued changes at a batch boundary, returns `Applied { applied, refused }`), `inventory()` (`StageView`: id, kind, name, version, contract, parameters with descriptor and current value) |
| `ParameterControl` | `request(stage, key, value)` from any thread: checks the stage, the key and the value, refuses a parameter that is not live while running (`RestartRequired`), queues it (bounded, `CHANGE_QUEUE` 16; full is `Busy`). Codes `pipeline.unknown_stage`, `pipeline.restart_required`, `pipeline.changes_busy` and the parameter codes |

Order of a build: values for unknown stages refused; for each stage in order, the factory, the requirements
and the parameters (no stage is touched before every check passed); then each stage is built in order, its
contract version, kind and ports checked against the definition, and the next stage's input rate is the
previous one's output rate. On any failure the stages already built are dropped before the error returns:
no partial instance is observable. An output the definition does not link (the chain ends at that stage)
is not used. Run-time changes go through the bounded queue and are applied by the executor between batches:
nothing on the data path takes a lock.

### Engine catalog

`src/catalog.rs`, registered by `StageRegistry::with_catalog`. Adapters of the `swr-dsp` blocks of Phase 6,
without signal processing of their own; all buffers sized from `blockSizeSamples` at build.

| Kind | Block | Ports | Parameters |
|---|---|---|---|
| `engine.convert` | `cu8_to_cf32`, `cs16_to_cf32`, copy (task 057) | `iq` → `complex` | none |
| `engine.dc_block` | `DcBlocker` (task 163) | `complex` → `complex` | `time_constant_s` 1e-4 to 60 s, default 0.05 |
| `engine.frequency_shift` | `Mixer` (task 061) | `complex` → `complex` | `shift_hz` ±5e8 Hz (within half the rate), default 0, live |
| `engine.lowpass` | `lowpass` design + `Fir` (task 062) | `complex` → `complex` | `passband_hz` (default 400 kHz), `transition_hz` (default 100 kHz), `attenuation_db` 21 to 150 (default 60) |
| `engine.resample` | `RationalResampler` (task 063) | `complex` → `complex` | `interpolation`, `decimation` 1 to 256 (default 1), `attenuation_db` (default 60); output rate × L/M |

A discontinuity resets the filter and resampler history and is passed to the DC blocker; the stage then
marks its next output. A unit the block cannot take (too long, wrong kind) is a data error.

## Execution control

Task 070. `src/run/` (`placement.rs`, `link.rs`, `unit.rs`, `supervisor.rs`, `registry.rs`); thread model in
[threading.md](../architecture/threading.md), flow rules in [data-flow.md](../architecture/data-flow.md#rules).

| Item | Meaning |
|---|---|
| `PlacementPolicy { placement, max_units }`, `Placement` | How consecutive stages are grouped into execution units, one worker thread each: `Merged` (one unit), `SignalDecode` (the decode unit starts at the first stage whose input is decoded data: soft symbols, bits, frames, packets, products), `PerStage` (one unit per stage: diagnostics and tests). `from_profile`: `Merged` when `mergePipelineSegments`, `SignalDecode` otherwise; `max_units` = `dspWorkerCount` (beyond it the last unit takes the remaining stages). `units(&graph)` gives the stage ranges |
| `ExecutionPlan::new(&graph, &profile, policy)` | The units (`UnitPlan { thread, stages, link_capacity }`), the stage identifiers, `has_sink`, `sink_capacity` (the link to the sink: the size of the sink's own queue). Thread names `swr-sig-<pipeline>`, `swr-dec-<pipeline>`, `swr-u<n>-<pipeline>` for `PerStage` |
| `ProductSink` | `deliver(unit)`: the exit of the products, injected by the composition root, called on the last unit's thread; it may wait for room in its own bounded queue (backpressure), never for disk or network I/O |
| `SourceOpener`, `PipelineIo { source, sink, observer }` | The source: a fresh processing subscription at each start (`Receiver<IqBlock>`); the sink (required when the chain ends at it); the receiver of run events |
| `Pipeline::spawn(instance, plan, io, &threads)` | Puts the instance under its supervisor thread (`swr-plc-<pipeline>`, role `Service`); nothing runs until `Start`. `SetupError`: `MissingSink`, `PlanMismatch`, `Thread`. `controller()`, `shutdown(deadline)` (stop, then end the supervisor); dropping it stops the run with a 1 s deadline |
| `Controller` | Cloneable, any thread: `submit(command, timeout) -> Ticket` (never blocks; `Busy` beyond `COMMAND_QUEUE` = 4 waiting commands), `execute(command, timeout).await` (Tokio or any executor), `execute_blocking`, `status() -> RunStatus`, `parameters()` (the `ParameterControl` of task 069) |
| `Command` | `Start`, `Stop { deadline }`, `Restart { deadline }` (default deadline `DEFAULT_STOP_DEADLINE`, 5 s) |
| `CommandOutcome` | `Started`, `AlreadyRunning`, `Stopped(StopReport)`, `AlreadyStopped`, `Restarted(Option<StopReport>)`: repeating a command in the state it produces is a success |
| `CommandError` | `Busy`, `TimedOut`, `StillStopping`, `Source` (class `temporarily_unavailable`); `Closed` (`conflict`); `Thread`, `StagesLost` (`internal`); `code()`, `class()` |
| `StopReport` | `graceful`, `duration`, `discarded` (units dropped inside the pipeline by a forced stop or behind a failed stage), `left_in_source` (blocks still in the processing queue when the intake stopped; back to the pool), `stragglers` (units still inside a stage call at the deadline), `refused_changes`, `fault` (`Fault { stage, error }`) |
| `RunStatus` | `running`, `placement`, `units` (`UnitView { thread, stages }`), `source` and `links` (`QueueStats` of the current run), `last` (the last `StopReport`) |
| `RunObserver`, `RunEvent` | Hook of task 071, called on the supervisor thread: `Started`, `Stopped(report)` (on command), `Ended(report)` (the source closed and the run drained, or a stage failed) |
| `Pipelines` | The application's pipelines by source device, one active pipeline per source: `new(threads, SourceFactory)`, `create(device, instance, plan, sink, observer)` (`SourceInUse`), `controller(device)`, `devices()`, `remove(device, deadline)`, `shutdown_all(deadline)` (every stop submitted at once) |

### Placement per profile

| Profile | `mergePipelineSegments` | `dspWorkerCount` | Units of a pipeline |
|---|---|---|---|
| Raspberry Pi 3 | `true` | 1 | One (`Merged`) |
| Raspberry Pi 4 | `false` | 2 | Signal and decode (`SignalDecode`) |
| Raspberry Pi 5 | `false` | 3 | Signal and decode |
| Linux and Windows computers | `false` | *L*/2, 1–8 | Signal and decode; one when *L*/2 is 1 |

A chain without decoded data (only IQ, complex or real samples) has one unit under `SignalDecode`. Every
unit runs at the `Dsp` role (normal priority), below acquisition; no core is pinned (no profile asks for
affinity, [threading.md](../architecture/threading.md#priorities)). Stage code is identical in every
placement: the same input gives the same output under each policy (tested).

### Runner

- **Units.** Inside a unit the stages call each other directly, depth first: each output unit of a stage is
  passed to the next stage and then given back to the stage's output as a spare. Between units, a link.
- **Batch.** One block of the processing queue (`blockSizeSamples`, from the profile) is the batch of the
  first unit; one unit of the link is the batch of the others. At each batch boundary a unit applies the
  parameter changes of its stages (one change queue per stage, `CHANGE_QUEUE` 16) and takes back the spares
  the next unit returned. No allocation, no log, no contended lock per batch (measured, below).
- **Links** are the bounded queues of task 058 with the capacity the graph gives on this machine. The
  producer calls `Sender::wait_room` before each push: a full link parks it until the consumer takes a
  unit (no busy-waiting, no sleeping loop); nothing is ever dropped or rejected on a link. A second bounded
  queue carries consumed units back upstream, where they become spares of the producing stage, so the steady
  state allocates nothing; the last output of a unit keeps room for the link's capacity plus two.
- **Backpressure** therefore runs from the slowest stage up to the first unit, which then stops taking from
  the processing queue; that queue fills and its producer (acquisition) drops and counts (`DropNewest`,
  task 059). Nothing above the processing queue is ever held.
- **Feeding.** The first unit waits on the processing queue (a parked thread, woken by the acquisition's
  push). No data is not an error: units wait. Waits end at least every 20 ms so that a stop request is seen;
  that bounds how late an idle unit notices a stop, it is not polling of the data. A gap of the processing
  queue (`Received::lost`) cannot be marked in the shared block, so the engine marks the next unit the first
  stage writes as a discontinuity.
- **Stage outcomes.** `OutputFull`: the output is drained and the stage is called again with the same
  input; 1 024 times in a row without progress is the engine fault `pipeline.output_stalled`. `DataError`
  is counted by the stage and processing goes on. `Fatal` ends the run: the unit stops, its links close
  (upstream units see the closed link and stop, downstream units drain and flush), the fault is in the
  report (the recovery policy is task 072's). A panic is caught by the `ThreadManager`; its stages are lost
  and the next start answers `StagesLost` (task 072 adds isolation and recovery).

### Commands

One supervisor thread per pipeline owns the instance while it does not run and executes the commands of a
bounded queue one at a time, so commands never interleave.

| Command | Steps |
|---|---|
| Start | Refuses `StillStopping` while a unit of the last run is still inside a stage call, `StagesLost` when a previous run lost its stages. Opens the source (`Source` on failure: device not connected, subscriber limit), resets every stage (a new run starts like a new instance), creates the links and one thread per unit, marks the parameters running (restart-only changes refused) |
| Stop | Stops the intake: the first unit drops the subscription (what is still queued returns to the pool and is counted in `left_in_source`), flushes its stages and closes its link; each next unit drains its link, flushes and closes, in data-flow order. Graceful when every unit ended within the deadline minus a reserve (a quarter of it, at most 250 ms); otherwise the stop is forced: every unit stops at its next batch boundary or wait, and units held or left in links are discarded and counted. The command returns by the deadline in any case; a unit still inside a stage call is reported as a straggler and its stages come back when it ends |
| Restart | Stop with the deadline, then Start with the same instance: same definition, same parameters (including live changes applied while running), stage state reset |

Timeouts: a command still queued when its timeout ends is answered `TimedOut` without being executed, and a
stop's deadline is cut to what is left of the timeout, so the answer comes within the timeout once the
command before it ended. `Ticket::outcome().await` never blocks a runtime thread; `Ticket::wait()` blocks a
dedicated thread. The supervisor checks every 50 ms whether a run ended by itself (end of the source or a
stage failure) and reports it as `Ended`.

### Composition root

`crates/app/src/pipelines.rs`: `registry(&connections, &profile, threads)` binds each pipeline's source to a
`processing` subscription named `pipeline` of its device (`processingQueueCapacity`, stream started when
needed); `PipelineService` stops every pipeline in the shutdown sequence with `DEFAULT_STOP_DEADLINE`, after
the acquisition stopped ([threading.md](../architecture/threading.md#shutdown-order)), and logs each report
(`Pipeline` category). The registry is created at startup; pipelines are created by tasks 168 and 074.

### Overhead baseline

`cargo bench -p swr-pipeline --bench execution` (release, Windows `x86_64`, Intel Core i7-7700, Rust 1.99.1,
2026-11-12): 200 000 blocks of 1 024 `cs16` samples through pass-through stages that share the block, fed as
fast as the pipeline takes them; the feeder writes every block, which dominates. Two runs:

| Case | ns per block |
|---|---|
| Baseline: the feeder and a bare consumer thread | 2 689–3 080 |
| 1 stage, `Merged` | 3 121–3 348 |
| 4 stages, `Merged` | 3 062–3 145 |
| 4 stages, `PerStage` (4 threads, 3 links) | 3 444–3 969 |

The engine's own cost per block is within the noise of the feeder for merged stages and below about 1 µs
for three links (parked threads woken per unit). At the largest profile rate (about 610 blocks per second)
that is under 0.1 % of a core. Not yet measured on ARM64 (Phase 13).

## Errors

`ERROR_CODES`: the two definition codes and the issue codes above, the build and parameter codes of task
069, and the execution codes of task 070 (`pipeline.output_stalled`, `pipeline.busy`, `pipeline.closed`,
`pipeline.command_timeout`, `pipeline.source_unavailable`, `pipeline.thread_unavailable`,
`pipeline.still_stopping`, `pipeline.stages_lost`, `pipeline.sink_missing`, `pipeline.plan_mismatch`,
`pipeline.source_in_use`), checked unique across the workspace by `crates/app/tests/error_codes.rs`.

## Tests

`cargo test -p swr-pipeline`. Unit tests: identifiers, descriptor, codes namespaced.
`tests/stage_management.rs`: a catalog chain built in one call with its inventory and every descriptor
valid; a failure at the third stage leaves no stage alive (live counter); missing factory
(`not_implemented`), requirement above the profile (`unsupported`), contract mismatch, port mismatch and a
duplicate registration refused; parameters validated before any build (wrong type, out of range, unknown
key, values for an unknown stage, a value the block refuses at the rate); run-time changes: restart-only
refused while running, wrong value and unknown stage refused, a live change applied only at the batch
boundary, the bounded queue, a change the stage refuses reported; every catalog stage passes the
conformance kit; the shift, DC and resampler stages give exactly what their block gives on synthetic input;
property test: random parameter sets are accepted or refused with a coded reason (500 cases). `tests/validator.rs`:
a valid chain in execution order, declaration order not mattering, a chain without the sink, capacities
resolved with a profile; port kind mismatch (stage to stage, source and sink); cycle (with and without a way
in, the latter also unreachable); duplicate stage and port; zero, too large and missing capacity; invalid
identifiers and name, an invalid stage not reported again as unknown; unknown stage and port, wrong
endpoints; unconnected ports, an input fed twice, no source; empty, too large and other contract versions;
non-linear shapes reported as `Unsupported` and not while the definition is invalid; conversion into
`swr_core::Error`. Property tests (2 000 cases each): random definitions never panic and an accepted one is a
chain whose link indexes and kinds are consistent; every generated valid chain (1 to 8 stages, with or
without the sink, any declaration order) is accepted in order. `tests/protocol_independence.rs`: no protocol
or satellite name in the sources.

Execution control (task 070), with a synthetic processing queue fed from a block pool and the test stages of
`swr-plugin` (`tests/support/mod.rs`). `tests/execution.rs`: every unit reaches the sink in order and the run
ends with its source; identical products under `Merged`, `SignalDecode` and `PerStage`; placement from the
profile and the unit limit; a gap of the processing queue arrives as a discontinuity; a slow stage holds the
upstream unit while the "acquisition" never waits (drops only in the processing queue, the link within its
capacity, nothing lost on it); stop during backpressure drains within the deadline (`left_in_source`
counted, every block back in the pool, no thread left); a forced stop returns by its deadline, counts what
it discards, and the next start waits for a straggler; restart keeps the parameters (a live change
included), resets the stages and gives the output of a new instance; idempotent commands, `TimedOut`, a
source that cannot be opened, `Closed` after shutdown; a fatal stage error ends the run with the fault and
the stages come back; setup refuses a missing sink, another plan and a second pipeline on a source; the
asynchronous interface (a minimal executor); the running flag of the parameters; property test (24 cases):
random commands, deadlines, feeding and stage delays under a random placement never deadlock, every
command answers in time, and no thread or block is left. `tests/execution_allocation.rs`: no allocation on
the worker threads between the 300th and the 1 300th block of a four-unit pipeline (counting global
allocator, enabled by the stages on their own threads). In `crates/app`: the registry binds a pipeline's
source to its device (refused while the device is not connected) and the shutdown service removes every
pipeline (`src/pipelines.rs`); in `tests/pipeline.rs`, a recorded IQ file played through the file source is
processed to the end and the pipeline stops cleanly, and a slow pipeline never holds the acquisition of a
simulated device (its processing queue drops and counts, the acquisition keeps publishing, the subscription
is released at the stop). Level 2 (real hardware, marked, never blocking CI): `tests/hw_pipeline.rs` in
`crates/app`, a sustained run fed by an Airspy Mini with the loss counters printed; passed on Windows
x86_64 (300 s at 3 MS/s, no loss, no drop of the processing queue, graceful stop;
[record](../hardware/airspy.md#real-hardware-tests)).
