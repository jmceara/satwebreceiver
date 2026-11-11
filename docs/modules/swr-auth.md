# swr-auth

Authentication and Authorization (`crates/swr-auth`), layer 4 ([modules.md](../architecture/modules.md)).

## Purpose

See the conceptual contract of the module in [modules.md](../architecture/modules.md).

## Layer and allowed dependencies

Layer 4. May depend on: `swr-core`, `swr-config`, `swr-storage`. The rule is enforced by the manifest and by the test
`crates/app/tests/dependency_direction.rs`.

## Exclusive resource

Credentials, sessions and permissions.

## Current state

`Not Implemented`. The crate only exposes `descriptor()`, which reports its identifier, display name,
layer and state. It returns no sample data.

## Planned

Implemented by task(s) M4 tasks (authentication, authorization, sessions). Errors, events and the module traits are added by the tasks that own
them.

## Errors

Error type `AuthError` (`src/error.rs`), convertible into `swr_core::Error`.

| Code | Class | Meaning |
|---|---|---|
| `auth.not_implemented` | `not_implemented` | The module does not exist yet in this version |

## Tests

`cargo test -p swr-auth`: the descriptor reports the right identifier, layer and `Not Implemented`.
