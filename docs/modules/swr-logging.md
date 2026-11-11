# swr-logging

Logging (`crates/swr-logging`), layer 1 ([modules.md](../architecture/modules.md)).

## Purpose

See the conceptual contract of the module in [modules.md](../architecture/modules.md).

## Layer and allowed dependencies

Layer 1. May depend on: `swr-core`. The rule is enforced by the manifest and by the test
`crates/app/tests/dependency_direction.rs`.

## Exclusive resource

The log files and the subscriber that stores log records.

## Current state

`Not Implemented`. The crate exposes `descriptor()` and `init()`, a minimal console subscriber
(level from `RUST_LOG`, default `info`) installed by the composition root so that startup events are
visible. Task 015 replaces the body of `init()` without changing the call.

## Planned

Implemented by task(s) 015. Errors, events and the module traits are added by the tasks that own
them.

## Errors

Error type `LoggingError` (`src/error.rs`), convertible into `swr_core::Error`.

| Code | Class | Meaning |
|---|---|---|
| `logging.not_implemented` | `not_implemented` | The module does not exist yet in this version |

## Tests

`cargo test -p swr-logging`: the descriptor reports the right identifier, layer and `Not Implemented`.
