# ADR-002 — Modular monolith in a Cargo workspace

- **Status:** Accepted
- **Date:** 2026-11-10

## Context

The station runs on a single machine, often a Raspberry Pi 3 with 1 GB of memory. The system has 17
modules with distinct responsibilities and needs to evolve for years without rewrites, with small,
independent tasks.

## Decision

- A single process and a single binary.
- Cargo workspace with one crate per module ([../modules.md](../modules.md)). The crate boundary
  enforces at compile time the direction of dependencies and the visibility of contracts.
- Layers with dependencies only downward; the binary crate is the only composition root.
- Protocol support modules (originally called plugins; see the amendment below) are internal crates compiled with the application, registered in the composition
  root, with a versioned metadata contract. No dynamic library loading until there is a real need.
- Microservices only with a proven need and a new ADR.

## Consequences

- Simple deployment (one executable) and communication between modules without serialization.
- A serious failure in any module affects the process; therefore failure isolation is done through
  threads, queues and error handling ([../data-flow.md](../data-flow.md)), and recovery after an
  unexpected shutdown is a requirement.
- Compile time grows with the number of crates; mitigated by incremental compilation.

## Amendment 2026-12-24

By owner decision, built-in modules (compiled into the binary) are called **support**: the product says
"we support satellite X, Y". The word "plugin" is reserved for external, separately loaded plugins,
which do not exist yet (task 195, on hold). The text is reworded by task 418; the identifiers that are
contracts are renamed with a compatibility path by ADR-045 and tasks 419 to 422. The architecture
decision itself is unchanged.

## Alternatives considered

- Single crate with modules: simpler, but does not prevent circular dependencies or improper access
  to internal structures.
- Separate processes (acquisition × application): would isolate failures, but adds IPC, sample
  copying and operational complexity on limited hardware. Can be reassessed if measurements show a
  need.
