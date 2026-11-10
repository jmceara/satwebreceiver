# ADR-010 — Milestone-ordered execution

- **Status:** Accepted
- **Date:** 2026-11-10

## Context

The roadmap groups the batches into 17 phases by subject (backend, interface, configuration, SDR,
spectrum, IQ, pipelines, GOES HRIT, images…). Executed phase by phase, the first real reception would
only happen after Phase 8, and the configuration, monitoring and spectrum screens of Phases 3 and 5
would be built before anything is received. The project owner asked for the software to become
minimally usable as early as possible, even if the main features are not yet available through the
web interface. The owner chose the native path (no interim external decoder) and the Airspy Mini as
the first device.

## Decision

- **Phases stay** as the subject grouping of the batches, with the same numbering (task = batch + 10).
- **Execution follows milestones.** A milestone is an ordered set of tasks that ends in a usable,
  versioned result. Each task belongs to exactly one milestone; its dependencies are in the same or an
  earlier milestone.
- **M1 — First usable receiver (version 0.1)** contains the shortest dependency path to real GOES-R
  HRIT reception with the Airspy Mini: Phase 1, the part of Phase 2 the status views need, configuration
  validation, platform profiles, SDR-HAL with the Airspy family driver and Bias-T, IQ acquisition,
  recording and playback, the pipeline engine and the native GOES HRIT decoder, validated against
  goestools. It is operated through `satwebreceiver.json` and the logs; the interface shows status.
- The following milestones add, in order: spectrum and signal tools; images on the web; remote
  operation (configuration, monitoring, logs, backup, authentication, network); complete SDR support;
  image enhancement; antenna alignment; security hardening; platforms and optimization; packaging;
  stabilization and 1.0; post-1.0 epics. The list, goals and versions are in
  [../../development/roadmap.md](../../development/roadmap.md).
- **Indexes:** `tasks/INDEX.md` holds the milestone summary, totals and the next recommended task;
  `tasks/milestones/mNN-*.md` holds the ordered tasks of one milestone with dependencies, model and
  status. A session reads the summary and the index of the current milestone. This replaces the phase
  indexes of ADR-008.
- **Milestone-boundary review:** before a milestone starts, its task files are reviewed against what the
  previous milestones actually produced, as described in the roadmap.

## Consequences

- Real reception arrives after about 80 tasks instead of after Phase 8 in phase order; the configuration
  screen, spectrum and gallery arrive later than in phase order.
- Until M4, the interface listens only on the local address (security baseline); a headless station is
  reached through an SSH tunnel.
- The version table of the specification (a suggestion) is re-mapped to the milestones.

## Alternatives considered

- **Phase order:** first reception only after Phase 8; rejected by the project owner.
- **Interim goestools bridge** (the application supervising `goesrecv`/`goesproc`): earlier reception,
  but throw-away work and Linux only; rejected by the project owner.
