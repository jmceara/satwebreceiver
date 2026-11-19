// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import { canonicalLayers, DEFAULT_GRID_STEP, type MapOverlay, type OverlayApi } from '../../api/overlay';
import { selectionKey, type MapSelection } from './mapLayers';

/** What the viewer knows of the map lines of the product it shows. */
export type MapOverlayState =
  /** No layer is on, or the product cannot have any: nothing is asked. */
  | { readonly status: 'off' }
  /** The lines of the selection are on their way; `previous` is the answer for the one before, if any. */
  | { readonly status: 'loading'; readonly previous: MapOverlay | null }
  | { readonly status: 'ready'; readonly overlay: MapOverlay }
  | { readonly status: 'error'; readonly error: unknown };

interface Answer {
  readonly key: string;
  readonly result: { readonly overlay: MapOverlay } | { readonly error: unknown };
}

/**
 * The lines of the layers that are on, asked of the server only when a layer is switched on and once per product, set of
 * layers and graticule spacing: the answers are kept in memory for as long as the viewer of the product lives, so switching a
 * layer off and on again, or going back to a set seen before, asks nothing (a full disk with three layers is about 0.3 MB).
 * `enabled` is false for a product that cannot have any (not an image, a derived version).
 */
export function useMapOverlay(
  api: OverlayApi | undefined,
  productId: string,
  selection: MapSelection,
  enabled: boolean,
): { readonly state: MapOverlayState; readonly retry: () => void } {
  const [cache] = useState(() => new Map<string, MapOverlay>());
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [attempt, setAttempt] = useState(0);
  const key = enabled && api !== undefined ? selectionKey(selection) : null;
  const layers = selection.layers;
  const step = layers.includes('grid') ? selection.gridStep : DEFAULT_GRID_STEP;
  // The layers as a text: the effect runs again for another set, not for another array of the same one.
  const layerList = canonicalLayers(layers).join(',');

  useEffect(() => {
    if (api === undefined || key === null || cache.has(key)) return undefined;
    const controller = new AbortController();
    const wanted = layerList.split(',') as ReturnType<typeof canonicalLayers>;
    api(productId, wanted, step, { signal: controller.signal }).then(
      (overlay) => {
        if (controller.signal.aborted) return;
        cache.set(key, overlay);
        setAnswer({ key, result: { overlay } });
      },
      (error: unknown) => {
        if (controller.signal.aborted) return;
        setAnswer({ key, result: { error } });
      },
    );
    return () => {
      controller.abort();
    };
  }, [api, cache, key, layerList, step, productId, attempt]);

  const retry = useCallback(() => {
    setAnswer(null);
    setAttempt((value) => value + 1);
  }, []);

  if (key === null) return { state: { status: 'off' }, retry };
  const cached = cache.get(key);
  if (cached !== undefined) return { state: { status: 'ready', overlay: cached }, retry };
  if (answer?.key === key && 'error' in answer.result) return { state: { status: 'error', error: answer.result.error }, retry };
  const previous = answer !== null && 'overlay' in answer.result ? answer.result.overlay : null;
  return { state: { status: 'loading', previous }, retry };
}
