# swr-pipeline

Pipeline Engine (`crates/swr-pipeline`), layer 3 ([modules.md](../architecture/modules.md)). Model and
rules: [pipelines.md](../architecture/pipelines.md); decision:
[ADR-017](../architecture/decisions/ADR-017-pipeline-topology-and-contract-placement.md). Requirement:
Pipeline Engine in [plugins-satellites.md](../requirements/plugins-satellites.md).

## Purpose and state

State `Not Implemented`: the crate holds the pipeline graph model and the definition validator (task 067)
and stage management with the engine catalog (task 069); nothing runs yet. Execution control (070), states
(071), error handling (072) and metrics (073) are added by their tasks ([owner table](../architecture/pipelines.md#crate-placement)).

## Layer and allowed dependencies

Layer 3. `swr-core`, `swr-dsp` (the catalog adapters) and `swr-plugin` only; enforced by the manifest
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

## Errors

`ERROR_CODES`: the two definition codes and the issue codes above, checked unique across the workspace by
`crates/app/tests/error_codes.rs`.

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
or satellite name in the sources. No real-hardware test.
