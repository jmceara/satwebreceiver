// SPDX-License-Identifier: GPL-3.0-or-later

import type { AlignmentSignal } from '../../api/types';

/** Samples of the history chart: at four a second this is a little over a minute. */
export const HISTORY_LIMIT = 300;

/** Samples compared on each side of the trend (about two seconds at four a second): the recent ones against the ones before them. Long enough that the noise of single readings does not flip the word (owner review 2026-11-21). */
const TREND_SPAN = 8;
/** Fewest samples with a value for a trend to be said. */
const TREND_MINIMUM = 8;
/** Decibels the recent mean must differ from the earlier one to count as a change (the estimate is noisy). */
export const TREND_THRESHOLD_DB = 1;

export type Trend = 'rising' | 'falling' | 'steady' | 'unknown';

/** One reading of the history; `null` for a source that had no value at that moment (never zero). */
export interface SignalSample {
  /** Milliseconds since the epoch. */
  readonly time: number;
  readonly snrDb: number | null;
  readonly channelPowerDbfs: number | null;
  readonly errorRatePercent: number | null;
}

/** The history with `sample` added, the oldest dropped beyond [`HISTORY_LIMIT`]. */
export function pushSample(history: readonly SignalSample[], sample: SignalSample): SignalSample[] {
  const next = [...history, sample];
  return next.length > HISTORY_LIMIT ? next.slice(next.length - HISTORY_LIMIT) : next;
}

function mean(values: readonly number[]): number {
  return values.reduce((sum, value) => sum + value, 0) / values.length;
}

/**
 * Whether the signal is rising or falling: the mean of the most recent values against the mean of the
 * values before them, with a threshold (decibels by default; the field mode passes points of its
 * score) so that the noise of an estimate does not flip it. `unknown`
 * with too few values; a gap (`null`) is skipped, never read as zero.
 */
export function trendOf(values: readonly (number | null)[], threshold: number = TREND_THRESHOLD_DB): Trend {
  const present = values.filter((value): value is number => value !== null);
  if (present.length < TREND_MINIMUM) return 'unknown';
  const span = Math.min(TREND_SPAN, Math.floor(present.length / 2));
  const recent = mean(present.slice(-span));
  const before = mean(present.slice(-2 * span, -span));
  const change = recent - before;
  if (change > threshold) return 'rising';
  if (change < -threshold) return 'falling';
  return 'steady';
}

/** The highest value seen, or `null` when none was. */
export function bestOf(values: readonly (number | null)[]): number | null {
  let best: number | null = null;
  for (const value of values) if (value !== null && (best === null || value > best)) best = value;
  return best;
}

/**
 * Whether the decoder is synchronized: its counter of synchronized frames grew since the previous
 * reading. `null` when either reading is missing, so a decoder that does not publish it says nothing.
 */
export function synchronized(previous: AlignmentSignal | null, current: AlignmentSignal): boolean | null {
  const before = previous?.decoder.framesSynchronized.value ?? null;
  const now = current.decoder.framesSynchronized.value;
  if (before === null || now === null) return null;
  return now > before;
}

/** The decoder lock as the page follows it: the verdict and the reading it was judged on. */
export interface DecoderLock {
  readonly reference: AlignmentSignal | null;
  readonly synchronized: boolean | null;
}

export const NO_LOCK: DecoderLock = { reference: null, synchronized: null };

/**
 * The lock after a new reading. The page polls faster than the monitor samples the decoder (the poll
 * follows the interface update interval, the counter the monitoring interval of the profile), so
 * several readings carry the same sample of the counter. Such a reading says nothing new: the verdict
 * and its reference are kept, instead of reading an unchanged sample as a loss of lock (task 264).
 * A counter that does not grow across two different samples is still a loss of lock.
 */
export function lockAfter(lock: DecoderLock, current: AlignmentSignal): DecoderLock {
  const before = lock.reference?.decoder.framesSynchronized ?? null;
  const now = current.decoder.framesSynchronized;
  if (before !== null && now.sampledAt !== null && now.sampledAt === before.sampledAt && now.value === before.value) return lock;
  return { reference: current, synchronized: synchronized(lock.reference, current) };
}

/** Lowest and highest pitch of the audio tone, hertz. */
export const TONE_MIN_HZ = 200;
export const TONE_MAX_HZ = 1200;
const TONE_LOW_SNR_DB = 0;
const TONE_HIGH_SNR_DB = 30;

/** The pitch for an SNR: higher for a stronger signal, between 200 and 1200 Hz; `null` for no value (silence). */
export function toneFor(snrDb: number | null): number | null {
  if (snrDb === null || !Number.isFinite(snrDb)) return null;
  const position = Math.min(1, Math.max(0, (snrDb - TONE_LOW_SNR_DB) / (TONE_HIGH_SNR_DB - TONE_LOW_SNR_DB)));
  return Math.round(TONE_MIN_HZ + position * (TONE_MAX_HZ - TONE_MIN_HZ));
}

/** The reading of the history for a poll. */
export function sampleOf(signal: AlignmentSignal, at: number): SignalSample {
  return {
    time: at,
    snrDb: signal.spectrum.state === 'measuring' ? signal.spectrum.snrDb : null,
    channelPowerDbfs: signal.spectrum.state === 'measuring' ? signal.spectrum.channelPowerDbfs : null,
    errorRatePercent: signal.decoder.channelErrorRatePercent.value,
  };
}
