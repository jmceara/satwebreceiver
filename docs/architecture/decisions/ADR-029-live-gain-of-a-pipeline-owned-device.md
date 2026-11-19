# ADR-029 — Live gain, AGC and Bias-T of a device a running pipeline reads

- **Status:** Accepted (approved by the project owner in chat on 2026-11-19, revision 2). Written by task 262;
  revision 2 of 2026-11-19 after the owner asked for the AGC and the Bias-T as live settings with their own
  buttons on the antenna alignment screen.
- **Date:** 2026-11-19
- **Related:** task 262, task 260 (field mode and live gain), task 159 (SDR device control), task 044 (Bias-T
  policy, control HW-1 of the [security baseline](../../security/baseline.md#hardware)),
  [ADR-028](ADR-028-milestone-exception-antenna-signal-page.md) (milestone exception, amended for task 262),
  [data-flow.md](../data-flow.md) rules 1 and 9.

## Context

The SDR control API refuses every settings change of a device that a starting or running pipeline
instance reads (`409 api.device_owned_by_pipeline`, `crates/swr-api/src/sdr/control.rs`), because no
stage of the plugin contract declares a device parameter adjustable at run time. The decoder figures
(Viterbi rate, synchronization) exist only while a pipeline runs, so the field mode of task 260 locks
its gain buttons exactly when they would be useful. When pointing an antenna, the operator also needs to
try the AGC and to power the LNA through the Bias-T while watching the same figures.

What exists already:

- A pipeline does not open its device. `swr-device` owns it: one worker thread serializes every control
  call, the acquisition thread reads the stream into pool blocks, and the pipeline holds one processing
  subscription ([swr-device.md](../../modules/swr-device.md), [swr-pipeline.md](../../modules/swr-pipeline.md#instances)).
- Each driver declares which settings it accepts while streaming (`Capabilities::streaming_changes`), and
  the HAL refuses the others with `sdr.invalid_state`. RTL-SDR and Airspy declare `gain`, `agc` and
  `bias_tee` true. Task 260 measured, on a real RTL-SDR, live gain changes while streaming answered in
  about 56 ms with 0 samples lost; the AGC and the Bias-T were not measured while streaming.
- The source preparer of a reception only tunes the frequency (`crates/app/src/tuning.rs`). No pipeline
  sets the gain, the AGC or the Bias-T: they are the device's stored settings and the operator's choice.
- None of the three changes the frequency, the sample rate or the sample format the pipeline was built
  for. The demodulators normalize the amplitude of their input.
- The Bias-T has one policy in `swr-device` (task 044): off by default, switched only by an operator
  command, the choice stored, every change logged with its origin; the interface asks for a confirmation.

## Decision

1. **Three live settings.** While a pipeline instance reads a device, the device control accepts a change
   of the **gain**, the **AGC** and the **Bias-T**, alone or together in one request. Frequency, sample
   rate, bandwidth, connect and disconnect stay refused with `409 api.device_owned_by_pipeline`. A request
   that carries any of these is refused whole, and the message names the pipeline and the refused field.
2. **A station rule, not a plugin declaration.** The rule lives in the SDR control path of `swr-api`. The
   plugin contract, the pipeline engine, the HAL and `swr-device` are not changed: the instance does not
   restart and does not need to be told. A plugin that cannot tolerate one of these changes would need an
   opt-out in the contract; none exists today, so none is added (AGENTS.md: no future functionality ahead
   of time).
3. **When each is allowed.** Each setting of the request is checked on its own; one that fails refuses the
   whole request with `api.device_owned_by_pipeline`, naming the pipeline, the field and the reason:
   - **every setting:** the driver declares it in `streamingChanges` for the open unit, and the unit has
     the feature (a gain that can be set, an AGC mode, a controllable Bias-T);
   - **gain:** the AGC applied after the request is off (with the AGC on, the AGC would override it);
   - **AGC:** a mode the capabilities list, or off. Switching it off leaves the manual gain the driver
     reports as applied, read back and shown; nothing is assumed about which value that is;
   - **Bias-T:** under the unchanged Bias-T policy of `swr-device` (operator command, stored choice,
     `device.bias_tee_*` refusals, audit log with origin `operator`). This ADR only removes the ownership
     refusal in front of it; control HW-1 is not weakened.
4. **One path to the driver.** The changes go through the validated settings path of task 159
   (`ConnectionManager::set_gain`, `set_agc`, `set_bias_tee` on the device's worker, HAL validation against
   the capabilities and the stream state). Each wait is bounded by the device command timeout (5 s,
   `503 device.not_responding`). The acquisition thread does not wait for the worker, so a change never
   blocks or reorders the acquisition. The values answered are the ones the driver applied, never the ones
   requested.
5. **Recording.** The reception recorder of the composition root (`swr-receptions` thread) follows the
   applied settings of each device (`ConnectionEvent::SettingsChanged`). While a reception of that device
   is open, a gain, AGC or Bias-T that differs from the last one is written to a new table
   `reception_setting_changes`: reception identifier, time (UTC), `setting` (`gain`, `agc`, `biasTee`),
   previous and new value (compact JSON, as the alignment log stores the gain), and a nullable `actor`.
   The three values in effect when the reception opens are written first, with no previous value. `actor`
   stays `NULL` until authentication exists (tasks 116 to 118); the interface then says "operator (no
   sign-in yet)". A lost event of the bounded bus is logged; the next change is recorded against the last
   value known. The table is part of the backup set, like the reception history it belongs to.
6. **Contract (additive, `/api/v1`).**
   - `owner` of a device (list, detail, `sdr.devices`) gains `liveSettings`: the subset of `gain`, `agc`,
     `biasTee` that rule 3 allows now (`gain` absent while the AGC is on), otherwise `[]`.
   - `GET /api/v1/receptions/setting-changes?from=&to=&reception=` lists the recorded changes (UTC times,
     bounded range and page, like the other reception resources).
   - The Reception Quality screen draws a marker at each change on its charts, so a change of the error
     rate can be read against the setting that changed.
7. **Interface.** The Signal tab of Antenna Alignment (full page and field mode) gains an **AGC** switch and
   a **Bias-T** switch next to the gain buttons. Each is drawn from the capabilities of the open device:
   a unit without the feature shows `Unsupported`; a driver that refuses the change while streaming, or a
   pipeline that does not allow it now, shows the control locked with the reason; the value shown is the
   one the device reports. Switching the Bias-T on asks for the same confirmation as the SDR Manager, with
   the limits the driver declares. The gain buttons are locked while the AGC is on, as in task 260. The
   SDR Manager unlocks the same three controls, and only those, when `liveSettings` allows them. Both say
   that a change applies to a running reception.
8. **Persistence and leaving the page.** The device manager stores every applied setting in the device
   configuration (task 159), so what is tried during a reception is stored as the device's setting. On
   leaving, the field mode restores the **gain and the AGC** it opened with, unless *Keep* was chosen, and
   the restore is itself a recorded change. The **Bias-T is never switched by the page on its own**: it
   changes only by the operator's press, so it stays as the operator left it and the page says so. The
   pipeline instance definition keeps none of the three.

## Consequences

- The field mode, the full Signal tab and the SDR Manager unlock the gain, AGC and Bias-T controls (and only
  those) when `owner.liveSettings` contains them, and say that the change applies to a running reception.
- One migration in `swr-storage` (SQLite, with the PostgreSQL and MariaDB scripts when tasks 235 and 236
  land), one recorder change in `crates/app`, one API resource, interface changes in two modules. No change to
  `swr-plugin`, `swr-pipeline`, `swr-sdr-hal` or `swr-device`.
- The safety of the reception depends on each driver's declaration in `streamingChanges`. The RTL-SDR gain is
  measured (task 260); the AGC and the Bias-T while streaming, and every Airspy change, are the drivers'
  declarations until they are run on hardware by this task.
- A change makes the error rate change: this is the purpose. A wrong setting can lose the lock; switching
  the Bias-T off cuts the LNA's power and the signal with it. The operator sees it on the field mode and can
  undo it.
- Who changed a setting is unknown until authentication exists; the record says so.
- The task grows: task 262 is re-estimated at three sessions (decision, back end, interface).

## Alternatives considered

- **Gain only** (revision 1 of this ADR). Changed by the owner on 2026-11-19: the AGC and the Bias-T are
  needed while pointing the antenna against the decoder figures.
- **The source stage of the plugin contract declares the settings adjustable at run time.** Rejected for
  now: a new minor version of the plugin contract with no consumer that needs it, and none of the three
  reaches the stages (the device applies them before the samples exist). It remains the route if a plugin
  ever needs to refuse a live change.
- **Restore the Bias-T on leaving the page as well.** Rejected: the Bias-T policy lets only an operator
  command switch it, and an automatic switch on leaving is not one.
- **Record the settings as monitor measurements in the quality history.** Rejected: the gain is not always
  one number (named stages, index stages, presets), and the quality history keeps per-minute aggregates,
  which would blur the instant of a change.
- **A non-persisting settings command** (a tried setting kept in the running state only). Out of scope of
  task 262; a separate decision if the owner wants it.
