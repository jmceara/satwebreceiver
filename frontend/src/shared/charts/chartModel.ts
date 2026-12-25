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
/** The colours of style B (approved mockup). */
export const ANALYTICS_COLORS: readonly string[] = ['--analytics-1', '--analytics-2', '--analytics-3', '--acc-success', '--acc-error'];
const PATTERNS = [undefined, 'dashed', 'dotted'] as const;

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
  /** The colours of the series, and a line pattern for the second and the third. */
  readonly colors?: readonly string[];
  readonly patterns?: boolean;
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
  readonly pattern?: 'dashed' | 'dotted';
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
    const colors = input.colors ?? SERIES_COLORS;
    const color = colors[index % colors.length] ?? '--series-1';
    const pattern = input.patterns === true ? PATTERNS[index] : undefined;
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
    series.push({ name: source.name, label, unit: source.unit, color, kind, ...(pattern === undefined ? {} : { pattern }), hidden: hiddenNow, scale });
    columns.push(values);
    rows.push({ key: source.name, name: source.name, label, unit: source.unit, previous: false, counter, color, ...(pattern === undefined ? {} : { pattern }), hidden: hiddenNow, values });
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

/**
 * At most `count` steps, for a chart of few pixels (task 411): a wide step holds the mean of its values, or their sum for the
 * counters of a chart that counts. It is made from the end, so the oldest one may be shorter; a wide step without a value stays a gap.
 */
export function widerSteps(model: ChartModel, count: number, sum: boolean): ChartModel {
  const size = Math.ceil(model.times.length / count);
  if (size <= 1) return model;
  const starts: number[] = [];
  for (let end = model.times.length; end > 0; end -= size) starts.unshift(Math.max(0, end - size));
  const join = (values: readonly (number | null)[], counter: boolean): (number | null)[] =>
    starts.map((start, index) => {
      const present = values.slice(start, starts[index + 1] ?? values.length).filter((value): value is number => value !== null);
      if (present.length === 0) return null;
      const total = present.reduce((all, value) => all + value, 0);
      return sum && counter ? total : total / present.length;
    });
  const times = starts.map((start) => model.times[start] ?? 0);
  const rows = model.rows.map((row) => ({ ...row, values: join(row.values, row.counter) }));
  return { ...model, times, rows, data: [times, ...rows.map((row) => row.values)] };
}

/** The series one on the other: each column is the sum up to it, of the series that are drawn. The previous period is left as one total. */
export function stackedOf(model: ChartModel): Pick<ChartModel, 'series' | 'data'> {
  const total = (previous: boolean, upTo: number): (number | null)[] =>
    model.times.map((_, at) => {
      let sum: number | null = null;
      model.rows.forEach((row, index) => {
        const value = row.values[at] ?? null;
        if (index <= upTo && row.previous === previous && !row.hidden && value !== null) sum = (sum ?? 0) + value;
      });
      return sum;
    });
  const series: ChartSeries[] = [];
  const columns: (number | null)[][] = [];
  model.rows.forEach((row, index) => {
    const entry = model.series[index];
    if (row.previous || entry === undefined) return;
    series.push(entry);
    // A step where this series has no value is a gap of its own, not a repeat of the one under it.
    columns.push(total(false, index).map((value, at) => (row.values[at] === null ? null : value)));
  });
  const lastPrevious = model.rows.findLastIndex((row) => row.previous && !row.hidden);
  const previous = model.series[lastPrevious];
  if (previous !== undefined) {
    series.push({ ...previous, color: '--text-muted' });
    columns.push(total(true, lastPrevious));
  }
  return { series, data: [model.times, ...columns] };
}
