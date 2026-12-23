// SPDX-License-Identifier: GPL-3.0-or-later

import type { Tone } from '../../components/Badge';
import type { Reception, ReceptionEndFilter, ReceptionEndReason, ReceptionQuery } from '../../api/types';

/** Rows per page the person can choose. */
export const PAGE_SIZES: readonly number[] = [25, 50, 100];
export const DEFAULT_SIZE = 25;

/** The values of the `end` filter, in the order the filter offers them. */
export const END_FILTERS: readonly ReceptionEndFilter[] = ['in_progress', 'stopped', 'error', 'interrupted'];

/** The view of the list: the page, the filters and the sort. It lives in the address. */
export interface ReceptionView {
  readonly page: number;
  readonly size: number;
  readonly satellite: string | null;
  readonly pipeline: string | null;
  readonly end: ReceptionEndFilter | null;
  /** A day, `YYYY-MM-DD` (UTC). */
  readonly from: string | null;
  readonly to: string | null;
  readonly order: 'asc' | 'desc';
}

export const DEFAULT_VIEW: ReceptionView = {
  page: 1,
  size: DEFAULT_SIZE,
  satellite: null,
  pipeline: null,
  end: null,
  from: null,
  to: null,
  order: 'desc',
};

const DAY = /^\d{4}-\d{2}-\d{2}$/;

/** Whether `value` is a real calendar day. */
export function validDay(value: string): boolean {
  if (!DAY.test(value)) return false;
  const date = new Date(`${value}T00:00:00Z`);
  return !Number.isNaN(date.getTime()) && date.toISOString().startsWith(value);
}

function whole(value: string | null, fallback: number): number {
  const n = Number(value);
  return value !== null && Number.isInteger(n) && n >= 1 ? n : fallback;
}

function text(value: string | null): string | null {
  return value !== null && value !== '' && value.length <= 256 ? value : null;
}

/** The view an address describes; anything not valid is left out, never an error. */
export function parseView(params: URLSearchParams): ReceptionView {
  const size = whole(params.get('size'), DEFAULT_SIZE);
  const end = params.get('end');
  const from = params.get('from');
  const to = params.get('to');
  return {
    page: whole(params.get('page'), 1),
    size: PAGE_SIZES.includes(size) ? size : DEFAULT_SIZE,
    satellite: text(params.get('satellite')),
    pipeline: text(params.get('pipeline')),
    end: END_FILTERS.find((value) => value === end) ?? null,
    from: from !== null && validDay(from) ? from : null,
    to: to !== null && validDay(to) ? to : null,
    order: params.get('order') === 'asc' ? 'asc' : 'desc',
  };
}

/** The address of a view: what differs from the default only. */
export function viewParams(view: ReceptionView, extra: Readonly<Record<string, string>> = {}): URLSearchParams {
  const params = new URLSearchParams(extra);
  if (view.page > 1) params.set('page', String(view.page));
  if (view.size !== DEFAULT_SIZE) params.set('size', String(view.size));
  if (view.satellite !== null) params.set('satellite', view.satellite);
  if (view.pipeline !== null) params.set('pipeline', view.pipeline);
  if (view.end !== null) params.set('end', view.end);
  if (view.from !== null) params.set('from', view.from);
  if (view.to !== null) params.set('to', view.to);
  if (view.order === 'asc') params.set('order', 'asc');
  return params;
}

function nextDay(day: string): string {
  const date = new Date(`${day}T00:00:00Z`);
  date.setUTCDate(date.getUTCDate() + 1);
  return date.toISOString().slice(0, 10);
}

/** The number of filters in effect. */
export function activeFilterCount(view: ReceptionView): number {
  return [view.satellite, view.pipeline, view.end, view.from, view.to].filter((value) => value !== null).length;
}

/** The query of the server for a view: the days become UTC instants (`to` is the start of the day after). */
export function apiQuery(view: ReceptionView): ReceptionQuery {
  return {
    limit: view.size,
    offset: (view.page - 1) * view.size,
    order: view.order,
    ...(view.satellite !== null && { satellite: [view.satellite] }),
    ...(view.pipeline !== null && { pipeline: [view.pipeline] }),
    ...(view.end !== null && { end: [view.end] }),
    ...(view.from !== null && { from: `${view.from}T00:00:00Z` }),
    ...(view.to !== null && { to: `${nextDay(view.to)}T00:00:00Z` }),
  };
}

/** Most receptions one export holds (ADR-040); a longer history is cut and the file says so. */
export const EXPORT_ROW_LIMIT = 100_000;

/** The formats of the export of the history. */
export type ExportFormat = 'csv' | 'json';

/**
 * The address of the download of the history under the filters and the sort of `view` (not its page):
 * `GET /api/v1/receptions/export`. It is a plain link, so the browser streams the file to disk.
 */
export function exportUrl(view: ReceptionView, format: ExportFormat): string {
  const filters = apiQuery(view);
  const params = new URLSearchParams({ format, order: view.order });
  for (const key of ['satellite', 'pipeline', 'end'] as const) {
    for (const value of filters[key] ?? []) params.append(key, value);
  }
  for (const key of ['from', 'to'] as const) {
    const value = filters[key];
    if (value !== undefined) params.set(key, value);
  }
  return `/api/v1/receptions/export?${params.toString()}`;
}

/** The tone of the end badge: the text always says the reason, the tone only helps. */
export function endTone(reception: Pick<Reception, 'inProgress' | 'endReason'>): Tone | undefined {
  if (reception.inProgress) return 'info';
  switch (reception.endReason) {
    case 'stopped':
      return 'success';
    case 'error':
      return 'error';
    case 'interrupted':
      return 'attention';
    case null:
      return undefined;
  }
}

/** The key of the end badge text: `inProgress` or the reason. */
export function endKey(reception: Pick<Reception, 'inProgress' | 'endReason'>): ReceptionEndReason | 'in_progress' {
  return reception.endReason ?? 'in_progress';
}

/**
 * The duration of a reception in milliseconds: from the start to the end, to the last checkpoint of an
 * interrupted one, or to `nowMs` while it runs. `null` when it cannot be told (an interrupted reception
 * with no checkpoint): the end is not invented.
 */
export function durationMs(reception: Reception, nowMs: number): number | null {
  const started = Date.parse(reception.startedAt);
  if (Number.isNaN(started)) return null;
  const end = reception.endedAt !== null ? Date.parse(reception.endedAt) : reception.inProgress ? nowMs : Number.NaN;
  if (Number.isNaN(end)) return null;
  return Math.max(0, end - started);
}

/** `2 h 5 min 3 s`: the units are symbols, the zero units at the front are left out. */
export function formatDuration(milliseconds: number): string {
  const total = Math.floor(milliseconds / 1000);
  const days = Math.floor(total / 86_400);
  const hours = Math.floor((total % 86_400) / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  const parts: string[] = [];
  if (days > 0) parts.push(`${String(days)} d`);
  if (days > 0 || hours > 0) parts.push(`${String(hours)} h`);
  if (days > 0 || hours > 0 || minutes > 0) parts.push(`${String(minutes)} min`);
  parts.push(`${String(seconds)} s`);
  return parts.join(' ');
}

/** The difference between the server clock at the answer and this one, to show a duration in progress. */
export function clockOffsetMs(serverNow: string, clientNowMs: number): number {
  const server = Date.parse(serverNow);
  return Number.isNaN(server) ? 0 : server - clientNowMs;
}
