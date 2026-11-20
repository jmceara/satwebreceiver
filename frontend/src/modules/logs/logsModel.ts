// SPDX-License-Identifier: GPL-3.0-or-later

import type { Tone } from '../../components/Badge';
import type { LogCategory, LogEntry, LogLevel, LogsFilter } from '../../api/types';

/** Entries of one page of the history. */
export const PAGE_SIZE = 50;
/** Entries the live view keeps on screen; the oldest leave first. */
export const LIVE_LIMIT = 500;
/** Most entries the diagnostic bundle holds (the server's `BUNDLE_ENTRIES`). */
export const BUNDLE_ENTRIES = 2_000;
/** Pause between the last keystroke in the search box and the request. */
export const SEARCH_DELAY_MS = 350;

/** The filters both views share. */
export interface LogView {
  readonly categories: readonly LogCategory[];
  readonly level: LogLevel | null;
  readonly text: string;
}

export const EMPTY_VIEW: LogView = { categories: [], level: null, text: '' };

export function activeFilterCount(view: LogView): number {
  return (view.categories.length > 0 ? 1 : 0) + (view.level === null ? 0 : 1) + (view.text.trim() === '' ? 0 : 1);
}

/** The filter the server takes, from the view. */
export function filterOf(view: LogView): LogsFilter {
  return {
    categories: view.categories.length === 0 ? undefined : view.categories,
    level: view.level ?? undefined,
    text: view.text.trim() === '' ? undefined : view.text.trim(),
  };
}

/** The color of a level; the text of the badge always says the level too. */
export function levelTone(level: LogLevel): Tone {
  switch (level) {
    case 'error':
      return 'error';
    case 'warning':
      return 'attention';
    case 'information':
      return 'info';
    default:
      return 'identity';
  }
}

/** A stable key of an entry: the sequence restarts with every run of the application. */
export function entryKey(entry: LogEntry): string {
  return `${entry.time}#${String(entry.seq)}`;
}

/** The entries of a batch (oldest first) added to the list on screen (newest first), bounded. */
export function prepend(current: readonly LogEntry[], batch: readonly LogEntry[], limit = LIVE_LIMIT): readonly LogEntry[] {
  if (batch.length === 0) return current;
  const known = new Set(current.map(entryKey));
  const fresh = batch.filter((entry) => !known.has(entryKey(entry))).reverse();
  return [...fresh, ...current].slice(0, limit);
}

/**
 * The UTC time of a `datetime-local` value (`YYYY-MM-DDTHH:mm`), as the server takes it; `null`
 * when the value is not a real moment. The time is read as UTC and the label says so.
 */
export function utcFromLocal(value: string): string | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})$/.exec(value);
  if (match === null) return null;
  const [, year, month, day, hour, minute] = match.map(Number);
  const date = new Date(Date.UTC(year ?? 0, (month ?? 1) - 1, day ?? 1, hour ?? 0, minute ?? 0));
  const real =
    date.getUTCFullYear() === year &&
    date.getUTCMonth() === (month ?? 1) - 1 &&
    date.getUTCDate() === day &&
    date.getUTCHours() === hour &&
    date.getUTCMinutes() === minute;
  return real ? `${value}:00Z` : null;
}

/** `YYYY-MM-DD HH:mm:ss.mmm` of a UTC time of the server, for the table. */
export function timeText(time: string): string {
  const match = /^(\d{4}-\d{2}-\d{2})T(\d{2}:\d{2}:\d{2})(\.\d+)?Z$/.exec(time);
  if (match === null) return time;
  const fraction = (match[3] ?? '').slice(0, 4);
  return `${match[1] ?? ''} ${match[2] ?? ''}${fraction}`;
}
