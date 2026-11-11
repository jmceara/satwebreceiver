# swr-config

Configuration Manager (`crates/swr-config`), layer 1 ([modules.md](../architecture/modules.md)).

## Purpose

See the conceptual contract of the module in [modules.md](../architecture/modules.md).

## Layer and allowed dependencies

Layer 1. May depend on: `swr-core`. The rule is enforced by the manifest and by the test
`crates/app/tests/dependency_direction.rs`.

## Exclusive resource

The `satwebreceiver.json` file; only this crate reads and writes it.

## Current state

`Not Implemented`. The crate only exposes `descriptor()`, which reports its identifier, display name,
layer and state. It returns no sample data.

## Planned

Implemented by task(s) 017 (loading), 027, 028, 029, 030. Errors, events and the module traits are added by the tasks that own
them.

## Errors

Error type `ConfigError` (`src/error.rs`), convertible into `swr_core::Error`.

| Code | Class | Meaning |
|---|---|---|
| `config.not_implemented` | `not_implemented` | The module does not exist yet in this version |

## Tests

`cargo test -p swr-config`: the descriptor reports the right identifier, layer and `Not Implemented`.
