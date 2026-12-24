// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The metrics history of the station (task 406, ADR-044 decision 5): the series it keeps and their points for a
 * range. A moment without a value is `null`, never 0; a counter only grows and returns to 0 at a restart.
 */

export const METRICS_SERIES_PATH = '/api/v1/metrics/series';
export const METRICS_HISTORY_PATH = '/api/v1/metrics/history';

export const HISTORY_RANGES = ['15m', '1h', '6h', '24h', '7d'] as const;
export type HistoryRange = (typeof HISTORY_RANGES)[number];

/** Seconds of each range, as the server reads them. */
export const RANGE_SECONDS: Readonly<Record<HistoryRange, number>> = {
  '15m': 900,
  '1h': 3_600,
  '6h': 21_600,
  '24h': 86_400,
  '7d': 604_800,
};

/** The range with no previous period: it would need 14 days, which the station does not keep. */
export function canCompare(range: HistoryRange): boolean {
  return range !== '7d';
}

/** At most this many names in one request. */
export const MAX_HISTORY_NAMES = 24;

export type SeriesKind = 'gauge' | 'counter';

export interface SeriesThresholds {
  readonly warning: number;
  readonly error: number;
}

/** One series the store keeps (`GET /api/v1/metrics/series`). */
export interface SeriesInfo {
  readonly name: string;
  readonly unit: string;
  readonly kind: SeriesKind;
  readonly provenance: string;
  readonly thresholds: SeriesThresholds | null;
  readonly oldest: string | null;
  /** `false` for a series that is no longer recorded and only keeps its old points (task 425). */
  readonly kept?: boolean;
}

/** A numeric measurement that is not recorded (task 425): no place left, or not chosen by the administrator. */
export interface LeftOutSeries {
  readonly name: string;
  readonly unit: string;
  readonly reason: 'cap' | 'notSelected';
}

export interface SeriesList {
  readonly enabled: boolean;
  readonly keepDays: number;
  readonly flushMinutes: number;
  readonly startedAt: string;
  readonly series: readonly SeriesInfo[];
  /** Most series the station keeps, and the memory of each. */
  readonly capacity?: number;
  readonly bytesPerSeries?: number;
  readonly leftOut?: readonly LeftOutSeries[];
}

/** `[time, min, mean, max, last]`: the time is the start of the step in Unix seconds, a gap is four `null`. */
export type HistoryPoint = readonly [number, number | null, number | null, number | null, number | null];

export interface HistorySummary {
  readonly min: number | null;
  readonly mean: number | null;
  readonly max: number | null;
  readonly change: number | null;
}

export interface HistoryPeriod {
  readonly points: readonly HistoryPoint[];
  readonly summary: HistorySummary;
}

export interface SeriesHistory {
  readonly name: string;
  readonly unit: string;
  /** `null` for a name the store does not keep. */
  readonly kind: SeriesKind | null;
  readonly points: readonly HistoryPoint[];
  readonly latest: { readonly time: number; readonly value: number } | null;
  readonly summary: HistorySummary;
  readonly previous: HistoryPeriod | null;
}

export interface HistoryAnswer {
  readonly from: string;
  readonly to: string;
  readonly stepSeconds: number;
  readonly tier: string;
  readonly series: readonly SeriesHistory[];
}

export interface HistoryQuery {
  readonly names: readonly string[];
  readonly range: HistoryRange;
  readonly compare?: boolean;
  readonly maxPoints?: number;
}

export function historyQueryString(query: HistoryQuery): string {
  const parts = [`names=${query.names.join(',')}`, `range=${query.range}`];
  if (query.compare === true) parts.push('compare=previous');
  if (query.maxPoints !== undefined) parts.push(`maxPoints=${String(query.maxPoints)}`);
  return `?${parts.join('&')}`;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isNumberOrNull(value: unknown): value is number | null {
  return value === null || (typeof value === 'number' && Number.isFinite(value));
}

function isThresholds(value: unknown): value is SeriesThresholds {
  return isRecord(value) && typeof value['warning'] === 'number' && typeof value['error'] === 'number';
}

function isSeriesInfo(value: unknown): value is SeriesInfo {
  return (
    isRecord(value) &&
    typeof value['name'] === 'string' &&
    typeof value['unit'] === 'string' &&
    (value['kind'] === 'gauge' || value['kind'] === 'counter') &&
    typeof value['provenance'] === 'string' &&
    (value['thresholds'] === null || isThresholds(value['thresholds'])) &&
    (value['oldest'] === null || typeof value['oldest'] === 'string') &&
    (value['kept'] === undefined || typeof value['kept'] === 'boolean')
  );
}

function isLeftOut(value: unknown): value is LeftOutSeries {
  return (
    isRecord(value) &&
    typeof value['name'] === 'string' &&
    typeof value['unit'] === 'string' &&
    (value['reason'] === 'cap' || value['reason'] === 'notSelected')
  );
}

export function isSeriesList(value: unknown): value is SeriesList {
  return (
    isRecord(value) &&
    typeof value['enabled'] === 'boolean' &&
    typeof value['keepDays'] === 'number' &&
    typeof value['flushMinutes'] === 'number' &&
    typeof value['startedAt'] === 'string' &&
    Array.isArray(value['series']) &&
    value['series'].every(isSeriesInfo) &&
    (value['capacity'] === undefined || typeof value['capacity'] === 'number') &&
    (value['bytesPerSeries'] === undefined || typeof value['bytesPerSeries'] === 'number') &&
    (value['leftOut'] === undefined || (Array.isArray(value['leftOut']) && value['leftOut'].every(isLeftOut)))
  );
}

function isPoint(value: unknown): value is HistoryPoint {
  return Array.isArray(value) && value.length === 5 && typeof value[0] === 'number' && value.slice(1).every(isNumberOrNull);
}

function isSummary(value: unknown): value is HistorySummary {
  return (
    isRecord(value) && isNumberOrNull(value['min']) && isNumberOrNull(value['mean']) && isNumberOrNull(value['max']) && isNumberOrNull(value['change'])
  );
}

function isPeriod(value: unknown): value is HistoryPeriod {
  return isRecord(value) && Array.isArray(value['points']) && value['points'].every(isPoint) && isSummary(value['summary']);
}

function isSeriesHistory(value: unknown): value is SeriesHistory {
  if (!isRecord(value)) return false;
  const latest = value['latest'];
  return (
    typeof value['name'] === 'string' &&
    typeof value['unit'] === 'string' &&
    (value['kind'] === null || value['kind'] === 'gauge' || value['kind'] === 'counter') &&
    Array.isArray(value['points']) &&
    value['points'].every(isPoint) &&
    (latest === null || (isRecord(latest) && typeof latest['time'] === 'number' && typeof latest['value'] === 'number')) &&
    isSummary(value['summary']) &&
    (value['previous'] === null || isPeriod(value['previous']))
  );
}

export function isHistoryAnswer(value: unknown): value is HistoryAnswer {
  return (
    isRecord(value) &&
    typeof value['from'] === 'string' &&
    typeof value['to'] === 'string' &&
    typeof value['stepSeconds'] === 'number' &&
    typeof value['tier'] === 'string' &&
    Array.isArray(value['series']) &&
    value['series'].every(isSeriesHistory)
  );
}
