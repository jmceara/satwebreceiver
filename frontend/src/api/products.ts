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

/** The longest sides, in pixels, that the image content can be asked for (the server accepts no other). */
export const IMAGE_SIDES: readonly number[] = [1024, 2048, 4096];

/**
 * Address of the image of a product in a form a browser shows (task 090): the stored file when a
 * browser shows it faithfully, else its display rendition (the `X-Image-Variant` header of the answer
 * says which). `maxSide` asks for a reduced one and must be one of `IMAGE_SIDES`.
 */
export function imageUrl(id: string, maxSide?: number): string {
  if (maxSide === undefined) return `${productPath(id)}/image`;
  if (!IMAGE_SIDES.includes(maxSide)) throw new RangeError('The size is not one the server accepts.');
  return `${productPath(id)}/image?maxSide=${String(maxSide)}`;
}

/** Address of the preview of an image product: a picture sized for a screen (a JPEG; a PNG for a colour version with transparency). */
export function cardUrl(id: string): string {
  return `${previewUrl(id)}?size=card`;
}

export function previewUrl(id: string): string {
  return `${productPath(id)}/preview`;
}

/** Address of the download of the original of a product, byte-identical to the stored file (task 095). */
export function downloadUrl(id: string): string {
  return `${productPath(id)}/download`;
}

/** Address of the download of a derived version of a product (task 095). */
export function versionDownloadUrl(id: string, version: string): string {
  return `${productPath(id)}/exports/${encodeURIComponent(version)}/download`;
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
