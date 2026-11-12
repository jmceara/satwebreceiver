# swr-plugin

Plugin Manager (`crates/swr-plugin`), layer 3 ([modules.md](../architecture/modules.md)). Model:
[pipelines.md](../architecture/pipelines.md); decision:
[ADR-017](../architecture/decisions/ADR-017-pipeline-topology-and-contract-placement.md). Requirement:
[plugins-satellites.md](../requirements/plugins-satellites.md).

## Purpose and state

State `Not Implemented`: the crate holds the types with which a plugin declares a pipeline (task 067) and
the stage contract with its conformance kit (task 068). Stage factories and parameter descriptors (task
069) and the registry of internal plugins with their metadata (task 164) are added by their tasks.

## Layer and allowed dependencies

Layer 3. `swr-core` only; enforced by the manifest and `crates/app/tests/dependency_direction.rs`. Plugin
crates (`swr-plugin-<protocol>`) depend on it for both the definitions and the stage contract.

## Pipeline definition types

`src/pipeline.rs`. Plain data as the plugin writes it (strings and numbers); `swr_pipeline::validate`
checks it ([swr-pipeline.md](swr-pipeline.md#validation-rules)).

| Item | Meaning |
|---|---|
| `PipelineDescriptor` | `id`, `name`, `version`, `contract_version` (must be `CONTRACT_VERSION`), `stages`, `links` |
| `StageDescriptor` | `id` (unique in the pipeline), `kind` (the stage factory of a plugin, for example `<plugin>.<stage>`), `inputs`, `outputs` |
| `PortDescriptor` | `name` (unique within the stage), `kind`, `attributes` (`PortAttributes`, task 068; `with_attributes`) |
| `LinkDescriptor` | `from`, `to` (`Endpoint::Source`, `Endpoint::Sink`, `Endpoint::Stage { stage, port }`), `capacity` (`Option<LinkCapacity>`; `None` is refused) |
| `DataKind` | `iq` (native IQ blocks, `swr_core::IqBlock`: the source), `complex` (`cf32`), `real`, `soft_symbols`, `bits`, `frames`, `packets`, `products` (the sink). Non-exhaustive; each kind's data-unit type is fixed by task 068 |
| `LinkCapacity` | `Class(CapacityClass)` or `Fixed(1..=MAX_LINK_CAPACITY)`; `resolve(&profile)` |
| `CapacityClass` | `processing`, `tap`, `decode`, `product`: the profile parameters `processingQueueCapacity`, `tapQueueCapacity`, `decodeQueueCapacity`, `productQueueCapacity` |
| `Version` | `major.minor.patch`; `parse`, `Display`, ordered |
| `CONTRACT_VERSION` (1), `MAX_LINK_CAPACITY` (1 024) | Constants of the contract |

## Stage contract

Task 068. `src/stage.rs`. A stage is synchronous and block-based: called by the engine's threads, it
creates no thread, does no blocking I/O, takes no lock shared with acquisition, and neither allocates nor
logs per unit in steady state.

| Item | Meaning |
|---|---|
| `Stage` | `info()`, `process(&Unit, &mut Output) -> Outcome`, `flush(&mut Output)` (end of stream; a second flush writes nothing), `reset()` (back to a new instance, counters included), `apply(name, &ParameterValue)` (a change already validated, task 069), `counters()` (`StageCounters`: units in, out, data errors), `status()` (contract 1.1, default `Nominal`), `well_known()` and `known_counters(&mut KnownCounters)` (contract 1.3, defaults: none) |
| `StageStatus` | Contract 1.1 (task 071), non-exhaustive: `Nominal`, `LockLost` (a stage that tracks a carrier, symbol timing or frame sync and lost it). Read by the engine at a low rate at a batch boundary to derive the stage's state ([swr-pipeline](swr-pipeline.md#states)); only measured conditions |
| `StageInfo` | `kind`, `name`, `version`, `contract` (`ContractVersion`), `input` and `output` (`PortSpec`: kind, attributes, `max_unit` bound), `max_outputs_per_input` |
| `Outcome` | `Processed`, `NeedsMoreInput`, `OutputFull` (the engine drains and calls again with the same input; the stage continues where it stopped), `DataError { count }` (counted, processing continues), `Recoverable(StageError)` (contract 1.2: the engine resets the stage, counts it, marks a discontinuity on its next output and goes on with the next input), `Fatal(StageError)` (the run ends; the engine's recovery policy applies, [swr-pipeline](swr-pipeline.md#error-management)) |
| `Output` | `with_capacity(n)` (allocated once by the engine), `room`, `push(unit)` (returns the unit back when full), `spare(kind)` (a recycled unit, emptied), `mark_discontinuity()` (the marker goes onto the next pushed unit), engine side `drain` and `recycle` |
| `WellKnown`, `KnownCounters` | Contract 1.3 (task 073): the well-known counter keys `packets_received`, `packets_lost`, `decoding_errors`, `files_reconstructed`, `images_received` (`key()`, `unit()`, `from_key`, `ALL`), and a fixed array of optional values (`set`, `add`, `get`, `iter`; never allocated). A stage declares the keys it counts in `well_known()` and writes their values in `known_counters`, read by the engine at the sampling window, never per unit; a key the stage does not declare is ignored, and a key no stage declares is absent from the pipeline's metrics, never zero ([swr-pipeline](swr-pipeline.md#well-known-counters)). Adding a key is a new minor version |
| `STAGE_CONTRACT`, `check_contract` | Version 1.3: 1.1 added `Stage::status` with a default, 1.2 the outcome `Recoverable`, 1.3 the well-known counters with defaults; a stage built against an earlier minor version is accepted unchanged (it never returns the new outcome and declares no key). Another major version, or a newer minor one, is refused with `ContractMismatch` and its reason |
| `PortAttributes`, `compatible` | Sample format and unit size; two ports link when their kinds match and every attribute both declare is equal (`PortMismatch`); used by the validator (`pipeline.attribute_mismatch`) |
| `ParameterValue`, `ParameterError` | `Bool`, `Integer`, `Float`, `Text`; `Unknown`, `Rejected(reason)` |
| `unit_kind(DataKind)` | The unit kind of a link data kind |

Steady state: the engine gives back each consumed unit with `recycle`, the stage reuses it through
`spare`; only the warm-up allocates (one unit per output slot). Measured with
`cargo bench -p swr-plugin --bench handoff` (Windows `x86_64`, Intel Core i7-7700, Rust 1.99.1,
2026-11-12, debug-free release build): 2.99 µs per 16 384-sample complex unit and 73 ns per 1 024-byte
frame for a pass-through stage, which copies the content (the contract's own cost is the frame figure).
Not measured on ARM64 yet (Phase 13).

## Stage factories and parameters

Task 069. `src/factory.rs`. Parameter descriptors are the single source for plugin metadata (task 164),
the API and the generated forms of the interface (task 074).

| Item | Meaning |
|---|---|
| `ParameterDescriptor` | `key` (lowercase letters, digits, `_`), `kind`, `unit`, `default`, `description_key` (`stage.<kind>.<key>`), `live` (may change while running; otherwise a restart is needed); builders `unit`, `live`, `described_by` |
| `ParameterKind` | `Integer { min, max, step }`, `Float { min, max }` (finite), `Boolean`, `Enumeration(names)`, `Text { max_len }` (at most 256 bytes, printable) |
| `check_value`, `check_descriptors`, `resolve` | One value against its descriptor; the descriptors themselves (valid unique keys, defaults inside their limits); the values given for a stage, unknown keys refused and defaults filled in, into a `ParameterSet` (`get`, `float`, `integer`, `values`) |
| `ParameterIssue` | `Unknown`, `WrongType`, `OutOfRange` (range or step), `NotAChoice`, `InvalidText`, `InvalidDescriptor`, each naming the parameter, with a code `pipeline.*` |
| `StageFactory` | `kind`, `parameters`, `requirements` (`Requirement`: a minimum of a performance-profile parameter), `output_rate(parameters, input_rate)` (a resampler changes it), `build(parameters, &BuildContext)`: every allocation of the stage happens here |
| `BuildContext` | `profile` (block sizes from `blockSizeSamples`; nothing assumes a larger board) and `input_rate` |
| `BuildError` | `code`, safe `message` naming the parameter when one is the cause |

## Conformance kit

`src/testing.rs`, feature `test-support` (tests only, never in the binary). A new stage is validated with
`check_stage(factory, inputs)`: contract version, input kind, declared room (no `OutputFull` with room
left), output kind and bounds, counters, a second flush writing nothing, determinism (two instances),
reset (same outputs as a new instance, counters cleared) and discontinuity propagation (a marker set on an
input reaches the next output). `drive(stage, inputs, recycle)` runs a stage as the engine does (a
`Recoverable` outcome resets the stage and is counted in `Driven::recoverable`);
`copy_unit` and `same_unit` help write stages and tests. Test-only stages: `PassThrough`, `CounterStage`
(writes the count at the flush), `FailingStage` (data error every n, fatal at m), `SlowStage` (a delay per
unit); none is ever registered.

## Tests

`cargo test -p swr-plugin`: descriptor, version parsing and printing, stable kind and class names, capacity
resolution from a profile; contract version negotiation, port compatibility, the bounded output with its
spares and the discontinuity marker. `tests/conformance.rs`: the test-only stages pass the kit (complex,
frames, packets, files, bits); the counter's flush and data errors; a unit over the bound is a data error;
a stage breaking each rule (contract, bounds, determinism, kind, discontinuity, flush, reset) is caught;
property test: any split of a stream into units gives the same samples (200 cases).
`tests/allocation.rs`: no allocation per unit in steady state (counting allocator). `benches/handoff.rs`:
the hand-off cost above. The validation of definitions is tested in [swr-pipeline](swr-pipeline.md#tests).
