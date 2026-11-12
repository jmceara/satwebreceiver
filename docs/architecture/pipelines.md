# Architecture — pipelines

Normative model of the Pipeline Engine: what a pipeline is, how it is fed, how stages are linked, which
crate owns each contract and which Phase 7 task fills each part. Decision:
[ADR-017](decisions/ADR-017-pipeline-topology-and-contract-placement.md). Requirement: Pipeline Engine in
[../requirements/plugins-satellites.md](../requirements/plugins-satellites.md). Implementation of the model:
[../modules/swr-pipeline.md](../modules/swr-pipeline.md).

## Vocabulary

| Term | Meaning |
|---|---|
| **Pipeline definition** | Plain data a plugin declares (`swr_plugin::PipelineDescriptor`): identifier, name, version, contract version, stage references and links. Holds no code and no protocol logic of the engine |
| **Pipeline graph** | A definition that passed the validator (`swr_pipeline::PipelineGraph`): identifiers checked, every link resolved, stages in execution order |
| **Pipeline instance** | One running copy of a graph, bound to one sample source (task 070) |
| **Stage** | One processing step, referenced in the definition by an instance identifier and a stage kind (the factory that builds it, provided by a plugin, tasks 068–069) |
| **Port** | A named, typed input or output of a stage. Its type is a **data kind** (`DataKind`: native IQ blocks, complex samples, real samples, soft symbols, bits, frames, packets, products); each kind is bound to its data-unit type by task 068 |
| **Link** | A directed edge from an output (or the source) to an input (or the sink), carrying one data kind, with a bounded capacity: a class resolved from the performance profile, or a fixed count within limits |
| **Source** | The single entry of an instance: a consumer endpoint of the processing queue of one device (`ConnectionManager::subscribe`, [swr-device](../modules/swr-device.md#acquisition)). Data kind: native IQ blocks (`swr_core::IqBlock`) |
| **Product sink** | The exit of the products (files, images, messages), a trait injected by the composition root (`swr_pipeline::ProductSink`, task 070); the pipeline never knows where products go |
| **Execution unit** | Consecutive stages run on one worker thread (a segment of [threading.md](threading.md)); units are linked by bounded queues with backpressure (task 070) |

## Rules

1. **Protocol independence.** `swr-pipeline` holds no protocol name, constant or satellite fact. Definitions
   and protocol stages come from plugins through `swr-plugin`; the satellite profile names the plugin and
   its parameters ([../modules/swr-satellite.md](../modules/swr-satellite.md)).
2. **One source per instance.** The source is a subscriber of the device's acquisition with its own bounded
   queue (`processingQueueCapacity`, `DropNewest`): the processing queue of
   [data-flow.md](data-flow.md#rules). A slow pipeline lets that queue fill; the drops are counted there and
   never reach the acquisition thread. A recorded IQ file enters through the SDR-HAL (task 065) and looks
   the same. The FFT tap and the IQ recorder are other subscribers, outside any pipeline.
3. **Graph.** The model is a directed acyclic graph of stages with typed ports. Every input has exactly one
   producer; every port is connected; every stage is reachable from the source; link kinds match at both
   ends; every link is bounded.
4. **Contract version 1 executes linear chains only:** source → stage → … → stage → (sink), each stage with
   one input and at most one output. Any other valid shape (fan-out, fan-in, several sinks) is rejected with
   an `Unsupported` reason, not an error of the definition. One active pipeline per sample source.
5. **Bounded links.** A link's capacity is a class (`processing`, `tap`, `decode`, `product`, mapped to the
   profile parameters of the same names) or a fixed count of 1 to 1 024. Missing or zero is invalid.
6. **Products leave through the sink.** `swr-pipeline` never depends on `swr-storage`, `swr-image`,
   `swr-monitor` or `swr-api`; products are `swr-core` product descriptors handed to the injected sink.
7. **Isolation.** A stage error or panic never reaches acquisition; the engine records it, exposes the state
   and recovers (tasks 070–072, [data-flow.md](data-flow.md#rules) rule 8).

## Data units and the stage contract

Task 068. Each link data kind is carried by one data unit of `swr-core`
([swr-core.md](../modules/swr-core.md#data-units)); the stage contract is in `swr-plugin`
([swr-plugin.md](../modules/swr-plugin.md#stage-contract)).

| Data kind | Unit | Content |
|---|---|---|
| `iq` | `IqBlock` (Phase 6) | Native-format samples with rate, center frequency, times, discontinuity |
| `complex` | `ComplexUnit` | `cf32` samples or symbols with their rate (symbol rate when known) |
| `real` | `RealUnit` | `f32` samples |
| `soft_symbols` | `SoftBitsUnit` | Signed soft decisions (`i8`) |
| `bits` | `BitsUnit` | Hard bits, packed most significant bit first |
| `frames` | `FrameUnit` | Fixed-size byte blocks with sync errors and correction state |
| `packets` | `PacketUnit` | Variable-length payloads with opaque channel and application identifiers |
| `products` | `FileUnit` | A reconstructed file: name, type, content handed off as an owned buffer, completeness |

Every unit has the common header (sequence, stream time, discontinuity, optional quality) and a bound
fixed by the producing stage; content beyond it is a data error. Units move by ownership and are
recycled as spares, so steady state allocates nothing. The discontinuity marker of an input reaches
the next output of every stage. Ports carry format attributes (sample format, unit size) that the
validator compares when both ends declare them.

## Parameters

Task 069. Each stage declares its parameters with descriptors (type, range or choices, unit, default,
description key, live or restart-only): the single source for plugin metadata, the API and the forms of the
interface. Values come resolved from the caller (the satellite profile and the operator's settings,
through `swr-config`); validation is strict, names the parameter, and happens before any stage is built.
A live parameter changes while running, delivered at a batch boundary; any other one needs a restart.

## Crate placement

Plugin crates may depend only on `core`, `dsp`, `decoder`, `plugin`; `swr-pipeline` on `core`, `dsp`,
`plugin` ([modules.md](modules.md)). Hence:

| Contract | Crate | Task |
|---|---|---|
| Data-unit types of the links (the IQ block of Phase 6 reused; complex and real sample buffers, symbols, bits, frames, packets) and the product descriptor | `swr-core` | 056 (`IqBlock`), 068 |
| Pipeline definition types (`PipelineDescriptor`, `StageDescriptor`, `PortDescriptor`, `LinkDescriptor`, `DataKind`, `LinkCapacity`, `Version`, contract version) | `swr-plugin` | 067 |
| Stage contract (trait of a stage, its factory and parameters) | `swr-plugin` | 068 |
| Plugin metadata and the registry of internal plugins | `swr-plugin` | 164 |
| Pipeline graph model and definition validator | `swr-pipeline` | 067 |
| Stage management: building stages from a graph through the registry, parameters | `swr-pipeline` | 069 |
| Execution control: segments and their threads, run-time queues, start/stop commands, the product sink trait | `swr-pipeline` | 070 |
| Pipeline and stage states | `swr-pipeline` | 071 |
| Error handling, isolation and restart | `swr-pipeline` | 072 |
| Pipeline and stage metrics | `swr-pipeline` | 073 |
| Management interface (REST, WebSocket channel, screen) | `swr-api`, frontend | 074 |
| Binding a device subscription to the source and the sink to storage | composition root (`crates/app`) | 070, 168 |

Another placement requires updating the table of [modules.md](modules.md) in the same change.

## Lifecycle outline

1. **Build.** The definition chosen by the satellite profile is validated into a graph (067); each stage is
   built from its kind through the plugin registry with its parameters (069). Any failure leaves nothing
   running.
2. **Start.** The supervisor of the instance opens the source (a processing subscription of the device),
   resets every stage and starts one thread per execution unit (070); the instance reports its state (071).
3. **Run.** Blocks flow source → stages → sink. Inside a unit the stages run in sequence on the same
   block; between units a bounded queue applies backpressure ([threading.md](threading.md)), up to the
   processing queue, whose overflow is dropped and counted by the acquisition. Which links cross a unit
   boundary is decided by the placement policy of the profile (`mergePipelineSegments`, `dspWorkerCount`;
   [../modules/swr-pipeline.md](../modules/swr-pipeline.md#placement-per-profile)).
4. **Stop.** The intake stops and the subscription is dropped (what the processing queue still holds returns
   to the pool, counted); each unit drains, flushes and stops in data-flow order, so pending products reach
   the sink. Past the stop deadline the stop is forced and what is discarded is counted. Restart is stop then
   start with the same definition and parameters.

## States

Task 071. A pipeline instance and each of its stages always show exactly one of the eight standard states
of [../frontend/navigation.md](../frontend/navigation.md#standard-states), with these meanings:

| State | Pipeline meaning |
|---|---|
| `Available` | Valid and ready, not started; also after a run whose source ended by itself |
| `Initializing` | Start requested: source opened, stages reset, threads started, no block taken yet |
| `Running` | Processing data (a block was taken from the source) |
| `Warning` | Running (or initializing) with a condition that requires attention; reason mandatory |
| `Stopped` | Stopped by an operator command only |
| `Error` | Failed: a stage failed, or a start could not complete; reason mandatory |
| `Not Implemented` | The definition names a stage kind that does not exist in this version (terminal) |
| `Unsupported` | A requirement this machine does not meet, or a shape this contract version does not execute (terminal) |

Transitions (the table in code, `StateKind::successors`, is tested against this diagram):

```mermaid
stateDiagram-v2
    [*] --> Available
    [*] --> NotImplemented
    [*] --> Unsupported
    Available --> Initializing : start
    Stopped --> Initializing : start
    Error --> Initializing : manual start
    Initializing --> Running : first block taken
    Initializing --> Warning : condition or recovering
    Initializing --> Error : start failed
    Initializing --> Stopped : stop
    Initializing --> Available : source ended
    Running --> Warning : condition or recovering
    Running --> Error : stage unresponsive, or failed without restart
    Running --> Stopped : stop
    Running --> Available : source ended
    Warning --> Running : condition cleared
    Warning --> Warning : another reason or attempt
    Warning --> Error : recovery exhausted or stage unresponsive
    Warning --> Stopped : stop
    Warning --> Available : source ended
    Warning --> Initializing : start during a recovery wait
```

`Not Implemented` and `Unsupported` are created as such and never left: every start is refused with the
reason. Any other change is refused by the table, counted, and never shown. The pipeline state is the most
severe of its own condition and its stages' states (severity, low to high: `Available`, `Stopped`, `Running`,
`Initializing`, `Warning`, `Error`, `Not Implemented`, `Unsupported`); a stage's reason names the stage.
Warning conditions are measured, never estimated: no block offered by the source, sustained drops at the
processing queue, a stage reporting the loss of its lock. Details and thresholds:
[../modules/swr-pipeline.md](../modules/swr-pipeline.md#states).

## Failures

Task 072. A failure inside a pipeline stays in that pipeline: data errors are counters (only a sustained rate
is a `Warning`), a recoverable failure resets the stage, a fatal failure or a panic in a stage ends the run
and is followed by a bounded automatic restart through the normal start path (`Warning` with the attempt,
then `Running` or `Error`), a stage that never returns is abandoned (`Error`; the thread cannot be killed and
is counted), a refusing product sink holds the pipeline through backpressure. None of them stops or slows
acquisition, the FFT tap, IQ recording or the API. Classes, policy, defaults and limitations:
[../modules/swr-pipeline.md](../modules/swr-pipeline.md#error-management).

## Extension points

Kept open, not implemented ([../requirements/future.md](../requirements/future.md)):

- Other protocols (GRB, HRPT, LRPT, APT, other LRIT/HRIT): new plugin crates with their own definitions and
  stage kinds; the engine does not change. New data kinds are added to the non-exhaustive `DataKind`.
- Shapes beyond linear chains (taps for a constellation view, several product streams): the graph model and
  validator already describe them; a later contract version enables their execution.
- Several stations or devices: one instance per source; the one-pipeline-per-source rule is per source.
- External plugins (task 195): definitions are plain, versioned data (`contract_version`), so a loader can
  supply them without changing the model.
