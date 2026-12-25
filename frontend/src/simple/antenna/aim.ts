// SPDX-License-Identifier: GPL-3.0-or-later

import { shortestTurn } from '../../modules/antenna-alignment/phoneSensors';

/** Where to point: whole degrees, from true north and above the horizon. */
export interface Target {
  readonly azimuth: number;
  readonly elevation: number;
}

/** How far the phone is from the target, whole degrees: to the left or below when negative. */
export interface Aim {
  readonly turn: number;
  readonly lift: number;
}

/** What the phone reads: the compass before the correction, and the tilt. */
export interface PhoneReading {
  readonly compass: number;
  readonly tilt: number;
}

export function aimOf(reading: PhoneReading, declination: number, target: Target): Aim {
  return { turn: Math.round(shortestTurn(target.azimuth, reading.compass + declination)), lift: Math.round(reading.tilt - target.elevation) };
}

/** Within these degrees the direction, or the height, is right; it stays so until the wider limit, so the words do not flicker. */
const LIMITS = { turn: { enter: 3, leave: 5 }, lift: { enter: 3, leave: 4 } } as const;

export function isRight(axis: keyof Aim, value: number, wasRight: boolean): boolean {
  return Math.abs(value) <= LIMITS[axis][wasRight ? 'leave' : 'enter'];
}

const COMPASS_POINTS = ['north', 'northEast', 'east', 'southEast', 'south', 'southWest', 'west', 'northWest'] as const;
export type CompassPoint = (typeof COMPASS_POINTS)[number];

export function compassPoint(azimuth: number): CompassPoint {
  return COMPASS_POINTS[Math.round(azimuth / 45) % 8] ?? 'north';
}

export type HeightWord = 'horizon' | 'low' | 'half' | 'high' | 'overhead';

export function heightWord(elevation: number): HeightWord {
  if (elevation < 20) return 'horizon';
  if (elevation < 38) return 'low';
  if (elevation < 56) return 'half';
  return elevation < 75 ? 'high' : 'overhead';
}

/** A bearing between 0 and 359. */
export const bearing = (degrees: number) => ((Math.round(degrees) % 360) + 360) % 360;
