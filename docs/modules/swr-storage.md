# swr-storage

Storage Manager (`crates/swr-storage`), layer 1 ([modules.md](../architecture/modules.md)).

## Purpose

See the conceptual contract of the module in [modules.md](../architecture/modules.md).

## Layer and allowed dependencies

Layer 1. May depend on: `swr-core`, `swr-config`. The rule is enforced by the manifest and by the test
`crates/app/tests/dependency_direction.rs`.

## Exclusive resource

The SQLite database and the file layout on disk.

## Current state

`Not Implemented`. The crate only exposes `descriptor()`, which reports its identifier, display name,
layer and state. It returns no sample data.

## Planned

Implemented by task(s) Phase 3 and M3 tasks (SQLite store, retention). Errors, events and the module traits are added by the tasks that own
them.

## Errors

Error type `StorageError` (`src/error.rs`), convertible into `swr_core::Error`.

| Code | Class | Meaning |
|---|---|---|
| `storage.not_implemented` | `not_implemented` | The module does not exist yet in this version |

## Tests

`cargo test -p swr-storage`: the descriptor reports the right identifier, layer and `Not Implemented`.
