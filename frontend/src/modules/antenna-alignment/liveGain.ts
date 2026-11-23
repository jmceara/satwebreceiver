// SPDX-License-Identifier: GPL-3.0-or-later

import type { SdrAppliedGain, SdrCapabilities, SdrDevice, SdrDeviceStatus, SdrGainRequest, SdrValueSet } from '../../api/types';
import { gainModes, setMaximum, setMinimum, setStep } from '../configuration/sdrEntry';

/**
 * The live gain of the field mode (task 260): which gain control of the running receiver the minus
 * and plus buttons move, its limits and its step, all taken from the capabilities the open device
 * declares and the gain it reports as applied. Nothing is assumed: a receiver without a declared
 * gain, or one whose capabilities were never read, has no control. Since task 262 (ADR-029) the gain
 * may also change while a pipeline receives, when the device's `owner.liveSettings` allows it.
 */

/** Why the buttons cannot change the gain now. */
export type GainLock =
  /** No receiver is selected. */
  | 'noDevice'
  /** The receiver is not open. */
  | 'notOpen'
  /** Its capabilities were never read: the limits are not known. */
  | 'capabilitiesUnknown'
  /** It declares no gain the station can set. */
  | 'noGain'
  /** It was never configured: the SDR Manager sets its first settings. */
  | 'notConfigured'
  /**
   * A running pipeline reads it and the station does not let the gain change under it now (a server
   * before ADR-029 that names no live setting, or one that leaves the gain out).
   */
  | 'pipeline'
  /** Its automatic gain control is on. */
  | 'agc'
  /** It streams and its driver does not accept a gain change while streaming. */
  | 'streaming';

/** The gain control the buttons move. */
export interface GainControl {
  /** `overall` gain, one named `stage`, or the index of a `preset`. */
  readonly kind: 'overall' | 'stage' | 'preset';
  /** The stage or preset name; `null` for the overall gain. */
  readonly name: string | null;
  readonly unit: 'dB' | 'index';
  readonly min: number;
  readonly max: number;
  /** The value the device reports as applied. */
  readonly current: number;
  /** The accepted decibel values; `null` for an index. */
  readonly values: SdrValueSet | null;
  /** The declared step; `null` for a list of values or a continuous range. */
  readonly step: number | null;
  /** A decibel range without a declared step: each press moves [`CONTINUOUS_STEP_DB`]. */
  readonly continuous: boolean;
}

export interface LiveGain {
  /** `null` when there is nothing to show (no device, not open, nothing declared, never configured). */
  readonly control: GainControl | null;
  /** `null` when the buttons may change the gain. */
  readonly lock: GainLock | null;
  /** The stages the operator may choose from, when the receiver applies its gain by stage. */
  readonly stages: readonly string[];
  /**
   * The pipeline that holds the device: with no lock the change applies to its running reception
   * (ADR-029); with the `pipeline` lock it is the reason.
   */
  readonly pipeline: string | null;
}

/** The move of one press on a decibel range that declares no step (stated on screen). */
export const CONTINUOUS_STEP_DB = 1;
/** Rounding tolerance of decibel values, as the HAL allows (1 mdB). */
const EPSILON = 1e-3;

/** Whether a device lifecycle is open (connected or streaming). */
export function isOpen(lifecycle: string | null): boolean {
  return lifecycle === 'connected' || lifecycle === 'streaming';
}

function rangeOf(min: number | null, max: number | null): { min: number; max: number } | null {
  return min === null || max === null ? null : { min, max };
}

function nothing(lock: GainLock, pipeline: string | null = null): LiveGain {
  return { control: null, lock, stages: [], pipeline };
}

function decibelControl(kind: 'overall' | 'stage', name: string | null, values: SdrValueSet, current: number): GainControl | null {
  const range = rangeOf(setMinimum(values), setMaximum(values));
  if (range === null) return null;
  const step = setStep(values);
  const continuous = values.kind === 'ranges' && values.ranges.every((r) => r.step === null || r.step <= 0);
  return { kind, name, unit: 'dB', ...range, current, values, step: continuous ? null : step, continuous };
}

/**
 * The control and its lock for a device. `stage` is the stage the operator chose (the first applied
 * stage otherwise).
 */
export function liveGainOf(
  device: SdrDevice | null,
  status: SdrDeviceStatus | null,
  capabilities: SdrCapabilities | null,
  stage: string | null = null,
): LiveGain {
  if (device === null) return nothing('noDevice');
  const lifecycle = status?.state.lifecycle ?? device.availability.lifecycle;
  if (!isOpen(lifecycle)) return nothing('notOpen');
  if (capabilities === null) return nothing('capabilitiesUnknown');
  const model = capabilities.gain;
  if (gainModes(model).length === 0) return nothing('noGain');
  const settings = status?.settings ?? null;
  if (settings?.gain === undefined) return nothing('notConfigured');
  const applied = settings.gain;

  let control: GainControl | null = null;
  let stages: string[] = [];
  if ('overallDb' in applied) {
    control = model.overall === null ? null : decibelControl('overall', null, model.overall, applied.overallDb);
  } else if ('preset' in applied) {
    const preset = model.presets.find((p) => p.name === applied.preset);
    control =
      preset === undefined
        ? null
        : { kind: 'preset', name: preset.name, unit: 'index', min: 0, max: preset.maxIndex, current: applied.index, values: null, step: 1, continuous: false };
  } else {
    stages = applied.stages.map((s) => s.stage).filter((name) => model.stages.some((declared) => declared.name === name));
    const name = stage !== null && stages.includes(stage) ? stage : (stages[0] ?? null);
    const declared = model.stages.find((s) => s.name === name);
    const level = applied.stages.find((s) => s.stage === name);
    if (declared !== undefined && level !== undefined) {
      if (declared.scale.kind === 'decibels' && level.db !== null) {
        control = decibelControl('stage', declared.name, declared.scale.values, level.db);
      } else if (declared.scale.kind === 'index' && level.index !== null) {
        control = { kind: 'stage', name: declared.name, unit: 'index', min: 0, max: declared.scale.max, current: level.index, values: null, step: 1, continuous: false };
      }
    }
  }
  if (control === null) return nothing('noGain');

  const owner = device.availability.owner;
  const pipeline = owner?.pipeline ?? null;
  let lock: GainLock | null = null;
  if ((settings.agc?.mode ?? null) !== null) lock = 'agc';
  else if (lifecycle === 'streaming' && !capabilities.streamingChanges.gain) lock = 'streaming';
  else if (pipeline !== null && !(owner?.liveSettings ?? []).includes('gain')) lock = 'pipeline';
  return { control, lock, stages, pipeline };
}

/**
 * The next value the receiver accepts from the current one, one press up (`1`) or down (`-1`), by
 * its own step; `null` at its limit. A list moves to the neighbouring value; a stepped range to the
 * next point of its grid; a continuous range by [`CONTINUOUS_STEP_DB`], clamped to its ends.
 */
export function nextValue(control: GainControl, direction: 1 | -1): number | null {
  const { current } = control;
  if (control.values === null) {
    const next = Math.round(current) + direction;
    return next < control.min || next > control.max ? null : next;
  }
  const candidates: number[] = [];
  const set = control.values;
  if (set.kind === 'list') {
    candidates.push(...set.values);
  } else {
    for (const range of set.ranges) {
      if (range.step === null || range.step <= 0) {
        candidates.push(range.min, range.max, Math.min(range.max, Math.max(range.min, current + direction * CONTINUOUS_STEP_DB)));
      } else {
        const position = (current - range.min) / range.step;
        const index = direction > 0 ? Math.floor(position + EPSILON) + 1 : Math.ceil(position - EPSILON) - 1;
        const value = range.min + index * range.step;
        candidates.push(range.min, range.max, Math.min(range.max, Math.max(range.min, value)));
      }
    }
  }
  const beyond = candidates.filter((value) => (direction > 0 ? value > current + EPSILON : value < current - EPSILON));
  if (beyond.length === 0) return null;
  const next = direction > 0 ? Math.min(...beyond) : Math.max(...beyond);
  // Decibel grids built from decimal steps: keep three decimals, the resolution the HAL tolerates.
  return Math.round(next * 1000) / 1000;
}

/** The settings request that sets the control to `value`: only that control changes. */
export function requestFor(control: GainControl, value: number): SdrGainRequest {
  switch (control.kind) {
    case 'overall':
      return { overallDb: value };
    case 'preset':
      return { preset: control.name ?? '', index: value };
    case 'stage':
      return { stages: [control.unit === 'dB' ? { stage: control.name ?? '', db: value } : { stage: control.name ?? '', index: value }] };
  }
}

/** The settings request that puts back a whole applied gain (the restore). */
export function requestOfApplied(gain: SdrAppliedGain): SdrGainRequest | null {
  if ('overallDb' in gain) return { overallDb: gain.overallDb };
  if ('preset' in gain) return { preset: gain.preset, index: gain.index };
  const stages: ({ stage: string; db: number } | { stage: string; index: number })[] = [];
  for (const stage of gain.stages) {
    if (stage.db !== null) stages.push({ stage: stage.stage, db: stage.db });
    else if (stage.index !== null) stages.push({ stage: stage.stage, index: stage.index });
    else return null;
  }
  return stages.length === 0 ? null : { stages };
}

/** Whether two applied gains are the same setting (decibels within 1 mdB). */
export function sameGain(a: SdrAppliedGain | null | undefined, b: SdrAppliedGain | null | undefined): boolean {
  if (a === null || a === undefined || b === null || b === undefined) return (a ?? null) === (b ?? null);
  const near = (x: number | null, y: number | null) => (x === null || y === null ? x === y : Math.abs(x - y) <= EPSILON);
  if ('overallDb' in a) return 'overallDb' in b && near(a.overallDb, b.overallDb);
  if ('preset' in a) return 'preset' in b && a.preset === b.preset && a.index === b.index;
  if (!('stages' in b) || a.stages.length !== b.stages.length) return false;
  return a.stages.every((stage, i) => {
    const other = b.stages[i];
    return other !== undefined && other.stage === stage.stage && near(stage.db, other.db) && stage.index === other.index;
  });
}

/** Position of the current value between the limits, 0 to 1 (the range marker). */
export function positionOf(control: GainControl): number {
  if (control.max <= control.min) return 0;
  return Math.min(1, Math.max(0, (control.current - control.min) / (control.max - control.min)));
}
