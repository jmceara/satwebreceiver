// SPDX-License-Identifier: GPL-3.0-or-later

import type { SdrAppliedSettings, SdrCapabilities, SdrSettingsRequest } from '../../api/types';
import type { GainDraft } from '../configuration/sdrEntry';
import { gainModes } from '../configuration/sdrEntry';
import { firstGain, nearestValue } from '../spectrum/firstConfig';
import { draftOfApplied, requestOfDraft } from '../spectrum/gain';

/** Frequency a device that was never configured is offered first: the middle of the 137 MHz weather band. */
const FIRST_FREQUENCY_HZ = 137_500_000;
/** Sample rate a device that was never configured is offered first. */
const FIRST_SAMPLE_RATE_SPS = 2_400_000;

/** The values the controls show; `null` while a value is missing or not accepted. */
export interface ControlDraft {
  readonly frequencyHz: number | null;
  readonly sampleRateSps: number | null;
  /** `null`: the driver chooses (or the receiver has no bandwidth setting). */
  readonly bandwidthHz: number | null;
  /** `null` when the receiver has no gain the station can set. */
  readonly gain: GainDraft | null;
  /** The AGC mode, `null` for off. */
  readonly agc: string | null;
}

/**
 * The values of the controls: the settings the device reports as applied, or, for a device that was
 * never configured, the nearest values it accepts to a modest starting point (the operator changes
 * them before applying; nothing is sent until then).
 */
export function draftOf(applied: SdrAppliedSettings | null, capabilities: SdrCapabilities): ControlDraft {
  if (applied !== null) {
    return {
      frequencyHz: applied.frequencyHz,
      sampleRateSps: applied.sampleRateSps,
      bandwidthHz: capabilities.bandwidths === null ? null : applied.bandwidthHz,
      gain: gainModes(capabilities.gain).length === 0 ? null : draftOfApplied(applied.gain),
      agc: applied.agc?.mode ?? null,
    };
  }
  const first = firstGain(capabilities);
  return {
    frequencyHz: nearestValue(capabilities.frequencies, FIRST_FREQUENCY_HZ),
    sampleRateSps: nearestValue(capabilities.sampleRates, FIRST_SAMPLE_RATE_SPS),
    bandwidthHz: null,
    gain: first === null ? null : draftOfApplied(appliedOfRequest(first)),
    agc: null,
  };
}

/** The form of the applied gain that stands for a request (the first gain of a device never configured). */
function appliedOfRequest(request: NonNullable<ReturnType<typeof firstGain>>): NonNullable<SdrAppliedSettings['gain']> {
  if ('overallDb' in request || 'preset' in request) return request;
  return {
    stages: request.stages.map((stage) =>
      'db' in stage ? { stage: stage.stage, db: stage.db, index: null } : { stage: stage.stage, db: null, index: stage.index },
    ),
  };
}

/**
 * The settings request that takes the device from `applied` to `draft`: only the fields that
 * changed. A device that was never configured (`applied` is `null`) needs the frequency, the sample
 * rate and the gain together, so a draft without one of them gives `null`. An empty object means
 * nothing changed.
 */
export function changesOf(
  draft: ControlDraft,
  applied: SdrAppliedSettings | null,
  capabilities: SdrCapabilities,
): SdrSettingsRequest | null {
  const gain = draft.gain === null ? null : requestOfDraft(draft.gain);
  const request: { -readonly [K in keyof SdrSettingsRequest]: SdrSettingsRequest[K] } = {};
  if (applied === null) {
    if (draft.frequencyHz === null || draft.sampleRateSps === null || gain === null) return null;
    request.frequencyHz = draft.frequencyHz;
    request.sampleRateSps = draft.sampleRateSps;
    request.gain = gain;
    if (capabilities.bandwidths !== null && draft.bandwidthHz !== null) request.bandwidthHz = draft.bandwidthHz;
    if (capabilities.agcModes.length > 0 && draft.agc !== null) request.agc = { mode: draft.agc };
    return request;
  }
  if (draft.frequencyHz !== null && draft.frequencyHz !== applied.frequencyHz) request.frequencyHz = draft.frequencyHz;
  if (draft.sampleRateSps !== null && draft.sampleRateSps !== applied.sampleRateSps) {
    request.sampleRateSps = draft.sampleRateSps;
  }
  if (capabilities.bandwidths !== null && draft.bandwidthHz !== applied.bandwidthHz && draft.bandwidthHz !== null) {
    request.bandwidthHz = draft.bandwidthHz;
  }
  const appliedGain = gainModes(capabilities.gain).length === 0 ? null : draftOfApplied(applied.gain);
  const appliedGainRequest = appliedGain === null ? null : requestOfDraft(appliedGain);
  if (gain !== null && JSON.stringify(gain) !== JSON.stringify(appliedGainRequest)) request.gain = gain;
  if (capabilities.agcModes.length > 0 && draft.agc !== (applied.agc?.mode ?? null)) request.agc = { mode: draft.agc };
  return request;
}
