// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { HistoryPoint, SeriesHistory } from '../../../api/metricsHistory';
import { changeOf, digitsOf, increaseBetween, keyFigure, risesOf } from './keyFigures';
import { PACKET_LOSS } from './packetLoss';
import { clampWindow, MIN_WINDOW_S, zoomedBy } from './zoomWindow';

const END = 1_000_000;
/** One point a minute for `minutes`, the last one at `END`. */
function history(kind: 'counter' | 'gauge', minutes: number, at: (minute: number) => number | null): SeriesHistory {
  const points = Array.from({ length: minutes }, (_, index): HistoryPoint => {
    const value = at(index);
    return [END - (minutes - 1 - index) * 60, value, value, value, value];
  });
  const answer: unknown = { name: 'x', unit: 'count', kind, points, previous: null, latest: { time: END, value: points.at(-1)?.[4] ?? 0 }, summary: { min: null, max: null, mean: null, change: null } };
  return answer as SeriesHistory;
}

describe('the key figures of style A', () => {
  it('counts a counter over the last hour and over the hour before it', () => {
    // Two images a minute in the last hour, one before it.
    const images = history('counter', 121, (minute) => (minute <= 60 ? minute : 60 + (minute - 60) * 2));
    expect(keyFigure('pipeline.images_received', new Map([['pipeline.images_received', images]]), 9_999)).toEqual({ value: 120, before: 60 });
  });

  it('leaves the step of a counter that was reset out, and has no figure without points', () => {
    expect(increaseBetween([[0, 5, 5, 5, 5], [60, 8, 8, 8, 8], [120, 1, 1, 1, 1], [180, 4, 4, 4, 4]], 0, 180)).toBe(6);
    expect(increaseBetween([], 0, 60)).toBeNull();
    expect(keyFigure('cpu.usage_percent', new Map(), null)).toEqual({ value: null, before: null });
  });

  it('has the loss of the last minutes, not the one since the start', () => {
    const received = history('counter', 121, (minute) => minute * 90);
    // Half of the packets lost until the last ten minutes, a tenth in them.
    const lost = history('counter', 121, (minute) => (minute <= 110 ? minute * 90 : 9_900 + (minute - 110) * 10));
    const figure = keyFigure(PACKET_LOSS, new Map([['pipeline.packets_received', received], ['pipeline.packets_lost', lost]]), null);
    expect(figure.value).toBeCloseTo(10);
    expect(figure.before).toBeCloseTo(50);
  });

  it('compares a level with its mean of an hour before', () => {
    const snr = history('gauge', 121, (minute) => (minute < 70 ? 4 : 5));
    expect(keyFigure('pipeline.snr_db', new Map([['pipeline.snr_db', snr]]), 5.5)).toEqual({ value: 5.5, before: 4 });
  });

  it('gives a colour only to a change that matters, by whether more is better', () => {
    expect(changeOf('pipeline.snr_db', { value: 5, before: 4 })).toEqual({ direction: 'up', amount: 1, tone: 'good' });
    expect(changeOf(PACKET_LOSS, { value: 9, before: 4 })).toEqual({ direction: 'up', amount: 5, tone: 'bad' });
    expect(changeOf('pipeline.snr_db', { value: 5.1, before: 5 })?.tone).toBeNull();
    expect(changeOf('pipeline.snr_db', { value: 5.001, before: 5 })?.direction).toBe('steady');
    expect(changeOf('pipeline.carrier_offset_hz', { value: 900, before: 1 })?.tone).toBeNull();
    expect(changeOf('pipeline.snr_db', { value: 5, before: null })).toBeNull();
    expect(digitsOf('pipeline.frames_decoded')).toBeNull();
  });

  it('finds the moments at which a counter grew', () => {
    const losses = history('counter', 5, (minute) => [3, 3, 4, null, 7][minute] ?? null);
    expect(risesOf(losses)).toEqual([{ time: END - 120, count: 1 }, { time: END, count: 3 }]);
    expect(risesOf(undefined)).toEqual([]);
  });
});

describe('the window of the page', () => {
  const whole = [0, 3_600] as const;
  it('stays in the range, is not shorter than two minutes, and is no zoom when it is nearly everything', () => {
    expect(clampWindow(-500, 500, whole)).toEqual([0, 1_000]);
    expect(clampWindow(1_800, 1_801, whole)).toEqual([1_800.5 - MIN_WINDOW_S / 2, 1_800.5 + MIN_WINDOW_S / 2]);
    expect(clampWindow(10, 3_595, whole)).toBeNull();
  });
  it('is halved at the newest end first and then around its middle, and doubled back to the whole', () => {
    expect(zoomedBy(0.5, null, whole)).toEqual([1_800, 3_600]);
    expect(zoomedBy(0.5, [1_800, 3_600], whole)).toEqual([2_250, 3_150]);
    expect(zoomedBy(2, [1_800, 3_600], whole)).toBeNull();
    expect(zoomedBy(2, null, whole)).toBeNull();
  });
});
