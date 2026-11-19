# ADR-029 — Live gain of a device a running pipeline reads

- **Status:** Proposed (written by task 262; waits for the owner's approval before any implementation)
- **Date:** 2026-11-19
- **Related:** task 262, task 260 (field mode and live gain), task 159 (SDR device control),
  [ADR-028](ADR-028-milestone-exception-antenna-signal-page.md) (milestone exception, amended for task 262),
  [data-flow.md](../data-flow.md) rules 1 and 9.

## Context

The SDR control API refuses every settings change of a device that a starting or running pipeline
instance reads (`409 api.device_owned_by_pipeline`, `crates/swr-api/src/sdr/control.rs`), because no
stage of the plugin contract declares a device parameter adjustable at run time. The decoder figures
(Viterbi rate, synchronization) exist only while a pipeline runs, so the field mode of task 260 locks
its gain buttons exactly when they would be useful.

What exists already:

- A pipeline does not open its device. `swr-device` owns it: one worker thread serializes every control
  call, the acquisition thread reads the stream into pool blocks, and the pipeline holds one processing
  subscription ([swr-device.md](../../modules/swr-device.md), [swr-pipeline.md](../../modules/swr-pipeline.md#instances)).
- Each driver declares which settings it accepts while streaming (`Capabilities::streaming_changes`), and
  the HAL refuses the others with `sdr.invalid_state`. RTL-SDR and Airspy declare `gain` true. Task 260
  measured, on a real RTL-SDR, live gain changes while streaming answered in about 56 ms with 0 samples lost.
- The source preparer of a reception only tunes the frequency (`crates/app/src/tuning.rs`). No pipeline
  sets the gain or the AGC: both are the device's stored settings.
- The gain does not change the frequency, the sample rate or the sample format the pipeline was built for.
  The demodulators normalize the amplitude of their input.

## Decision

1. **Gain only.** While a pipeline instance reads a device, the device control accepts a change of the
   **receiver gain** and nothing else. Frequency, sample rate, bandwidth, AGC, Bias-T, connect and
   disconnect stay refused with `409 api.device_owned_by_pipeline`. A request that carries the gain with
   any other field is refused whole, and the message names the pipeline and the refused field.
2. **A station rule, not a plugin declaration.** The rule lives in the SDR control path of `swr-api`. The
   plugin contract, the pipeline engine and the instance are not changed: the instance does not restart
   and does not need to be told. A plugin that cannot tolerate a gain change would need an opt-out in
   the contract; none exists today, so none is added (AGENTS.md: no future functionality ahead of time).
3. **When it is allowed.** All of these must hold, otherwise the request is refused with
   `api.device_owned_by_pipeline`, naming the pipeline and the reason:
   - the driver declares `streamingChanges.gain` for the open unit;
   - the unit has a settable gain and has been configured before (task 260's rules);
   - the AGC applied to the unit is off. With the AGC on, the AGC would override the value, and switching
     the AGC off would change the reception, so both stay refused while the pipeline runs.
4. **One path to the driver.** The change goes through the validated settings path of task 159
   (`ConnectionManager::set_gain` on the device's worker, HAL validation against the capabilities and
   the stream state). The wait is bounded by the device command timeout (5 s, `503 device.not_responding`).
   The acquisition thread does not wait for the worker, so a gain change never blocks or reorders the
   acquisition. The value answered is the value the driver applied, never the value requested.
5. **Recording.** The reception recorder of the composition root (`swr-receptions` thread) follows the
   applied settings of each device (`ConnectionEvent::SettingsChanged`). While a reception of that device
   is open, a gain that differs from the last one is written to a new table `reception_gain_changes`:
   reception identifier, time (UTC), previous gain, new gain (compact JSON, as the alignment log stores
   it), and a nullable `actor`. The gain applied when the reception opens is written as the first row,
   with no previous gain. `actor` stays `NULL` until authentication exists (tasks 116 to 118); the
   interface then says "operator (no sign-in yet)". A lost event of the bounded bus is logged; the next
   change is recorded against the last gain known. The table is part of the backup set, like the
   reception history it belongs to.
6. **Contract (additive, `/api/v1`).**
   - `owner` of a device (list, detail, `sdr.devices`) gains `liveSettings`: `["gain"]` when rule 3 allows
     a live gain change now, otherwise `[]`.
   - `GET /api/v1/receptions/gain-changes?from=&to=&reception=` lists the recorded changes (UTC times,
     bounded range and page, like the other reception resources).
   - The Reception Quality screen draws a marker at each change on its charts, so a change of the error
     rate can be read against the gain.
7. **Persistence: unchanged from task 260.** The device manager stores every applied setting in the
   device configuration, so a gain tried during a reception is stored as the device's gain. The field
   mode still restores the gain it opened with when the operator leaves, unless *Keep this gain* was
   chosen, and the restore is itself a recorded change. The pipeline instance definition keeps no gain.

## Consequences

- The field mode and the SDR Manager unlock the gain control (and only it) when `owner.liveSettings`
  contains `gain`, and say that the change applies to a running reception.
- One migration in `swr-storage` (SQLite, with the PostgreSQL and MariaDB scripts when tasks 235 and 236
  land), one recorder change in `crates/app`, one API resource, one interface change. No change to
  `swr-plugin`, `swr-pipeline`, `swr-sdr-hal` or `swr-device`.
- The safety of the reception depends on each driver's declaration of `streamingChanges.gain`. RTL-SDR is
  measured (task 260); Airspy is the driver's declaration only until it is run on hardware.
- A gain change makes the error rate change: this is the purpose. A wrong gain can lose the lock; the
  operator sees it on the field mode and can restore the previous gain.
- Who changed the gain is unknown until authentication exists; the record says so.

## Alternatives considered

- **The source stage of the plugin contract declares the gain adjustable at run time.** Rejected for now:
  it is a new minor version of the plugin contract with no consumer that needs it, and the gain never
  reaches the stages (the device applies it before the samples exist). It remains the route if a plugin
  ever needs to refuse live gain changes.
- **Allow the AGC as a second live setting.** Rejected: switching the AGC on hands the gain to the device
  and switching it off sets a gain nobody chose. Changing it means stopping the pipeline.
- **Record the gain as a monitor measurement in the quality history.** Rejected: the gain is not always one
  number (named stages, index stages, presets), and the quality history keeps per-minute aggregates, which
  would blur the instant of a change.
- **A non-persisting settings command** (the tried gain kept in the running state only). Out of scope of
  task 262; a separate decision if the owner wants it.
