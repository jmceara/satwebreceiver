# swr-plugin

Plugin Manager (`crates/swr-plugin`), layer 3 ([modules.md](../architecture/modules.md)). Model:
[pipelines.md](../architecture/pipelines.md); decision:
[ADR-017](../architecture/decisions/ADR-017-pipeline-topology-and-contract-placement.md). Requirement:
[plugins-satellites.md](../requirements/plugins-satellites.md).

## Purpose and state

State `Available`: the crate holds the types with which a plugin declares a pipeline (task 067), the stage
contract with its conformance kit (task 068), stage factories and parameter descriptors (task 069), and the
plugin contract with the registry of internal plugins (task 164), and the lossless PNG encoder of the image
products of the protocol plugins ([PNG encoder](#png-encoder), task 302). Plugins: GOES-R HRIT
([swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#plugin-and-pipeline), task 168) and Meteor LRPT
([swr-plugin-meteor-lrpt.md](swr-plugin-meteor-lrpt.md#plugin-and-pipeline), task 291).

## Layer and allowed dependencies

Layer 3. `swr-core` only; enforced by the manifest and `crates/app/tests/dependency_direction.rs`. External:
`miniz_oxide` (the DEFLATE of the PNG encoder, [dependencies.md](../development/dependencies.md)). Plugin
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
| `WellKnown`, `KnownCounters` | Contract 1.3 (task 073): the well-known counter keys `packets_received`, `packets_lost`, `decoding_errors`, `files_reconstructed`, `images_received`; contract 1.4 (task 079): `frames_synchronized` (frames delivered by a frame synchronizer), `sync_losses` (losses of its lock), `sync_slips` (markers found away from where the lock expected them), `markers_with_errors` (markers accepted with at least one symbol in error) (`key()`, `unit()`, `from_key`, `ALL`), and a fixed array of optional values (`set`, `add`, `get`, `iter`; never allocated). A stage declares the keys it counts in `well_known()` and writes their values in `known_counters`, read by the engine at the sampling window, never per unit; a key the stage does not declare is ignored, and a key no stage declares is absent from the pipeline's metrics, never zero ([swr-pipeline](swr-pipeline.md#well-known-counters)). Adding a key is a new minor version |
| `STAGE_CONTRACT`, `check_contract` | Version 1.5: 1.1 added `Stage::status` with a default, 1.2 the outcome `Recoverable`, 1.3 the well-known counters with defaults, 1.4 the frame synchronization keys (task 079), 1.5 the in-band loss marker `UnitHeader::gap` of [swr-core](swr-core.md) (task 081: a stage of an earlier minor version leaves it `None` and never reads it); a stage built against an earlier minor version is accepted unchanged (it never returns the new outcome and declares no key). Another major version, or a newer minor one, is refused with `ContractMismatch` and its reason |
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
| `ParameterDescriptor` | `key` (lowercase letters, digits, `_`), `kind`, `unit`, `default`, `description_key` (`stage.<kind>.<key>`), `live` (may change while running; otherwise a restart is needed); builders `unit`, `live`, `described_by`. Stage parameters only: the receiver gain, AGC and Bias-T a pipeline tolerates while running are a station rule, not a stage declaration ([ADR-029](../architecture/decisions/ADR-029-live-gain-of-a-pipeline-owned-device.md), task 262; the contract is unchanged) |
| `ParameterKind` | `Integer { min, max, step }`, `Float { min, max }` (finite), `Boolean`, `Enumeration(names)`, `Text { max_len }` (at most 256 bytes, printable) |
| `check_value`, `check_descriptors`, `resolve` | One value against its descriptor; the descriptors themselves (valid unique keys, defaults inside their limits); the values given for a stage, unknown keys refused and defaults filled in, into a `ParameterSet` (`get`, `float`, `integer`, `values`) |
| `ParameterIssue` | `Unknown`, `WrongType`, `OutOfRange` (range or step), `NotAChoice`, `InvalidText`, `InvalidDescriptor`, each naming the parameter, with a code `pipeline.*` |
| `StageFactory` | `kind`, `parameters`, `requirements` (`Requirement`: a minimum of a performance-profile parameter), `output_rate(parameters, input_rate)` (a resampler changes it), `build(parameters, &BuildContext)`: every allocation of the stage happens here |
| `BuildContext` | `profile` (block sizes from `blockSizeSamples`; nothing assumes a larger board) and `input_rate` |
| `BuildError` | `code`, safe `message` naming the parameter when one is the cause |

## Plugin contract

Task 164. `src/metadata.rs`. A plugin is a Rust value implementing `Plugin` (`metadata() -> PluginMetadata`)
in its own crate (`swr-plugin-<protocol>`), compiled with the application. Strategy of the requirement:
internal plugins only; versioned interfaces that prepare for external plugins (task 195); **no dynamic
library loading and no directory scan**.

`PLUGIN_CONTRACT` (1.0) is the version of this metadata, separate from the plugin's own `version` and from
the processing contracts (`CONTRACT_VERSION` of pipelines, `STAGE_CONTRACT` of stages). A new optional field
is a new minor version; changing a field is a new major version.

The 13 mandatory fields (`Field::ALL`, names as the API writes them). Each is an `Option` in
`PluginMetadata`, so a forgotten field (`None`, refused with `plugin.missing_field`) is told apart from a
field declared empty (an empty list is valid: no dependency, no parameter):

| Field | Type | Rule |
|---|---|---|
| `id` | text | Lowercase letters, digits and hyphens, starting with a letter, 1–64 bytes (`is_plugin_identifier`); unique in the application |
| `name` | text | Not blank, at most 128 bytes, no control character |
| `version` | `Version` | `major.minor.patch` of the plugin |
| `description` | text | Not blank, at most 1 024 bytes, no control character |
| `protocol` | identifier | Stable protocol identifier, also used by the satellite profiles (`transmissions[].plugin`) |
| `supportedSatellites` | identifiers | Satellite profile identifiers; the join with the profiles is by identifier, outside this crate |
| `capabilities` | identifiers | What the plugin produces or does (for example `decode-frames`) |
| `hardwareRequirements` | `HardwareRequirements` | `min_sample_rate` (samples/s) and `min_bandwidth_hz`, positive and finite; `platforms` (`PlatformTarget`: `linux-arm64`, `linux-x86_64`, `windows-x86_64`), empty for no constraint |
| `configurationParameters` | `ParameterDescriptor`s | Key, type, unit, range, default, live or restart (task 069), checked by `check_descriptors` |
| `availablePipelines` | `PipelineDescriptor`s | Definitions of task 067, checked by the validator of the Pipeline Engine; identifiers unique across all plugins |
| `outputFormats` | identifiers | Formats of the products |
| `dependencies` | `Dependency`s | Another plugin (`plugin`) at least at `min_version`; never the plugin itself |
| `compatibility` | `Compatibility` | The plugin, pipeline and stage contract versions it is written for, and `validated_platforms`: only platforms on which a test was executed (may be empty) |

Lists hold at most 64 entries (`MAX_PLUGIN_LIST`) and no repeated entry. A contract version is accepted
when the major version is the same and the minor version is not newer (the rule of `check_contract`); the
pipeline contract must be equal. `check_metadata` gives `PluginInfo` (every field present and valid) or
every `PluginIssue` found.

| Issue | Code | Field | Effect |
|---|---|---|---|
| `MissingField` | `plugin.missing_field` | the field | `Error` |
| `InvalidField` | `plugin.invalid_field` | the field | `Error` |
| `DuplicateIdentifier` | `plugin.duplicate_identifier` | `id` | `Error`; the plugin registered first keeps the identifier |
| `IncompatibleContract` | `plugin.incompatible_contract` | `compatibility` | `Error`, with the declared and supported versions |
| `InvalidPipeline` | `plugin.invalid_pipeline` | `availablePipelines` | `Error`, with the validator's reason |
| `DuplicatePipeline` | `plugin.duplicate_pipeline` | `availablePipelines` | `Error` |
| `InvalidParameter` | `plugin.invalid_parameter` | `configurationParameters` | `Error` |
| `MissingDependency` | `plugin.missing_dependency` | `dependencies` | `Error` |
| `UnsupportedPlatform` | `plugin.unsupported_platform` | `hardwareRequirements` | `Unsupported` |

The texts name fields and identifiers; they are written by the binary's own code.

## Registry

Task 164. `src/registry.rs`. `RegistryBuilder::new(check, platform)` takes the pipeline validator
(`PipelineCheck`, injected by the composition root because this crate depends on `swr-core` only) and the
platform of the binary (`PlatformTarget::current()`). `register(&plugin)` validates the metadata, the
uniqueness of the identifier, the pipelines and the platform, and keeps the plugin **valid or not**; it
answers the reasons. `build(activity)` resolves the dependencies (a plugin needing an absent, refused or
older plugin becomes `Error`, repeated until nothing changes, so a chain of dependencies fails together) and
gives the `PluginRegistry`, fixed for the life of the process.

| Item | Meaning |
|---|---|
| `entries()` | Every plugin in registration order (`PluginEntry`: `position`, the declared `id` and `name` even when refused, `info` when the metadata is valid, `issues`) |
| `get(id)` | The plugin registered first with that identifier |
| `by_protocol(protocol)` | The usable plugins of a protocol |
| `state(entry)` | `PluginState`: `Available`, `Running` (one of its pipelines runs, asked of `PipelineActivity`), `Error` (refused; the reasons say why), `Unsupported` (valid, but not for this platform). No other state applies |
| `PipelineActivity`, `NoActivity` | Whether a pipeline definition runs; the composition root reads the Pipeline Engine (a pipeline `Initializing`, `Running` or `Warning` counts) |
| `ERROR_CODES`, `unknown_plugin()`, `invalid_identifier()` | The codes above and the API errors `404 plugin.unknown_plugin` and `400 plugin.invalid_identifier` |

At startup the composition root (`crates/app/src/plugins.rs`) builds the registry, logs each plugin that
cannot be used (`System` category, warning, with its identifier and reasons) and the counts, and gives the
registry to the Web API ([swr-api.md](swr-api.md#plugins)).

### How to add a plugin

1. Create the crate `crates/swr-plugin-<protocol>` (layer 3, depending on `swr-core` and `swr-plugin`;
   declare it in the workspace and in the allow-list of `crates/app/tests/dependency_direction.rs`).
2. Implement `Plugin` on a value whose `metadata()` returns all 13 fields. Build the pipelines from the
   stage kinds of the plugin (`<plugin>.<stage>`) and of the engine catalog (`engine.*`); declare in
   `compatibility.validated_platforms` only platforms where a test was executed.
3. Register it with one call in `register_all` of `crates/app/src/plugins.rs`:
   `let _ = builder.register(&swr_plugin_<protocol>::Plugin::new());`, and register its stage factories in the
   stage registry of the instances beside it (`crates/app/src/goes_hrit.rs` is the model: the factories, their
   report cells and a measurement source).
4. Test it: registration succeeds with the real validator (`plugins::pipeline_check`), and its stages pass
   the conformance kit (`check_stage`).
5. Document it in `docs/protocols/` and the module index. The Plugin Manager screen shows it with no
   interface change.

Nothing else discovers plugins: a crate that is not registered in `register_all` does not exist for the
application.

## PNG encoder

`src/png.rs` (task 302): `encode_gray(samples, width, height, bits, max_octets)`, `png_depth(bits)`,
`sample_octets(bits)`, `crc32(data)`, `PngError`. Written for the GOES-R HRIT image handler (task 085) and moved
here unchanged so that every protocol plugin delivers its images with the same encoder (the Meteor LRPT channel
images, task 302); the description of the format choices and the measurements is in
[swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#image-processing). Grayscale at the depth transmitted, never
scaled, encoded row by row up to a size limit. Unit tests: the CRC-32 check value and the structure of a small image;
the images of both plugins are tested in their crates.

## Conformance kit

`src/testing.rs`, feature `test-support` (tests only, never in the binary). A new stage is validated with
`check_stage(factory, inputs)`: contract version, input kind, declared room (no `OutputFull` with room
left), output kind and bounds, counters, a second flush writing nothing, determinism (two instances),
reset (same outputs as a new instance, counters cleared) and discontinuity propagation (a marker set on an
input reaches the next output). `drive(stage, inputs, recycle)` runs a stage as the engine does (a
`Recoverable` outcome resets the stage and is counted in `Driven::recoverable`);
`copy_unit` and `same_unit` help write stages and tests. Test-only stages: `PassThrough`, `CounterStage`
(writes the count at the flush), `FailingStage` (data error every n, fatal at m), `SlowStage` (a delay per
unit); none is ever registered. The test-only plugin `TestPlugin` (task 164: complete metadata and one valid
pipeline `<id>-chain`, changed through `with`), `test_pipeline` and `test_plugin_metadata` serve the
registry, API and composition-root tests; the application never registers it.

## Tests

`cargo test -p swr-plugin`: descriptor, version parsing and printing, stable kind and class names, capacity
resolution from a profile; contract version negotiation, port compatibility, the bounded output with its
spares and the discontinuity marker. `tests/conformance.rs`: the test-only stages pass the kit (complex,
frames, packets, files, bits); the counter's flush and data errors; a unit over the bound is a data error;
a stage breaking each rule (contract, bounds, determinism, kind, discontinuity, flush, reset) is caught;
property test: any split of a stream into units gives the same samples (200 cases).
`tests/registry.rs` (task 164): a complete plugin registers as `Available`; one test per missing field (13);
an empty declared list is not a missing field; duplicate identifier; malformed fields; an invalid parameter
descriptor; incompatible plugin, pipeline and stage contracts (an older stage minor version is accepted);
invalid and duplicate pipelines; lookups by identifier and protocol; the empty registry; `Running` from the
pipeline activity; `Unsupported` on another platform; dependencies (satisfied, too old, absent, chained);
no self-dependency; stable names. The real validator is exercised in `crates/app/src/plugins.rs`.
`tests/allocation.rs`: no allocation per unit in steady state (counting allocator). `benches/handoff.rs`:
the hand-off cost above. The validation of definitions is tested in [swr-pipeline](swr-pipeline.md#tests).
