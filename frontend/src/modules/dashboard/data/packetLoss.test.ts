// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { SeriesHistory } from '../../../api/metricsHistory';
import { info, measurement, seriesOf } from '../widgets/historyTesting';
import { livePacketLoss, lossShare, packetLossHistory, packetLossInfo, PACKET_LOSS } from './packetLoss';

const received = 'pipeline.packets_received';
const lost = 'pipeline.packets_lost';
const both = (a: Parameters<typeof seriesOf>[3], b: Parameters<typeof seriesOf>[3]) =>
  new Map<string, SeriesHistory>([
    [received, seriesOf(received, 'count', 'counter', a)],
    [lost, seriesOf(lost, 'count', 'counter', b)],
  ]);

describe('the share of the packets lost', () => {
  it('is lost over all the packets, and nothing without packets or without one of the counters', () => {
    expect(lossShare(75, 25)).toBe(25);
    expect(lossShare(0, 0)).toBeNull();
    expect(lossShare(null, 5)).toBeNull();
    expect(lossShare(5, null)).toBeNull();
  });

  it('is offered as a series only when the station keeps both counters', () => {
    const entries = [info(received, 'count', 'counter'), info(lost, 'count', 'counter')] as const;
    expect(packetLossInfo(new Map(entries.map((entry) => [entry.name, entry])))).toMatchObject({ name: PACKET_LOSS, unit: 'percent', kind: 'gauge', provenance: 'calculated' });
    expect(packetLossInfo(new Map([[received, entries[0]]]))).toBeNull();
  });

  it('takes the increase of each step, leaves a gap where a counter went back, and weighs the period by its packets', () => {
    const answer = packetLossHistory(both({ values: [0, 90, 180, 10, 60], change: 230 }, { values: [0, 10, 20, 0, 50], change: 70 }));
    expect(answer?.points.map((point) => point[2])).toEqual([null, 10, 10, null, 50]);
    expect(answer?.summary).toEqual({ min: 10, max: 50, mean: (100 * 70) / 300, change: null });
    expect(answer?.previous).toBeNull();
  });

  it('has no history without one of the counters', () => {
    const series = both({ values: [0, 1] }, { values: [0, 1] });
    series.delete(lost);
    expect(packetLossHistory(series)).toBeUndefined();
  });

  it('reads the counters since the start from the snapshot, and never takes an absent one for zero', () => {
    const live = new Map([measurement(received, 80), measurement(lost, 20)].map((entry) => [entry.name, entry]));
    expect(livePacketLoss((name) => live.get(name))).toBe(20);
    live.set(lost, measurement(lost, null));
    expect(livePacketLoss((name) => live.get(name))).toBeNull();
  });
});
