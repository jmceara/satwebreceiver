# swr-monitor

Monitoring (`crates/swr-monitor`), layer 1 ([modules.md](../architecture/modules.md)).

## Purpose

See the conceptual contract of the module in [modules.md](../architecture/modules.md).

## Layer and allowed dependencies

Layer 1. May depend on: `swr-core`. The rule is enforced by the manifest and by the test
`crates/app/tests/dependency_direction.rs`.

## Exclusive resource

The system information sources (CPU, memory, temperature, disk).

## Current state

`Not Implemented`. The crate only exposes `descriptor()`, which reports its identifier, display name,
layer and state. It returns no sample data.

## Planned

Implemented by task(s) 031. Errors, events and the module traits are added by the tasks that own
them.

## Tests

`cargo test -p swr-monitor`: the descriptor reports the right identifier, layer and `Not Implemented`.
