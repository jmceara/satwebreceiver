// SPDX-License-Identifier: GPL-3.0-or-later

import type { SeriesHistory } from '../../api/metricsHistory';
import type { ChartData, ChartSeries } from '../../components/TimeSeriesChart';
import type { ChartModel } from './chartModel';

/** The colours of style A (approved mockup, task 412). */
export const MISSION_COLORS: readonly string[] = ['--mission-1', '--mission-2', '--mission-3', '--acc-identity', '--acc-error'];

/** The colours of style C (approved mockup, task 414). */
export const CHAIN_COLORS: readonly string[] = ['--signal-1', '--signal-2', '--signal-3', '--acc-identity', '--acc-error'];

/** Measurements of a level: zero says nothing about them, so their axis follows the values and a bar goes from the minimum to the maximum. */
const LEVELS: ReadonlySet<string> = new Set([
  'pipeline.snr_db', 'pipeline.mer_db', 'pipeline.signal_level_dbfs', 'pipeline.carrier_offset_hz', 'temperature.cpu_celsius', 'pipeline.processing_ratio_percent', 'storage.volume0_used_percent',
]);

export function isLevel(name: string): boolean {
  return LEVELS.has(name);
}

/** One plot of a box: some of its series over the shared axis of times. */
export interface PlotPane {
  readonly names: readonly string[];
  readonly series: readonly ChartSeries[];
  readonly data: ChartData;
  readonly fromZero: boolean;
}

/** The lowest and the highest value of a series inside each step of the model, from the points of the history. */
export function extremesOf(times: readonly number[], history: SeriesHistory | undefined): { readonly low: (number | null)[]; readonly high: (number | null)[] } {
  const low: (number | null)[] = times.map(() => null);
  const high: (number | null)[] = times.map(() => null);
  let step = 0;
  for (const [time, min, , max] of history?.points ?? []) {
    if (times[0] === undefined || time < times[0]) continue;
    while (step + 1 < times.length && (times[step + 1] ?? Infinity) <= time) step += 1;
    if (min !== null) low[step] = Math.min(low[step] ?? Infinity, min);
    if (max !== null) high[step] = Math.max(high[step] ?? -Infinity, max);
  }
  return { low, high };
}

/**
 * The plots of a box of style A, one for each group of series that share an axis (task 412). A series that is switched off leaves its
 * plot, and a plot without a series is not drawn. In the area and bars views a level shows its minimum and maximum.
 */
export function panesOf(model: ChartModel, groups: readonly (readonly string[])[], view: 'line' | 'area' | 'bars', histories: ReadonlyMap<string, SeriesHistory>): readonly PlotPane[] {
  const grouped = new Set(groups.flat());
  const rest = [...new Set(model.rows.map((row) => row.name))].filter((name) => !grouped.has(name));
  return [...groups, ...(rest.length > 0 ? [rest] : [])].flatMap((names): readonly PlotPane[] => {
    const series: ChartSeries[] = [];
    const data: (readonly (number | null)[])[] = [model.times];
    model.rows.forEach((row, index) => {
      const entry = model.series[index];
      if (entry === undefined || row.hidden || !names.includes(row.name)) return;
      const base = { ...entry, scale: 'y' as const };
      if (row.previous || view === 'line') {
        series.push({ ...base, kind: 'line' });
        data.push(row.values);
      } else if (isLevel(row.name)) {
        const { low, high } = extremesOf(model.times, histories.get(row.name));
        // The step of the live value may be newer than the history.
        const lowest = low.map((value, at) => value ?? row.values[at] ?? null);
        const highest = high.map((value, at) => value ?? row.values[at] ?? null);
        series.push({ ...base, kind: view === 'area' ? 'band' : 'span' });
        if (view === 'area') data.push(row.values, lowest, highest);
        else data.push(highest, lowest);
      } else {
        series.push({ ...base, kind: view });
        data.push(row.values);
      }
    });
    return series.length === 0 ? [] : [{ names, series, data, fromZero: !names.every(isLevel) }];
  });
}

/** The number of steps style A counts images in, for each range: 1, 5 and 30 minutes, 1 and 6 hours. */
export const IMAGE_STEPS = { '15m': 15, '1h': 12, '6h': 12, '24h': 24, '7d': 28 } as const;
