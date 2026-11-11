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
| `Error`, `ErrorClass`, `FieldError`, `is_valid_code` | Common error model: stable code `<module>.<snake_case_name>`, class, safe operator message, internal detail and cause chain (log only), module of origin, optional field problems. `Display` is the safe message only; `log_detail()` carries the rest. The ten classes are `invalid_input`, `not_found`, `conflict`, `not_permitted`, `not_authenticated`, `not_implemented`, `unsupported`, `temporarily_unavailable`, `resource_limit_exceeded`, `internal`; `swr-core` does not know HTTP |
| `Sensitive<T>`, `REDACTED` | Wrapper whose `Display` and `Debug` print `[redacted]` |
| `Service`, `ServiceError` | Lifecycle contract of long-running services: `start` with the shutdown signal, blocking `stop` |
| `ShutdownSignal` | Shared, runtime-agnostic shutdown signal (`async-channel`): `trigger`, `is_triggered`, `wait_blocking`, `wait().await` |
| `APP_VERSION` | Version from the workspace package metadata at compile time; the binary prints it, so the version is written in one place only (`[workspace.package]` in the root `Cargo.toml`) |

## Planned

Further shared types, event bus,
metrics, sample path primitives and platform identification, per
[modules.md](../architecture/modules.md). Not implemented yet.

## Error model decisions

- Code uniqueness is checked by `crates/app/tests/error_codes.rs`, which collects the `ERROR_CODES`
  of every module crate; a new crate must be added to that test.
- `Error::new` asserts the code format in debug builds.
- `ServiceError` stays a separate minimal type for service start failures; it may be converted to
  `Error` when a service task needs it.

## Tests

Unit tests check the name and that the version equals the package version
(`cargo test -p swr-core`).
