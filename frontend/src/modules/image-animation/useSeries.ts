// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useMemo, useSyncExternalStore } from 'react';

import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';
import type { ProductSeries, SeriesFrame } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { FramePreloader, type FrameProgress, type FrameState, type PreloaderOptions } from './framePreloader';
import { type AnimationParams, resolveRange, splitKind, toApiTime } from './series';

/** The most frames the server returns (`images.animationMaxFrames` allows up to this). */
export const MAX_ANIMATION_FRAMES = 300;

/** What the module needs from the application. */
export interface AnimationServices {
  readonly api: Pick<ApiClient, 'getLatestProducts' | 'getProductSeries' | 'getSatellites'> &
    Pick<
      ApiClient,
      | 'getAnimationCapabilities'
      | 'createAnimationExport'
      | 'createAnimationComposition'
      | 'getAnimationExport'
      | 'cancelAnimationExport'
    > &
    Partial<Pick<ApiClient, 'getCatalog'>>;
  /** The live channel of the export progress (task 222); without it the job is read every two seconds. */
  readonly socket?: Pick<SocketClient, 'subscribe'> | undefined;
  /** Replaces the two seconds between two readings of an export job (tests). */
  readonly exportPollMs?: number | undefined;
  /** Replaces `fetch` for the previews (tests). */
  readonly fetcher?: PreloaderOptions['fetcher'];
  /** Replaces `createImageBitmap` (tests). */
  readonly decode?: PreloaderOptions['decode'];
  /** Replaces the ten seconds before a preview that was not ready is asked for again (tests). */
  readonly retryDelayMs?: number;
}

/** The product a series follows. */
export interface SeriesProduct {
  readonly satellite: string;
  readonly productType: string;
  readonly channel: string | null;
  readonly region: string | null;
}

export type SeriesState =
  /** There is no product or no valid range to ask for. */
  | { readonly status: 'idle' }
  | { readonly status: 'loading' }
  | { readonly status: 'error'; readonly error: unknown }
  | { readonly status: 'ready'; readonly series: ProductSeries };

/**
 * The frames and gaps of a product in the range of the address (`GET /api/v1/products/series`),
 * loaded when the product or the range changes and again on `reload`. A range that ends "now" is
 * resolved when the request is made, so a reload brings the images that arrived since.
 */
export function useSeries(
  api: Pick<ApiClient, 'getProductSeries'>,
  product: SeriesProduct | null,
  range: Pick<AnimationParams, 'range' | 'from' | 'to'>,
): { readonly state: SeriesState; readonly reload: () => void } {
  const { getProductSeries } = api;
  const satellite = product?.satellite ?? null;
  // The kind of an animation names the rule of automatic enhanced products after the product type (task 249).
  const kind = product?.productType ?? null;
  const productType = kind === null ? null : splitKind(kind).productType;
  const rule = kind === null ? null : splitKind(kind).rule;
  const channel = product?.channel ?? null;
  const region = product?.region ?? null;
  const { range: rangeId, from, to } = range;
  const load = useCallback(
    (signal: AbortSignal): Promise<ProductSeries | null> => {
      if (satellite === null || productType === null) return Promise.resolve(null);
      const resolved = resolveRange({ range: rangeId, from, to }, new Date());
      if (!resolved.ok) return Promise.resolve(null);
      return getProductSeries(
        {
          satellite,
          productType,
          channel,
          region,
          from: toApiTime(resolved.from),
          to: toApiTime(resolved.to),
          ...(rule !== null && { rule }),
        },
        { signal },
      );
    },
    [getProductSeries, satellite, productType, channel, region, rule, rangeId, from, to],
  );
  const request = useRequest(load);
  const { reload } = request;
  let state: SeriesState;
  if (request.status === 'error') state = { status: 'error', error: request.error };
  else if (request.status === 'loading') state = { status: 'loading' };
  else state = request.data === null ? { status: 'idle' } : { status: 'ready', series: request.data };
  return { state, reload };
}

export interface FramePreloading {
  readonly progress: FrameProgress;
  readonly stateOf: (id: string) => FrameState;
  readonly bitmapOf: (id: string) => ImageBitmap | null;
}

const NO_FRAMES: FrameProgress = { loaded: 0, missing: 0, total: 0 };
const NEVER = (): (() => void) => () => undefined;

/**
 * Loads the previews of `frames` (newest first, four at a time) into bitmaps and reports each one as
 * it arrives. The bitmaps are closed when the frames change and when the page is left.
 */
export function useFramePreloader(
  frames: readonly SeriesFrame[] | null,
  options: Pick<AnimationServices, 'fetcher' | 'decode' | 'retryDelayMs'>,
): FramePreloading {
  const { fetcher, decode, retryDelayMs } = options;
  const preloader = useMemo(
    () =>
      frames === null
        ? null
        : new FramePreloader({
            maxFrames: MAX_ANIMATION_FRAMES,
            ...(fetcher === undefined ? {} : { fetcher }),
            ...(decode === undefined ? {} : { decode }),
            ...(retryDelayMs === undefined ? {} : { retryDelayMs }),
          }),
    [frames, fetcher, decode, retryDelayMs],
  );
  useEffect(() => {
    if (preloader === null || frames === null) return undefined;
    preloader.load(frames.map((frame) => frame.id));
    return () => {
      preloader.dispose();
    };
  }, [preloader, frames]);
  const version = useSyncExternalStore(preloader?.subscribe ?? NEVER, preloader?.getVersion ?? (() => 0));
  return useMemo(
    () => ({
      progress: preloader?.progress() ?? NO_FRAMES,
      stateOf: (id) => preloader?.state(id) ?? 'pending',
      bitmapOf: (id) => preloader?.bitmap(id) ?? null,
    }),
    // The version changes with every frame that arrives; the functions read the live preloader.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [preloader, version],
  );
}
