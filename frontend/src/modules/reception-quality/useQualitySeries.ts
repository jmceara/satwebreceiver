// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useMemo, useState } from 'react';

import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';
import type { QualityPoint } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import type { QualityValue } from './charts';

/** What the screen needs from the application. */
export interface QualityServices {
  readonly api: Pick<ApiClient, 'getQualityMeasurements' | 'getQualitySeries' | 'getReceptionSettingChanges'>;
  readonly socket: Pick<SocketClient, 'subscribeMonitor'>;
}

export type RangeId = 'live' | '1h' | '6h' | '24h' | '7d' | '30d';

const HOUR_MS = 3_600_000;
const DAY_MS = 24 * HOUR_MS;

export interface RangeDef {
  readonly id: RangeId;
  /** Length of the range in milliseconds. */
  readonly spanMs: number;
  readonly days: number;
}

/** The ranges of the selector; `live` is the last 15 minutes followed by the monitor channel. */
export const LIVE_RANGE: RangeDef = { id: 'live', spanMs: 15 * 60_000, days: 0 };

export const RANGES: readonly RangeDef[] = [
  LIVE_RANGE,
  { id: '1h', spanMs: HOUR_MS, days: 0 },
  { id: '6h', spanMs: 6 * HOUR_MS, days: 0 },
  { id: '24h', spanMs: DAY_MS, days: 1 },
  { id: '7d', spanMs: 7 * DAY_MS, days: 7 },
  { id: '30d', spanMs: 30 * DAY_MS, days: 30 },
];

export const DEFAULT_RANGE: RangeId = 'live';

/** The range of an address parameter; an unknown or missing value is Live. */
export function rangeOf(value: string | null): RangeDef {
  return RANGES.find((range) => range.id === value) ?? LIVE_RANGE;
}

/** Most points of a series kept in the live buffer; the oldest are dropped. */
export const LIVE_BUFFER_POINTS = 1_800;
/** Longest width, in points, asked of the server. */
export const MAX_POINTS = 720;
/** The width is rounded to this step so that resizing a little does not ask again. */
const WIDTH_STEP = 40;

/** `maxPoints` of a request: the width of the chart in pixels, between 10 and 720. */
export function maxPointsFor(width: number): number {
  const rounded = Math.ceil(width / WIDTH_STEP) * WIDTH_STEP;
  return Math.min(MAX_POINTS, Math.max(10, rounded));
}

/** RFC 3339 in UTC, to the second, as the API takes it. */
function rfc3339(ms: number): string {
  return new Date(ms).toISOString().replace(/\.\d{3}Z$/, 'Z');
}

function valueOf(point: QualityPoint): QualityValue {
  return { time: Date.parse(point[0]) / 1000, min: point[1], mean: point[2], max: point[3], last: point[4] };
}

export type SeriesState =
  | { readonly status: 'loading' }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | {
      readonly status: 'ready';
      readonly values: ReadonlyMap<string, readonly QualityValue[]>;
      readonly bucketMinutes: number;
      readonly reload: () => void;
    };

interface LiveBuffer {
  readonly key: string;
  readonly values: ReadonlyMap<string, readonly QualityValue[]>;
  /** `sampledAt` of the last value taken, by name: a sample the monitor repeats is taken once. */
  readonly sampled: ReadonlyMap<string, string>;
}

/** Whether the tab is visible, and how many times it became visible again. */
function useVisibility(): { readonly hidden: boolean; readonly shown: number } {
  const [state, setState] = useState(() => ({ hidden: document.hidden, shown: 0 }));
  useEffect(() => {
    const onChange = () => {
      setState((previous) =>
        document.hidden ? { ...previous, hidden: true } : { hidden: false, shown: previous.shown + 1 },
      );
    };
    document.addEventListener('visibilitychange', onChange);
    return () => {
      document.removeEventListener('visibilitychange', onChange);
    };
  }, []);
  return state;
}

/**
 * The series of the charts: one request to `GET /api/v1/quality/series` with every name asked for,
 * `maxPoints` following the width of the charts. **Live** asks for the last 15 minutes and then
 * appends the values of the `monitor.snapshot` channel to a buffer of at most `LIVE_BUFFER_POINTS`
 * points of each series, with no polling. While the tab is hidden nothing is appended and nothing is
 * requested; when it shows again the data is loaded again.
 */
export function useQualitySeries(
  { api, socket }: QualityServices,
  range: RangeDef,
  names: readonly string[],
  width: number,
): SeriesState {
  const { hidden, shown } = useVisibility();
  const namesKey = names.join(',');
  const maxPoints = maxPointsFor(width);
  const live = range.id === 'live';
  const key = `${range.id}|${namesKey}|${String(maxPoints)}|${String(shown)}`;

  const load = useCallback(
    async (signal: AbortSignal) => {
      if (namesKey === '') return { bucketMinutes: 1, values: new Map<string, readonly QualityValue[]>() };
      const to = Date.now();
      const answer = await api.getQualitySeries(
        { names: namesKey.split(','), from: rfc3339(to - range.spanMs), to: rfc3339(to), maxPoints },
        { signal },
      );
      return {
        bucketMinutes: answer.bucketMinutes,
        values: new Map(answer.series.map((series) => [series.name, series.points.map(valueOf)] as const)),
      };
    },
    [api, namesKey, range.spanMs, maxPoints],
  );
  const request = useRequest(load);
  const { reload } = request;
  // The data is loaded again when the tab becomes visible: what happened while it was hidden is not on screen.
  useEffect(() => {
    const onVisible = () => {
      if (!document.hidden) reload();
    };
    document.addEventListener('visibilitychange', onVisible);
    return () => {
      document.removeEventListener('visibilitychange', onVisible);
    };
  }, [reload]);

  const [buffer, setBuffer] = useState<LiveBuffer | null>(null);
  useEffect(() => {
    if (!live || hidden) return undefined;
    const wanted = new Set(namesKey.split(',').filter((name) => name !== ''));
    return socket.subscribeMonitor({
      onEvent: (event) => {
        setBuffer((previous) => {
          const base: LiveBuffer = previous?.key === key ? previous : { key, values: new Map(), sampled: new Map() };
          const values = new Map(base.values);
          const sampled = new Map(base.sampled);
          const oldest = Date.now() / 1000 - LIVE_RANGE.spanMs / 1000;
          for (const measurement of event.data.measurements) {
            const { name, value, provenance, sampledAt } = measurement;
            if (!wanted.has(name) || sampledAt === null || sampled.get(name) === sampledAt) continue;
            sampled.set(name, sampledAt);
            if (typeof value !== 'number' || provenance === 'unavailable') continue;
            const time = Date.parse(sampledAt) / 1000;
            const own = values.get(name) ?? [];
            const newest = own[own.length - 1];
            if (newest !== undefined && newest.time >= time) continue;
            const next = [...own, { time, min: value, mean: value, max: value, last: value }].filter(
              (point) => point.time >= oldest,
            );
            values.set(name, next.slice(-LIVE_BUFFER_POINTS));
          }
          return { key, values, sampled };
        });
      },
    });
  }, [socket, live, hidden, key, namesKey]);

  const stored = request.data;
  const failed = request.status === 'error';
  const error: unknown = request.status === 'error' ? request.error : undefined;
  const appended = buffer?.key === key ? buffer.values : null;
  return useMemo((): SeriesState => {
    if (stored === null) {
      return failed ? { status: 'error', error, reload } : { status: 'loading' };
    }
    if (!live || appended === null) return { status: 'ready', values: stored.values, bucketMinutes: stored.bucketMinutes, reload };
    // The stored minutes up to the first live value, then the live values.
    const merged = new Map<string, readonly QualityValue[]>();
    for (const [name, points] of stored.values) {
      const first = appended.get(name)?.[0];
      merged.set(name, first === undefined ? points : points.filter((point) => point.time < first.time));
    }
    for (const [name, points] of appended) merged.set(name, [...(merged.get(name) ?? []), ...points]);
    return { status: 'ready', values: merged, bucketMinutes: stored.bucketMinutes, reload };
  }, [stored, appended, live, failed, error, reload]);
}
