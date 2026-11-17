// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isReceptionsChanged } from '../../api/guards';
import type { SocketClient } from '../../api/socket';
import {
  RECEPTIONS_CHANNEL,
  type ProductList,
  type ReceptionDetail,
  type ReceptionFacets,
  type ReceptionList,
  type ReceptionsChanged,
} from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { apiQuery, clockOffsetMs, type ReceptionView } from './receptionHistory';

/** What the screen needs from the application. */
export interface ReceptionServices {
  readonly api: Pick<ApiClient, 'getReceptions' | 'getReceptionFacets' | 'getReception' | 'getReceptionProducts'>;
  readonly socket: Pick<SocketClient, 'subscribe'>;
}

/** Shortest time between two reloads caused by the notices of the channel. */
export const NOTICE_THROTTLE_MS = 1_000;

/** Products of a reception shown on a page of the detail. */
export const PRODUCTS_PAGE_SIZE = 12;

/**
 * Runs `reload` when a notice of `receptions.history` arrives (`relevant` says whether it concerns
 * the data on screen), at most once per `NOTICE_THROTTLE_MS`: a reception is checkpointed every few
 * seconds and the screen follows it without hammering the server. The channel is optional: without it
 * the screen shows what the last request returned.
 */
export function useReceptionNotices(
  socket: Pick<SocketClient, 'subscribe'>,
  reload: () => void,
  relevant: (notice: ReceptionsChanged) => boolean,
): void {
  const reloadRef = useRef(reload);
  const relevantRef = useRef(relevant);
  useEffect(() => {
    reloadRef.current = reload;
    relevantRef.current = relevant;
  });
  useEffect(() => {
    let timer: number | null = null;
    const unsubscribe = socket.subscribe(RECEPTIONS_CHANNEL, isReceptionsChanged, {
      onEvent: (event) => {
        if (!relevantRef.current(event.data) || timer !== null) return;
        timer = window.setTimeout(() => {
          timer = null;
          reloadRef.current();
        }, NOTICE_THROTTLE_MS);
      },
    });
    return () => {
      unsubscribe();
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [socket]);
}

export type ListState =
  | { readonly status: 'loading' }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | {
      readonly status: 'ready';
      readonly list: ReceptionList;
      /** Server clock minus this one when the answer arrived. */
      readonly clockOffset: number;
      readonly refreshing: boolean;
      readonly reload: () => void;
    };

/** One page of the history: `GET /api/v1/receptions`, again when the view changes or a notice arrives. */
export function useReceptionList({ api, socket }: ReceptionServices, view: ReceptionView): ListState {
  const key = JSON.stringify(apiQuery(view));
  // The offset of the clocks is measured when the answer arrives, not while rendering.
  const load = useCallback(
    async (signal: AbortSignal) => {
      const list = await api.getReceptions(JSON.parse(key) as ReturnType<typeof apiQuery>, { signal });
      return { list, clockOffset: clockOffsetMs(list.now, Date.now()) };
    },
    [api, key],
  );
  const request = useRequest(load);
  const { reload } = request;
  useReceptionNotices(socket, reload, () => true);
  if (request.data === null) {
    return request.status === 'error' ? { status: 'error', error: request.error, reload } : { status: 'loading' };
  }
  return {
    status: 'ready',
    list: request.data.list,
    clockOffset: request.data.clockOffset,
    refreshing: request.status === 'loading',
    reload,
  };
}

export type DetailState =
  | { readonly status: 'loading' }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | {
      readonly status: 'ready';
      readonly detail: ReceptionDetail;
      readonly clockOffset: number;
      readonly reload: () => void;
    };

/** One reception: `GET /api/v1/receptions/{id}`, again when the channel says it changed. */
export function useReception({ api, socket }: ReceptionServices, id: string): DetailState {
  const load = useCallback(
    async (signal: AbortSignal) => {
      const detail = await api.getReception(id, { signal });
      return { detail, clockOffset: clockOffsetMs(detail.now, Date.now()) };
    },
    [api, id],
  );
  const request = useRequest(load);
  const { reload } = request;
  useReceptionNotices(socket, reload, (notice) => notice.id === id);
  if (request.data === null) {
    return request.status === 'error' ? { status: 'error', error: request.error, reload } : { status: 'loading' };
  }
  return { status: 'ready', detail: request.data.detail, clockOffset: request.data.clockOffset, reload };
}

export type ProductsState =
  | { readonly status: 'loading' }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | { readonly status: 'ready'; readonly list: ProductList };

/** A page of the products of a reception. */
export function useReceptionProducts({ api, socket }: ReceptionServices, id: string, page: number): ProductsState {
  const load = useCallback(
    (signal: AbortSignal) =>
      api.getReceptionProducts(id, { limit: PRODUCTS_PAGE_SIZE, offset: (page - 1) * PRODUCTS_PAGE_SIZE }, { signal }),
    [api, id, page],
  );
  const request = useRequest(load);
  const { reload } = request;
  useReceptionNotices(socket, reload, (notice) => notice.id === id);
  if (request.data === null) {
    return request.status === 'error' ? { status: 'error', error: request.error, reload } : { status: 'loading' };
  }
  return { status: 'ready', list: request.data };
}

export type FacetsState =
  | { readonly status: 'loading' | 'error' }
  | { readonly status: 'ready'; readonly facets: ReceptionFacets };

/**
 * The satellites and pipelines the filters offer; asked again when a reception opens (it may bring a
 * new value). A failure leaves the filters empty, never the page.
 */
export function useReceptionFacets({ api, socket }: ReceptionServices): FacetsState {
  const load = useCallback((signal: AbortSignal) => api.getReceptionFacets({ signal }), [api]);
  const request = useRequest(load);
  useReceptionNotices(socket, request.reload, (notice) => notice.event === 'opened');
  if (request.data !== null) return { status: 'ready', facets: request.data };
  return { status: request.status === 'error' ? 'error' : 'loading' };
}

/** The time now in milliseconds, refreshed every second while `active`; the duration of a reception in progress follows it. */
export function useNow(active: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return undefined;
    const timer = window.setInterval(() => {
      setNow(Date.now());
    }, 1_000);
    return () => {
      window.clearInterval(timer);
    };
  }, [active]);
  return now;
}
