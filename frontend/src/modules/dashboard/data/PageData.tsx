// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useCallback, useContext, useEffect, useMemo, useState, useSyncExternalStore, type ReactNode } from 'react';

import type { ApiClient } from '../../../api/client';
import { ApiClientError } from '../../../api/errors';
import type { HistoryRange, SeriesHistory, SeriesInfo, SeriesList } from '../../../api/metricsHistory';
import type { ProductItem } from '../../../api/types';
import { useRequest } from '../../../api/useRequest';
import type { ZoomWindow } from '../../../shared/charts/HistoryChart';
import { SeriesChoicesContext, type SeriesChoices } from '../../../shared/widgets/seriesChoices';
import { useMonitor, type MonitorServices, type MonitorState } from '../useMonitor';
import type { StageId } from './chain';
import { PACKET_LOSS, PACKET_LOSS_SOURCES, packetLossHistory, packetLossInfo } from './packetLoss';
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

function withPacketLoss(series: readonly SeriesInfo[]): ReadonlyMap<string, SeriesInfo> {
  const byName = new Map(series.map((entry) => [entry.name, entry]));
  const loss = packetLossInfo(byName);
  if (loss !== null) byName.set(loss.name, loss);
  return byName;
}

interface PageData {
  /** The one live subscription of the page (`monitor.snapshot`): every widget reads it from here. */
  readonly monitor: MonitorState;
  readonly catalogue: SeriesCatalogue;
  readonly store: HistoryStore;
  /** The zoom shared by the charts of the page, used unless the page option *synchronised zoom* is off. */
  readonly zoom: ZoomWindow | null;
  /** The range the zoom was made in: the charts read it while the zoom holds, so the window is inside what they show. */
  readonly zoomRange: HistoryRange | null;
  readonly setZoom: (window: ZoomWindow | null, range?: HistoryRange) => void;
  /** The figures and charts of the page stand still; the subscription stays open. */
  readonly paused: boolean;
  readonly setPaused: (paused: boolean) => void;
  /** The image the person picked in the strip for the story; `null`: the newest one. */
  readonly featured: ProductItem | null;
  readonly setFeatured: (product: ProductItem | null) => void;
  /** The page has a story to show a picked image in. */
  readonly hasStory: boolean;
  readonly setHasStory: (present: boolean) => void;
  /** The stage of the signal chain that is open (task 414); `null` until the person picks one. */
  readonly stage: StageId | null;
  readonly setStage: (stage: StageId) => void;
  /** The measurement a key figure asked the history of the page to show; a new object for each request. */
  readonly asked: { readonly series: string } | null;
  readonly askFor: (series: string) => void;
  /** The page has a history chart that shows what is asked for. */
  readonly hasHistory: boolean;
  readonly setHasHistory: (present: boolean) => void;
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
  const live = useMonitor(services.monitor);
  const [frozen, setFrozen] = useState<MonitorState | null>(null);
  const monitor = frozen ?? live;
  const paused = frozen !== null;
  const [featured, setFeatured] = useState<ProductItem | null>(null);
  const [hasStory, setHasStory] = useState(false);
  const [stage, setStage] = useState<StageId | null>(null);
  const [asked, setAsked] = useState<{ readonly series: string } | null>(null);
  const [hasHistory, setHasHistory] = useState(false);
  const askFor = useCallback((series: string) => {
    setAsked({ series });
  }, []);
  const { api } = services;
  const loadSeries = useCallback((signal: AbortSignal) => api.getMetricsSeries({ signal }), [api]);
  const request = useRequest(loadSeries);
  const [zoomed, setZoomed] = useState<{ readonly window: ZoomWindow; readonly range: HistoryRange | null } | null>(null);
  const setZoom = useCallback((window: ZoomWindow | null, range?: HistoryRange) => {
    setZoomed(window === null ? null : { window, range: range ?? null });
  }, []);
  const store = useMemo(
    () => new HistoryStore((query, signal) => api.getMetricsHistory(query, { signal })),
    [api],
  );

  useEffect(() => {
    if (paused) return undefined;
    const timer = window.setInterval(() => {
      if (document.visibilityState !== 'hidden') store.refresh();
    }, HISTORY_REFRESH_MS);
    return () => {
      window.clearInterval(timer);
    };
  }, [store, paused]);
  useEffect(
    () => () => {
      store.dispose();
    },
    [store],
  );
  const setPaused = useCallback(
    (next: boolean) => {
      setFrozen(next ? live : null);
      if (!next) store.refresh();
    },
    [live, store],
  );

  const { reload } = request;
  const failed = request.status === 'error';
  const failure = request.status === 'error' ? request.error : null;
  const catalogue = useMemo<SeriesCatalogue>(() => {
    if (failed) {
      return isNotImplemented(failure) ? { status: 'notImplemented' } : { status: 'error', error: failure, reload };
    }
    if (request.data === null) return { status: 'loading' };
    if (!request.data.enabled) return { status: 'disabled' };
    return { status: 'ready', list: request.data, byName: withPacketLoss(request.data.series) };
  }, [failed, failure, request.data, reload]);

  const value = useMemo<PageData>(
    () => ({
      monitor,
      catalogue,
      store,
      zoom: zoomed?.window ?? null,
      zoomRange: zoomed?.range ?? null,
      setZoom,
      paused,
      setPaused,
      featured,
      setFeatured,
      hasStory,
      setHasStory,
      stage,
      setStage,
      asked,
      askFor,
      hasHistory,
      setHasHistory,
    }),
    [monitor, catalogue, store, zoomed, setZoom, paused, setPaused, featured, hasStory, stage, asked, askFor, hasHistory],
  );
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
  const derived = names.includes(PACKET_LOSS);
  const key = [...new Set(names.flatMap((name) => (name === PACKET_LOSS ? PACKET_LOSS_SOURCES : [name])))].join(',');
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
  const series = useMemo(() => {
    const loss = derived ? packetLossHistory(state.series) : undefined;
    return loss === undefined ? state.series : new Map([...state.series, [loss.name, loss]]);
  }, [state.series, derived]);
  return { ...state, series, retry };
}
