// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isProductsChanged } from '../../api/guards';
import type { SocketClient } from '../../api/socket';
import {
  type ChannelEvent,
  type LatestProduct,
  type LatestProducts,
  PRODUCTS_CHANNEL,
  type ProductDetail,
  type ProductsChanged,
} from '../../api/types';
import { useRequest } from '../../api/useRequest';

/** What the module needs from the application. `getCatalog` is optional: without it nothing is described. */
export interface LatestImagesServices {
  readonly api: Pick<ApiClient, 'getLatestProducts' | 'getProduct' | 'getSatellites'> & Partial<Pick<ApiClient, 'getCatalog'>>;
  readonly socket: Pick<SocketClient, 'subscribe'>;
}

/** Most cards the endpoint returns; the list never grows beyond it. */
export const MAX_LATEST_CARDS = 200;
/** How often the relative ages are refreshed, in milliseconds. */
export const AGE_REFRESH_MS = 30_000;

/**
 * The identity of a card: one per product kind, channel, region, rule of automatic enhanced products (task 249) and title
 * (task 270: the products that have no channel are told apart by their title).
 */
export function cardKey(product: Pick<LatestProduct, 'productType' | 'channel' | 'region' | 'rule' | 'title'>): string {
  return JSON.stringify([product.productType, product.channel, product.region, product.rule ?? null, product.title ?? null]);
}

/** The card of an indexed product, in the shape of the endpoint. */
export function latestOf(detail: ProductDetail): LatestProduct {
  return {
    id: detail.id,
    satellite: detail.satellite,
    productType: detail.productType,
    channel: detail.channel,
    region: detail.region,
    time: detail.time,
    status: detail.status,
    width: detail.widthPx,
    height: detail.heightPx,
    ...(detail.rule !== undefined && { rule: detail.rule }),
    ...(detail.title !== undefined && { title: detail.title }),
  };
}

/**
 * The cards after `product` arrived: it replaces the card of its kind, channel and region when it is
 * newer (or is the same product with a new status), becomes a card of its own when there is none and
 * room is left, and is ignored otherwise. The list is returned unchanged when nothing changes.
 */
export function withProduct(items: readonly LatestProduct[], product: LatestProduct): readonly LatestProduct[] {
  const key = cardKey(product);
  const index = items.findIndex((item) => cardKey(item) === key);
  if (index < 0) return items.length < MAX_LATEST_CARDS ? [...items, product] : items;
  const current = items[index];
  if (current === undefined) return items;
  const newer = Date.parse(product.time) > Date.parse(current.time);
  if (!newer && product.id !== current.id) return items;
  return items.map((item, position) => (position === index ? product : item));
}

function sameSatellite(a: string | null, b: string): boolean {
  return a !== null && a.toLowerCase() === b.toLowerCase();
}

export type LatestImagesState =
  | { readonly status: 'loading' }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | { readonly status: 'ready'; readonly items: readonly LatestProduct[] };

/**
 * The newest image of every product of a satellite (`GET /api/v1/products/latest`), loaded when the
 * satellite is chosen and kept current by the `products.indexed` channel only: the page never polls.
 * A notice of a new or changed product reads that product and replaces its card; a removal or a
 * re-indexing loads the list again.
 */
export function useLatestImages({ api, socket }: LatestImagesServices, satellite: string | null): LatestImagesState {
  const { getLatestProducts, getProduct } = api;
  const load = useCallback(
    (signal: AbortSignal): Promise<LatestProducts | null> =>
      satellite === null ? Promise.resolve(null) : getLatestProducts(satellite, { signal }),
    [getLatestProducts, satellite],
  );
  const request = useRequest(load);
  const [base, setBase] = useState<LatestProducts | null>(null);
  const [items, setItems] = useState<readonly LatestProduct[]>([]);
  if (request.status === 'success' && request.data !== base) {
    // A new answer of the server replaces what the live notices built on the previous one.
    setBase(request.data);
    setItems(request.data?.items ?? []);
  }

  const { reload } = request;

  useEffect(() => {
    if (satellite === null) return undefined;
    const controller = new AbortController();
    const onEvent = ({ data: event }: ChannelEvent<ProductsChanged>) => {
      if (event.event === 'removed' || event.event === 'reindexed') {
        reload();
        return;
      }
      if (event.id === null) return;
      getProduct(event.id, { signal: controller.signal }).then(
        (detail) => {
          if (controller.signal.aborted || detail.media !== 'image' || !sameSatellite(detail.satellite, satellite)) return;
          setItems((current) => withProduct(current, latestOf(detail)));
        },
        () => undefined,
      );
    };
    const unsubscribe = socket.subscribe(PRODUCTS_CHANNEL, isProductsChanged, { onEvent });
    return () => {
      unsubscribe();
      controller.abort();
    };
  }, [socket, getProduct, satellite, reload]);

  if (request.status === 'error') return { status: 'error', error: request.error, reload: request.reload };
  const answered = request.status === 'success' && request.data !== null && sameSatellite(request.data.satellite, satellite ?? '');
  if (!answered || base === null) return { status: 'loading' };
  return { status: 'ready', items };
}

/**
 * The current time, refreshed every `intervalMs` with one timer for the page. The timer is paused
 * while the tab is hidden and the time is refreshed at once when it is shown again.
 */
export function useNow(intervalMs: number = AGE_REFRESH_MS): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    let timer: number | null = null;
    const stop = () => {
      if (timer !== null) window.clearInterval(timer);
      timer = null;
    };
    const start = () => {
      stop();
      timer = window.setInterval(() => {
        setNow(Date.now());
      }, intervalMs);
    };
    const onVisibility = () => {
      if (document.hidden) {
        stop();
      } else {
        setNow(Date.now());
        start();
      }
    };
    if (!document.hidden) start();
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      stop();
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, [intervalMs]);
  return now;
}
