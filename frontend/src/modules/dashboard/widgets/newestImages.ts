// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef } from 'react';

import { isProductsChanged } from '../../../api/guards';
import { PRODUCTS_CHANNEL, type ProductItem } from '../../../api/types';
import { useRequest } from '../../../api/useRequest';
import { FULL_DISK } from '../../../simple/images/pictures';
import { useWidgetServices } from './services';

/** A burst of notices is read once, this long after the last one, milliseconds. */
export const NEWEST_RELOAD_MS = 2_000;

export type NewestImages =
  | { readonly status: 'loading' }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | { readonly status: 'ready'; readonly items: readonly ProductItem[] };

/**
 * The newest indexed images (the image index, `media=image`, newest first), read again two seconds after the last
 * `products.indexed` notice. Pass `enabled` false when the person may not see images: nothing is requested.
 */
export function useNewestImages(limit: number, enabled = true, channel: string | null = null, fullDisk = false): NewestImages {
  const { content } = useWidgetServices();
  const { api, socket } = content;
  const load = useCallback(
    (signal: AbortSignal) => (enabled ? api.getProducts({ media: 'image', limit, offset: 0, ...(channel === null ? {} : { channel: [channel] }), ...(fullDisk ? { region: [...FULL_DISK] } : {}) }, { signal }) : Promise.resolve(null)),
    [api, enabled, limit, channel, fullDisk],
  );
  const request = useRequest(load);
  const { reload } = request;
  const timer = useRef<number | null>(null);

  useEffect(() => {
    if (!enabled) return undefined;
    const unsubscribe = socket.subscribe(PRODUCTS_CHANNEL, isProductsChanged, {
      onEvent: () => {
        if (timer.current !== null) window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => {
          timer.current = null;
          reload();
        }, NEWEST_RELOAD_MS);
      },
    });
    return () => {
      unsubscribe();
      if (timer.current !== null) window.clearTimeout(timer.current);
    };
  }, [socket, reload, enabled]);

  if (request.data === null) {
    if (!enabled) return { status: 'ready', items: [] };
    return request.status === 'error' ? { status: 'error', error: request.error, reload } : { status: 'loading' };
  }
  return { status: 'ready', items: request.data.items };
}
