// SPDX-License-Identifier: GPL-3.0-or-later

import type { OrbitalFormat, OrbitalRefreshReport } from '../../api/types';

/**
 * The most a file may hold to be uploaded. The request body limit of the server is 64 KiB (the text
 * travels inside a JSON object), so a file over this size is refused in the browser, with a message,
 * before any request.
 */
export const UPLOAD_LIMIT_BYTES = 60 * 1024;

/** The formats an upload can carry, in the order of the select. */
export const UPLOAD_FORMATS = ['tle', 'omm-json'] as const satisfies readonly OrbitalFormat[];

/** The extensions the file chooser offers. */
export const UPLOAD_ACCEPT = '.txt,.tle,.json,.3le';

/** The format a file most likely holds: OMM JSON for `.json`, TLE for anything else. */
export function formatOfFile(name: string): OrbitalFormat {
  return name.toLowerCase().endsWith('.json') ? 'omm-json' : 'tle';
}

/** Whether a file is small enough to upload. */
export function fitsUpload(size: number): boolean {
  return size <= UPLOAD_LIMIT_BYTES;
}

/** The age of a set of elements as a count of one unit (minutes below an hour, hours below two days, then days). */
export type AgeUnit = 'underMinute' | 'minutes' | 'hours' | 'days';

export interface HumanAge {
  readonly unit: AgeUnit;
  readonly count: number;
}

const MINUTE = 60;
const HOUR = 3600;
const DAY = 86_400;

/** Rounds an age in seconds down to the unit the operator reads: minutes, hours or days. */
export function humanAge(seconds: number): HumanAge {
  const value = Math.max(0, seconds);
  if (value < MINUTE) return { unit: 'underMinute', count: 0 };
  if (value < HOUR) return { unit: 'minutes', count: Math.floor(value / MINUTE) };
  if (value < 2 * DAY) return { unit: 'hours', count: Math.floor(value / HOUR) };
  return { unit: 'days', count: Math.floor(value / DAY) };
}

/** `YYYY-MM-DDTHH:MM:SSZ`: the only time format the API accepts (UTC, no offset, no fraction). */
const UTC_TIME = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/u;

/** The time the operator typed for a position: `undefined` for none (now), `null` for a text that is not UTC time. */
export function utcTimeOf(text: string): string | null | undefined {
  const value = text.trim();
  if (value === '') return undefined;
  if (!UTC_TIME.test(value) || Number.isNaN(Date.parse(value))) return null;
  return value;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

/** The stored `antenna.orbitalData` object (empty when none is stored or it cannot be read). */
export function readOrbitalData(value: unknown): Record<string, unknown> {
  return isRecord(value) ? value : {};
}

/**
 * The `antenna.orbitalData` object to store with the switch set: every other key (the sources and the
 * intervals) stays as it is stored.
 */
export function orbitalDataWithEnabled(stored: unknown, enabled: boolean): Record<string, unknown> {
  return { ...readOrbitalData(stored), enabled };
}

/** The more recent of two refresh reports; either can be absent. */
export function newerReport(
  first: OrbitalRefreshReport | null,
  second: OrbitalRefreshReport | null,
): OrbitalRefreshReport | null {
  if (first === null) return second;
  if (second === null) return first;
  return Date.parse(second.finishedAt) > Date.parse(first.finishedAt) ? second : first;
}
