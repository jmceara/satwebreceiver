// SPDX-License-Identifier: GPL-3.0-or-later

import type { SeriesHistory } from '../../../api/metricsHistory';
import { counterIncreases, valuesOf, type SeriesValues } from '../../../shared/charts/historyModel';

/** Most points of a chart of a panel. */
const POINTS = 150;

/**
 * A series as a panel draws it: a level as it is, a counter as how fast it grew (`per` seconds: 1 for each second, 3 600 for each hour).
 * More points than the panel has room for are joined by their mean; a part without a value stays a gap.
 */
export function panelSeries(history: SeriesHistory | undefined, per = 1, factor = 1): SeriesValues {
  if (history === undefined) return { times: [], values: [] };
  const counter = history.kind === 'counter';
  const { times, values } = counter ? counterIncreases(history.points) : valuesOf(history.points);
  const scaled = values.map((value, index) => {
    if (value === null) return null;
    if (!counter) return value * factor;
    const seconds = (times[index] ?? 0) - (times[index - 1] ?? 0);
    return seconds <= 0 ? null : (value * per * factor) / seconds;
  });
  const size = Math.ceil(times.length / POINTS);
  if (size <= 1) return { times, values: scaled };
  const starts = Array.from({ length: Math.ceil(times.length / size) }, (_, index) => index * size);
  return {
    times: starts.map((start) => times[start] ?? 0),
    values: starts.map((start) => {
      const present = scaled.slice(start, start + size).filter((value): value is number => value !== null);
      return present.length === 0 ? null : present.reduce((sum, value) => sum + value, 0) / present.length;
    }),
  };
}
