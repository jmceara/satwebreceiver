// SPDX-License-Identifier: GPL-3.0-or-later

import type { SdrCapabilities, SdrGainRequest, SdrSettingsRequest, SdrValueSet } from '../../api/types';

/** Sample rate asked for first: wide enough to see a weather-satellite channel with its surroundings. */
export const FIRST_SAMPLE_RATE_SPS = 2_400_000;
/** Overall gain asked for first, decibels: a modest value that does not overload a strong signal. */
const FIRST_OVERALL_GAIN_DB = 20;

/** The value of the set closest to `target` (and, for a range with a step, on its grid). */
export function nearestValue(set: SdrValueSet, target: number): number | null {
  let best: number | null = null;
  const consider = (value: number) => {
    if (best === null || Math.abs(value - target) < Math.abs(best - target)) best = value;
  };
  if (set.kind === 'list') {
    set.values.forEach(consider);
  } else {
    for (const { min, max, step } of set.ranges) {
      const clamped = Math.min(max, Math.max(min, target));
      if (step === null || step <= 0) {
        consider(clamped);
      } else {
        const snapped = min + Math.round((clamped - min) / step) * step;
        consider(Math.min(max, snapped));
      }
    }
  }
  return best;
}

/** The smallest value of a set. */
function lowest(set: SdrValueSet): number | null {
  const values = set.kind === 'list' ? set.values : set.ranges.map((range) => range.min);
  return values.length === 0 ? null : Math.min(...values);
}

/**
 * The gain of a first configuration, in the form the device supports: an overall level, else the
 * first preset at index 0, else every stage at its lowest level. `null` when the device offers none.
 */
export function firstGain(capabilities: SdrCapabilities): SdrGainRequest | null {
  const { overall, presets, stages } = capabilities.gain;
  if (overall !== null) {
    const db = nearestValue(overall, FIRST_OVERALL_GAIN_DB);
    if (db !== null) return { overallDb: db };
  }
  const preset = presets[0];
  if (preset !== undefined) return { preset: preset.name, index: 0 };
  if (stages.length > 0) {
    const levels: ({ stage: string; db: number } | { stage: string; index: number })[] = [];
    for (const stage of stages) {
      if (stage.scale.kind === 'decibels') {
        const db = lowest(stage.scale.values);
        if (db === null) return null;
        levels.push({ stage: stage.name, db });
      } else {
        levels.push({ stage: stage.name, index: 0 });
      }
    }
    return { stages: levels };
  }
  return null;
}

/**
 * The first configuration of a device that was never configured (the settings request needs the
 * frequency, the sample rate and the gain together), from what the device reports it supports.
 * `null` when the capabilities leave no valid choice.
 */
export function firstConfiguration(capabilities: SdrCapabilities, frequencyHz: number): SdrSettingsRequest | null {
  const sampleRate = nearestValue(capabilities.sampleRates, FIRST_SAMPLE_RATE_SPS);
  const gain = firstGain(capabilities);
  if (sampleRate === null || gain === null) return null;
  return { frequencyHz, sampleRateSps: sampleRate, gain };
}

/** Whether the device accepts `hertz` as a center frequency. */
export function acceptsFrequency(set: SdrValueSet, hertz: number): boolean {
  if (set.kind === 'list') return set.values.includes(hertz);
  return set.ranges.some((range) => hertz >= range.min && hertz <= range.max);
}
