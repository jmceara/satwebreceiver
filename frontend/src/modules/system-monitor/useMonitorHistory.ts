// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import type { ApiClient } from '../../api/client';
import type { MonitorSnapshot } from '../../api/types';
import { useRequest } from '../../api/useRequest';

/** What the history needs from the application. */
export interface HistoryServices {
  readonly api: Pick<ApiClient, 'getMonitorHistory'>;
}

/** The recent values of one measurement: times in seconds, oldest first, and `null` for a gap. */
export interface HistorySeries {
  readonly times: readonly number[];
  readonly values: readonly (number | null)[];
  /** Most points kept; the oldest are dropped past it. */
  readonly capacity: number;
}

/** Most points of a series kept in the browser, whatever the server's ring holds. */
export const MAX_BUFFER_POINTS = 3_600;
/** Capacity assumed for a measurement whose history reports none. */
export const DEFAULT_BUFFER_POINTS = 600;

/** The buffer size of a series: the server ring, within the bound of the browser. */
export function capacityOf(reported: number): number {
  return Math.min(MAX_BUFFER_POINTS, reported > 0 ? reported : DEFAULT_BUFFER_POINTS);
}

/** A new value appended; a repeated or older sample is ignored and the buffer never grows past its capacity. */
export function appendPoint(series: HistorySeries, time: number, value: number | null): HistorySeries {
  const newest = series.times[series.times.length - 1];
  if (newest !== undefined && newest >= time) return series;
  return {
    capacity: series.capacity,
    times: [...series.times, time].slice(-series.capacity),
    values: [...series.values, value].slice(-series.capacity),
  };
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

type Buffers = ReadonlyMap<string, HistorySeries>;

export type HistoryState =
  | { readonly status: 'loading' }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | { readonly status: 'ready'; readonly series: ReadonlyMap<string, HistorySeries>; readonly paused: boolean };

/** The samples of a snapshot appended to the buffers of the measurements that have one. */
function appendSnapshot(previous: Buffers, snapshot: MonitorSnapshot): Buffers {
  const next = new Map(previous);
  for (const measurement of snapshot.measurements) {
    const own = next.get(measurement.name);
    if (own === undefined || measurement.sampledAt === null) continue;
    const value =
      typeof measurement.value === 'number' && measurement.provenance !== 'unavailable' ? measurement.value : null;
    next.set(measurement.name, appendPoint(own, Date.parse(measurement.sampledAt) / 1000, value));
  }
  return next;
}

/**
 * The history of the named measurements: `GET /api/v1/monitor/history/{name}` once, then the samples
 * of the monitor channel (`snapshot`, from the monitoring store) appended to bounded buffers, with no
 * polling. While the tab is hidden nothing is appended; when it shows again the history is loaded again.
 * A measurement the monitor no longer publishes (404) has no series.
 */
export function useMonitorHistory(
  { api }: HistoryServices,
  snapshot: MonitorSnapshot | null,
  names: readonly string[],
): HistoryState {
  const { hidden, shown } = useVisibility();
  const namesKey = names.join(',');
  const load = useCallback(
    async (signal: AbortSignal): Promise<Buffers> => {
      const wanted = namesKey === '' ? [] : namesKey.split(',');
      const answers = await Promise.all(
        wanted.map((name) =>
          api.getMonitorHistory(name, { signal }).then(
            (history) => [name, history] as const,
            (error: unknown) => {
              if (signal.aborted) throw error;
              return [name, null] as const;
            },
          ),
        ),
      );
      const buffers = new Map<string, HistorySeries>();
      for (const [name, history] of answers) {
        if (history === null) continue;
        const capacity = capacityOf(history.capacity);
        buffers.set(name, {
          capacity,
          times: history.points.map((point) => Date.parse(point.time) / 1000).slice(-capacity),
          values: history.points.map((point) => point.value).slice(-capacity),
        });
      }
      return buffers;
    },
    [api, namesKey],
  );
  const request = useRequest(load);
  const { reload } = request;
  const loaded = request.data;

  // What happened while the tab was hidden is not in the buffers: load it again.
  useEffect(() => {
    if (shown > 0) reload();
  }, [shown, reload]);

  // The buffers follow the loaded history and then the samples of the monitor. They are derived while
  // rendering, from the history that was loaded and the last sample taken, so no effect copies state.
  const [state, setState] = useState<{
    readonly base: Buffers | null;
    readonly sequence: number | undefined;
    readonly buffers: Buffers | null;
  }>({ base: null, sequence: undefined, buffers: null });
  let current = state;
  if (current.base !== loaded) current = { base: loaded, sequence: current.sequence, buffers: loaded };
  if (snapshot !== null && current.sequence !== snapshot.sequence) {
    // One append per sample of the monitor; none while the tab is hidden (the history is loaded again then).
    current = {
      ...current,
      sequence: snapshot.sequence,
      buffers: hidden || current.buffers === null ? current.buffers : appendSnapshot(current.buffers, snapshot),
    };
  }
  if (current !== state) setState(current);
  const buffers = current.buffers;

  if (buffers !== null) return { status: 'ready', series: buffers, paused: hidden };
  return request.status === 'error' ? { status: 'error', error: request.error, reload } : { status: 'loading' };
}
