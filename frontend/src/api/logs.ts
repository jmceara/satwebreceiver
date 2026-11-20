// SPDX-License-Identifier: GPL-3.0-or-later

import type { LogsFilter, LogsQuery } from './types';

/** Path of the log history. */
export const LOGS_PATH = '/api/v1/logs';
/** Path of the log export. */
export const LOGS_EXPORT_PATH = '/api/v1/logs/export';
/** Path of the diagnostic bundle. */
export const LOGS_BUNDLE_PATH = '/api/v1/logs/bundle';

/** Longest export the server makes, in bytes (8 MiB). */
export const LOGS_EXPORT_MAX_BYTES = 8 * 1024 * 1024;

/** Longest search text the server accepts, in characters. */
export const LOGS_MAX_TEXT = 128;

/** The query string (with its `?`, or empty) of a history or export request. */
export function logsQueryString(query: LogsQuery): string {
  const params = new URLSearchParams();
  if (query.from !== undefined) params.set('from', query.from);
  if (query.to !== undefined) params.set('to', query.to);
  if (query.categories !== undefined && query.categories.length > 0) params.set('category', query.categories.join(','));
  if (query.level !== undefined) params.set('level', query.level);
  const text = query.text?.trim();
  if (text !== undefined && text !== '') params.set('q', text);
  if (query.offset !== undefined && query.offset > 0) params.set('offset', String(query.offset));
  if (query.limit !== undefined) params.set('limit', String(query.limit));
  const encoded = params.toString();
  return encoded === '' ? '' : `?${encoded}`;
}

/** The address a link downloads the export from; the browser sends the session cookie. */
export function logsExportUrl(query: LogsQuery, format: 'text' | 'jsonl'): string {
  const params = new URLSearchParams(logsQueryString({ ...query, offset: undefined, limit: undefined }));
  params.set('format', format);
  return `${LOGS_EXPORT_PATH}?${params.toString()}`;
}

/** The parameters of a subscription to `logs.entries`. */
export function logsSubscriptionParams(filter: LogsFilter): Record<string, unknown> {
  const params: Record<string, unknown> = {};
  if (filter.categories !== undefined && filter.categories.length > 0) params['categories'] = [...filter.categories];
  if (filter.level !== undefined) params['level'] = filter.level;
  const text = filter.text?.trim();
  if (text !== undefined && text !== '') params['text'] = text;
  return params;
}
