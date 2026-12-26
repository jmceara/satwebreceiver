// SPDX-License-Identifier: GPL-3.0-or-later

import type { Language } from './language';
import { serverClock } from './serverClock';

/** Which clock a date or time is shown in. It is always shown next to the value. */
export type TimeReference = 'utc' | 'local';

export function formatNumber(language: Language, value: number, options?: Intl.NumberFormatOptions): string {
  return new Intl.NumberFormat(language, options).format(value);
}

/**
 * Date and time with the time reference in the text (`UTC`, or the zone name of the local clock).
 * `timeZone` selects the local zone explicitly (tests, or a station configured elsewhere); by
 * default the zone of the browser is used.
 */
export function formatDateTime(
  language: Language,
  value: Date | number,
  reference: TimeReference,
  timeZone?: string,
): string {
  const text = new Intl.DateTimeFormat(language, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hourCycle: 'h23',
    timeZone: reference === 'utc' ? 'UTC' : timeZone,
    timeZoneName: 'short',
  }).format(value);
  const server = reference === 'utc' ? serverClock(language, value) : null;
  return server === null ? text : `${text} · ${server}`;
}

/** Date only, with the time reference. */
export function formatDate(
  language: Language,
  value: Date | number,
  reference: TimeReference,
  timeZone?: string,
): string {
  return new Intl.DateTimeFormat(language, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    timeZone: reference === 'utc' ? 'UTC' : timeZone,
    timeZoneName: 'short',
  }).format(value);
}
