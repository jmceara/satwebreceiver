// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { HistoryPoint, SeriesHistory } from '../../../api/metricsHistory';
import { panelSeries } from './panelSeries';

const history = (kind: 'gauge' | 'counter', values: readonly (number | null)[]): SeriesHistory => ({
  name: 'x', unit: 'count', kind, latest: null, previous: null, summary: { min: null, mean: null, max: null, change: null },
  points: values.map((value, index): HistoryPoint => [index * 60, value, value, value, value]),
});

describe('the series of a panel', () => {
  it('draws a counter as its rate, and a reset or a missing value as a gap', () => {
    expect(panelSeries(history('counter', [0, 60, 180, 10, null, 70])).values).toEqual([null, 1, 2, null, null, null]);
    expect(panelSeries(history('counter', [0, 1]), 3600).values).toEqual([null, 60]);
  });

  it('keeps a level, in the unit asked for', () => {
    expect(panelSeries(history('gauge', [3_000_000, null]), 1, 1e-6).values).toEqual([3, null]);
  });

  it('joins what has no room by its mean', () => {
    const joined = panelSeries(history('gauge', Array.from({ length: 300 }, (_, index) => index)));
    expect(joined.values).toHaveLength(150);
    expect(joined.values[0]).toBe(0.5);
    expect(panelSeries(undefined).times).toEqual([]);
  });
});
