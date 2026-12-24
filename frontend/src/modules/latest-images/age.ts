// SPDX-License-Identifier: GPL-3.0-or-later

/** The age of `time` at `now`, in whole minutes; never negative. */
export function ageMinutes(time: string, now: number): number {
  return Math.max(0, Math.floor((now - Date.parse(time)) / 60_000));
}

/** The unit and size a relative age is told in. */
export function relativeParts(age: number): { readonly value: number; readonly unit: 'minute' | 'hour' | 'day' } {
  if (age < 60) return { value: age, unit: 'minute' };
  if (age < 48 * 60) return { value: Math.floor(age / 60), unit: 'hour' };
  return { value: Math.floor(age / (24 * 60)), unit: 'day' };
}
