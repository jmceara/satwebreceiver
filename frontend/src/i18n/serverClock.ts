// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The time zone of the server (`timeZone` of `GET /api/v1/system/info`), so that every time shown in
 * UTC can say the local time of the station beside it. Unknown until it is read, and then nothing is
 * added.
 */
let zone: string | null = null;
const listeners = new Set<() => void>();

export function serverTimeZone(): string | null {
  return zone;
}

export function setServerTimeZone(next: string | null | undefined): void {
  const known = isZone(next) ? next : null;
  if (known === zone) return;
  zone = known;
  for (const listener of listeners) listener();
}

export function onServerTimeZone(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function isZone(name: string | null | undefined): name is string {
  if (typeof name !== 'string' || name === '') return false;
  try {
    new Intl.DateTimeFormat('en', { timeZone: name });
    return true;
  } catch {
    return false;
  }
}

/**
 * `20:09 GMT-3`: the clock of the server at `value`, with its day when that is not the UTC day;
 * `null` while the zone is unknown or is UTC itself.
 */
export function serverClock(language: string, value: Date | number | string): string | null {
  if (zone === null) return null;
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return null;
  const dayIn = (timeZone: string) => new Intl.DateTimeFormat(language, { month: 'short', day: 'numeric', timeZone }).format(date);
  const clock = new Intl.DateTimeFormat(language, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23', timeZone: zone, timeZoneName: 'short' }).format(date);
  if (/\b(UTC|GMT)$/.test(clock)) return null;
  return dayIn(zone) === dayIn('UTC') ? clock : `${dayIn(zone)}, ${clock}`;
}

/** Minutes east of UTC of the clock of the server at `value`; `null` while the zone is unknown. */
export function serverOffsetMinutes(value: Date | number | string): number | null {
  if (zone === null) return null;
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return null;
  const parts = new Intl.DateTimeFormat('en-US', { timeZone: zone, year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', hourCycle: 'h23' }).formatToParts(date);
  const of = (type: Intl.DateTimeFormatPartTypes) => Number(parts.find((part) => part.type === type)?.value);
  const local = Date.UTC(of('year'), of('month') - 1, of('day'), of('hour'), of('minute'));
  return Math.round((local - date.getTime()) / 60_000);
}
