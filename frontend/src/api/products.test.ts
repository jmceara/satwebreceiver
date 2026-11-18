// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import manifestSample from '../../../tests/data/api/tiles-manifest.json';

import { createApiClient } from './client';
import { ApiClientError } from './errors';
import { isTilesManifest } from './guards';
import { levelSize, levelTiles, previewUrl, tileUrl, tilesManifest, tilesManifestUrl } from './products';
import type { TilesManifest } from './types';

// The sample is verified by the backend test of the rendition resources
// (crates/swr-api/tests/products.rs): both sides test the same contract.

const ID = '0123456789abcdef0123456789abcdef';

function reply(status: number, body: unknown, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json', ...headers },
  });
}

describe('rendition addresses', () => {
  it('builds the preview, manifest and tile addresses from the identifier', () => {
    expect(previewUrl(ID)).toBe(`/api/v1/products/${ID}/preview`);
    expect(tilesManifestUrl(ID)).toBe(`/api/v1/products/${ID}/tiles`);
    expect(tileUrl(ID, 4, 10, 7)).toBe(`/api/v1/products/${ID}/tiles/4/10/7`);
    expect(tileUrl(ID, 0, 0, 0)).toBe(`/api/v1/products/${ID}/tiles/0/0/0`);
  });

  it('never lets an identifier change the path', () => {
    expect(previewUrl('../../config')).toBe('/api/v1/products/..%2F..%2Fconfig/preview');
    expect(tileUrl('a/b', 1, 2, 3)).toBe('/api/v1/products/a%2Fb/tiles/1/2/3');
  });

  it('refuses a tile number that is not a non-negative integer', () => {
    for (const [z, x, y] of [
      [-1, 0, 0],
      [0, 1.5, 0],
      [0, 0, Number.NaN],
      [Number.POSITIVE_INFINITY, 0, 0],
    ] as const) {
      expect(() => tileUrl(ID, z, x, y)).toThrow(RangeError);
    }
  });
});

describe('the tile manifest', () => {
  it('accepts the documented shape', () => {
    expect(isTilesManifest(manifestSample)).toBe(true);
  });

  it('accepts the PNG encoding of the tiles of a colour version with transparency', () => {
    expect(isTilesManifest({ ...manifestSample, encoding: 'png' })).toBe(true);
  });

  it('refuses a body that is not a manifest of this format', () => {
    const variants: unknown[] = [
      null,
      [],
      {},
      { ...manifestSample, format: 'swr-tiles/2' },
      { ...manifestSample, encoding: 'gif' },
      { ...manifestSample, encoding: 'JPEG' },
      { ...manifestSample, width: 0 },
      { ...manifestSample, height: -48 },
      { ...manifestSample, tileSize: 16.5 },
      { ...manifestSample, levels: '3' },
      { ...manifestSample, quality: null },
      { ...manifestSample, sourceChecksum: 7 },
    ];
    for (const variant of variants) {
      expect(isTilesManifest(variant)).toBe(false);
    }
  });

  it('gives the size and the tiles of each level', () => {
    const fullDisk: TilesManifest = {
      format: 'swr-tiles/1',
      width: 5424,
      height: 5424,
      tileSize: 512,
      levels: 5,
      encoding: 'jpeg',
      quality: 85,
      sourceChecksum: 'ab'.repeat(32),
    };
    expect([0, 1, 2, 3, 4].map((z) => levelSize(fullDisk, z)?.width)).toEqual([339, 678, 1356, 2712, 5424]);
    expect([0, 1, 2, 3, 4].map((z) => levelTiles(fullDisk, z)?.columns)).toEqual([1, 2, 3, 6, 11]);
    expect(levelTiles(fullDisk, 4)).toEqual({ columns: 11, rows: 11 });
    expect(levelSize(fullDisk, 5)).toBeNull();
    expect(levelTiles(fullDisk, -1)).toBeNull();
    expect(levelSize(fullDisk, 1.5)).toBeNull();
    // A wide image: the short side never reaches zero.
    const wide: TilesManifest = { ...fullDisk, width: 4000, height: 3, levels: 4 };
    expect(levelSize(wide, 0)).toEqual({ width: 500, height: 1 });
    expect(levelTiles(wide, 3)).toEqual({ columns: 8, rows: 1 });
  });

  it('is read from the manifest address through the client', async () => {
    const fetchMock = vi.fn<typeof fetch>(() => Promise.resolve(reply(200, manifestSample)));
    const client = createApiClient({ fetch: fetchMock });
    await expect(tilesManifest(client, ID)).resolves.toEqual(manifestSample);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(fetchMock.mock.calls[0]?.[0]).toBe(tilesManifestUrl(ID));
  });

  it('reports a pyramid that is not built yet as the documented error, never as a manifest', async () => {
    const notReady = {
      error: {
        code: 'image.rendition_not_ready',
        class: 'temporarily_unavailable',
        message: 'The rendition is not ready yet.',
      },
    };
    const fetchMock = vi.fn<typeof fetch>(() => Promise.resolve(reply(503, notReady, { 'Retry-After': '2' })));
    const client = createApiClient({ fetch: fetchMock });
    await expect(tilesManifest(client, ID)).rejects.toBeInstanceOf(ApiClientError);
    // A body of another shape is refused as well.
    const wrong = createApiClient({ fetch: vi.fn<typeof fetch>(() => Promise.resolve(reply(200, { levels: 3 }))) });
    await expect(tilesManifest(wrong, ID)).rejects.toBeInstanceOf(ApiClientError);
  });
});

describe('the pixel resource (task 244)', () => {
  it('asks for the column and line by the identifier and reads the count', async () => {
    const fetchMock = vi.fn<typeof fetch>(() => Promise.resolve(reply(200, { id: ID, x: 2711, y: 1203, count: 255, received: true })));
    const client = createApiClient({ fetch: fetchMock });
    await expect(client.getProductPixel(ID, 2711, 1203)).resolves.toEqual({ id: ID, x: 2711, y: 1203, count: 255, received: true });
    expect(fetchMock.mock.calls[0]?.[0]).toBe(`/api/v1/products/${ID}/pixel?x=2711&y=1203`);
    // The identifier never changes the path, and a fraction is cut, never sent.
    await client.getProductPixel('a/b', 3.9, 4.2);
    expect(fetchMock.mock.calls[1]?.[0]).toBe('/api/v1/products/a%2Fb/pixel?x=3&y=4');
  });

  it('refuses an answer that is not a pixel and passes the error of the server on', async () => {
    const wrong = createApiClient({ fetch: () => Promise.resolve(reply(200, { id: ID, x: 1, y: 1, count: 300, received: true })) });
    await expect(wrong.getProductPixel(ID, 1, 1)).rejects.toBeInstanceOf(ApiClientError);
    const refused = createApiClient({
      fetch: () => Promise.resolve(reply(422, { error: { code: 'image.pixel_unavailable', class: 'unsupported', message: 'm', requestId: 'r' } })),
    });
    await expect(refused.getProductPixel(ID, 1, 1)).rejects.toMatchObject({ code: 'image.pixel_unavailable', status: 422 });
  });
});
