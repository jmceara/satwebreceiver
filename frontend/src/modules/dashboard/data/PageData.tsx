// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useCallback, useContext, useEffect, useMemo, useState, useSyncExternalStore, type ReactNode } from 'react';

import type { ApiClient } from '../../../api/client';
import { ApiClientError } from '../../../api/errors';
import type { HistoryRange, SeriesHistory, SeriesInfo, SeriesList } from '../../../api/metricsHistory';
import { useRequest } from '../../../api/useRequest';
import type { ZoomWindow } from '../../../shared/charts/HistoryChart';
import { SeriesChoicesContext, type SeriesChoices } from '../../../shared/widgets/seriesChoices';
import { useMonitor, type MonitorServices, type MonitorState } from '../useMonitor';
import { HISTORY_POINTS, HistoryStore, type HistoryStatus } from './historyStore';

/** What the page data service needs from the application. */
export interface PageDataServices {
  readonly api: Pick<ApiClient, 'getMetricsSeries' | 'getMetricsHistory'>;
  readonly monitor: MonitorServices;
}

/** Each minute the page reads the history again; between two reads a chart appends the live value. */
export const HISTORY_REFRESH_MS = 60_000;

/** The series the station keeps: what the choosers offer and what units and thresholds the cards use. */
export type SeriesCatalogue =
  | { readonly status: 'loading' }
  /** The station has no history store (`501 api.not_implemented`). */
  | { readonly status: 'notImplemented' }
  /** The store exists and is switched off in the configuration. */
  | { readonly status: 'disabled' }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | { readonly status: 'ready'; readonly list: SeriesList; readonly byName: ReadonlyMap<string, SeriesInfo> };

interface PageData {
  /** The one live subscription of the page (`monitor.snapshot`): every widget reads it from here. */
  readonly monitor: MonitorState;
  readonly catalogue: SeriesCatalogue;
  readonly store: HistoryStore;
  /** The zoom shared by the charts of the page, used by the ones whose page option *synchronised zoom* is on. */
  readonly zoom: ZoomWindow | null;
  readonly setZoom: (window: ZoomWindow | null) => void;
}

const PageDataContext = createContext<PageData | null>(null);

export function usePageData(): PageData {
  const data = useContext(PageDataContext);
  if (data === null) throw new Error('A history widget needs the PageDataProvider');
  return data;
}

function isNotImplemented(error: unknown): boolean {
  return error instanceof ApiClientError && (error.status === 501 || error.code === 'api.not_implemented');
}

/** The page data service: one monitor subscription, one series list and one history store for the whole dashboard. */
export function PageDataProvider({ services, children }: { readonly services: PageDataServices; readonly children: ReactNode }) {
  const monitor = useMonitor(services.monitor);
  const { api } = services;
  const loadSeries = useCallback((signal: AbortSignal) => api.getMetricsSeries({ signal }), [api]);
  const request = useRequest(loadSeries);
  const [zoom, setZoom] = useState<ZoomWindow | null>(null);
  const store = useMemo(
    () => new HistoryStore((query, signal) => api.getMetricsHistory(query, { signal })),
    [api],
  );

  useEffect(() => {
    const timer = window.setInterval(() => {
      if (document.visibilityState !== 'hidden') store.refresh();
    }, HISTORY_REFRESH_MS);
    return () => {
      window.clearInterval(timer);
      store.dispose();
    };
  }, [store]);

  const { reload } = request;
  const failed = request.status === 'error';
  const failure = request.status === 'error' ? request.error : null;
  const catalogue = useMemo<SeriesCatalogue>(() => {
    if (failed) {
      return isNotImplemented(failure) ? { status: 'notImplemented' } : { status: 'error', error: failure, reload };
    }
    if (request.data === null) return { status: 'loading' };
    if (!request.data.enabled) return { status: 'disabled' };
    return { status: 'ready', list: request.data, byName: new Map(request.data.series.map((entry) => [entry.name, entry])) };
  }, [failed, failure, request.data, reload]);

  const value = useMemo<PageData>(() => ({ monitor, catalogue, store, zoom, setZoom }), [monitor, catalogue, store, zoom]);
  const choices = useMemo<SeriesChoices>(
    () =>
      catalogue.status === 'ready'
        ? { status: 'ready', series: catalogue.list.series.map((entry) => ({ name: entry.name, unit: entry.unit })) }
        : { status: catalogue.status === 'loading' ? 'loading' : 'unavailable', series: [] },
    [catalogue],
  );
  return (
    <PageDataContext.Provider value={value}>
      <SeriesChoicesContext.Provider value={choices}>{children}</SeriesChoicesContext.Provider>
    </PageDataContext.Provider>
  );
}

export interface HistoryOf {
  readonly status: HistoryStatus;
  readonly error: unknown;
  readonly series: ReadonlyMap<string, SeriesHistory>;
  readonly from: number | null;
  readonly to: number | null;
  readonly stepSeconds: number | null;
  readonly version: number;
  readonly retry: () => void;
}

/** The history of some series for a range, from the page store (one batched request per range for all widgets). */
export function useHistory(names: readonly string[], range: HistoryRange, points: number = HISTORY_POINTS): HistoryOf {
  const { store, catalogue } = usePageData();
  const request = useMemo(() => ({ range, points }), [range, points]);
  const key = names.join(',');
  const kept = catalogue.status === 'ready';
  useEffect(() => {
    if (!kept || key === '') return undefined;
    return store.want(request, key.split(','));
  }, [store, request, key, kept]);
  const state = useSyncExternalStore(
    store.subscribe,
    () => store.stateOf(request),
    () => store.stateOf(request),
  );
  const retry = useCallback(() => {
    store.refresh(request);
  }, [store, request]);
  return { ...state, retry };
}
