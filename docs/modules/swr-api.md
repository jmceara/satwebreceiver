# swr-api

Web API (`crates/swr-api`), layer 4 ([modules.md](../architecture/modules.md)).

## Purpose

See the conceptual contract of the module in [modules.md](../architecture/modules.md).

## Layer and allowed dependencies

Layer 4. May depend on: `swr-core`, `swr-config`, `swr-storage`, `swr-logging`, `swr-monitor`, `swr-auth`. The rule is enforced by the manifest and by the test
`crates/app/tests/dependency_direction.rs`.

## Exclusive resource

The HTTP and WebSocket listener.

## Current state

`Not Implemented`. The crate only exposes `descriptor()`, which reports its identifier, display name,
layer and state. It returns no sample data.

## Planned

Implemented by task(s) 024. Errors, events and the module traits are added by the tasks that own
them.

## Tests

`cargo test -p swr-api`: the descriptor reports the right identifier, layer and `Not Implemented`.
