// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { HistoryPoint, SeriesHistory } from '../../api/metricsHistory';
import { buildChartModel, factsOf, hasValues, stackedOf, widerSteps, type ChartModelInput, type ChartSource } from './chartModel';

const point = (time: number, value: number | null): HistoryPoint => [time, value, value, value, value];
const NO_SUMMARY = { min: null, mean: null, max: null, change: null };

function history(name: string, kind: 'gauge' | 'counter', points: readonly HistoryPoint[], previous: readonly HistoryPoint[] | null = null): SeriesHistory {
  return {
    name,
    unit: 'x',
    kind,
    points,
    latest: null,
    summary: NO_SUMMARY,
    previous: previous === null ? null : { points: previous, summary: NO_SUMMARY },
  };
}

function source(name: string, unit: string, answer: SeriesHistory | undefined, kind: 'gauge' | 'counter' | null = 'gauge'): ChartSource {
  return { name, label: name.toUpperCase(), unit, kind, history: answer };
}

const BASE: Omit<ChartModelInput, 'sources'> = {
  kind: 'line',
  compare: false,
  rangeSeconds: 600,
  stepSeconds: 60,
  live: null,
  hidden: new Set(),
  previousLabel: 'previous',
  increaseLabel: 'increase',
};

describe('buildChartModel', () => {
  it('has no rows and no values without data', () => {
    const model = buildChartModel({ ...BASE, sources: [source('a', 'x', undefined, null)] });
    expect(model.missing).toEqual(['a']);
    expect(hasValues(model)).toBe(false);
  });

  it('keeps a single point, a constant series and negative values as they are', () => {
    const model = buildChartModel({ ...BASE, sources: [source('a', 'x', history('a', 'gauge', [point(60, -3)]))] });
    expect(model.data).toEqual([[60], [-3]]);
    expect(hasValues(model)).toBe(true);
  });

  it('draws a gap as null and never as zero', () => {
    const model = buildChartModel({ ...BASE, sources: [source('a', 'x', history('a', 'gauge', [point(0, 1), point(60, null), point(120, 2)]))] });
    expect(model.data[1]).toEqual([1, null, 2]);
  });

  it('draws a counter as its increase and says so in the label', () => {
    const model = buildChartModel({ ...BASE, sources: [source('c', 'count', history('c', 'counter', [point(0, 5), point(60, 9), point(120, 12)]), 'counter')] });
    expect(model.data[1]).toEqual([null, 4, 3]);
    expect(model.series[0]?.label).toBe('C (increase)');
  });

  it('draws counters in one minute when asked, whatever the step, with the gaps kept', () => {
    const points = [point(0, 5), point(75, 15), point(150, null), point(225, 40), point(300, 41)];
    const model = buildChartModel({ ...BASE, stepSeconds: 75, perMinute: true, increaseLabel: '', sources: [source('c', 'count', history('c', 'counter', points), 'counter')] });
    expect(model.data[1]?.[1]).toBe(8);
    expect(model.data[1]?.[2]).toBeNull();
    expect(model.data[1]?.[4]).toBe(0.8);
    expect(model.series[0]?.label).toBe('C');
  });

  it('adds the previous period as a dashed series on the same axis', () => {
    const model = buildChartModel({
      ...BASE,
      compare: true,
      sources: [source('a', 'x', history('a', 'gauge', [point(1000, 1), point(1060, 2)], [point(400, 7), point(460, 8)]))],
    });
    expect(model.series.map((entry) => entry.dash === true)).toEqual([false, true]);
    expect(model.data[2]).toEqual([7, 8]);
    expect(model.rows[1]?.previous).toBe(true);
  });

  it('switches a series off without losing its data', () => {
    const model = buildChartModel({ ...BASE, hidden: new Set(['a']), sources: [source('a', 'x', history('a', 'gauge', [point(0, 1)]))] });
    expect(model.series[0]?.hidden).toBe(true);
    expect(model.data[1]).toEqual([1]);
  });

  it('appends the live value to the open step, or as a new step after it', () => {
    const answer = history('a', 'gauge', [point(0, 1), point(60, 2)]);
    const replaced = buildChartModel({ ...BASE, sources: [source('a', 'x', answer)], live: { time: 90, values: new Map([['a', 5]]) } });
    expect(replaced.data[1]).toEqual([1, 5]);
    const appended = buildChartModel({ ...BASE, sources: [source('a', 'x', answer)], live: { time: 130, values: new Map([['a', 6]]) } });
    expect(appended.data[0]).toEqual([0, 60, 130]);
    expect(appended.data[1]).toEqual([1, 2, 6]);
  });

  it('adds nothing for a live measurement without a value', () => {
    const answer = history('a', 'gauge', [point(0, 1)]);
    const model = buildChartModel({ ...BASE, sources: [source('a', 'x', answer)], live: { time: 200, values: new Map([['a', null]]) } });
    expect(model.data[0]).toEqual([0]);
    expect(model.data[1]).toEqual([1]);
  });

  it('gives two units an axis each and leaves the third out, saying so', () => {
    const answer = (name: string) => history(name, 'gauge', [point(0, 1)]);
    const model = buildChartModel({
      ...BASE,
      sources: [source('a', 'dB', answer('a')), source('b', 'Hz', answer('b')), source('c', 'percent', answer('c'))],
    });
    expect(model.series.map((entry) => entry.scale)).toEqual(['y', 'y2']);
    expect(model.withoutAxis).toEqual(['c']);
  });

  it('knows a chart of percentages only', () => {
    const model = buildChartModel({ ...BASE, sources: [source('a', 'percent', history('a', 'gauge', [point(0, 1)]))] });
    expect(model.percentOnly).toBe(true);
  });

  it('summarises each series for the text alternative', () => {
    const model = buildChartModel({ ...BASE, sources: [source('a', 'x', history('a', 'gauge', [point(0, 1), point(60, 5), point(120, 3)]))] });
    expect(factsOf(model.rows)).toEqual([{ label: 'A', unit: 'x', latest: 3, min: 1, max: 5, mean: 3 }]);
  });
});

describe('the charts of style B', () => {
  const model = () =>
    buildChartModel({
      ...BASE,
      sources: [
        source('a', 'x', history('a', 'gauge', [point(0, 1), point(60, 3), point(120, 5), point(180, null), point(240, 9)])),
        source('b', 'x', history('b', 'gauge', [point(0, 10), point(60, 10), point(120, null), point(180, 10), point(240, 10)])),
      ],
    });

  it('joins the steps from the newest one back, with the mean of the values present', () => {
    const wide = widerSteps(model(), 3, false);
    expect(wide.times).toHaveLength(3);
    expect(wide.rows[0]?.values).toEqual([1, 4, 9]);
    expect(wide.rows[1]?.values).toEqual([10, 10, 10]);
    expect(widerSteps(model(), 50, false).times).toEqual(model().times);
  });

  it('stacks each series on the ones under it, with a gap where it has no value', () => {
    const { data } = stackedOf(model());
    expect(data[1]).toEqual([1, 3, 5, null, 9]);
    expect(data[2]).toEqual([11, 13, null, 10, 19]);
  });
});
