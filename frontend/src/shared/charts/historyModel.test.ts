// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { HistoryPoint } from '../../api/metricsHistory';
import { alignPrevious, counterIncreases, deltaOf, endsOf, formatSigned, formatWithUnit, sparklineShape, thresholdState, trendOf, valuesOf } from './historyModel';

const format = (value: number, options?: Intl.NumberFormatOptions) => new Intl.NumberFormat('en', options).format(value);
const point = (time: number, value: number | null): HistoryPoint => [time, value, value, value, value];

describe('valuesOf and counterIncreases', () => {
  it('keeps a gap as null and never turns it into zero', () => {
    expect(valuesOf([point(0, 1), point(60, null), point(120, 3)]).values).toEqual([1, null, 3]);
  });
  it('draws a counter as its increase and a reset as a gap, never a negative increase', () => {
    const points = [point(0, 10), point(60, 14), point(120, 2), point(180, 5)];
    expect(counterIncreases(points).values).toEqual([null, 4, null, 3]);
  });
  it('has no increase across a gap', () => {
    expect(counterIncreases([point(0, 1), point(60, null), point(120, 4)]).values).toEqual([null, null, null]);
  });
});

describe('alignPrevious', () => {
  it('moves the previous period onto the steps of the current one', () => {
    const current = [1000, 1060, 1120];
    const previous = { times: [100, 160, 220], values: [1, 2, 3] };
    expect(alignPrevious(current, previous, 900, 60)).toEqual([1, 2, 3]);
  });
  it('leaves a gap where the previous period has nothing near', () => {
    expect(alignPrevious([1000, 1060, 1120], { times: [100], values: [7] }, 900, 60)).toEqual([7, null, null]);
  });
  it('gives only gaps without a previous period', () => {
    expect(alignPrevious([1, 2], { times: [], values: [] }, 10, 1)).toEqual([null, null]);
  });
});

describe('deltaOf', () => {
  const summary = { min: 1, mean: 5, max: 9, change: 114 };
  it('is the increase for a counter', () => {
    expect(deltaOf({ kind: 'counter', summary, previous: null })).toEqual({ kind: 'increase', amount: 114 });
  });
  it('is the mean against the previous mean for a gauge', () => {
    const previous = { points: [], summary: { min: 0, mean: 4, max: 8, change: 0 } };
    expect(deltaOf({ kind: 'gauge', summary, previous })).toEqual({ kind: 'againstPrevious', amount: 1 });
  });
  it('is the change when there is no previous period, and nothing when there is none', () => {
    expect(deltaOf({ kind: 'gauge', summary, previous: null })).toEqual({ kind: 'change', amount: 114 });
    expect(deltaOf({ kind: 'gauge', summary: { ...summary, change: null }, previous: null })).toBeNull();
  });
});

describe('thresholdState', () => {
  it('colours only a measurement that has thresholds', () => {
    expect(thresholdState(95, null)).toBeNull();
    expect(thresholdState(null, { warning: 80, error: 90 })).toBeNull();
  });
  it('reads rising thresholds', () => {
    const limits = { warning: 80, error: 90 };
    expect([70, 85, 95].map((value) => thresholdState(value, limits))).toEqual(['ok', 'warning', 'error']);
  });
  it('reads falling thresholds (a low value is the problem)', () => {
    const limits = { warning: 20, error: 10 };
    expect([30, 15, 5].map((value) => thresholdState(value, limits))).toEqual(['ok', 'warning', 'error']);
  });
});

describe('trend and ends', () => {
  it('finds the first and the last value across gaps', () => {
    expect(endsOf([null, 2, null, 5, null])).toEqual({ first: 2, last: 5 });
    expect(endsOf([null])).toEqual({ first: null, last: null });
  });
  it('calls a very small change steady', () => {
    expect(trendOf(100, 100.2)).toBe('flat');
    expect(trendOf(100, 120)).toBe('up');
    expect(trendOf(100, 50)).toBe('down');
    expect(trendOf(null, 3)).toBeNull();
  });
});

describe('text of a value', () => {
  it('writes the unit, binary sizes and durations', () => {
    expect(formatWithUnit(12.34, 'percent', format)).toBe('12.3 %');
    expect(formatWithUnit(48.5, 'celsius', format)).toBe('48.5 °C');
    expect(formatWithUnit(2048, 'bytes', format)).toBe('2 KiB');
    expect(formatWithUnit(93_784, 's', format)).toBe('1 d 2 h');
    expect(formatWithUnit(null, 'percent', format)).toBe('—');
  });
  it('writes the sign of a change', () => {
    expect(formatSigned(114, 'count', format)).toBe('+114');
    expect(formatSigned(-0.5, 'dB', format)).toBe('−0.5 dB');
  });
});

describe('sparklineShape', () => {
  it('draws nothing without a value', () => {
    expect(sparklineShape([], 120, 32)).toBeNull();
    expect(sparklineShape([null, null], 120, 32)).toBeNull();
  });
  it('draws a lone point as a dot', () => {
    const shape = sparklineShape([4], 120, 32);
    expect(shape?.paths).toEqual([]);
    expect(shape?.dots).toHaveLength(1);
  });
  it('draws a constant series as a straight line in the middle', () => {
    const shape = sparklineShape([5, 5, 5], 120, 32);
    expect(shape?.paths).toHaveLength(1);
    expect(shape?.paths[0]).toMatch(/^M2 16 L60 16 L118 16$/);
  });
  it('ends the line at a gap: two segments and no line across it', () => {
    const shape = sparklineShape([1, 2, null, 3, 4], 120, 32);
    expect(shape?.paths).toHaveLength(2);
  });
  it('handles negative values and huge ranges', () => {
    const shape = sparklineShape([-5, 0, 1e12], 120, 32);
    expect(shape?.min).toBe(-5);
    expect(shape?.max).toBe(1e12);
    expect(shape?.paths[0]).not.toMatch(/NaN|Infinity/);
  });
});
