// SPDX-License-Identifier: GPL-3.0-or-later

import type { HistoryPoint, SeriesHistory, SeriesKind } from '../../api/metricsHistory';
import type { ChartData, ChartSeries, ChartSeriesKind } from '../../components/TimeSeriesChart';
import { alignPrevious, counterIncreases, valuesOf, type SeriesValues } from './historyModel';

/**
 * From the answers of the history to what the chart draws and what the table lists (task 409). One axis of times;
 * a counter is drawn as its increase in each step (calculated by the interface, a reset is a gap); the previous
 * period is moved onto the same axis and drawn dashed; the live value is appended to the open step of a gauge.
 */

/** Colours of the series, tokens of the theme; the legend also names each series, so colour is never the only difference. */
export const SERIES_COLORS: readonly string[] = ['--series-1', '--series-2', '--acc-success', '--acc-identity', '--acc-error'];

export interface ChartSource {
  readonly name: string;
  /** Translated label of the series. */
  readonly label: string;
  readonly unit: string;
  readonly kind: SeriesKind | null;
  readonly history: SeriesHistory | undefined;
}

export interface LivePoint {
  /** Unix seconds of the snapshot. */
  readonly time: number;
  /** The value of each series now; absent or `null`: nothing to add. */
  readonly values: ReadonlyMap<string, number | null>;
}

export interface ChartModelInput {
  readonly sources: readonly ChartSource[];
  readonly kind: Exclude<ChartSeriesKind, 'step' | 'band'>;
  readonly compare: boolean;
  /** Seconds of the range: the previous period is moved forward by it. */
  readonly rangeSeconds: number;
  readonly stepSeconds: number;
  readonly live: LivePoint | null;
  readonly hidden: ReadonlySet<string>;
  /** Written after the label of the previous period. */
  readonly previousLabel: string;
  /** Written after the label of a counter; empty when the chart says it beside its title. */
  readonly increaseLabel: string;
  /** Counters are drawn as their increase in one minute instead of in one step. */
  readonly perMinute?: boolean;
}

/** A line of the table and of the legend: one drawn series. */
export interface ChartRow {
  readonly key: string;
  readonly name: string;
  readonly label: string;
  readonly unit: string;
  readonly previous: boolean;
  readonly counter: boolean;
  readonly color: string;
  readonly hidden: boolean;
  readonly values: readonly (number | null)[];
}

export interface ChartModel {
  readonly series: readonly ChartSeries[];
  readonly data: ChartData;
  readonly times: readonly number[];
  readonly rows: readonly ChartRow[];
  /** Names that are not drawn: a third unit has no axis. */
  readonly withoutAxis: readonly string[];
  /** Names the station keeps no history of. */
  readonly missing: readonly string[];
  /** Every series is percent: the axis is 0 to 100. */
  readonly percentOnly: boolean;
}

function valuesFor(history: SeriesHistory, counter: boolean): SeriesValues {
  return counter ? counterIncreases(history.points) : valuesOf(history.points, 'mean');
}

function previousValues(points: readonly HistoryPoint[], counter: boolean): SeriesValues {
  return counter ? counterIncreases(points) : valuesOf(points, 'mean');
}

/** The series on the axis of `times`, by time; a time that the series lacks is a gap. */
function onAxis(times: readonly number[], values: SeriesValues): (number | null)[] {
  if (values.times.length === times.length && values.times.every((time, index) => time === times[index])) return [...values.values];
  const byTime = new Map(values.times.map((time, index) => [time, values.values[index] ?? null]));
  return times.map((time) => byTime.get(time) ?? null);
}

export function buildChartModel(input: ChartModelInput): ChartModel {
  const { sources, kind, compare, rangeSeconds, stepSeconds, live, hidden } = input;
  const scaled = (values: SeriesValues, counter: boolean): SeriesValues =>
    counter && input.perMinute === true && stepSeconds > 0
      ? { ...values, values: values.values.map((value) => (value === null ? null : Math.round((value * 600) / stepSeconds) / 10)) }
      : values;
  const missing = sources.filter((source) => source.history === undefined || source.kind === null).map((source) => source.name);
  const present = sources.filter((source) => source.history !== undefined && source.kind !== null);

  const units: string[] = [];
  for (const source of present) if (!units.includes(source.unit)) units.push(source.unit);
  const drawable = present.filter((source) => units.indexOf(source.unit) < 2);
  const withoutAxis = present.filter((source) => units.indexOf(source.unit) >= 2).map((source) => source.name);

  const axisSource = drawable.find((source) => (source.history?.points.length ?? 0) > 0);
  const times: number[] = axisSource?.history === undefined ? [] : axisSource.history.points.map((point) => point[0]);

  const lastTime = times.at(-1);
  // A live point is only added when the monitor has a real value for one of the drawn series.
  const liveTime = live !== null && drawable.some((source) => live.values.get(source.name) != null) ? live.time : null;
  const liveAppends = liveTime !== null && lastTime !== undefined && liveTime >= lastTime + stepSeconds;
  const liveReplaces = liveTime !== null && lastTime !== undefined && !liveAppends && liveTime >= lastTime;
  if (liveAppends) times.push(liveTime);

  const rows: ChartRow[] = [];
  const series: ChartSeries[] = [];
  const columns: (number | null)[][] = [];

  drawable.forEach((source, index) => {
    const history = source.history;
    if (history === undefined) return;
    const counter = history.kind === 'counter';
    const color = SERIES_COLORS[index % SERIES_COLORS.length] ?? '--series-1';
    const label = counter && input.increaseLabel !== '' ? `${source.label} (${input.increaseLabel})` : source.label;
    const scale = units.indexOf(source.unit) === 0 ? 'y' : 'y2';
    const values = onAxis(times, scaled(valuesFor(history, counter), counter));
    const liveValue = live?.values.get(source.name) ?? null;
    if (liveValue !== null && (liveAppends || liveReplaces)) {
      const position = values.length - 1;
      if (counter) {
        // The step that is still open holds a part of its increase: drawn, it would be a fall that did not happen.
        values[position] = null;
      } else {
        values[position] = liveValue;
      }
    }
    const hiddenNow = hidden.has(source.name);
    series.push({ name: source.name, label, unit: source.unit, color, kind, hidden: hiddenNow, scale });
    columns.push(values);
    rows.push({ key: source.name, name: source.name, label, unit: source.unit, previous: false, counter, color, hidden: hiddenNow, values });
    if (compare && history.previous !== null) {
      const shifted = alignPrevious(times, scaled(previousValues(history.previous.points, counter), counter), rangeSeconds, stepSeconds);
      const previousLabel = `${label} (${input.previousLabel})`;
      series.push({ name: `${source.name}:previous`, label: previousLabel, unit: source.unit, color, kind: 'line', dash: true, hidden: hiddenNow, scale });
      columns.push([...shifted]);
      rows.push({
        key: `${source.name}:previous`,
        name: source.name,
        label: previousLabel,
        unit: source.unit,
        previous: true,
        counter,
        color,
        hidden: hiddenNow,
        values: shifted,
      });
    }
  });

  return {
    series,
    data: [times, ...columns],
    times,
    rows,
    withoutAxis,
    missing,
    percentOnly: drawable.length > 0 && drawable.every((source) => source.unit === 'percent'),
  };
}

/** Whether the chart has anything to draw: at least one real value. */
export function hasValues(model: ChartModel): boolean {
  return model.rows.some((row) => !row.previous && row.values.some((value) => value !== null));
}

/** The text alternative of a chart: each series with its latest value and the range of the window. */
export interface SeriesFacts {
  readonly label: string;
  readonly unit: string;
  readonly latest: number | null;
  readonly min: number | null;
  readonly max: number | null;
  readonly mean: number | null;
}

export function factsOf(rows: readonly ChartRow[]): readonly SeriesFacts[] {
  return rows
    .filter((row) => !row.previous)
    .map((row) => {
      const present = row.values.filter((value): value is number => value !== null);
      const sum = present.reduce((total, value) => total + value, 0);
      return {
        label: row.label,
        unit: row.unit,
        latest: present.at(-1) ?? null,
        min: present.length === 0 ? null : Math.min(...present),
        max: present.length === 0 ? null : Math.max(...present),
        mean: present.length === 0 ? null : sum / present.length,
      };
    });
}
