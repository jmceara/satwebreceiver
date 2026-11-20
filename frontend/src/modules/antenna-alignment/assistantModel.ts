// SPDX-License-Identifier: GPL-3.0-or-later

import type { AlignmentEntry, AlignmentSignal, Pointing, SdrDevice, SdrDeviceStatus } from '../../api/types';
import { decoderPercent, spectrumPercent, viterbiPerFrame } from './fieldQuality';

/** The eight steps of the alignment assistant, in order (`docs/requirements/antenna.md`). */
export const STEP_IDS = ['satellite', 'location', 'pointing', 'angles', 'signal', 'record', 'compare', 'best'] as const;
export type StepId = (typeof STEP_IDS)[number];

/** Number of steps. */
export const STEP_COUNT = STEP_IDS.length;

/** The text the completion summary starts with, so the assistant never counts its own summary as a recorded position. */
export const SUMMARY_PREFIX = '[assistant]';

/** The step of a stored number (1 to 8), or the first one for anything else. */
export function stepIdOf(step: number): StepId {
  return STEP_IDS[Math.min(Math.max(Math.trunc(step), 1), STEP_COUNT) - 1] ?? 'satellite';
}

// ---- the recorded positions ------------------------------------------------------------------

/** Where the quality of an entry comes from. */
export type ScoreSource = 'decoder' | 'spectrum';

/** An entry of the log with the quality score of its readings (`null` when it has none). */
export interface ScoredEntry {
  readonly entry: AlignmentEntry;
  /** 0 to 100, the scale of the field mode; `null` when the entry has no decoder error rate and no spectrum SNR. */
  readonly percent: number | null;
  readonly source: ScoreSource | null;
}

/**
 * The quality of a recorded entry, with the rule of the field mode: the decoder (the channel error rate as Viterbi
 * corrections per frame) when the entry has it, otherwise the SNR estimate of the spectrum; neither gives no score.
 * The synchronization state is not recorded with an entry, so a lost lock is not known here.
 */
export function scoreOf(entry: AlignmentEntry): { readonly percent: number; readonly source: ScoreSource } | null {
  const viterbi = viterbiPerFrame(entry.decoder?.channelErrorRatePercent ?? null);
  if (viterbi !== null) return { percent: decoderPercent(viterbi), source: 'decoder' };
  const snr = entry.spectrum?.snrDb;
  if (snr !== undefined && Number.isFinite(snr)) return { percent: spectrumPercent(snr), source: 'spectrum' };
  return null;
}

/** Whether an entry is a completion summary written by the assistant. */
export function isSummary(entry: AlignmentEntry): boolean {
  return entry.notes.startsWith(SUMMARY_PREFIX);
}

/**
 * The positions recorded in this session of the assistant: for the chosen satellite, recorded since the session started,
 * not the assistant's own summaries; newest first, each with its score.
 */
export function sessionEntries(entries: readonly AlignmentEntry[], satellite: string | null, startedAt: string | null): ScoredEntry[] {
  const since = startedAt === null ? Number.NEGATIVE_INFINITY : Date.parse(startedAt);
  return entries
    .filter((entry) => !isSummary(entry))
    .filter((entry) => satellite === null || entry.satellite === satellite)
    .filter((entry) => {
      const at = Date.parse(entry.recordedAt);
      return Number.isNaN(at) || Number.isNaN(since) || at >= since;
    })
    .sort((a, b) => b.id - a.id)
    .map((entry) => {
      const score = scoreOf(entry);
      return { entry, percent: score?.percent ?? null, source: score?.source ?? null };
    });
}

/**
 * The best alignment found: the highest score, and the most recent of equal scores. An entry with no score is never the
 * best, and nothing is the best when no entry has a score.
 */
export function bestOf(scored: readonly ScoredEntry[]): ScoredEntry | null {
  let best: ScoredEntry | null = null;
  for (const item of scored) {
    if (item.percent === null) continue;
    if (best === null || item.percent > (best.percent ?? -1) || (item.percent === best.percent && item.entry.id > best.entry.id)) best = item;
  }
  return best;
}

// ---- the pre-checks --------------------------------------------------------------------------

export type CheckState = 'ok' | 'info' | 'warning' | 'blocked';

/** One pre-check: what is checked, how it stands and the variant of its text. */
export interface Check {
  readonly id: 'station' | 'visible' | 'orbital' | 'receiver' | 'biasTee';
  readonly state: CheckState;
  /** The variant of the text: `antennaAlignment.assistant.checks.<id>.<variant>`. */
  readonly variant: string;
  readonly params?: Readonly<Record<string, string | number>>;
}

export function stationCheck(registered: boolean): Check {
  return registered ? { id: 'station', state: 'ok', variant: 'registered' } : { id: 'station', state: 'blocked', variant: 'none' };
}

/**
 * The checks of the pointing: whether the satellite is visible and whether its orbital data are fresh. `pointing` is `null`
 * when it has not been calculated, and `failure` the error code that stopped the calculation, if any.
 */
export function pointingChecks(pointing: Pointing | null, failure: string | null): Check[] {
  if (pointing === null) {
    const orbitalMissing = failure === 'pointing.no_position' || failure === 'pointing.no_orbital_elements';
    return [
      { id: 'visible', state: 'info', variant: 'unknown' },
      orbitalMissing ? { id: 'orbital', state: 'blocked', variant: 'missing' } : { id: 'orbital', state: 'info', variant: 'unknown' },
    ];
  }
  const { visibility, position } = pointing;
  const visible: Check =
    visibility.state === 'belowHorizon'
      ? { id: 'visible', state: 'blocked', variant: 'belowHorizon' }
      : visibility.state === 'belowMask'
        ? { id: 'visible', state: 'blocked', variant: 'belowMask', params: { mask: visibility.maskDeg } }
        : visibility.lowElevationWarning
          ? { id: 'visible', state: 'warning', variant: 'low', params: { threshold: visibility.lowElevationThresholdDeg } }
          : { id: 'visible', state: 'ok', variant: 'visible' };
  const elements = position.elements;
  const orbital: Check =
    position.source === 'nominal' || elements === null
      ? { id: 'orbital', state: 'info', variant: 'nominal' }
      : elements.ageState === 'warning'
        ? { id: 'orbital', state: 'warning', variant: 'old', params: { days: elements.warnAfterDays } }
        : { id: 'orbital', state: 'ok', variant: 'fresh' };
  return [visible, orbital];
}

/** Whether a receiver is open (connected or streaming). */
export function isOpen(device: SdrDevice): boolean {
  const { lifecycle } = device.availability;
  return lifecycle === 'connected' || lifecycle === 'streaming';
}

/**
 * The checks of the receiver: connected, tuned (a frequency applied to it, a band selected on its spectrum or a pipeline
 * decoding with it) and the Bias-T as the status reports it.
 */
export function receiverChecks(device: SdrDevice | null, status: SdrDeviceStatus | null, signal: AlignmentSignal | null): Check[] {
  if (device === null) return [{ id: 'receiver', state: 'blocked', variant: 'noDevice' }];
  if (!isOpen(device)) return [{ id: 'receiver', state: 'blocked', variant: 'notOpen' }];
  const frequency = status?.settings?.frequencyHz ?? null;
  const spectrum = signal?.spectrum.state;
  const decoding = signal?.decoder.state === 'available';
  const receiver: Check =
    frequency !== null
      ? { id: 'receiver', state: 'ok', variant: 'tuned', params: { mhz: frequency / 1e6 } }
      : decoding
        ? { id: 'receiver', state: 'ok', variant: 'pipeline' }
        : spectrum === 'measuring' || spectrum === 'waiting'
          ? { id: 'receiver', state: 'ok', variant: 'spectrum' }
          : { id: 'receiver', state: 'warning', variant: 'notTuned' };
  const bias = status?.biasTee;
  const biasCheck: Check =
    bias === undefined || bias.support === 'unknown'
      ? { id: 'biasTee', state: 'info', variant: 'unknown' }
      : bias.support === 'unsupported'
        ? { id: 'biasTee', state: 'info', variant: 'unsupported' }
        : bias.enabled === true
          ? { id: 'biasTee', state: 'warning', variant: 'on' }
          : bias.enabled === false
            ? { id: 'biasTee', state: 'info', variant: 'off' }
            : { id: 'biasTee', state: 'info', variant: 'unknown' };
  return [receiver, biasCheck];
}

/** Whether a set of checks lets the operator go on: nothing is blocked. */
export function noneBlocked(checks: readonly Check[]): boolean {
  return checks.every((check) => check.state !== 'blocked');
}
