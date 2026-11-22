// SPDX-License-Identifier: GPL-3.0-or-later

import type { Pass, PassQuery } from '../../api/types';
import { compassPoint, type Point } from '../../components/indicatorGeometry';

/** The Passes page shows a filter of every satellite with this value. */
export const ALL_SATELLITES = '';

/** The tab the operator is sent to when the prediction is refused. */
export type PassesTab = 'station' | 'orbit';

/** The tab where the cause of a refused prediction is fixed; `null` when none. */
export function passesTabForError(code: string): PassesTab | null {
  return code === 'passes.station_not_registered' ? 'station' : null;
}

/** The minimum elevation typed by the operator: `undefined` when empty (the configured one), `null` when not a number from 0 to 90. */
export function minElevationOf(text: string): number | null | undefined {
  const value = text.trim().replace(',', '.');
  if (value === '') return undefined;
  if (!/^\d{1,2}(\.\d+)?$/u.test(value)) return null;
  const degrees = Number(value);
  return degrees >= 0 && degrees <= 90 ? degrees : null;
}

/** The query of the page: one satellite or all, and the minimum elevation when one is typed. */
export function passesQuery(satellite: string, minElevation: number | undefined, frequencyHz: number | null): PassQuery {
  return {
    ...(satellite === ALL_SATELLITES ? {} : { satellites: [satellite] }),
    ...(minElevation === undefined ? {} : { minElevation }),
    ...(frequencyHz === null ? {} : { frequencyHz }),
  };
}

/** What the countdown says: the pass in progress, the next one, or none in the window. */
export type NextPass =
  | { readonly kind: 'now'; readonly pass: Pass; readonly seconds: number }
  | { readonly kind: 'next'; readonly pass: Pass; readonly seconds: number }
  | { readonly kind: 'none' };

/** The pass in progress at `nowMs` (seconds to its set), else the next one (seconds to its rise). */
export function nextPass(passes: readonly Pass[], nowMs: number): NextPass {
  for (const pass of passes) {
    const rise = Date.parse(pass.rise.time);
    const set = Date.parse(pass.set.time);
    if (rise <= nowMs && nowMs < set) return { kind: 'now', pass, seconds: Math.floor((set - nowMs) / 1000) };
    if (rise > nowMs) return { kind: 'next', pass, seconds: Math.floor((rise - nowMs) / 1000) };
  }
  return { kind: 'none' };
}

/** Seconds as `H:MM:SS` (or `D d H:MM:SS` from a day up). */
export function clockText(totalSeconds: number): string {
  const value = Math.max(0, Math.floor(totalSeconds));
  const days = Math.floor(value / 86_400);
  const hours = Math.floor((value % 86_400) / 3600);
  const minutes = Math.floor((value % 3600) / 60);
  const seconds = value % 60;
  const clock = `${String(hours)}:${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}`;
  return days > 0 ? `${String(days)} d ${clock}` : clock;
}

/** Seconds as whole minutes and seconds. */
export function minutesAndSeconds(totalSeconds: number): { readonly minutes: number; readonly seconds: number } {
  const value = Math.max(0, Math.round(totalSeconds));
  return { minutes: Math.floor(value / 60), seconds: value % 60 };
}

/** Centre and radius of the sky plot, in its viewBox units. */
export const SKY_CENTRE: Point = { x: 130, y: 130 };
export const SKY_RADIUS = 100;

/**
 * A direction in the sky on the polar plot: the zenith in the centre, the horizon on the outer circle, north up,
 * east to the right (the plot is the sky seen from below, as on a map of the horizon around the station).
 */
export function skyPoint(azimuthDeg: number, elevationDeg: number): Point {
  const elevation = Math.min(90, Math.max(0, elevationDeg));
  return compassPoint(SKY_CENTRE, (SKY_RADIUS * (90 - elevation)) / 90, azimuthDeg);
}

/** The SVG path of the points of a pass that have an azimuth (the zenith itself has none and is skipped). */
export function skyPath(points: readonly { readonly azimuthDeg: number | null; readonly elevationDeg: number }[]): string {
  const parts: string[] = [];
  for (const point of points) {
    if (point.azimuthDeg === null) continue;
    const at = skyPoint(point.azimuthDeg, point.elevationDeg);
    parts.push(`${parts.length === 0 ? 'M' : 'L'}${String(at.x)} ${String(at.y)}`);
  }
  return parts.join(' ');
}

type MaskPoint = { readonly azimuthDeg: number; readonly elevationDeg: number };

/** The elevation of the horizon mask at an azimuth: linear between neighbouring points around the circle, as the server judges it. */
export function maskElevationAt(points: readonly MaskPoint[], azimuthDeg: number): number {
  if (points.length === 0) return 0;
  const sorted = [...points].sort((a, b) => a.azimuthDeg - b.azimuthDeg);
  const first = sorted[0];
  const last = sorted[sorted.length - 1];
  if (first === undefined || last === undefined) return 0;
  if (sorted.length === 1) return first.elevationDeg;
  const azimuth = ((azimuthDeg % 360) + 360) % 360;
  const index = sorted.findIndex((point) => point.azimuthDeg >= azimuth);
  const lower = index <= 0 ? last : sorted[index - 1];
  const upper = index <= 0 ? { azimuthDeg: first.azimuthDeg + 360, elevationDeg: first.elevationDeg } : sorted[index];
  if (lower === undefined || upper === undefined) return 0;
  const at = azimuth < lower.azimuthDeg ? azimuth + 360 : azimuth;
  const span = upper.azimuthDeg - lower.azimuthDeg;
  if (span <= 0) return Math.max(lower.elevationDeg, upper.elevationDeg);
  return lower.elevationDeg + ((upper.elevationDeg - lower.elevationDeg) * (at - lower.azimuthDeg)) / span;
}

/** The SVG path of the horizon mask, sampled every 5° and closed around the circle; empty without points. */
export function maskPath(points: readonly MaskPoint[]): string {
  if (points.length === 0) return '';
  const ring = Array.from({ length: 72 }, (_, index) => ({ azimuthDeg: index * 5, elevationDeg: maskElevationAt(points, index * 5) }));
  return `${skyPath(ring)} Z`;
}
