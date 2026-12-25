// SPDX-License-Identifier: GPL-3.0-or-later

import type { HistoryPoint, HistoryPeriod, SeriesHistory, SeriesInfo } from '../../../api/metricsHistory';
import type { Measurement } from '../../../api/types';

/**
 * The share of the packets that was lost, percent: `lost ÷ (received + lost)`. The station counts both and publishes no share, so the
 * interface calculates it, for the cards and charts that name it like any other series (task 411).
 */
export const PACKET_LOSS = 'derived.packet_loss_percent';
export const PACKET_LOSS_SOURCES = ['pipeline.packets_received', 'pipeline.packets_lost'] as const;

export function lossShare(received: number | null, lost: number | null): number | null {
  if (received === null || lost === null || received + lost <= 0) return null;
  return (100 * lost) / (received + lost);
}

/** The catalogue entry, when the station keeps both counters. */
export function packetLossInfo(byName: ReadonlyMap<string, SeriesInfo>): SeriesInfo | null {
  const received = byName.get(PACKET_LOSS_SOURCES[0]);
  return received === undefined || !byName.has(PACKET_LOSS_SOURCES[1])
    ? null
    : { name: PACKET_LOSS, unit: 'percent', kind: 'gauge', provenance: 'calculated', thresholds: null, oldest: received.oldest };
}

function increase(points: readonly HistoryPoint[], index: number): number | null {
  const now = points[index]?.[4] ?? null;
  const before = points[index - 1]?.[4] ?? null;
  // A counter that went back was reset: the step is a gap.
  return now === null || before === null || now < before ? null : now - before;
}

function lossOf(received: HistoryPeriod, lost: HistoryPeriod): HistoryPeriod {
  const byTime = new Map(lost.points.map((point, index) => [point[0], index]));
  const points = received.points.map((point, index): HistoryPoint => {
    const other = byTime.get(point[0]);
    const share = other === undefined ? null : lossShare(increase(received.points, index), increase(lost.points, other));
    return [point[0], share, share, share, share];
  });
  const values = points.flatMap((point) => (point[2] === null ? [] : [point[2]]));
  return {
    points,
    summary: {
      min: values.length === 0 ? null : Math.min(...values),
      max: values.length === 0 ? null : Math.max(...values),
      // The share of all the packets of the period, not the mean of the steps: a quiet minute does not weigh as a busy one.
      mean: lossShare(received.summary.change, lost.summary.change),
      change: null,
    },
  };
}

export function packetLossHistory(series: ReadonlyMap<string, SeriesHistory>): SeriesHistory | undefined {
  const received = series.get(PACKET_LOSS_SOURCES[0]);
  const lost = series.get(PACKET_LOSS_SOURCES[1]);
  if (received === undefined || lost === undefined || received.kind === null || lost.kind === null) return undefined;
  const last = lossShare(received.latest?.value ?? null, lost.latest?.value ?? null);
  return {
    name: PACKET_LOSS,
    unit: 'percent',
    kind: 'gauge',
    ...lossOf(received, lost),
    latest: last === null || received.latest === null ? null : { time: received.latest.time, value: last },
    previous: received.previous === null || lost.previous === null ? null : lossOf(received.previous, lost.previous),
  };
}

/** The share since the pipelines started, from the counters of the live snapshot. */
export function livePacketLoss(measurement: (name: string) => Measurement | undefined): number | null {
  const [received, lost] = PACKET_LOSS_SOURCES.map((name) => {
    const entry = measurement(name);
    return entry === undefined || entry.provenance === 'unavailable' || typeof entry.value !== 'number' ? null : entry.value;
  });
  return lossShare(received ?? null, lost ?? null);
}
