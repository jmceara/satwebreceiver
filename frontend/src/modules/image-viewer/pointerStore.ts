// SPDX-License-Identifier: GPL-3.0-or-later

import { useSyncExternalStore } from 'react';

/** A pixel of the original: column and line from 0. */
export interface PointedPixel {
  readonly x: number;
  readonly y: number;
}

/**
 * Where the pointer is over the original image (task 244). The pointer moves many times a second, and
 * only the readout needs it: it is kept outside the state of the viewer so a movement re-renders the
 * readout, not the viewer, its tiles and its panels.
 */
export interface PointerStore {
  readonly get: () => PointedPixel | null;
  /** Sets the pixel; the same pixel again notifies nobody. */
  readonly set: (pixel: PointedPixel | null) => void;
  readonly subscribe: (listener: () => void) => () => void;
}

export function createPointerStore(): PointerStore {
  let current: PointedPixel | null = null;
  const listeners = new Set<() => void>();
  return {
    get: () => current,
    set: (pixel) => {
      const same = pixel === current || (pixel !== null && current !== null && pixel.x === current.x && pixel.y === current.y);
      if (same) return;
      current = pixel;
      for (const listener of listeners) listener();
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

/** The pixel under the pointer now, re-read when it changes. */
export function usePointedPixel(store: PointerStore): PointedPixel | null {
  return useSyncExternalStore(store.subscribe, store.get, store.get);
}
