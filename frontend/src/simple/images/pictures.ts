// SPDX-License-Identifier: GPL-3.0-or-later

import type { ProductItem, SatelliteProfileView } from '../../api/types';

/** The satellite takes a photo of the whole Earth every half hour that the station can colour. */
export const PICTURE_INTERVAL_MS = 30 * 60_000;
/** Past this, the newest picture is no longer "now": two were missed. */
const OLD_AFTER_MS = 100 * 60_000;
/** The names of the full disk: the one in the file names of the broadcast, and the one of its text. */
export const FULL_DISK = ['FD', 'Full Disk'] as const;

const HOUR_MS = 3_600_000;

export type Day = 'today' | 'yesterday';

/** What an animation goes through: a day, or everything the station keeps. */
export type Span = Day | 'all';

/** At most `most` items spread evenly over `items`, the first and the last always among them. */
export function evenly<T>(items: readonly T[], most: number): readonly T[] {
  if (items.length <= most) return items;
  return Array.from({ length: most }, (_, index) => items[Math.round((index * (items.length - 1)) / (most - 1))] as T);
}

/** The day of the viewer, from midnight to midnight, in RFC 3339 UTC. */
export function dayRange(now: number, day: Day): { readonly from: string; readonly to: string } {
  const start = new Date(now);
  start.setHours(0, 0, 0, 0);
  if (day === 'yesterday') start.setDate(start.getDate() - 1);
  const end = new Date(start);
  end.setDate(end.getDate() + 1);
  return { from: start.toISOString(), to: end.toISOString() };
}

/** Hours and minutes of the viewer's clock, the same in both languages, as the mockup draws them. */
export function clockOf(time: string | number): string {
  return new Intl.DateTimeFormat('pt-BR', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(new Date(time));
}

/** Whether most of the side of the Earth that the satellite sees is dark: the hour of the sun under it. */
export function isNight(time: string, longitude: number): boolean {
  const at = new Date(time);
  const hour = (at.getUTCHours() + at.getUTCMinutes() / 60 + longitude / 15 + 24) % 24;
  return hour < 6 || hour >= 18;
}

export const isOld = (time: string, now: number) => now - Date.parse(time) > OLD_AFTER_MS;

/** How many pictures did not arrive between two neighbours; 0 when none. */
export function missingBetween(earlier: string, later: string): number {
  return Math.max(0, Math.round((Date.parse(later) - Date.parse(earlier)) / PICTURE_INTERVAL_MS) - 1);
}

/** The place in the sky of the satellite of a picture; `null` when the station does not know it. */
export function longitudeOf(satellite: string | null, profiles: readonly SatelliteProfileView[]): number | null {
  if (satellite === null) return null;
  const id = satellite.toLowerCase();
  const view = profiles.find(({ profile }) => profile.id === id);
  return view?.profile.orbit.type === 'geostationary' ? view.profile.orbit.longitudeDegrees.value : null;
}

/** What the station is doing for its first picture. */
export type Stage = 'searching' | 'receiving' | 'making';

/** The channels that make the colour picture: the visible one (2 of GOES, 3 of Himawari) and the infrared one, of one scan. */
export function hasBothParts(items: readonly ProductItem[]): boolean {
  const of = (channels: readonly number[]) => items.filter((item) => item.status === 'complete' && channels.includes(Number(item.channel)));
  const named = (name: string) => items.filter((item) => item.status === 'complete' && item.channel === name);
  // The parts of Himawari that GOES relays have names, not numbers.
  const infrared = [...of([13]), ...named('IR1')];
  return [...of([2, 3]), ...named('VIS')].some((visible) => infrared.some((other) => Math.abs(Date.parse(other.time) - Date.parse(visible.time)) < PICTURE_INTERVAL_MS / 2));
}

/** Whole days of pictures that still fit; `null` when the station does not say how much is free. */
export function daysLeft(availableBytes: number | null, perDay: number): number | null {
  return availableBytes === null || perDay <= 0 ? null : Math.floor(availableBytes / perDay);
}

export const minutesSince = (time: string, now: number) => Math.max(0, Math.floor((now - Date.parse(time)) / 60_000));
export const hoursSince = (time: string, now: number) => Math.floor((now - Date.parse(time)) / HOUR_MS);
