# swr-pipeline

Pipeline Engine (`crates/swr-pipeline`), layer 3 ([modules.md](../architecture/modules.md)). Model and
rules: [pipelines.md](../architecture/pipelines.md); decision:
[ADR-017](../architecture/decisions/ADR-017-pipeline-topology-and-contract-placement.md). Requirement:
Pipeline Engine in [plugins-satellites.md](../requirements/plugins-satellites.md).

## Purpose and state

State `Not Implemented`: the crate holds the pipeline graph model and the definition validator (task 067),
stage management with the engine catalog (task 069), execution control (task 070): a built instance runs
on worker threads under its supervisor, the pipeline and stage states (task 071), error management:
failure classes, isolation and bounded recovery (task 072) and metrics per stage, link and pipeline (task
073). The application creates pipelines as instances (task 074); the first real one is the GOES HRIT
reception pipeline (task 168) ([owner table](../architecture/pipelines.md#crate-placement)).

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

**Pieces (task 239).** `engine.convert` writes an IQ block as units of 4 096 samples (longer when a
block would give more than 256 of them): it answers `OutputFull` after each one, the engine passes the
unit through the following stages and calls again with the same block. The buffers of every stage of
the execution unit then stay in the processor's cache (Raspberry Pi 4: about 15 ns per input sample less
than with 32 768-sample units). The block counts as one input unit; its discontinuity marker goes on the
first piece; every piece carries the time of the block. A stage that needs large units on a link gathers
them (the soft-symbols stage of [swr-plugin-goes-hrit](swr-plugin-goes-hrit.md#soft-symbol-units)).

A discontinuity resets the filter and resampler history and is passed to the DC blocker; the stage then
marks its next output. A unit the block cannot take (too long, wrong kind) is a data error.

## Execution control

Task 070. `src/run/` (`placement.rs`, `link.rs`, `unit.rs`, `supervisor.rs`, `registry.rs`); thread model in
[threading.md](../architecture/threading.md), flow rules in [data-flow.md](../architecture/data-flow.md#rules).

| Item | Meaning |
|---|---|
| `PlacementPolicy { placement, max_units }`, `Placement` | How consecutive stages are grouped into execution units, one worker thread each: `Merged` (one unit), `SignalDecode` (the decode unit starts at the first stage whose input is decoded data: soft symbols, bits, frames, packets, products), `PerStage` (one unit per stage: diagnostics and tests). `from_profile`: `Merged` when `mergePipelineSegments`, `SignalDecode` otherwise; `max_units` = `dspWorkerCount` (beyond it the last unit takes the remaining stages). `units(&graph)` gives the stage ranges |
| `ExecutionPlan::new(&graph, &profile, policy)` | The units (`UnitPlan { thread, stages, link_capacity }`), the stage identifiers, `has_sink`, `sink_capacity` (the link to the sink: the size of the sink's own queue). Thread names `swr-sig-<pipeline>`, `swr-dec-<pipeline>`, `swr-u<n>-<pipeline>` for `PerStage` |
| `ProductSink` | `deliver(unit) -> Result<(), Refused>`: the exit of the products, injected by the composition root, called on the last unit's thread; it may wait for room in its own bounded queue (backpressure), never for disk or network I/O. `Refused { unit }` hands the unit back when the sink cannot take it (task 072, [resource failure](#error-management)) |
| `SourceOpener`, `PipelineIo { source, sink, observer }` | The source: a fresh processing subscription at each start (`Receiver<IqBlock>`); the sink (required when the chain ends at it); the receiver of run events |
| `Pipeline::spawn(instance, plan, io, &threads)` | Puts the instance under its supervisor thread (`swr-plc-<pipeline>`, role `Service`); nothing runs until `Start`. `SetupError`: `MissingSink`, `PlanMismatch`, `Thread`. `controller()`, `shutdown(deadline)` (stop, then end the supervisor); dropping it stops the run with a 1 s deadline |
| `Controller` | Cloneable, any thread: `submit(command, timeout) -> Ticket` (never blocks; `Busy` beyond `COMMAND_QUEUE` = 4 waiting commands), `execute(command, timeout).await` (Tokio or any executor), `execute_blocking`, `status() -> RunStatus`, `parameters()` (the `ParameterControl` of task 069) |
| `Command` | `Start`, `Stop { deadline }`, `Restart { deadline }` (default deadline `DEFAULT_STOP_DEADLINE`, 5 s) |
| `CommandOutcome` | `Started`, `AlreadyRunning`, `Stopped(StopReport)`, `AlreadyStopped`, `Restarted(Option<StopReport>)`: repeating a command in the state it produces is a success |
| `CommandError` | `Busy`, `TimedOut`, `StillStopping`, `Source` (class `temporarily_unavailable`); `Closed` (`conflict`); `Thread`, `StagesLost` (`internal`); `code()`, `class()` |
| `StopReport` | `graceful`, `duration`, `discarded` (units dropped inside the pipeline by a forced stop or behind a failed stage), `left_in_source` (blocks still in the processing queue when the intake stopped; back to the pool), `stragglers` (units still inside a stage call at the deadline), `refused_changes`, `fault` (`Fault { stage, error }`) |
| `RunStatus` | `running`, `placement`, `units` (`UnitView { thread, stages }`), `source` and `links` (`QueueStats` of the current run), `last` (the last `StopReport`) |
| `RunObserver`, `RunEvent` | Hook of task 071, called on the supervisor thread: `Started`, `Stopped(report)` (on command), `Ended(report)` (the source closed and the run drained, or a stage failed) |
| `Pipelines` | The application's pipelines by source device, one active pipeline per source: `new(threads, SourceFactory)`, `create(device, instance, plan, sink, observer)` (`SourceInUse`), `controller(device)`, `devices()`, `remove(device, deadline)`, `shutdown_all(deadline)` (every stop submitted at once); metrics (task 073): `with_metrics(policy, load)`, `metrics()` (the bus of the snapshots), `snapshots()` |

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
  is counted by the stage and processing goes on. `Recoverable` resets the stage and processing goes on.
  `Fatal` ends the run: the unit stops, its links close (upstream units see the closed link and stop,
  downstream units drain and flush), the fault is in the report and the recovery policy applies. A panic in a
  stage is caught at the panic boundary and is a fatal failure of that stage; its stages are kept
  ([error management](#error-management)).

### Commands

One supervisor thread per pipeline owns the instance while it does not run and executes the commands of a
bounded queue one at a time, so commands never interleave.

| Command | Steps |
|---|---|
| Start | Refuses `StillStopping` while a unit of the last run is still inside a stage call, `StagesLost` when a previous run lost its stages. Opens the source (`Source` on failure: device not connected, subscriber limit), resets every stage (a new run starts like a new instance; a reset that panics is `StageFailed`), creates the links and one thread per unit, marks the parameters running (restart-only changes refused). An operator's start gives a fresh recovery budget and also cuts a recovery wait short |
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
(`Pipeline` category). The registry is created at startup; the instances of the configuration are added by `crates/app/src/instances.rs`
(task 074): `manager(...)` turns `pipelines.instances` into instances, `rate_probe` reads the sample rate from the
settings applied to the connected device, `persistence` writes changed values to
`pipelines.instances.<name>.parameters` through `ConfigManager::apply` (retried on a stale revision), and
`AutostartService` starts the instances marked `autostart` once their source is connected (up to two minutes), logging
the reason of a failure and leaving the instance in `Error`. The satellite pipelines of task 168 are instances too.
Since task 232 the same service follows the configuration: it subscribes to the `ConfigurationChanged` bus when it is
created (so no save is missed before it starts) and, on its thread `swr-pipeline-start`, checks the subscription every
250 ms; after a change of the `pipelines` section (or a lost event) it calls `instances::reconcile`, which hands the
saved list (`saved_specs` of the current snapshot) to `InstanceManager::reconcile`, logs what changed, and queues the
added instances marked `autostart` for the same start-when-ready wait as at startup. The thread also reconciles once
when it starts and ends with the shutdown signal. Nothing of this runs on the acquisition or the data path.

### Instances

Task 074. `InstanceManager` (`src/instances.rs`) owns the life of the configured instances; the API and the
autostart both go through it. It knows no JSON, no configuration file and no device: the composition root
injects the sample rate of a source (`RateProbe`) and the persistence of changed values (`ValuesSink`).

- **Definition.** An `InstanceSpec` (name, plugin, pipeline, source device identifier, satellite, parameter values,
  `autostart`) names a pipeline of a plugin of the `PluginRegistry` (task 164). `add` checks what a start would
  meet first: the plugin is usable, declares the pipeline, the definition validates (task 067), every stage and
  parameter exists and the value suits its descriptor (task 069). A definition that fails is kept in `Error`
  with `pipeline.instance_invalid` as `last_error`: the operator sees why and the application keeps running. A
  whole number for a real parameter becomes a real.
- **Start.** The instance is built when it starts, because the source rate is only known then
  (`pipeline.source_not_ready` when the source is not connected and configured), put under a supervisor of
  `Pipelines` and started. `Start` of a running instance is a success. A failure sets the instance to `Error`
  with the failure as `last_error` and never aborts anything; a start that works clears it.
- **Source connector (task 234).** When the source is not connected and configured at a start, the manager asks the
  **source connector** injected by the composition root (`with_source_connector`,
  `SourceConnector = Fn(&str) -> bool`) to open it, then reads the rate again; without a connector, or when it
  cannot, the start is `pipeline.source_not_ready` as before. `connect_source(name)` does the same for the
  autostart, which calls it at each poll while an instance waits for its source. The application connects a device
  that is listed and not connected, with its stored settings ([app.md](app.md#reception)); the manager still knows no
  device. A remote source that is `Reconnecting` (task 280) is not ready: the instance waits, and a running one keeps
  its acquisition subscription and continues after a discontinuity when the source answers again
  ([swr-device.md](swr-device.md#remote-sources)).
- **Hardware requirements (task 168).** Before anything is built, the rate of the source is compared with the
  plugin's `hardwareRequirements.min_sample_rate`: a slower source is refused with
  `pipeline.hardware_insufficient` (class `unsupported`, the message gives both rates) and the instance is
  `Unsupported`, not `Error`. Then the **source preparer** injected by the composition root
  (`with_source_preparer`, `SourcePreparer = Fn(&InstanceSpec, &PluginInfo) -> Result<(), InstanceError>`) runs:
  it checks the receiver and tunes it from the satellite profile ([app.md](app.md#reception)); its refusal is the
  failure of the start, and a refusal of class `unsupported` gives the `Unsupported` state the same way.
  Nothing is built, the source stays free, and a later start checks again.
- **Product sink (task 168).** A pipeline that ends at the product sink takes its sink from the **sink
  factory** injected by the composition root (`with_sinks`,
  `SinkFactory = Fn(&InstanceSpec) -> Result<Box<dyn ProductSink>, InstanceError>`), called at each build.
  Without a factory such a pipeline is refused (`pipeline.sink_missing`).
- **Source ownership.** One pipeline per source (`Pipelines::create`). A second instance on the same source is
  refused with `pipeline.source_in_use` naming the instance that holds it. The device itself is opened only by
  `swr-device`; the instance holds its processing subscription. While it runs, the device's gain, AGC and Bias-T may
  change through the SDR control of the API ([ADR-029](../architecture/decisions/ADR-029-live-gain-of-a-pipeline-owned-device.md), task 262); the instance is not
  told and not restarted (the samples keep their rate and format), and the change is recorded with its reception by the
  composition root. Frequency, sample rate and bandwidth stay as the source preparer set them.
- **Stop and restart.** `stop` stops the pipeline within `DEFAULT_STOP_DEADLINE` and removes it from `Pipelines`,
  which frees the source; the history of the run is kept and the state is `Stopped`. `restart` is a stop and a
  start, so a changed definition or a non-live parameter takes effect. Stopping a stopped instance is a
  success.
- **Parameters.** `set_parameters` checks every value against its descriptor before anything changes
  (`pipeline.unknown_stage`, `pipeline.unknown_parameter`, the value codes), refuses a parameter that is not
  live while the instance runs (`pipeline.restart_required`), hands live values to the stages
  (`ParameterControl`, applied at the next batch boundary), stores the values through the sink
  (`pipeline.parameters_not_saved` if that fails, the values being already applied) and publishes a change.
- **Stage parameters (task 207).** `stage_parameters(kind)` gives the descriptors of the stage factory of `kind`
  (`None` when none is registered) without an instance, so a form can be drawn before one is created; the API
  publishes them with each stage of a plugin's pipelines.
- **Views.** `InstanceView`: the definition in effect, the state with its reason and `since`, the state of each
  stage, the stages with their descriptors and current values (`InstanceStage`: `name`, `version` are `None` until
  the instance was built once; nothing is invented), the last error, the state history and `restart_needed`
  ([below](#applying-a-saved-list)). `changes()` publishes an
  `InstanceChange` after every command and `transitions()` is the bus of the pipelines' state transitions; the
  API publishes `pipelines.state` from both.
- **Operator intent (task 342).** The manager records nothing: the Web API records the operator's start, restart and stop, and
  the `pipelines` participant of the recovery restarts the running ones with `start` after an unexpected shutdown
  ([recovery](../operations/recovery.md#operating-state)); the autostart and the pass gate are not operator intent.

#### Applying a saved list

Task 232, [ADR-023](../architecture/decisions/ADR-023-simple-and-advanced-configuration.md): a saved
`pipelines.instances` takes effect without a restart. `src/instances/diff.rs` and `InstanceManager::reconcile`.

| Item | Meaning |
|---|---|
| `diff_instances(registered, saved) -> InstanceDiff` | Pure: `added`, `changed` (any field of the definition differs), `removed`, `unchanged`, by name, each sorted. A rename is a removal plus an addition: the name is the identity. `is_empty()` when nothing is added, changed or removed |
| `InstanceManager::reconcile(saved) -> Reconciliation` | The saved specs (coerced like `add`) against the registered ones, then: removals first (room for the additions), an idle instance unregistered; a changed idle instance registered again with the saved definition (fresh state: `Available`, or `Error` with `pipeline.instance_invalid`); an unchanged instance loses any pending change; an added instance registered (`pipeline.too_many_instances` beyond `MAX_INSTANCES`, reported in `refused`). Publishes one `InstanceChange` per instance touched. Starts nothing |
| `Reconciliation` | `diff`, `deferred` (changed or removed instances left as they are), `autostart` (added instances marked `autostart`: the caller starts them), `refused` |
| `InstanceView::restart_needed` | A saved definition (or a removal) waits for the instance to stop |

**An instance under a supervisor is never touched.** An instance with a controller (running, recovering, or whose
run ended by a failure) keeps its definition and its run; the saved definition is kept as pending and the instance is
`restart_needed`. The pending definition applies when the supervisor is removed: `stop` (and so `restart`), or a
`start` of an instance whose run is no longer running (the ended supervisor is removed first, so the start uses the
saved definition); a pending removal unregisters the instance at its stop. Saving the definition in effect again
clears the mark, and so does a stored parameter change that makes the definitions equal. The reconciliation only
takes the instance lock (no command, no wait for a supervisor), so acquisition and running pipelines never wait on
it. A save during a start's build is handled when the start registers its supervisor: a changed definition becomes
the pending one (the built one is in effect), and for a removed instance the new pipeline is removed at once and the
start answers `pipeline.unknown_instance`.

Tests: unit tests of the diff in `src/instances/diff.rs` (empty, added, removed, every field a change, a rename,
all cases sorted); `tests/instances.rs`: a saved list registers, replaces and removes idle instances, marks a
running one without stopping it (its source opened once), clears the mark when the definition in effect is saved
again, applies the saved definition on restart and unregisters a removed running instance at its stop, and
publishes a change per instance touched; a renamed running instance keeps its source until it stops (the new name
is refused with the owner named, then starts); a list beyond the limit reports what was not registered. In
`crates/app`, `tests/instances.rs`: with the simulated driver and the configuration manager, a saved instance is
registered without a restart and started on request, a save never stops the running reception (blocks keep
arriving) and marks it, its restart takes the saved value, and a saved instance with `autostart` starts on its own.

Errors added to `ERROR_CODES`: `pipeline.unknown_instance`, `pipeline.instance_invalid`,
`pipeline.instance_exists`, `pipeline.too_many_instances`, `pipeline.source_not_ready`,
`pipeline.parameters_not_saved`, and with task 168 `pipeline.hardware_insufficient`, `pipeline.satellite_invalid`
and `pipeline.tuning_failed` (the last two are raised by the source preparer of the composition root), and with
task 284 `pipeline.source_read_only` (raised by the same preparer for a source another client controls,
[app.md](app.md#reception)). `InstanceManager::revalidate_source(name)` (task 284) runs the source preparer again
for a running instance; a refusal stops it, leaves it in `Error` with the refusal and returns it (`None` when it
does not run, there is no preparer or it accepts). Tests: `tests/instances.rs` (invalid definitions kept in `Error`, start waiting
for the source, stop and restart, the source owner named, parameters checked first, applied live or at the next
start and stored, the buses, the autostart list; a source below the plugin's requirement refused as
`Unsupported` with nothing built; the source preparer called before the build with the instance and the
plugin, its refusal recorded; the parameters a stage accepts known before any instance exists).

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
that is under 0.1 % of a core. Not yet measured on ARM64 (Phase 13). Task 073 measured the same cases with the metrics
collection off and on ([collection overhead](#collection-overhead)).

## States

Task 071. `src/state.rs` (states, table, aggregation, the per-instance cell), `src/run/watch.rs` (warning
conditions), `src/run/unbuildable.rs`; the supervisor of task 070 derives and applies them. Model and
diagram: [pipelines.md](../architecture/pipelines.md#states).

| Item | Meaning |
|---|---|
| `State` | `Available`, `Initializing`, `Running`, `Warning(Reason)`, `Stopped`, `Error(Reason)`, `NotImplemented(Reason)`, `Unsupported(Reason)`: `Warning` and `Error` cannot be built without a reason. `name()` is the exact standard name (`Not Implemented` with its space), `kind()`, `reason()`, `same_as` (equal but for the `since` of the reason), `to_standard()` (the `swr_core::StandardState`, reason code and key) |
| `StateKind` | The state without its reason: `ALL`, `name()`, `severity()`, `successors()` (the transition table), `allows(next)` |
| `Reason` | `code()` (machine-readable: `pipeline.*`, or a stage's own error code), `key()` (translation key of the message, `pipelines.reason.*`), `stage()`, `attempt()` (recovery, task 072), `since()` (when the condition began) |
| `aggregate(own, stages)` | The pipeline state: the most severe of its own condition and its stages; on equal severity its own condition, then the first stage in execution order; a stage reason names the stage |
| `Transition` | `pipeline`, `stage` (`None` for the pipeline), `sequence` (per instance, from 1, no gap), `previous`, `next` (its reason is the transition's), `time` |
| `StateSnapshot`, `StageState` | The pipeline state with its `since`, and each stage's |
| `Controller::state()`, `transitions()`, `refused_transitions()` | A consistent snapshot; the latest transitions, oldest first (bounded, `TRANSITION_HISTORY` 64); changes the table refused (0 unless the engine has a defect) |
| `SupervisorOptions::states`, `SupervisorOptions::events` | The thresholds and the `EventBus<Transition>` of a pipeline ([error management](#error-management) lists the other fields); `Pipeline::spawn` uses the defaults and no bus |
| `Pipelines::with_policy`, `Pipelines::events()` | The registry's thresholds (the composition root passes the profile's) and the bus every pipeline of the registry publishes on |
| `StatePolicy { window, no_input, input_drops, lock_lost }`, `Hysteresis { raise_after, clear_after }` | Thresholds in sampling windows; `from_profile`, `Default` |
| `Unbuildable` | `from_build_failure(pipeline, stages, &BuildFailure)` (`NotImplemented` → `Not Implemented`; `Unsupported` and `Contract` → `Unsupported`; the others → `Error` `pipelines.reason.buildFailed`; the failing stage takes the state, the others are `Available`), `from_definition_error` (`pipeline.unsupported_definition` → `Unsupported`, otherwise `Error`); `state()`, `execute(command)`: a start is refused with `CommandError::Unbuildable(state)` (`pipeline.not_implemented`, `pipeline.unsupported`, `pipeline.not_buildable`), a stop answers `AlreadyStopped`. No thread |

**Writer and readers.** The supervisor thread is the only writer. It derives the states from its phase (idle,
starting, running, stopped, failed) and the conditions, checks every change against the table, then applies
and publishes them under the cell's lock (stage transitions first, in execution order, then the pipeline), so
subscribers receive each transition exactly once and in order. Readers copy a snapshot under that lock; the
data path never takes it. Publication on the bus never blocks (a slow subscriber loses its oldest events and
is told, [swr-core](swr-core.md#event-bus)).

**Derivation.**

| Supervisor phase | Pipeline's own condition | Stages |
|---|---|---|
| Idle (created; source ended by itself) | `Available` | `Available` |
| Starting (from the start command until the source has delivered a block) | `Initializing`, or `Warning` no input or input drops | `Initializing` |
| Running | `Running`, or `Warning` no input or input drops | `Running`, or `Warning` lock lost |
| Stopped (stop command) | `Stopped` | `Stopped` |
| Recovering (task 072: after a fatal failure, waiting for the next attempt, then restarted until the source has delivered a block) | `Warning`: `pipelines.reason.recovering` with the failure's code, the stage and the attempt | All `Warning` with the same reason |
| Failed | `Error`: `pipelines.reason.stageFailed` (no automatic restart) or `pipelines.reason.recoveryExhausted` (with the last attempt) with the stage and the failure's code; `pipelines.reason.stageUnresponsive` (`pipeline.stage_unresponsive`); `pipelines.reason.startFailed` with the command's code (`pipeline.source_unavailable`, `pipeline.thread_unavailable`, `pipeline.stage_panicked`); `pipeline.stages_lost` | The failed stage `Error`, the others `Available` |

**Warning conditions.** Sampled by the supervisor once per window, never per batch: the processing queue's
counters (`QueueStats::offered`, `lost()`) and the status of each stage (`Stage::status`, contract 1.1,
[swr-plugin](swr-plugin.md#stage-contract)). At each window the supervisor raises a sample request (one
atomic); at their next batch boundary the units copy each stage's status and counters into per-stage atomics
(one atomic load per batch otherwise, no lock, no allocation), and copy them a last time when they end. A
condition enters after `raise_after` windows in a row and leaves after `clear_after` windows without it.

| Condition | Measured as | Reason | Applies |
|---|---|---|---|
| No input | No block offered to the processing queue during a window | `pipeline.no_input`, `pipelines.reason.noInput` | Starting and running |
| Input drops | Blocks dropped at the processing queue during a window | `pipeline.input_drops`, `pipelines.reason.inputDrops` | Starting and running |
| Lock lost | A stage reports `StageStatus::LockLost` | `pipeline.lock_lost`, `pipelines.reason.lockLost`, the stage named | Running |
| Data errors (task 072) | A stage's invalid units (its `DataError` count plus the engine's oversized refusals) reach `data_error_percent` of its input in a window | `pipeline.data_errors`, `pipelines.reason.dataErrors`, the stage named | Starting and running |
| Sink refused (task 072) | The product sink refused a unit during a window | `pipeline.sink_refused`, `pipelines.reason.sinkRefused` | Starting and running |

| Profile | Window | No input (raise / clear) | Input drops | Lock lost | Data errors (from 50 %) | Sink refused |
|---|---|---|---|---|---|---|
| Raspberry Pi 3 | 1 s | 3 / 2 (3 s) | 5 / 10 | 2 / 3 | 5 / 5 | 1 / 2 |
| Raspberry Pi 4, 5, Linux and Windows computers (`Default`) | 500 ms | 6 / 2 (3 s) | 6 / 10 | 2 / 4 | 10 / 10 | 2 / 4 |

The thresholds are passed by the caller (`StatePolicy` fields); the composition root uses the profile's.
Exposing them in the configuration file belongs to the start-up configuration of task 074.

**Log.** `crates/app/src/pipelines.rs`: `PipelineService` subscribes to the registry's bus when it is created
and logs each transition in the `Pipeline` category from a task of the runtime (`pipeline <id>: <previous> ->
<next>` with the reason's code; `Warning` as a warning, `Error` as an error, other pipeline transitions as
information, stage transitions at debug level; lost events are reported). Nothing is logged from the data
path.

**Interface.** The translation keys `pipelines.reason.*` are defined here; their texts in the locale files
come with the screen of task 074.

## Error management

Task 072. `src/run/guard.rs` (the panic boundary), `src/run/failure.rs` (classes, policy, records, notices),
`src/run/clock.rs`; the execution unit and the supervisor apply them. Rule 8 of
[data-flow.md](../architecture/data-flow.md#rules) and [ADR-002](../architecture/decisions/ADR-002-modular-monolith.md):
one process, so isolation is threads, bounded queues and error handling.

| Item | Meaning |
|---|---|
| `FailureClass` | `Data`, `Recoverable`, `Fatal`, `Panic`, `Stall`, `Resource`; `name()` |
| `RecoveryPolicy { max_attempts, initial_delay, max_delay, reset_window, stall_after, summary_interval }` | `Default`, `from_profile`, `without_restart()` (0 attempts), `delay(attempt)`: `initial_delay` doubled per attempt, capped at `max_delay` |
| `SupervisorOptions { states, recovery, events, errors, clock }`, `Pipeline::spawn_with` | Everything a supervisor is given; `Default`: the default policies, no bus, the system clock |
| `Pipelines::with_recovery`, `Pipelines::errors()` | The registry's recovery policy (the composition root passes the profile's) and the bus of its error notices |
| `Controller::errors() -> ErrorReport` | Per stage (`StageErrors`): `data_errors`, `oversized`, `recoverable`, `fatal`, `panics`, `stalls`, `last` (`ErrorRecord { class, code, message, time }`, the last failure that is not a data error); `sink_refusals`, `abandoned_threads`, `recovery` (`RecoveryView { attempt, next_attempt_in, restarts, exhausted }`), the pipeline's `last` failure. Counted since the instance was created; refreshed once per window and at the end of each run |
| `ErrorNotice` | `First { pipeline, stage, class, code, message }`, then `Summary { pipeline, stage, class, count, total }`; `stage` `None` for the sink |
| `Clock`, `SystemClock`, `ManualClock` | The clock of the recovery delays, the reset window, the unresponsive threshold and the summaries; tests advance a `ManualClock` instead of waiting |
| `Refused` | A unit the product sink hands back |
| `CommandError::StageFailed(Fault)` | A stage whose reset panicked during a start (code `pipeline.stage_panicked`, class `internal`) |

### Failure classes

| Class | Detected by | Handling | State |
|---|---|---|---|
| Data | `Outcome::DataError` (the stage counts); a unit longer than the `max_unit` its input port declares, refused by the engine before the stage (`oversized`) | Counted; processing continues | None by itself; a sustained rate raises `Warning` `pipeline.data_errors` (above), with hysteresis. Weak signals produce data errors: they are counters, not incidents |
| Recoverable | `Outcome::Recoverable(StageError)` (stage contract 1.2) | The stage is reset, the failure counted and kept as its last error, a discontinuity marked on its next output; the input is not given again; processing continues | None |
| Fatal | `Outcome::Fatal(StageError)`; the engine's `pipeline.output_stalled` | The run ends (units stop in data-flow order, links close); the recovery policy applies | `Warning` recovering, then `Running` or `Error` |
| Panic | A panic in any stage call (`process`, `flush`, `reset`, `apply`, `status`, `counters`), caught at the boundary | A fatal failure of that stage, code `pipeline.stage_panicked`; the stages stay with their unit and come back as for any end of run; the recovery resets them | As fatal |
| Stall | A unit whose progress beat has not moved for `stall_after` while it is inside a stage call | The run is forced to stop; the unit inside the call is abandoned and counted (`abandoned_threads`); no automatic restart | `Error` `pipeline.stage_unresponsive` naming the stage |
| Resource | The product sink returns `Refused` | The unit is kept and offered again every 20 ms: the pipeline holds through backpressure, up to the processing queue, whose drops are counted there; refusals counted | `Warning` `pipeline.sink_refused` while it lasts |

**Panic boundary.** `guard::contain` is the single place where the engine catches unwinding (the workspace
keeps `panic = "unwind"`); every call into a stage passes through it. It exists only to contain defects in
stages: pipeline code itself has no `unwrap`, `expect` or `panic`. The panic message reaches the log through
the process panic hook (`System` category); the API only ever sees the code and the safe message.

**Progress beat.** Each unit increments a per-unit counter at every batch boundary and every wait slice
(waiting for input, for room in a link, for a refusing sink) and records the stage it calls (one relaxed
store per call). The supervisor compares the beats once per window: a unit inside the product sink, or
waiting, is not stalled. The data path takes no lock and allocates nothing for this.

**Recovery.** After a fatal failure (or a panic, or a failed automatic start) the supervisor counts an
attempt. While attempts remain it shows `Warning` with the attempt number and waits `delay(attempt)` on its
clock, then restarts through the normal start path (a new source subscription, every stage reset, new
threads), never a special shortcut. `Running` returns when the source delivers a block; a run that stays
`Running` for `reset_window` resets the counter. When the attempts are exhausted the state is `Error`
(`pipelines.reason.recoveryExhausted`) and nothing restarts by itself: never a retry loop. The operator can
always start: from `Error`, from `Stopped`, or during a recovery wait (a fresh budget). A stop during a
recovery wait cancels it (`Stopped`). Recovery never deletes received data and never discards products
already handed to the sink: a restart only drops what a stop drops (counted in its report).

| Profile | Attempts | First delay | Longest delay | Reset window | Unresponsive after | Summary interval |
|---|---|---|---|---|---|---|
| Raspberry Pi 3 | 5 | 2 s | 60 s | 120 s | 20 s | 60 s |
| Raspberry Pi 4, 5, Linux and Windows computers (`Default`) | 5 | 1 s | 30 s | 60 s | 10 s | 60 s |

**Unresponsive stage — limitation.** A thread cannot be killed safely. A stage that never returns keeps its
worker thread and the instance's stages: after the forced stop the unit is abandoned, the thread counted in
`abandoned_threads`, and every start answers `StillStopping` until the call returns (its stages then come
back and a manual start works). The abandoned thread keeps whatever CPU the stage uses. Acquisition is not
affected: the pipeline holds nothing acquisition needs (its subscription is dropped with the first unit, the
processing queue is lossy) — tested with a simulated receiver, below.

**Isolation.** No failure class reaches another pipeline (each has its own supervisor, threads and queues),
acquisition (the processing queue is lossy, `DropNewest`), the FFT tap or the IQ recorder (other
subscribers of the same acquisition), or the API (the supervisor is a dedicated thread; commands and queries
never wait for a stage).

**Records and log.** The counters and last errors are exposed for query (`Controller::errors`, for the API of
task 074 and the metrics of task 073). Nothing is logged from the data path: once per window the supervisor
compares the counters with what it reported and publishes on the error bus at most one `First` notice per
stage and class (with the code and safe message), then at most one `Summary` per `summary_interval` with the
count since the previous notice. `crates/app/src/pipelines.rs` logs them in the `Pipeline` category (data
errors as information, the other classes as warnings). The log volume under a continuous fault is therefore
bounded by the number of stages and classes, whatever the error rate.

**Hostile input.** A unit beyond the bound its consumer declares never reaches the consumer: it is a data
error counted by the engine (`oversized`). Units are created with a bound by their producer and cannot grow
past it (task 068), so no stage can make the engine allocate beyond the declared bounds.

## Metrics

Task 073. `src/run/metrics.rs`; collected by the execution units (`src/run/unit.rs`, `src/run/link.rs`),
turned into snapshots by the supervisor. Requirement: Processing Latency and Throughput of
[data-flow.md](../architecture/data-flow.md#required-metrics), per stage and per pipeline. Buffer Overruns,
Buffer Underruns, Sample Loss, CPU and memory stay with task 066 and the monitoring sources (tasks 031–033)
and are not repeated here.

| Item | Meaning |
|---|---|
| `MetricsPolicy { enabled, interval }` | `Default` (on, 1 s), `from_profile` (on, `monitoringIntervalMs`: 1 s on the Pi 4); `interval` at least 10 ms. Off, the data path measures nothing and every measured value of a run is absent |
| `SupervisorOptions::metrics`, `metrics_bus`, `load` | The policy, the `EventBus<PipelineMetrics>` every snapshot is published on, the `DegradationState` that stretches the interval |
| `Controller::metrics() -> PipelineMetrics` | The latest snapshot, always present (the first is taken when the pipeline is created) |
| `PipelineMetrics` | `pipeline`, `sequence` (from 1), `time`, `interval`, `stretch`, `run` (`None`: never ran), `known` (`KnownCounters`), `runs`, `recoveries`, `discarded`, `errors` (the `ErrorReport` of task 072) |
| `RunMetrics`, `StageMetrics`, `LinkMetrics`, `LatencyMetrics` | Below |
| `item_unit(DataKind)` | `samples` (IQ, complex, real), `symbols`, `bits`, `bytes` (frames, packets, products) |

**Collection.** On the data path only atomic counters and per-thread accumulators: each execution unit keeps,
per stage, a tally of plain integers that it adds to the stage's atomic meter once per batch, at the batch
boundary, and once more when it ends. Per unit given to a stage: two increments and its length; per stage
call: two monotonic clock readings (the call is timed, never a sample); per unit leaving the last stage: one
clock reading and the latency histogram of `swr-core` (atomic). A link producer reads the clock only when the
link is full, around its wait. No allocation, no lock, no log (checked by `tests/execution_allocation.rs` with
collection on and a snapshot every 10 ms). Rates, means and window maxima are computed by the supervisor at
snapshot time, from the difference with the previous snapshot of the same run.

**Snapshots.** One when the pipeline is created, one when a run starts (no window yet), then every
`interval × stretch`, and one when a run ends (its counters as they ended, without rates). Under load,
publication yields before processing: the supervisor stretches the interval by the treatment of operational
information (`Reduced` × 4, `Minimal` × 10, the factors of the monitor) and reports the factor in `stretch`.
Each snapshot is published on the bus (a slow subscriber loses its oldest snapshots) and kept as the latest.

**Absent, not zero.** A value that does not exist is `None`: `run` before the first start; every rate and
window value at the first snapshot of a run and once it ended; the latency without a unit carrying an
acquisition time; the sample rate before the first block; every measured value when collection is off; a
well-known counter that no stage of the pipeline declares. Every value is measured or calculated from
measured values; none is an estimate.

**Reset.** Run counters start at 0 at each start (an operator's start or an automatic restart, which also
resets every stage) and only grow during the run; `number` and `started` make the reset visible. The error
counters, `runs`, `recoveries` and `discarded` count since the instance was created.

### Per stage

`StageMetrics`.

| Metric | Unit | How it is measured |
|---|---|---|
| `units_in`, `units_out` | units | Counted by the engine: units given to the stage, units taken out of its output |
| `items_in`, `items_out` (`items_in_unit`, `items_out_unit`) | samples, symbols, bits or bytes, by the port's kind | Sum of the lengths of those units |
| `units_in_per_second`, `units_out_per_second`, `items_in_per_second`, `items_out_per_second` | per second | Difference over the window divided by the window (calculated) |
| `batches` | batches | Batches of its execution unit in which the stage was called |
| `batch_time_mean`, `batch_time_max` | duration | Time inside the stage's calls (`process`, `flush`) per batch: mean and maximum over the window |
| `busy`, `busy_percent` | duration, percent of one core | Time inside the stage over the run; its share of the window |
| `discontinuities` | units | Input units marked as following a gap; at the first stage, also the gaps of the processing queue |
| `resets` | resets | One per start plus one per recoverable failure (task 072) |
| `known` | per key | The well-known counters the stage declares, as it reports them at the sampling window |

Data errors, oversized refusals, recoverable and fatal failures, panics and stalls per stage are those of the
error report (task 072), carried in `PipelineMetrics::errors`.

### Per link

`LinkMetrics`.

| Metric | Unit | How it is measured |
|---|---|---|
| `from`, `to` | thread names | The producing and consuming execution units |
| `capacity`, `occupancy`, `fill_percent`, `high_water`, `delivered` | units, percent | The queue's own counters (`QueueStats`, task 058) |
| `held`, `held_percent` | duration, percent | Time the producer waited for room (backpressure) over the run; its share of the window |

### Per pipeline

`RunMetrics` and `PipelineMetrics`.

| Metric | Unit | How it is measured |
|---|---|---|
| `number`, `started`, `running` | | The run since the instance was created; when it started |
| `input_samples`, `input_samples_per_second` | samples, samples/s | Elements taken by the first stage (IQ samples) |
| `sample_rate` | samples/s | `sample_rate_hz` of the last block taken (its metadata) |
| `processing_ratio` | ratio | `input_samples_per_second` / `sample_rate` (calculated); it cannot exceed what the source offers: below 1 the pipeline does not keep up and its processing queue drops |
| `latency` (`count`, `mean`, `p95`, `max`) | duration | From the acquisition time of the block (`UnitHeader::time`) to the exit of the last stage, over the window; `p95` is the upper bound of its bucket (`LATENCY_BUCKETS_US`) |
| `time_running` | duration | Time since the run reached `Running`; `None` in any other state |
| `last_output`, `outputs` | time, units | When the last unit left the last stage; units that left it |
| `discarded` | units | Units discarded inside the pipeline by a forced stop or behind a failed stage, this run; `PipelineMetrics::discarded` over every run |
| `runs`, `recoveries` | runs, restarts | Runs started; automatic restarts (task 072) |
| `known` | per key | Each well-known counter summed over the stages that declare it |

### Well-known counters

Keys of the stage contract 1.4 ([swr-plugin](swr-plugin.md#stage-contract)): `frames_synchronized`, `sync_losses`, `sync_slips`, `markers_with_errors` (task 079), `packets_received`,
`packets_lost`, `decoding_errors`, `files_reconstructed`, `images_received`. A stage declares the keys it
counts (`Stage::well_known`) and reports their values (`Stage::known_counters`, read at the sampling window
like the status); the engine needs no change for a stage to publish one. The values are produced by the
stages of Phase 8: the frame keys by the frame synchronization of the GOES HRIT plugin (task 079), the others
by tasks 081–085. The plugin is registered (task 168); `images_received` has no stage that declares it until
the image handler (task 085) and is absent.

### Signal chain

Task 413. `chain.rs`: the counters of the stages of a reception arranged as a chain, for the dashboard style *Signal chain*
([ADR-044](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md)). **Nothing was added to the data
path**: the chain is derived at read time, on the monitoring side, from what the engine and the stages already count with
relaxed atomics once per batch (the per-stage meters above and the well-known counters), so reception cannot wait for it.
`derive_chain(&PipelineMetrics, &ChainLayout) -> Chain`; a `ChainLayout` says which stages of the pipeline play which role
(`Role`: receiver, demodulator, frame synchronization, error correction, packets, files, images, storage); the composition
root owns the layouts because this crate knows no protocol (`crates/app/src/chain.rs`).

| Stage (unit it receives) | `in` | `out` | `lost` | Other |
|---|---|---|---|---|
| `receiver` (samples) | `RunMetrics::input_samples` | = `in` | not counted (`null`) | event `queue_gaps`: gaps of the processing queue |
| `demodulator` (samples) | `items_in` of the first stage of the demodulation | = `in` | not counted | `produced`: symbols out of its last stage |
| `frame-sync` (frames) | `frames_synchronized` | = `in` | not counted | events `sync_losses`, `sync_slips`, `markers_with_errors` |
| `error-correction` (frames) | `frames_synchronized` of the synchronizer | `in − lost` (`outDerived`) | `decoding_errors` as `uncorrectable` | |
| `packets` (packets) | received + missing | `packets_received` | `packets_lost` as `sequence_gap` | |
| `files` (files) | = `out` | `files_reconstructed` | not counted | |
| `images` (images) | = `out` | `images_received` | not counted | `notImplemented` if no stage declares it |
| `storage` (products) | — | — | — | `notImplemented` in every protocol: no counter yet |

Layouts: GOES HRIT (`convert`; `rate` to `soft-symbols`; `frame-sync`; `error-correction`; `packets`; `files`), Meteor LRPT
(`convert`; `demod`; `link`, which synchronizes and corrects in one stage and so has no separate frame-sync stage;
`packets`; `images`) and HimawariCast (`convert`; `demod`, which also synchronizes; `fec`; `transport`; `products`).
A number no counter provides is `None`, a stage without a counter is `ChainState::NotImplemented`, and a stage that
does not count its losses has `lost: None`: `ChainStage::balanced()` answers `None` for it instead of pretending
`in = out`. The measurements `chain.<stage>_<in|out|lost>` (counters, with history; summed over the running pipelines;
`out` of the error correction `calculated`) are registered by the composition root and flow into the metrics history
(task 406). The API: [swr-api](swr-api.md#signal-chain).

**Checks** (`crates/app/tests/common/chain_checks.rs`): on the replay of the Meteor LRPT reference pass (29 s, 19 759 104
samples), the nominal GOES HRIT recording (180 000 000 samples) and the synthetic HimawariCast recording, every stage
with all terms counted balances, a stage without a counter shows no number, the receiver equals the pipeline's input
samples, and no number goes down between a reading during the run and the one after the stop. Observed on the reference
pass: 924 frames, 2 uncorrectable; 3 612 packets expected, 3 604 received, 8 missing; 3 images. GOES nominal: 3 394 frames
(2 351 markers accepted with errors, 0 sync losses), 3 394 passed error correction, 45 packets of 45, 45 files.

**Cost.** The counters are the ones of tasks 073 and 079 (no instruction added). The read side (one chain read per second
per connected client at most, only while a client is subscribed to the channel or the monitor samples):

`cargo bench -p swr-api --bench chain` (release, one GOES HRIT chain; the messages are the same on every machine):

| Machine | `derive_chain` | Encode `pipelines.chain` (1 680 bytes, one instance) | Encode `pipelines.constellation` (2 862 bytes, 1 024 points) | Server work per second with one client (1 chain read + 5 frames) | Feed to the client |
|---|---|---|---|---|---|
| PC (Windows, x86_64) | 0.4 µs | 2.8 µs | 11.9 µs | 0.063 ms (0.006 % of a core) | chain 1.6 KiB/s at 1 Hz + constellation 14 KiB/s at 5 Hz |
| Raspberry Pi 4 (`pi-station`, app running, benchmark at `nice` 10) | 1.0 µs | 7.9 µs | 17.6 µs | 0.097 ms (0.010 %) | same |
| Raspberry Pi 3 (`pi-station-4`, ARM64 cross build) | 2.4 µs | 23.6 µs | 52.6 µs | 0.289 ms (0.029 %) | same |

Budget of ADR-044, decision 8 (*one open dashboard on the station*: 2 % of one core on a Pi 4, 5 % on a Pi 3): the server side of the
chain and the constellation uses under 0.04 % of a core on the Pi 3. The memory is a snapshot buffer of 1 024 points (8 KiB) per
demodulator and one message of about 3 KiB per read; nothing grows with time. The `chain.*` measurements are 16 series of the 96 the
history keeps (they declare `history: true`, so they take priority over the series that do not). The browser side (drawing) is task 414.
Measured on a PC, a Raspberry Pi 4 and a Raspberry Pi 3 with synthetic input; a real browser and phone were not part of this task.

### Monitoring and interface

`crates/app/src/pipeline_metrics.rs` registers a source of the `Fast` group that reads the latest snapshot of
every pipeline ([swr-monitor](swr-monitor.md#processing-metrics)); the composition root gives the registry the
profile's policy and the monitor's degradation state. The per-stage and per-link snapshots reach the
management interface through `Pipelines::metrics()` (task 074) and the dashboard block (task 166).

### Collection overhead

`cargo bench -p swr-pipeline --bench execution` (release, Windows `x86_64`, Intel Core i7-7700, Rust 1.99.1,
2026-11-12), each case with collection off and on, two runs:

| Case | Off, ns per block | On, ns per block |
|---|---|---|
| Baseline: the feeder and a bare consumer thread | 2 264–2 307 | — |
| 1 stage, `Merged` | 2 446–2 513 | 2 451–2 463 |
| 4 stages, `Merged` | 2 448–3 868 | 2 444–2 515 |
| 4 stages, `PerStage` (4 threads, 3 links) | 2 479–3 751 | 2 793–2 799 |

Merged stages: within the noise of the feeder. One thread per stage: about 0.3 µs more per block for four
timed stages and three links (the probe of a full link at each send), at the largest profile rate (about 610
blocks per second) under 0.02 % of a core. Not measured on ARM64 yet (Phase 13). The level 2 test of the task
(the metrics of a sustained run on a Raspberry Pi and on a computer, for the performance baseline of
`docs/hardware/`) has not been run.


## Errors

`ERROR_CODES`: the two definition codes and the issue codes above, the build and parameter codes of task
069, and the execution codes of task 070 (`pipeline.output_stalled`, `pipeline.busy`, `pipeline.closed`,
`pipeline.command_timeout`, `pipeline.source_unavailable`, `pipeline.thread_unavailable`,
`pipeline.still_stopping`, `pipeline.stages_lost`, `pipeline.sink_missing`, `pipeline.plan_mismatch`,
`pipeline.source_in_use`), the state codes of task 071 (`pipeline.no_input`, `pipeline.input_drops`,
`pipeline.lock_lost`, `pipeline.illegal_transition`, `pipeline.not_implemented`, `pipeline.unsupported`,
`pipeline.not_buildable`), the codes of task 072 (`pipeline.stage_panicked`, `pipeline.stage_unresponsive`,
`pipeline.data_errors`, `pipeline.sink_refused`) and the instance codes of task 074 (above), checked unique across the workspace by `crates/app/tests/error_codes.rs`.

## Tests

`cargo test -p swr-pipeline`. Unit tests: identifiers, descriptor, codes namespaced; states (names equal to
`swr_core::StandardState`'s; the cell applies every allowed transition and refuses every other one leaving the
snapshot, the history and the stages unchanged; a refused stage change changes nothing; a new reason is a
`Warning` → `Warning` transition, a new `since` is not; the history is bounded); warning conditions
(hysteresis enters and leaves after the configured streaks; an alternating signal never flaps; no input and
drops measured on the source counters; a lost lock; every profile's defaults within limits).
`tests/states.rs` (task 071): the eight names character by character; every one of the 64 pairs against the
documented table; aggregation for each class of own and stage state (most severe, own condition first on a
tie, the stage named); a test pipeline shows `Available` when created, `Initializing` then `Warning` no input
without data, `Running` with data, `Warning` naming the stage when it loses its lock and `Running` when it
gets it back, `Stopped` on command; a failed stage gives `Error` naming the stage, and a manual start leaves
it; a source that cannot open gives `Error` with `pipeline.source_unavailable`; sustained drops raise
`Warning` input drops; every transition reaches a bus subscriber exactly once, in order, numbered without a
gap, identical to the history, each one starting where the previous ended; a missing stage kind gives
`Not Implemented` naming the stage and an unexecutable shape `Unsupported`, both refusing to start; property
test (16 cases): random starts, stops, restarts, feeding, lock reports and source closures never produce a
refused or undefined state, every `Warning` or `Error` has a code and a key, and the published chain is
consistent.
Error management (task 072): unit tests of the panic boundary, the doubling capped delays, the notices (a
burst over ten minutes gives one first notice and nine summaries carrying every occurrence), the data-error
rate (occasional errors never warn, a sustained rate does and clears) and the sink condition.
`tests/errors.rs`, with fault-injection stages (`test.fault`: fatal, panic, recoverable, data error or a
call that never returns, on demand; `test.split`: a hostile parser writing packets beyond its declared
bound) and a refusing sink: data errors are counters and only a sustained rate warns; a recoverable failure
resets the stage and the stream goes on; a fatal failure recovers with three attempts at 1, 2 and 3 s of a
mock clock (nothing happens before each delay; each restart opens a new source), then `Error`
`recoveryExhausted` and no further attempt, then a manual start runs; a successful recovery returns to
`Running` and the attempts reset after the reset window; a panic is contained (safe message, stages kept,
restart runs them); a stalled stage is abandoned (`Error` `stage_unresponsive`, one abandoned thread, starts
refused until the call returns, then a start works); a refusing sink holds the pipeline (`Warning`, drops
only at the processing queue, nothing lost on links) and delivery resumes; a burst of identical errors over
ten minutes of the mock clock gives one first notice and at most eleven summaries; regression guard: under
each failure mode the "acquisition" keeps offering a block every millisecond or so, no push waits, and the
supervisor still answers; fuzz target (24 cases): random samples and block lengths through the hostile
parser never crash, every packet beyond its bound is refused before the next stage, and nothing panics or
fails.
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
allocator, enabled by the stages on their own threads), with metrics collected and a snapshot every 10 ms.
Metrics (task 073): unit tests of the policy per profile and the stretch factors, a batch reaching its meter
once, the item units, the run meter (latency, last output, sample rate, held time). `tests/metrics.rs`, with
known rates and delays: a block every 10 ms through a stage sleeping 4 ms gives 100 units and 102 400 samples
per second, a processing ratio of 1, a time per batch of at least 4 ms and about 40 % busy (medians of the
windows, 35 % tolerance), and final counters equal to the blocks delivered; a 10 ms stage behind a block per
millisecond fills its link (high-water mark at the capacity), holds the producer more than half of the time
and gives a ratio under 0.5; blocks acquired 100 ms before they are offered give a latency of at least 100 ms,
and a ratio of 0.5 against twice the offered rate; absent values (never run, first window, no acquisition
time, keys no stage declares, a key written but not declared; a declared key at zero is zero); counters reset
at each start, with the run number and start time; data errors in the snapshot; snapshots never closer than
the interval, stretched four times at the `High` level and back; collection off gives absent values. In
`crates/app`: `src/pipeline_metrics.rs` (names valid and unique; nothing invented without pipelines; sums, the
lowest ratio, the highest latency) and, in `tests/pipeline.rs`, the metrics of the recorded-file run (every
block counted, the sample rate from the file, every stage measured). In `crates/app`: the registry binds a pipeline's
source to its device (refused while the device is not connected) and the shutdown service removes every
pipeline (`src/pipelines.rs`); in `tests/pipeline.rs`, a recorded IQ file played through the file source is
processed to the end and the pipeline stops cleanly, and a slow pipeline never holds the acquisition of a
simulated device (its processing queue drops and counts, the acquisition keeps publishing, the subscription
is released at the stop), and a pipeline whose stage panics again and again, then never returns, leaves the
acquisition publishing, a `Spectrum` subscriber receiving and a Tokio runtime answering within 500 ms (the
panics recover; the stall ends in `Error` with one abandoned thread). Level 2 (real hardware, marked, never blocking CI): `tests/hw_pipeline.rs` in
`crates/app`, a sustained run fed by an Airspy Mini with the loss counters printed; passed on Windows
x86_64 (300 s at 3 MS/s, no loss, no drop of the processing queue, graceful stop;
[record](../hardware/airspy.md#real-hardware-tests)).
