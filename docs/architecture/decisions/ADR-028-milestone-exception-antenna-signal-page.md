# ADR-028 — Milestone exception: signal and gain page of antenna alignment

- **Status:** Accepted (approved by the project owner in chat on 2026-11-19)
- **Date:** 2026-11-19
- **Related:** [ADR-010](ADR-010-milestone-ordered-execution.md) (milestone-ordered execution), tasks 107, 114, 160, 260, 259 and 262.
- **Amended:** 2026-11-19, task 262 added on the owner's order in chat (see [Amendment](#amendment-2026-11-19-task-262)).

## Context

Milestone M7 (antenna alignment) holds the phone pages added on 2026-11-19: task 260 (Field Signal
Mode and Live Gain, with the signal level and the gain buttons) and task 259 (Phone Coarse
Alignment, the compass and inclinometer page that reads the phone sensors).

Their dependencies are:

- 260 depends on 114 (Signal Monitoring for Alignment) and 160 (SDR Manager Screen).
- 114 depends on 107 (Station Registration), 055 and 073 (both completed).
- 160 depends on 159 and 026 (both completed); it belongs to M5.
- 259 depends on 113 and 124 (Network Hardening). 124 depends on 119 (REST Security), in M4.

Under ADR-010, M7 starts only after M3 to M6 are completed and reviewed. The owner needs the signal
and gain page before the rest of that sequence is finished. The sensor page (259) is not part of
this exception.

## Decision

The owner authorizes starting these tasks before the milestones that contain them are completed,
in this order:

1. Task 107 (M7, Station Registration).
2. Task 160 (M5, SDR Manager Screen), in parallel with 107 when a session is free.
3. Task 114 (M7, Signal Monitoring for Alignment), after 107.
4. Task 260 (M7, Field Signal Mode and Live Gain), after 114 and 160.

Task 259 and its dependency 124 (and 119) stay where they are. Their order is unchanged and they
are not part of this exception.

The exception does not change any dependency between tasks, does not change any security setting,
and does not waive the acceptance criteria of AGENTS.md section 8. Each task keeps its own task file,
its own tests and its own closing steps.

## Consequences

- M5 and M7 are open at the same time as M4 and M6. The milestone index records the exception.
- The signal and gain page is available on the phone before the compass page.
- The compass page stays blocked by hardening (119, 124). Remote access to the sensor data over the
  network is not authorized by this ADR.

## Alternatives considered

- Remove the dependency 259 → 124 so the compass page can start now. Rejected here: it would
  expose the phone sensor page without the security baseline. That needs its own ADR and a recorded
  justification (AGENTS.md section 4, Security).
- Keep the strict milestone order. Rejected by the owner, who needs the signal page first.

## Amendment 2026-11-19: task 262

The owner ordered task 262 (Live Gain While a Pipeline Receives, M7, the follow-up of task 260) to be
executed now. It joins this exception after task 260, which is completed. Its own decision record,
[ADR-029](ADR-029-live-gain-of-a-pipeline-owned-device.md), must be approved by the owner before the task
implements anything. Nothing else changes: task 259, 124 and 119 keep their place.
