// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isProductsChanged } from '../../api/guards';
import type { SocketClient } from '../../api/socket';
import { PRODUCTS_CHANNEL, type ProductList } from '../../api/types';
import { useRequest } from '../../api/useRequest';

/** What the gallery needs from the application. */
export interface GalleryServices {
  readonly api: Pick<ApiClient, 'getProducts'>;
  readonly socket: Pick<SocketClient, 'subscribe'>;
}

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

/**
 * One page of the image products, newest first, read from the server (`GET /api/v1/products`). The
 * `products.indexed` channel only counts notices: the list never changes under the pointer, it is
 * loaded again when the person asks (`reload`) or changes the page.
 */
export function useGallery({ api, socket }: GalleryServices, page: number, size: number): GalleryState {
  const load = useCallback(
    (signal: AbortSignal) => api.getProducts({ media: 'image', limit: size, offset: (page - 1) * size }, { signal }),
    [api, page, size],
  );
  const request = useRequest(load);
  const [changes, setChanges] = useState(0);
  const position = `${String(page)}:${String(size)}`;
  const [loadedFor, setLoadedFor] = useState(position);
  if (loadedFor !== position) {
    // Another page or size: the notices counted for the previous one are not about this one.
    setLoadedFor(position);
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
