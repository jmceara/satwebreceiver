# swr-plugin

Plugin Manager (`crates/swr-plugin`), layer 3 ([modules.md](../architecture/modules.md)). Model:
[pipelines.md](../architecture/pipelines.md); decision:
[ADR-017](../architecture/decisions/ADR-017-pipeline-topology-and-contract-placement.md). Requirement:
[plugins-satellites.md](../requirements/plugins-satellites.md).

## Purpose and state

State `Not Implemented`: the crate holds the types with which a plugin declares a pipeline (task 067). The
stage contract and its factory (task 068) and the registry of internal plugins with their metadata (task
164) are added by their tasks.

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
| `PortDescriptor` | `name` (unique within the stage), `kind` |
| `LinkDescriptor` | `from`, `to` (`Endpoint::Source`, `Endpoint::Sink`, `Endpoint::Stage { stage, port }`), `capacity` (`Option<LinkCapacity>`; `None` is refused) |
| `DataKind` | `iq` (native IQ blocks, `swr_core::IqBlock`: the source), `complex` (`cf32`), `real`, `soft_symbols`, `bits`, `frames`, `packets`, `products` (the sink). Non-exhaustive; each kind's data-unit type is fixed by task 068 |
| `LinkCapacity` | `Class(CapacityClass)` or `Fixed(1..=MAX_LINK_CAPACITY)`; `resolve(&profile)` |
| `CapacityClass` | `processing`, `tap`, `decode`, `product`: the profile parameters `processingQueueCapacity`, `tapQueueCapacity`, `decodeQueueCapacity`, `productQueueCapacity` |
| `Version` | `major.minor.patch`; `parse`, `Display`, ordered |
| `CONTRACT_VERSION` (1), `MAX_LINK_CAPACITY` (1 024) | Constants of the contract |

## Tests

`cargo test -p swr-plugin`: descriptor, version parsing and printing, stable kind and class names, capacity
resolution from a profile. The validation of definitions is tested in [swr-pipeline](swr-pipeline.md#tests).
