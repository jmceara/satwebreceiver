// SPDX-License-Identifier: GPL-3.0-or-later

import type { ThresholdState } from '../../../shared/charts/historyModel';

/**
 * The proposed health score of ADR-044 decision 7, computed by the interface from real inputs over the last hour. It is an
 * **estimate**: it raises no alert and controls nothing.
 *
 * `score = max(0, 100 − loss − lock − margin − sync − computer)`
 */

export const REFERENCE_MER_DB = 9;
export const GOOD_FROM = 85;
export const FAIR_FROM = 50;

export type HealthPartId = 'loss' | 'lock' | 'margin' | 'sync' | 'computer';
export type HealthBand = 'good' | 'fair' | 'poor';

export interface HealthInputs {
  /** Pipelines running now; `null`: unknown. */
  readonly running: number | null;
  /** Increase of `pipeline.packets_received` and `pipeline.packets_lost` over the hour. */
  readonly packetsReceived: number | null;
  readonly packetsLost: number | null;
  /** Mean of `pipeline.locked` over the hour: the share of the samples locked, 0 to 1. */
  readonly lockedShare: number | null;
  /** Mean of `pipeline.mer_db` over the hour, dB. */
  readonly merDb: number | null;
  /** Increase of `pipeline.sync_losses` over the hour. */
  readonly syncLosses: number | null;
  /** Threshold state of processor, memory, temperature and storage; `null`: no value or no threshold. */
  readonly computer: readonly ThresholdState[];
}

export interface HealthPart {
  readonly id: HealthPartId;
  /** Points taken, whole; `null`: the part is not counted (no data). */
  readonly points: number | null;
}

export type NoScoreReason = 'noPipeline' | 'noLoss' | 'noLock';

export interface HealthScore {
  /** `null` without a score: see `reason`. */
  readonly score: number | null;
  readonly band: HealthBand | null;
  readonly reason: NoScoreReason | null;
  readonly parts: readonly HealthPart[];
  /** Share of the packets lost, percent (`L` of the formula), when known. */
  readonly lossPercent: number | null;
}

export function bandOf(score: number): HealthBand {
  return score >= GOOD_FROM ? 'good' : score >= FAIR_FROM ? 'fair' : 'poor';
}

export function computeHealth(input: HealthInputs): HealthScore {
  const received = input.packetsReceived;
  const lost = input.packetsLost;
  const total = received === null || lost === null ? null : received + lost;
  const lossPercent = total === null || total <= 0 || lost === null ? null : (lost / total) * 100;

  const loss = lossPercent === null ? null : Math.round(Math.min(40, 1.2 * lossPercent));
  const lock = input.lockedShare === null ? null : Math.round(20 * (1 - Math.min(1, Math.max(0, input.lockedShare))));
  const margin = input.merDb === null ? null : Math.round(Math.min(20, 2.2 * Math.max(0, REFERENCE_MER_DB - input.merDb)));
  const sync = input.syncLosses === null ? null : Math.round(Math.min(10, 1.6 * Math.max(0, input.syncLosses)));
  const computer =
    input.computer.length === 0
      ? null
      : Math.min(10, input.computer.reduce((sum, state) => sum + (state === 'error' ? 10 : state === 'warning' ? 4 : 0), 0));

  const parts: readonly HealthPart[] = [
    { id: 'loss', points: loss },
    { id: 'lock', points: lock },
    { id: 'margin', points: margin },
    { id: 'sync', points: sync },
    { id: 'computer', points: computer },
  ];
  const none = (reason: NoScoreReason): HealthScore => ({ score: null, band: null, reason, parts, lossPercent });
  if (input.running === null || input.running <= 0) return none('noPipeline');
  if (loss === null) return none('noLoss');
  if (lock === null) return none('noLock');
  const taken = parts.reduce((sum, part) => sum + (part.points ?? 0), 0);
  const score = Math.max(0, 100 - taken);
  return { score, band: bandOf(score), reason: null, parts, lossPercent };
}
