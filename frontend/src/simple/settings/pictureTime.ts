// SPDX-License-Identifier: GPL-3.0-or-later

import type { RetentionApi, RetentionPolicy } from '../../api/retention';
import type { ApiClient } from '../../api/client';
import type { MonitorSnapshot, ProductItem } from '../../api/types';

/** The rules that make the pictures of the Simple mode (ADR-046, decision 6): GeoColor, of GOES and of Himawari. */
export const PICTURE_RULES = ['usrg-geocolor', 'usrg-geocolor-himawari9'] as const;
/** The choices of the approved mockup, in days. */
export const KEEP_DAYS = [2, 7, 30] as const;

/** One picture, in octets, and the pictures of a day: the measured size of docs/operations/retention.md (task 431), until the station has its own. */
const TYPICAL_PICTURE_BYTES = 49e6;
const TYPICAL_PICTURES_PER_DAY = 48;
const DAY_MS = 86_400_000;

/** The identifier of the policy the station keeps for a rule (`composite-<rule>`, task 431). */
export const pictureKeepPolicy = (rule: string) => `composite-${rule}`;

/** How many days the pictures are kept; `null` when no enabled policy deletes them by age. */
export function keptDays(policies: readonly RetentionPolicy[]): number | null {
  const policy = policies.find((candidate) => candidate.id === pictureKeepPolicy(PICTURE_RULES[0]));
  if (policy?.enabled !== true || policy.maxAge === undefined) return null;
  const { value, unit } = policy.maxAge;
  switch (unit) {
    case 'minutes':
      return value / 1_440;
    case 'hours':
      return value / 24;
    case 'days':
      return value;
    case 'weeks':
      return value * 7;
  }
}

/** Octets of a day of pictures: from the pictures of the station when it has some, otherwise the typical ones. */
export function bytesPerDay(pictures: readonly ProductItem[]): number {
  const times = pictures.map((picture) => Date.parse(picture.time)).filter((time) => !Number.isNaN(time)).sort((a, b) => a - b);
  const gaps = times.slice(1).map((time, index) => time - (times[index] ?? time)).filter((gap) => gap > 0).sort((a, b) => a - b);
  const gap = gaps[Math.floor(gaps.length / 2)];
  if (gap === undefined) return TYPICAL_PICTURE_BYTES * TYPICAL_PICTURES_PER_DAY;
  const size = pictures.reduce((sum, picture) => sum + picture.sizeBytes, 0) / pictures.length;
  return size * (DAY_MS / gap);
}

/** Whole gigabytes, rounded up: an estimate for a person, not a measurement. */
export function gigabytes(days: number, perDay: number): number {
  return Math.max(1, Math.ceil((days * perDay) / 1e9));
}

/**
 * Keeps the pictures for `days`. The station enables a policy only with the digest of its preview, so each one is saved,
 * previewed and enabled; nothing is deleted here, the station does it on its own time.
 */
export async function keepPictures(retention: RetentionApi, policies: readonly RetentionPolicy[], days: number, rules: readonly string[] = PICTURE_RULES): Promise<void> {
  for (const rule of rules) {
    const id = pictureKeepPolicy(rule);
    const stored = policies.find((policy) => policy.id === id);
    await retention.saveRetentionPolicy(id, {
      name: stored?.name ?? `Short retention: ${rule}`,
      action: 'delete',
      area: 'derived',
      satellites: stored?.satellites ?? [],
      productTypes: stored?.productTypes ?? [],
      statuses: stored?.statuses ?? [],
      rule,
      criterion: 'maxAge',
      limit: days,
      unit: 'days',
      schedule: stored?.schedule ?? null,
    });
    const preview = await retention.previewRetentionPolicy(id, 1);
    await retention.enableRetentionPolicy(id, preview.digest);
  }
}

/** The last pictures of the station, enough to say how much a day of them takes. */
export async function lastPictures(api: Pick<ApiClient, 'getProducts'>, signal: AbortSignal): Promise<readonly ProductItem[]> {
  const list = await api.getProducts({ rule: [PICTURE_RULES[0]], type: ['enhanced'], limit: 12, offset: 0 }, { signal });
  return list.items;
}

export interface DiskSpace {
  readonly usedPercent: number;
  readonly availableBytes: number | null;
  /** See `isAlmostFull`. */
  readonly almostFull: boolean;
}

/** Limits for a station that sends none, in used percentage. */
const WARNING_PERCENT = 85;
const ERROR_PERCENT = 95;
/** About four days of pictures. */
const LITTLE_SPACE_BYTES = 10e9;

/**
 * Whether the space is worth a word: past the error limit of the station, or past its warning with little space left. The
 * warning alone would call a large disk almost full with more than a hundred gigabytes free.
 */
function isAlmostFull(usedPercent: number, availableBytes: number | null, limits: { readonly warning: number; readonly error: number } | null): boolean {
  if (usedPercent >= (limits?.error ?? ERROR_PERCENT)) return true;
  return usedPercent >= (limits?.warning ?? WARNING_PERCENT) && availableBytes !== null && availableBytes < LITTLE_SPACE_BYTES;
}

/** The fullest of the disks the station writes to; `null` when it does not measure them. */
export function diskSpace(snapshot: MonitorSnapshot): DiskSpace | null {
  const number = (name: string) => {
    const value = snapshot.measurements.find((measurement) => measurement.name === name)?.value;
    return typeof value === 'number' ? value : null;
  };
  let fullest: DiskSpace | null = null;
  for (const measurement of snapshot.measurements) {
    const volume = /^storage\.(volume\d+)_used_percent$/.exec(measurement.name)?.[1];
    if (volume === undefined || typeof measurement.value !== 'number') continue;
    if (fullest !== null && fullest.usedPercent >= measurement.value) continue;
    const availableBytes = number(`storage.${volume}_available_bytes`);
    fullest = {
      usedPercent: measurement.value,
      availableBytes,
      almostFull: isAlmostFull(measurement.value, availableBytes, measurement.thresholds),
    };
  }
  return fullest;
}
