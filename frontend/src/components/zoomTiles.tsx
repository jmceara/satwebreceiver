// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState } from 'react';

import type { ApiClient } from '../api/client';
import { isApiClientError } from '../api/errors';
import { tileUrl } from '../api/products';
import type { TilesManifest } from '../api/types';
import { LruCache, visibleTiles, type Size, type View } from './viewTransform';

/** Most tiles kept in memory; the least recently used is dropped first. */
export const TILE_CACHE_SIZE = 64;
/** Wait before a pyramid that is not ready is asked for again, in milliseconds. */
export const TILES_RETRY_MS = 2_000;

/** Times a tile is asked for before it is given up, and the wait between tries in milliseconds. */
export const TILE_MAX_ATTEMPTS = 4;
export const TILE_RETRY_MS = 500;

/** Loads one tile into something a canvas can draw. */
export type TileLoader = (url: string) => Promise<CanvasImageSource>;

/** Where the tiles of one product come from. */
export interface TileSource {
  readonly id: string;
  readonly api: Pick<ApiClient, 'getTilesManifest'>;
  /** Replaces the loader of tiles (tests). */
  readonly loadTile?: TileLoader | undefined;
  /** The address of a tile; the private route of the product by default (the public gallery, task 274, has its own). */
  readonly tileUrl?: ((z: number, x: number, y: number) => string) | undefined;
}

/** The pyramid of a product as the viewer sees it. */
export type TilesState =
  | { readonly status: 'idle' | 'none' }
  /** The server is still building the pyramid: it is asked for again; the preview stays on screen. */
  | { readonly status: 'waiting' }
  | { readonly status: 'ready'; readonly manifest: TilesManifest };

/** Loads a tile as an image element, decoded off the main thread when the browser can. */
export const loadTileImage: TileLoader = async (url) => {
  const image = new Image();
  image.decoding = 'async';
  image.src = url;
  await image.decode();
  return image;
};

/**
 * The tile pyramid of a product, asked for only once `wanted` (the zoom exceeds the picture on
 * screen). A pyramid that is not ready (`503 image.rendition_not_ready`) is asked for again every
 * `retryMs`; an image without tiles, or any other refusal, ends in `none`: the preview is all there is.
 * A pyramid that does not describe `original` is not used.
 */
export function useTiles(
  source: TileSource | undefined,
  wanted: boolean,
  original: Size | null,
  retryMs: number = TILES_RETRY_MS,
): TilesState {
  const [state, setState] = useState<TilesState>({ status: 'idle' });
  const [tick, setTick] = useState(0);
  const id = source?.id;
  const api = source?.api;
  /** The product whose pyramid is held in `state`. */
  const readyFor = useRef<string | null>(null);

  useEffect(() => {
    if (readyFor.current !== null && readyFor.current !== id) readyFor.current = null;
    if (!wanted || api === undefined || id === undefined) return undefined;
    // A pyramid already known for this product is kept: zooming out and in again must not drop it
    // (and with it the tiles drawn) nor ask the server again.
    if (readyFor.current === id) return undefined;
    const controller = new AbortController();
    let timer: number | undefined;
    api.getTilesManifest(id, { signal: controller.signal }).then(
      (manifest) => {
        if (controller.signal.aborted) return;
        const matches = original === null || (manifest.width === original.width && manifest.height === original.height);
        readyFor.current = matches ? id : null;
        setState(matches ? { status: 'ready', manifest } : { status: 'none' });
      },
      (error: unknown) => {
        if (controller.signal.aborted) return;
        if (isApiClientError(error) && error.kind === 'aborted') return;
        if (isApiClientError(error) && error.code === 'image.rendition_not_ready') {
          setState({ status: 'waiting' });
          timer = window.setTimeout(() => {
            setTick((n) => n + 1);
          }, retryMs);
          return;
        }
        setState({ status: 'none' });
      },
    );
    return () => {
      controller.abort();
      if (timer !== undefined) window.clearTimeout(timer);
    };
    // `original` is read when the answer arrives; a change of it does not ask again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wanted, api, id, retryMs, tick]);

  return state;
}

type Entry = { readonly state: 'loading' } | { readonly state: 'failed' } | { readonly state: 'ready'; readonly image: CanvasImageSource };

interface DrawInput {
  readonly source: TileSource;
  readonly manifest: TilesManifest;
  readonly view: View;
  readonly area: Size;
  /** Pixels are drawn smoothed (the choice of the person); sharp when off. */
  readonly smoothing: boolean;
}

/** The drawing of the tiles on one canvas: a bounded cache and one draw per display frame. */
interface TileDrawer {
  readonly update: (input: DrawInput) => void;
  readonly dispose: () => void;
}

function createTileDrawer(canvas: HTMLCanvasElement, first: DrawInput): TileDrawer {
  const cache = new LruCache<Entry>(TILE_CACHE_SIZE);
  let latest = first;
  let frame: number | null = null;
  let disposed = false;
  const failures = new Map<string, number>();
  let retryTimer: number | undefined;

  const draw = () => {
    frame = null;
    if (disposed) return;
    const density = window.devicePixelRatio > 0 ? window.devicePixelRatio : 1;
    const width = Math.max(1, Math.round(latest.area.width * density));
    const height = Math.max(1, Math.round(latest.area.height * density));
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    const context = canvas.getContext('2d');
    if (context === null) return;
    context.setTransform(density, 0, 0, density, 0, 0);
    context.clearRect(0, 0, latest.area.width, latest.area.height);
    // Sharp pixels at 100 % and above; smoothed below, where tiles are minified, or when asked.
    context.imageSmoothingEnabled = latest.smoothing || latest.view.scale * density < 1;
    const centre = { x: latest.area.width / 2, y: latest.area.height / 2 };
    const wanted = visibleTiles(latest.view, latest.area, latest.manifest, density)
      .sort(
        (a, b) =>
          Math.hypot(a.left + a.width / 2 - centre.x, a.top + a.height / 2 - centre.y) -
          Math.hypot(b.left + b.width / 2 - centre.x, b.top + b.height / 2 - centre.y),
      )
      .slice(0, TILE_CACHE_SIZE);
    const { source } = latest;
    const load = source.loadTile ?? loadTileImage;
    for (const tile of wanted) {
      const key = `${source.id}/${String(tile.z)}/${String(tile.x)}/${String(tile.y)}`;
      const entry = cache.get(key);
      if (entry === undefined) {
        cache.set(key, { state: 'loading' });
        load(source.tileUrl?.(tile.z, tile.x, tile.y) ?? tileUrl(source.id, tile.z, tile.x, tile.y)).then(
          (image) => {
            if (disposed) return;
            // Kept even if the entry was evicted while loading: the tile is still the one asked for.
            cache.set(key, { state: 'ready', image });
            schedule();
          },
          () => {
            if (disposed) return;
            const attempts = (failures.get(key) ?? 0) + 1;
            failures.set(key, attempts);
            if (attempts >= TILE_MAX_ATTEMPTS) {
              cache.set(key, { state: 'failed' });
              return;
            }
            // Forgotten, so the next draw asks for it again; a failure is not final at the first try.
            cache.delete(key);
            retryTimer = window.setTimeout(schedule, TILE_RETRY_MS * attempts);
          },
        );
      } else if (entry.state === 'ready') {
        context.drawImage(entry.image, tile.left, tile.top, tile.width, tile.height);
      }
    }
  };

  const schedule = () => {
    if (frame !== null || disposed) return;
    frame = window.requestAnimationFrame(draw);
  };

  schedule();
  return {
    update: (input) => {
      latest = input;
      schedule();
    },
    dispose: () => {
      disposed = true;
      if (frame !== null) window.cancelAnimationFrame(frame);
      frame = null;
      if (retryTimer !== undefined) window.clearTimeout(retryTimer);
      cache.clear();
    },
  };
}

/**
 * The tiles of the level that matches the zoom, drawn on a canvas over the picture. Only the tiles
 * that meet the area are asked for, at most `TILE_CACHE_SIZE` are kept, and the drawing is done once
 * per display frame. A tile that has not arrived leaves the preview underneath showing.
 */
export function TileCanvas({ source, manifest, view, area, smoothing }: DrawInput) {
  const canvas = useRef<HTMLCanvasElement | null>(null);
  const drawer = useRef<TileDrawer | null>(null);

  // The tiles of another product, or of another pyramid, are not these: a new drawer, a new cache.
  useEffect(() => {
    const element = canvas.current;
    if (element === null) return undefined;
    const created = createTileDrawer(element, { source, manifest, view, area, smoothing });
    drawer.current = created;
    return () => {
      created.dispose();
      drawer.current = null;
    };
    // The drawer is replaced for another product or pyramid only; the rest is handed over by `update`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source.id, manifest]);

  // Every change of the view, the area or the choice is drawn at the next frame.
  useEffect(() => {
    drawer.current?.update({ source, manifest, view, area, smoothing });
  }, [source, manifest, view, area, smoothing]);

  return <canvas ref={canvas} className="viewer-tiles" aria-hidden="true" data-testid="viewer-tiles" />;
}
