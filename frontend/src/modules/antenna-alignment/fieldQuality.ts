// SPDX-License-Identifier: GPL-3.0-or-later

import type { AlignmentSignal } from '../../api/types';

/**
 * The quality score of the field mode (task 260): one percentage an operator reads at arm's length
 * while turning the antenna. It is an **indicator**, not a calibrated measurement: it maps the
 * metrics the station has to a scale, and always says which one it used.
 *
 * - **Decoder** (a running pipeline publishes the channel error rate): the error rate is first
 *   expressed as Goestools shows it, Viterbi corrections per frame (rate × 16 384 channel symbols of
 *   a GOES HRIT frame), then mapped linearly from [`VITERBI_BEST`] (100 %) to [`VITERBI_WORST`]
 *   (0 %). A decoder that reports it lost synchronization is held below the fair threshold.
 * - **Spectrum** (otherwise): the SNR estimate of the selected band, mapped linearly from
 *   [`SNR_WORST_DB`] (0 %) to [`SNR_BEST_DB`] (100 %).
 * - Neither: no score (never zero).
 *
 * Documentation: docs/user-guide/antenna-alignment.md (field mode).
 */

/** Channel symbols of one GOES HRIT frame (8 192 bits at rate 1/2): the unit of Goestools' Viterbi count. */
export const SYMBOLS_PER_FRAME = 16_384;
/** Viterbi corrections per frame scored 100 %. */
export const VITERBI_BEST = 100;
/** Viterbi corrections per frame scored 0 % (Goestools rarely keeps lock above it). */
export const VITERBI_WORST = 2_000;
/** The figure Goestools users aim below. */
export const VITERBI_GOAL = 500;
/** SNR of the spectrum estimate scored 0 %, decibels. */
export const SNR_WORST_DB = 0;
/** SNR of the spectrum estimate scored 100 %, decibels. */
export const SNR_BEST_DB = 15;

/** Lower bounds, percent, of the words and colours; below `fair` is weak. */
export interface QualityThresholds {
  readonly fair: number;
  readonly good: number;
  readonly excellent: number;
}

/** Defaults: weak below 35 %, fair from 35 %, good from 65 %, excellent from 90 %. */
export const DEFAULT_THRESHOLDS: QualityThresholds = { fair: 35, good: 65, excellent: 90 };

export type QualityWord = 'weak' | 'fair' | 'good' | 'excellent';
/** `closed`: the receiver is not open, nothing is received and the score is 0 %. */
export type QualitySource = 'decoder' | 'spectrum' | 'closed';

export interface QualityScore {
  /** 0 to 100, whole. */
  readonly percent: number;
  readonly source: QualitySource;
}

function clampPercent(value: number): number {
  return Math.round(Math.min(100, Math.max(0, value)));
}

/** The score, whole percent, of a Viterbi count per frame (decoder source). */
export function decoderPercent(viterbi: number): number {
  return clampPercent((100 * (VITERBI_WORST - viterbi)) / (VITERBI_WORST - VITERBI_BEST));
}

/** The score, whole percent, of the SNR estimate in decibels (spectrum source). */
export function spectrumPercent(snrDb: number): number {
  return clampPercent((100 * (snrDb - SNR_WORST_DB)) / (SNR_BEST_DB - SNR_WORST_DB));
}

/** Goestools' figure for a channel error rate in percent: Viterbi corrections per frame; `null` without a rate. */
export function viterbiPerFrame(errorRatePercent: number | null): number | null {
  if (errorRatePercent === null || !Number.isFinite(errorRatePercent)) return null;
  return Math.round((errorRatePercent / 100) * SYMBOLS_PER_FRAME);
}

/**
 * The score of a reading. `synchronized` is the decoder lock as the page derives it (`null` when it
 * cannot say); `thresholds` cap a decoder without lock below `fair`. A receiver that is not open
 * scores 0 %: the decoder figures it still holds are from before it closed.
 */
export function qualityOf(
  signal: AlignmentSignal | null,
  synchronized: boolean | null,
  thresholds: QualityThresholds = DEFAULT_THRESHOLDS,
  receiverOpen = true,
): QualityScore | null {
  if (!receiverOpen) return { percent: 0, source: 'closed' };
  if (signal === null) return null;
  const viterbi = viterbiPerFrame(signal.decoder.channelErrorRatePercent.value);
  if (signal.decoder.state === 'available' && viterbi !== null) {
    const percent = decoderPercent(viterbi);
    return { percent: synchronized === false ? Math.min(percent, Math.max(0, thresholds.fair - 1)) : percent, source: 'decoder' };
  }
  const { spectrum } = signal;
  if (spectrum.state === 'measuring' && spectrum.snrDb !== null && Number.isFinite(spectrum.snrDb)) {
    return { percent: spectrumPercent(spectrum.snrDb), source: 'spectrum' };
  }
  return null;
}

/** The word of a percentage. */
export function wordOf(percent: number, thresholds: QualityThresholds = DEFAULT_THRESHOLDS): QualityWord {
  if (percent >= thresholds.excellent) return 'excellent';
  if (percent >= thresholds.good) return 'good';
  if (percent >= thresholds.fair) return 'fair';
  return 'weak';
}

/** Whether a set of thresholds is usable: whole percentages, increasing, between 1 and 100. */
export function thresholdsValid(value: QualityThresholds): boolean {
  const all = [value.fair, value.good, value.excellent];
  return all.every((n) => Number.isInteger(n) && n >= 1 && n <= 100) && value.fair < value.good && value.good < value.excellent;
}

const STORAGE_KEY = 'swr.alignment.fieldThresholds';

/** The thresholds this browser keeps; the defaults when none were kept or the storage cannot be read. */
export function loadThresholds(storage: Pick<Storage, 'getItem'> | null = safeStorage()): QualityThresholds {
  try {
    const text = storage?.getItem(STORAGE_KEY) ?? null;
    if (text === null) return DEFAULT_THRESHOLDS;
    const parsed: unknown = JSON.parse(text);
    if (typeof parsed !== 'object' || parsed === null) return DEFAULT_THRESHOLDS;
    const { fair, good, excellent } = parsed as Record<string, unknown>;
    const value = { fair, good, excellent } as QualityThresholds;
    return thresholdsValid(value) ? value : DEFAULT_THRESHOLDS;
  } catch {
    return DEFAULT_THRESHOLDS;
  }
}

/** Keeps the thresholds in this browser; `false` when the storage refused. */
export function saveThresholds(value: QualityThresholds, storage: Pick<Storage, 'setItem'> | null = safeStorage()): boolean {
  if (!thresholdsValid(value) || storage === null) return false;
  try {
    storage.setItem(STORAGE_KEY, JSON.stringify(value));
    return true;
  } catch {
    return false;
  }
}

function safeStorage(): Storage | null {
  try {
    return typeof window === 'undefined' ? null : window.localStorage;
  } catch {
    return null;
  }
}
