// SPDX-License-Identifier: GPL-3.0-or-later

import type { HistoryPoint, SeriesHistory, SeriesInfo, SeriesThresholds } from '../../api/metricsHistory';
import { formatBytes } from '../../components/bytes';

/**
 * Pure helpers of the history widgets (task 409): the values of a series, the previous period on the same
 * axis, the delta of a card, the path of a sparkline and the text of a value with its unit. Nothing here
 * invents a point: a moment without a value stays `null` and is drawn as a gap.
 */

export type FormatNumber = (value: number, options?: Intl.NumberFormatOptions) => string;

/** A series as a chart wants it: the time of each step and one value per step (`null` for a gap). */
export interface SeriesValues {
  readonly times: readonly number[];
  readonly values: readonly (number | null)[];
}

export function valuesOf(points: readonly HistoryPoint[], field: 'min' | 'mean' | 'max' | 'last' = 'mean'): SeriesValues {
  const index = { min: 1, mean: 2, max: 3, last: 4 }[field];
  return { times: points.map((point) => point[0]), values: points.map((point) => point[index] ?? null) };
}

/**
 * The increase of a counter in each step, from the last value of the step: a drop is a reset of the counter and
 * gives a gap, never a negative increase (ADR-044 decision 5). The first step has nothing before it: a gap.
 */
export function counterIncreases(points: readonly HistoryPoint[]): SeriesValues {
  const last = valuesOf(points, 'last');
  const values: (number | null)[] = [];
  let previous: number | null = null;
  for (const value of last.values) {
    if (value === null || previous === null) values.push(null);
    else values.push(value >= previous ? value - previous : null);
    previous = value;
  }
  return { times: last.times, values };
}

/**
 * The previous period on the axis of the current one: each point of the previous period is moved forward by the
 * length of the range and lands on the step of the current period that is the nearest within half a step. A step
 * without a match stays a gap.
 */
export function alignPrevious(
  current: readonly number[],
  previous: SeriesValues,
  shiftSeconds: number,
  stepSeconds: number,
): readonly (number | null)[] {
  const result: (number | null)[] = current.map(() => null);
  if (current.length === 0 || previous.times.length === 0) return result;
  const tolerance = Math.max(1, stepSeconds) / 2;
  let cursor = 0;
  previous.times.forEach((time, index) => {
    const moved = time + shiftSeconds;
    while (cursor + 1 < current.length && Math.abs((current[cursor + 1] ?? 0) - moved) <= Math.abs((current[cursor] ?? 0) - moved)) cursor += 1;
    const target = current[cursor];
    if (target !== undefined && Math.abs(target - moved) <= tolerance) result[cursor] = previous.values[index] ?? null;
  });
  return result;
}

export type TrendDirection = 'up' | 'down' | 'flat';

/** Direction of a change; a change under 0.5 % of the larger end counts as flat. */
export function trendOf(first: number | null, last: number | null): TrendDirection | null {
  if (first === null || last === null) return null;
  const scale = Math.max(Math.abs(first), Math.abs(last));
  if (scale === 0 || Math.abs(last - first) <= scale * 0.005) return 'flat';
  return last > first ? 'up' : 'down';
}

/** First and last value present in a list. */
export function endsOf(values: readonly (number | null)[]): { readonly first: number | null; readonly last: number | null } {
  let first: number | null = null;
  let last: number | null = null;
  for (const value of values) {
    if (value === null) continue;
    first ??= value;
    last = value;
  }
  return { first, last };
}

/** What a card says about the change: always with its meaning, never a bare sign (ADR-044 decision 5). */
export type Delta =
  | { readonly kind: 'increase'; readonly amount: number }
  | { readonly kind: 'againstPrevious'; readonly amount: number }
  | { readonly kind: 'change'; readonly amount: number };

/**
 * A counter shows its increase in the range. A gauge shows its mean against the mean of the previous period, or its
 * change from the start of the range when there is no previous one. `null`: nothing to compare.
 */
export function deltaOf(history: Pick<SeriesHistory, 'kind' | 'summary' | 'previous'>): Delta | null {
  const { kind, summary, previous } = history;
  if (kind === 'counter') return summary.change === null ? null : { kind: 'increase', amount: summary.change };
  if (previous !== null && summary.mean !== null && previous.summary.mean !== null) {
    return { kind: 'againstPrevious', amount: summary.mean - previous.summary.mean };
  }
  return summary.change === null ? null : { kind: 'change', amount: summary.change };
}

export type ThresholdState = 'ok' | 'warning' | 'error';

/** Whether a value passes the thresholds the monitor defines; a series without thresholds is never coloured. */
export function thresholdState(value: number | null, thresholds: SeriesThresholds | null): ThresholdState | null {
  if (value === null || thresholds === null) return null;
  const ascending = thresholds.error >= thresholds.warning;
  if (ascending) {
    if (value >= thresholds.error) return 'error';
    return value >= thresholds.warning ? 'warning' : 'ok';
  }
  if (value <= thresholds.error) return 'error';
  return value <= thresholds.warning ? 'warning' : 'ok';
}

const UNIT_SYMBOLS: Readonly<Record<string, string>> = { percent: '%', celsius: '°C', count: '', text: '' };

export function unitSymbol(unit: string): string {
  return UNIT_SYMBOLS[unit] ?? unit;
}

function digitsFor(value: number): number {
  const magnitude = Math.abs(value);
  if (magnitude >= 1000) return 0;
  if (magnitude >= 10) return 1;
  if (magnitude >= 1) return 2;
  return 3;
}

/** A number with the digits its size needs. */
export function formatPlain(value: number, formatNumber: FormatNumber): string {
  const digits = digitsFor(value);
  return formatNumber(value, { minimumFractionDigits: 0, maximumFractionDigits: digits });
}

function formatDuration(seconds: number): string {
  const whole = Math.round(seconds);
  const days = Math.floor(whole / 86_400);
  const hours = Math.floor((whole % 86_400) / 3_600);
  const minutes = Math.floor((whole % 3_600) / 60);
  if (days > 0) return `${String(days)} d ${String(hours)} h`;
  if (hours > 0) return `${String(hours)} h ${String(minutes)} min`;
  return `${String(minutes)} min`;
}

const SCALED_UNITS: ReadonlySet<string> = new Set(['bytes', 's']);

/** The unit to write where the title already names what is counted (`images`, `packets`): none, except the units the text scales. */
export function countUnit(kind: SeriesHistory['kind'] | undefined, unit: string): string {
  return kind === 'counter' && !SCALED_UNITS.has(unit) ? 'count' : unit;
}

/** The text of a value with its unit (sizes in binary units, uptime as a duration). */
export function formatWithUnit(value: number | null, unit: string, formatNumber: FormatNumber): string {
  if (value === null || !Number.isFinite(value)) return '—';
  if (unit === 'bytes') return formatBytes(value, formatNumber);
  if (unit === 's' && Math.abs(value) >= 120) return formatDuration(value);
  const symbol = unitSymbol(unit);
  return symbol === '' ? formatPlain(value, formatNumber) : `${formatPlain(value, formatNumber)} ${symbol}`;
}

/** A change with its sign written out (`+114`, `−0.5`). */
export function formatSigned(value: number, unit: string, formatNumber: FormatNumber): string {
  const sign = value > 0 ? '+' : value < 0 ? '−' : '';
  const text = formatWithUnit(Math.abs(value), unit, formatNumber);
  return `${sign}${text}`;
}

// ---- sparkline --------------------------------------------------------------------------------

export interface SparklineShape {
  /** Line segments, one path each; a gap ends a segment. */
  readonly paths: readonly string[];
  /** A step that stands alone between gaps has no line: it is a dot. */
  readonly dots: readonly { readonly x: number; readonly y: number }[];
  readonly min: number;
  readonly max: number;
}

const round = (value: number): number => Math.round(value * 100) / 100;

/**
 * The increases of a counter in at most `count` wide steps, for a line of a few pixels: the narrow steps of a slow counter are a
 * comb of zeros and ones. A wide step with a gap inside it is a gap; the last one, still open, is left out.
 */
export function wideIncreases(points: readonly HistoryPoint[], count: number): readonly (number | null)[] {
  const { values } = counterIncreases(points);
  const size = Math.max(1, Math.ceil(values.length / count));
  const wide: (number | null)[] = [];
  // From the end, so every step but the oldest is whole; the oldest value has no value before it.
  for (let end = values.length - 1; end > size; end -= size) {
    const part = values.slice(end - size, end);
    wide.unshift(part.some((value) => value === null) ? null : part.reduce<number>((sum, value) => sum + (value ?? 0), 0));
  }
  return wide;
}

/**
 * The path of a sparkline in a box. The vertical scale is the range of the values (a constant series is drawn as a
 * straight line in the middle); `null` values end a segment, so a gap is drawn as a gap.
 */
export function sparklineShape(values: readonly (number | null)[], width: number, height: number, pad = 2, padX = pad): SparklineShape | null {
  const present = values.filter((value): value is number => value !== null);
  if (present.length === 0) return null;
  const min = Math.min(...present);
  const max = Math.max(...present);
  const span = max - min;
  const inner = Math.max(1, height - pad * 2);
  const stepX = values.length > 1 ? (width - padX * 2) / (values.length - 1) : 0;
  const point = (value: number, index: number) => ({
    x: round(values.length > 1 ? padX + index * stepX : width / 2),
    y: round(span === 0 ? height / 2 : pad + inner - ((value - min) / span) * inner),
  });
  const paths: string[] = [];
  const dots: { x: number; y: number }[] = [];
  let run: { x: number; y: number }[] = [];
  const flush = () => {
    if (run.length === 1 && run[0] !== undefined) dots.push(run[0]);
    else if (run.length > 1) paths.push(run.map((entry, index) => `${index === 0 ? 'M' : 'L'}${String(entry.x)} ${String(entry.y)}`).join(' '));
    run = [];
  };
  values.forEach((value, index) => {
    if (value === null) flush();
    else run.push(point(value, index));
  });
  flush();
  return { paths, dots, min, max };
}

/** The series a name belongs to in a list of the series the station keeps. */
export function infoOf(list: readonly SeriesInfo[], name: string): SeriesInfo | undefined {
  return list.find((entry) => entry.name === name);
}
