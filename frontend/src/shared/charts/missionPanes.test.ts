// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import type { SeriesHistory } from '../../api/metricsHistory';
import { missionRange, missionSplits } from '../../components/TimeSeriesChart';
import { buildChartModel, type ChartSource } from './chartModel';
import { extremesOf, panesOf } from './missionPanes';

vi.mock('uplot', async () => (await import('../../modules/dashboard/widgets/historyTesting')).fakeUplot([]));

const series = (name: string, base: number): SeriesHistory =>
  ({ name, unit: 'dB', kind: 'gauge', points: [0, 60, 120, 180].map((time) => [time, base - 1, base, base + 1, base]), previous: null, latest: null, summary: { min: null, max: null, mean: null, change: null } }) as unknown as SeriesHistory;
const NAMES = ['pipeline.snr_db', 'pipeline.signal_level_dbfs', 'cpu.usage_percent'];
const HISTORIES = new Map(NAMES.map((name, index) => [name, series(name, 10 * (index + 1))]));
const GROUPS = [['pipeline.snr_db', 'cpu.usage_percent'], ['pipeline.signal_level_dbfs']];

function modelOf(kind: 'line' | 'area' | 'bars', hidden: readonly string[] = []) {
  const sources = NAMES.map((name): ChartSource => ({ name, label: name, unit: 'dB', kind: 'gauge', history: HISTORIES.get(name) }));
  return buildChartModel({ sources, kind, compare: false, rangeSeconds: 900, stepSeconds: 60, live: null, hidden: new Set(hidden), previousLabel: '', increaseLabel: '', perMinute: false });
}

describe('the plots of a box of style A', () => {
  it('puts the series that share an axis in one plot, over the same times', () => {
    const model = modelOf('line');
    const panes = panesOf(model, GROUPS, 'line', HISTORIES);
    expect(panes.map((pane) => pane.series.length)).toEqual([2, 1]);
    for (const pane of panes) {
      expect(pane.data[0]).toBe(model.times);
      expect(new Set(pane.series.map((entry) => entry.scale))).toEqual(new Set(['y']));
    }
    // An axis of levels follows the values; one with a share starts at zero.
    expect(panes.map((pane) => pane.fromZero)).toEqual([true, false]);
  });

  it('drops the plot whose series are all off, and draws the series without a group in a plot of their own', () => {
    expect(panesOf(modelOf('line', ['pipeline.signal_level_dbfs']), GROUPS, 'line', HISTORIES)).toHaveLength(1);
    expect(panesOf(modelOf('line'), [['pipeline.snr_db']], 'line', HISTORIES).map((pane) => pane.series.length)).toEqual([1, 2]);
  });

  it('shows a level from its minimum to its maximum in bars and areas, and a share from zero', () => {
    const [mixed, level] = panesOf(modelOf('bars'), GROUPS, 'bars', HISTORIES);
    expect(mixed?.series.map((entry) => entry.kind)).toEqual(['span', 'bars']);
    // Times, then maximum and minimum.
    expect(level?.data.slice(1).map((column) => column.find((value) => value !== null))).toEqual([21, 19]);
    const [, band] = panesOf(modelOf('area'), GROUPS, 'area', HISTORIES);
    expect(band?.series[0]?.kind).toBe('band');
    expect(band?.data.slice(1).map((column) => column.find((value) => value !== null))).toEqual([20, 19, 21]);
  });

  it('joins the extremes of the points inside each wide step, and leaves a gap empty', () => {
    expect(extremesOf([0, 120, 240], series('x', 5))).toEqual({ low: [4, 4, null], high: [6, 6, null] });
  });
});

describe('the axis of style A', () => {
  it('leaves room around a level and starts at zero for the rest', () => {
    expect(missionRange(10, 20, false)).toEqual([8.8, 21.2]);
    expect(missionRange(10, 20, true)[0]).toBe(0);
    expect(missionRange(5, 5, false)).toEqual([4.85, 5.15]);
    expect(missionRange(null, null, true)).toEqual([0, 1]);
    expect(missionRange(0, 0, true)).toEqual([0, 1]);
  });
  it('draws round lines, about one for each 27 px', () => {
    expect(missionSplits(0, 1000, 200)).toEqual([0, 200, 400, 600, 800, 1000]);
    expect(missionSplits(4.7, 6.1, 100)).toEqual([5, 5.5, 6]);
    expect(missionSplits(3, 3, 100)).toEqual([3]);
  });
});
