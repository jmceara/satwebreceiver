// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The renditions of an image product (task 219): the addresses of its preview and of the tiles of
 * its zoom pyramid, and the manifest that says which tiles exist. A rendition that is not made yet
 * answers `503 image.rendition_not_ready` with `Retry-After`; nothing here invents a picture.
 */
import type { ApiClient, RequestOptions } from './client';
import type { TilesManifest } from './types';

function productPath(id: string): string {
  return `/api/v1/products/${encodeURIComponent(id)}`;
}

/** Address of the preview of an image product: a JPEG sized for a screen. */
export function previewUrl(id: string): string {
  return `${productPath(id)}/preview`;
}

/** Address of the manifest of the tile pyramid of an image product. */
export function tilesManifestUrl(id: string): string {
  return `${productPath(id)}/tiles`;
}

/**
 * Address of one tile: level `z` (0 is the smallest), column `x` and row `y`, each a non-negative
 * integer inside the range the manifest gives.
 */
export function tileUrl(id: string, z: number, x: number, y: number): string {
  for (const part of [z, x, y]) {
    if (!Number.isInteger(part) || part < 0) {
      throw new RangeError('A tile level, column and row are non-negative integers.');
    }
  }
  return `${tilesManifestUrl(id)}/${String(z)}/${String(x)}/${String(y)}`;
}

/** `GET /api/v1/products/{id}/tiles`: the manifest of the tile pyramid, once it is built. */
export function tilesManifest(
  client: Pick<ApiClient, 'getTilesManifest'>,
  id: string,
  options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
): Promise<TilesManifest> {
  return client.getTilesManifest(id, options);
}

/** The width and height of level `z` of a pyramid, in pixels; `null` for a level it does not have. */
export function levelSize(manifest: TilesManifest, z: number): { width: number; height: number } | null {
  if (!Number.isInteger(z) || z < 0 || z >= manifest.levels) return null;
  const divisor = 2 ** (manifest.levels - 1 - z);
  return {
    width: Math.max(1, Math.ceil(manifest.width / divisor)),
    height: Math.max(1, Math.ceil(manifest.height / divisor)),
  };
}

/** The number of tile columns and rows of level `z`; `null` for a level the pyramid does not have. */
export function levelTiles(manifest: TilesManifest, z: number): { columns: number; rows: number } | null {
  const size = levelSize(manifest, z);
  if (size === null) return null;
  return {
    columns: Math.ceil(size.width / manifest.tileSize),
    rows: Math.ceil(size.height / manifest.tileSize),
  };
}
