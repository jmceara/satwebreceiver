// SPDX-License-Identifier: GPL-3.0-or-later

/** Which coordinate a value is: it decides the hemisphere letters and the limit. */
export type Axis = 'latitude' | 'longitude';

const LIMIT: Record<Axis, number> = { latitude: 90, longitude: 180 };
const LETTERS: Record<Axis, readonly [string, string]> = { latitude: ['N', 'S'], longitude: ['E', 'W'] };

/** Decimal degrees as degrees, minutes and seconds with the hemisphere letter, e.g. `23°30'0.000"S`. */
export function formatDms(value: number, axis: Axis, secondDigits = 3): string {
  const letter = LETTERS[axis][value < 0 ? 1 : 0];
  const scale = 10 ** secondDigits;
  // Work in the smallest displayed unit so rounding carries into the minutes and degrees.
  let units = Math.round(Math.abs(value) * 3600 * scale);
  const seconds = (units % (60 * scale)) / scale;
  units = Math.floor(units / (60 * scale));
  const minutes = units % 60;
  const degrees = Math.floor(units / 60);
  return `${String(degrees)}°${String(minutes)}'${seconds.toFixed(secondDigits)}"${letter}`;
}

const NUMBER = String.raw`\d+(?:[.,]\d+)?`;
const DMS_PATTERN = new RegExp(
  String.raw`^([+-])?\s*(${NUMBER})\s*(?:°|º|\s)\s*(?:(${NUMBER})\s*(?:'|′|\s)\s*(?:(${NUMBER})\s*(?:"|″|'')?)?)?\s*([NSEWnsew])?$`,
  'u',
);

const toNumber = (text: string) => Number(text.replace(',', '.'));

/**
 * Reads a coordinate typed as decimal degrees (`-23.5`) or as degrees, minutes and seconds
 * (`23°30'0"S`, `23 30 0 S`, `-23:30`). Returns `null` for text that is not a coordinate of the axis or is
 * outside its limit; never a guess.
 */
export function parseCoordinate(text: string, axis: Axis): number | null {
  const trimmed = text.trim();
  if (trimmed === '') return null;
  const plain = /^([+-])?\s*(\d+(?:[.,]\d+)?)$/u.exec(trimmed);
  let value: number;
  if (plain !== null) {
    value = toNumber(plain[2] ?? '');
    if (plain[1] === '-') value = -value;
  } else {
    const match = DMS_PATTERN.exec(trimmed.replace(/:/gu, ' '));
    if (match === null) return null;
    const [, sign, degrees, minutes, seconds, letter] = match;
    const parts = [degrees, minutes, seconds].map((part) => (part === undefined ? 0 : toNumber(part)));
    const [d = 0, m = 0, s = 0] = parts;
    if (m >= 60 || s >= 60) return null;
    value = d + m / 60 + s / 3600;
    let negative = sign === '-';
    if (letter !== undefined) {
      const upper = letter.toUpperCase();
      if (!LETTERS[axis].includes(upper)) return null;
      // A letter and a minus sign together would say the hemisphere twice.
      if (sign !== undefined) return null;
      negative = upper === LETTERS[axis][1];
    }
    if (negative) value = -value;
  }
  return Number.isFinite(value) && Math.abs(value) <= LIMIT[axis] ? value : null;
}
