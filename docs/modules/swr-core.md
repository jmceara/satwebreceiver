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
| `Service`, `ServiceError` | Lifecycle contract of long-running services: `start` with the shutdown signal, blocking `stop` |
| `ShutdownSignal` | Shared, runtime-agnostic shutdown signal (`async-channel`): `trigger`, `is_triggered`, `wait_blocking`, `wait().await` |
| `APP_VERSION` | Version from the workspace package metadata at compile time; the binary prints it, so the version is written in one place only (`[workspace.package]` in the root `Cargo.toml`) |

## Planned

Error model (task 016), further shared types, event bus,
metrics, sample path primitives and platform identification, per
[modules.md](../architecture/modules.md). Not implemented yet.

## Tests

Unit tests check the name and that the version equals the package version
(`cargo test -p swr-core`).
