// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect } from 'react';

import type { ApiClient } from '../../api/client';
import type { ReceptionSettingChange } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import type { RangeDef } from './useQualitySeries';

/**
 * The receiver setting changes recorded with the receptions (task 262, ADR-029): the gain, the AGC
 * and the Bias-T at the start of each reception and each change during it, so a change of the error
 * rate can be read against the setting that changed. Read for the range of the charts; refreshed
 * while the live range is shown.
 */

/** How often the live range reads the changes again, milliseconds. */
export const LIVE_REFRESH_MS = 30_000;
/** Most changes one range shows (the server's page). */
export const MAX_CHANGES = 1_000;

export type SettingChangesServices = Pick<ApiClient, 'getReceptionSettingChanges'>;

function rfc3339(ms: number): string {
  return new Date(ms).toISOString();
}

export interface SettingChangesState {
  readonly status: 'loading' | 'ready' | 'error';
  readonly items: readonly ReceptionSettingChange[];
  /** More changes match than were read. */
  readonly truncated: boolean;
  readonly error: unknown;
  readonly reload: () => void;
}

/** The changes in the range of the charts. */
export function useSettingChanges(api: SettingChangesServices, range: RangeDef): SettingChangesState {
  const load = useCallback(
    (signal: AbortSignal) => {
      // The server reads times to the whole second and `to` is exclusive: rounded up, so a change made
      // in the current second is in the range.
      const to = Math.ceil(Date.now() / 1000) * 1000;
      return api.getReceptionSettingChanges({ from: rfc3339(to - range.spanMs), to: rfc3339(to), limit: MAX_CHANGES }, { signal });
    },
    [api, range.spanMs],
  );
  const request = useRequest(load);
  const { reload } = request;
  useEffect(() => {
    if (range.id !== 'live') return undefined;
    const timer = setInterval(() => {
      if (!document.hidden) reload();
    }, LIVE_REFRESH_MS);
    return () => {
      clearInterval(timer);
    };
  }, [range.id, reload]);
  const data = request.data;
  return {
    status: data !== null ? 'ready' : request.status === 'error' ? 'error' : 'loading',
    items: data?.items ?? [],
    truncated: data !== null && data.total > data.items.length,
    error: request.status === 'error' ? request.error : null,
    reload,
  };
}

/**
 * The time of a change in UTC with the zone written, as the legend of the charts writes it. Kept here
 * so the screen does not load the plotting library before its first chart.
 */
export function changeTime(changedAt: string): string {
  const ms = Date.parse(changedAt);
  return Number.isFinite(ms) ? `${new Date(ms).toISOString().slice(0, 19).replace('T', ' ')} UTC` : changedAt;
}

/** The changes made during a reception (not its start values), as chart markers in seconds. */
export function markersOf(items: readonly ReceptionSettingChange[]): readonly number[] {
  const times = new Set<number>();
  for (const item of items) {
    if (item.previous === null) continue;
    const ms = Date.parse(item.changedAt);
    if (Number.isFinite(ms)) times.add(Math.floor(ms / 1000));
  }
  return [...times].sort((a, b) => a - b);
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/**
 * A recorded value as text, in the words of the interface: a gain as its decibels, stages or preset,
 * the AGC as its mode or off, the Bias-T as on or off. `null` for a value the screen cannot read.
 */
export function valueText(
  setting: ReceptionSettingChange['setting'],
  value: unknown,
  words: { readonly on: string; readonly off: string; readonly db: (value: number) => string },
): string | null {
  if (setting === 'biasTee') return typeof value === 'boolean' ? (value ? words.on : words.off) : null;
  if (!isObject(value)) return null;
  if (setting === 'agc') {
    const mode = value['mode'];
    return mode === null ? words.off : typeof mode === 'string' ? mode : null;
  }
  const overall = value['overallDb'];
  if (typeof overall === 'number') return words.db(overall);
  const preset = value['preset'];
  const index = value['index'];
  if (typeof preset === 'string' && typeof index === 'number') return `${preset} ${String(index)}`;
  const stages = value['stages'];
  if (!Array.isArray(stages)) return null;
  const parts: string[] = [];
  for (const stage of stages as unknown[]) {
    if (!isObject(stage) || typeof stage['stage'] !== 'string') return null;
    const db = stage['db'];
    const position = stage['index'];
    if (typeof db === 'number') parts.push(`${stage['stage']} ${words.db(db)}`);
    else if (typeof position === 'number') parts.push(`${stage['stage']} #${String(position)}`);
    else return null;
  }
  return parts.join(', ');
}
