// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isProductsChanged } from '../../api/guards';
import type { SocketClient } from '../../api/socket';
import { PRODUCTS_CHANNEL, type ProductFacets, type ProductList, type ProductQuery } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { apiFilters, apiOrganization, type GalleryFilters, type GalleryView } from './galleryView';

/** What the gallery needs from the application. */
export interface GalleryServices {
  /** `getCatalog` is optional: without it the gallery shows only what the index holds. */
  readonly api: Pick<ApiClient, 'getProducts' | 'getProductFacets'> & Partial<Pick<ApiClient, 'getCatalog' | 'getProductExports'>>;
  readonly socket: Pick<SocketClient, 'subscribe'>;
}

/** How long a change of the filters waits for the next one before it is asked of the server. */
export const FILTER_DEBOUNCE_MS = 250;

export type GalleryState =
  | { readonly status: 'loading'; readonly reload: () => void }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | {
      readonly status: 'ready';
      readonly list: ProductList;
      /** Notices of the index received since the page was loaded: new products may be waiting. */
      readonly changes: number;
      /** True while a reload runs; the grid keeps what it shows meanwhile. */
      readonly refreshing: boolean;
      readonly reload: () => void;
    };

/** The query of a view: the images, the filters, the organization and the page. */
export function queryOf(view: GalleryView): ProductQuery {
  return {
    media: 'image',
    limit: view.size,
    offset: (view.page - 1) * view.size,
    ...apiFilters(view.filters),
    ...apiOrganization(view),
  };
}

/**
 * The value of `query` that is asked of the server. A change of the filters waits `delay` for the
 * next one (a date typed, boxes ticked one after the other); any other change, a page or a sort, is
 * asked at once. The first value is immediate.
 */
export function useSettled<T>(value: T, filtersKey: string, delay: number = FILTER_DEBOUNCE_MS): T {
  const [settled, setSettled] = useState({ value, filtersKey });
  const waiting = settled.filtersKey !== filtersKey;
  useEffect(() => {
    if (!waiting) return undefined;
    const timer = window.setTimeout(() => {
      setSettled({ value, filtersKey });
    }, delay);
    return () => {
      window.clearTimeout(timer);
    };
  }, [waiting, value, filtersKey, delay]);
  // While the filters have not changed, the value is the live one; after a change, the last settled one until the wait ends.
  return waiting ? settled.value : value;
}

/** A stable text for the filters, to tell whether they changed. */
export function filtersKey(filters: GalleryFilters): string {
  return JSON.stringify(filters);
}

/**
 * One page of the image products of a view, read from the server (`GET /api/v1/products`). The
 * `products.indexed` channel only counts notices: the list never changes under the pointer, it is
 * loaded again when the person asks (`reload`) or changes the view. A new request cancels the one
 * still running.
 */
export function useGallery({ api, socket }: GalleryServices, view: GalleryView): GalleryState {
  const requested = useSettled(JSON.stringify(queryOf(view)), filtersKey(view.filters));
  const load = useCallback(
    (signal: AbortSignal) => api.getProducts(JSON.parse(requested) as ProductQuery, { signal }),
    [api, requested],
  );
  const request = useRequest(load);
  const [changes, setChanges] = useState(0);
  const [loadedFor, setLoadedFor] = useState(requested);
  if (loadedFor !== requested) {
    // Another view: the notices counted for the previous one are not about this one.
    setLoadedFor(requested);
    setChanges(0);
  }

  useEffect(
    () =>
      socket.subscribe(PRODUCTS_CHANNEL, isProductsChanged, {
        onEvent: () => {
          setChanges((n) => n + 1);
        },
      }),
    [socket],
  );

  const { reload: requestReload } = request;
  const reload = useCallback(() => {
    setChanges(0);
    requestReload();
  }, [requestReload]);

  if (request.data === null) {
    return request.status === 'error' ? { status: 'error', error: request.error, reload } : { status: 'loading', reload };
  }
  return { status: 'ready', list: request.data, changes, refreshing: request.status === 'loading', reload };
}

export type FacetsState =
  | { readonly status: 'loading' }
  | { readonly status: 'error' }
  | { readonly status: 'ready'; readonly facets: ProductFacets };

/**
 * The values of every criterion under the filters (`GET /api/v1/products/facets`), with their
 * counts. Asked again when the filters change (after the same wait as the list) and when the index
 * changes; the values already shown stay until the new ones arrive.
 */
export function useFacets({ api }: Pick<GalleryServices, 'api'>, filters: GalleryFilters, version: number): FacetsState {
  const asked = useSettled(JSON.stringify([version, apiFilters(filters)]), filtersKey(filters));
  const load = useCallback(
    (signal: AbortSignal) => {
      const [, wanted] = JSON.parse(asked) as [number, object];
      return api.getProductFacets({ media: 'image', ...wanted }, { signal });
    },
    [api, asked],
  );
  const request = useRequest(load);
  if (request.data !== null) return { status: 'ready', facets: request.data };
  return request.status === 'error' ? { status: 'error' } : { status: 'loading' };
}
