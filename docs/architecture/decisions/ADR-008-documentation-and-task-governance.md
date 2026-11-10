# ADR-008 — Modular documentation and one file per task

- **Status:** Accepted
- **Date:** 2026-11-10

## Context

Development is done in independent sessions, without shared memory, and must consume as little
context as possible. Each session needs to quickly find what to do and what to read.

## Decision

- **Global rules** in `AGENTS.md`, short, with pointers.
- **Documentation** in `docs/`, hierarchical: one short `INDEX.md` per section and specialized
  documents. One subject, one document. A single all-in-one document is forbidden.
- **Requirements** of the product in `docs/requirements/`, one file per area, so that no task
  depends on material outside the repository.
- **Tasks** in `tasks/`, one file per work batch, using the template in `tasks/TEMPLATE.md`.
  Completed ones go to `tasks/done/`; they are never deleted; partial ones are not moved.
- **State between sessions** is kept in the "Execution log" of the task and in `tasks/INDEX.md`.
- **Numbering:** task files use global sequential numbering (`NNN-title.md`). Tasks 001–010 are
  Phase 0. The batches of the phase plan are identified by `L001`–`L142` in
  [../../development/roadmap.md](../../development/roadmap.md); each task created from them cites
  the batches it covers. A batch can become several tasks, and small, contiguous batches can be
  grouped, as long as they fit in one session.
- **Model classification** by category (Economy, Intermediate, Advanced), without a specific model
  name, except when there is reliable information about availability.

## Consequences

- Small fixed cost per session: `AGENTS.md`, `tasks/INDEX.md`, the task and the documents it cites.
- Indexes need to be maintained at every state change; an outdated index is a defect.

## Alternatives considered

- Single plan file and single task file: simple at first, but grows without limit and forces each
  session to read everything.
