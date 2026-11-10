# ADR-008 — Modular documentation and one file per task

- **Status:** Accepted (task execution unit refined by ADR-010; model naming by ADR-011)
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
- **State between sessions** is kept in the "Execution log" of the task and in the task indexes.
- **Task indexes** are hierarchical, like the documentation: `tasks/INDEX.md` holds the summary,
  totals and the next recommended task; one index per execution unit holds the complete sequence,
  dependencies and status of its tasks. A session reads the summary and one such index. The
  execution unit is the milestone ([ADR-010](ADR-010-milestone-ordered-execution.md)).
- **Complete plan up front:** every batch from the foundation to version 1.0, plus the post-1.0
  epics, has its task file from the start. Planning is not execution: a task file is reviewed
  against what previous milestones actually produced before its milestone starts
  ([../../development/roadmap.md](../../development/roadmap.md)).
- **Numbering:** one task file per batch (`NNN-title.md`). Tasks 001–010 are Phase 0; from there,
  task number = batch number + 10 (task 011 is batch `L001`). Batches `L001`–`L142` are the original
  sequence; `L143`–`L165` cover features that had no batch of their own and belong to the phase
  indicated in the task file; `L166`–`L185` are post-1.0 epics (Phase 16). A task too large for
  one session is split into new task files, which take the next free numbers and cite the same
  batch.
- **Model classification** by category (Economy, Intermediate, Advanced), with the Claude model and
  effort named per [ADR-011](ADR-011-claude-model-recommendation.md).

## Consequences

- Small fixed cost per session: `AGENTS.md`, `tasks/INDEX.md`, one milestone index, the task and
  the documents it cites.
- Task files written far ahead of their execution can drift from the decisions taken in between;
  the milestone-boundary review exists to correct that.
- Indexes need to be maintained at every state change; an outdated index is a defect.

## Alternatives considered

- Single plan file and single task file: simple at first, but grows without limit and forces each
  session to read everything.
