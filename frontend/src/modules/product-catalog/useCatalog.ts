// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import type { ApiClient } from '../../api/client';
import type { ProductCatalog } from '../../api/types';
import { useRequest, type RequestResult } from '../../api/useRequest';
import { findChannel, type DescribedChannel } from './catalogSearch';

export type CatalogApi = Pick<ApiClient, 'getCatalog'>;

/** The product catalog (`GET /api/v1/catalog`), loaded when the page appears and on `reload`. */
export function useCatalog(api: CatalogApi): RequestResult<ProductCatalog> {
  const load = useCallback((signal: AbortSignal) => api.getCatalog({ signal }), [api]);
  return useRequest(load);
}

/** What `useChannelLookup` returns. */
export type ChannelLookup = (satellite: string | null, channel: string | null) => DescribedChannel | null;

/** A source of catalog descriptions that screens other than the catalog may or may not have (tests). */
export type OptionalCatalogApi = Partial<CatalogApi> | undefined;

const NOTHING = (): Promise<ProductCatalog> => Promise.resolve({ satellites: [] });

/**
 * The description of a channel for the gallery and the viewer. It is read quietly: while the catalog
 * loads, or when it cannot be read, no channel is described and the screen shows only what the index
 * holds (the catalog is a help, never a requirement).
 */
export function useChannelLookup(api: OptionalCatalogApi): ChannelLookup {
  const getCatalog = api?.getCatalog;
  const load = useCallback(
    (signal: AbortSignal) =>
      getCatalog === undefined ? NOTHING() : getCatalog({ signal }).catch(() => ({ satellites: [] })),
    [getCatalog],
  );
  const request = useRequest(load);
  const catalog = request.data;
  return useCallback((satellite, channel) => findChannel(catalog, satellite, channel), [catalog]);
}
