// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import {
  LruCache,
  MAX_ZOOM,
  actualView,
  clampView,
  exceedsResolution,
  fitScale,
  fitView,
  isFit,
  levelFor,
  panBy,
  percentOf,
  sameDimensions,
  visibleTiles,
  wheelFactor,
  zoomAt,
  type Pyramid,
} from './viewTransform';

const AREA = { width: 800, height: 600 };
const IMAGE = { width: 4000, height: 3000 };

describe('fit and limits', () => {
  it('fits the whole image and never enlarges a small one past its own pixels', () => {
    expect(fitScale(AREA, IMAGE)).toBeCloseTo(0.2);
    expect(fitScale(AREA, { width: 100, height: 50 })).toBe(1);
    expect(fitView(AREA, IMAGE)).toEqual({ scale: 0.2, x: 0, y: 0 });
  });

  it('keeps the scale between fit and the maximum', () => {
    const fit = fitView(AREA, IMAGE);
    expect(zoomAt(fit, 0.1, { x: 0, y: 0 }, AREA, IMAGE).scale).toBeCloseTo(0.2);
    expect(zoomAt(fit, 1000, { x: 0, y: 0 }, AREA, IMAGE).scale).toBe(MAX_ZOOM);
    expect(clampView({ scale: 50, x: 0, y: 0 }, AREA, IMAGE).scale).toBe(MAX_ZOOM);
    expect(clampView({ scale: Number.NaN, x: Number.NaN, y: 1 }, AREA, IMAGE)).toEqual({ scale: 0.2, x: 0, y: 0 });
  });

  it('reports fit and the percentage of the original pixels', () => {
    const fit = fitView(AREA, IMAGE);
    expect(isFit(fit, AREA, IMAGE)).toBe(true);
    expect(percentOf(fit)).toBe(20);
    const zoomed = zoomAt(fit, 2, { x: 0, y: 0 }, AREA, IMAGE);
    expect(isFit(zoomed, AREA, IMAGE)).toBe(false);
    expect(percentOf(zoomed)).toBe(40);
  });
});

describe('zoom about a point', () => {
  it('keeps the image point under the pointer fixed', () => {
    const start = { scale: 0.5, x: 30, y: -20 };
    const point = { x: 120, y: -70 };
    const under = (view: { scale: number; x: number; y: number }) => ({
      u: (point.x - view.x) / view.scale,
      v: (point.y - view.y) / view.scale,
    });
    const after = zoomAt(start, 1.8, point, AREA, IMAGE);
    expect(after.scale).toBeCloseTo(0.9);
    expect(under(after).u).toBeCloseTo(under(start).u, 6);
    expect(under(after).v).toBeCloseTo(under(start).v, 6);
  });

  it('is exact in both directions when no limit is reached', () => {
    const start = { scale: 1, x: 0, y: 0 };
    const there = zoomAt(start, 2, { x: 100, y: 50 }, AREA, IMAGE);
    expect(there).toEqual({ scale: 2, x: -100, y: -50 });
    const back = zoomAt(there, 0.5, { x: 100, y: 50 }, AREA, IMAGE);
    expect(back.scale).toBe(1);
    expect(back.x).toBeCloseTo(0);
    expect(back.y).toBeCloseTo(0);
  });
});

describe('pan', () => {
  it('cannot move the image so that it leaves the area', () => {
    const view = { scale: 1, x: 0, y: 0 };
    // 4000 x 3000 at 100 % in an 800 x 600 area: 1600 and 1200 pixels of slack on each side.
    expect(panBy(view, 100, -50, AREA, IMAGE)).toEqual({ scale: 1, x: 100, y: -50 });
    expect(panBy(view, 99999, 99999, AREA, IMAGE)).toEqual({ scale: 1, x: 1600, y: 1200 });
    expect(panBy(view, -99999, -99999, AREA, IMAGE)).toEqual({ scale: 1, x: -1600, y: -1200 });
  });

  it('keeps an image that fits the area centred', () => {
    const fit = fitView(AREA, IMAGE);
    expect(panBy(fit, 40, 40, AREA, IMAGE)).toEqual(fit);
  });
});

describe('fit and 100 % actions', () => {
  it('goes to 100 % about the centre and back to fit', () => {
    const fit = fitView(AREA, IMAGE);
    const actual = actualView(fit, AREA, IMAGE);
    expect(actual).toEqual({ scale: 1, x: 0, y: 0 });
    expect(fitView(AREA, IMAGE)).toEqual(fit);
  });

  it('stays at fit for an image smaller than the area (100 % is fit)', () => {
    const small = { width: 100, height: 100 };
    expect(actualView(fitView(AREA, small), AREA, small).scale).toBe(1);
  });
});

describe('keep view', () => {
  it('applies to the same dimensions only', () => {
    expect(sameDimensions({ width: 5424, height: 5424 }, { width: 5424, height: 5424 })).toBe(true);
    expect(sameDimensions({ width: 5424, height: 5424 }, { width: 5424, height: 1356 })).toBe(false);
    expect(sameDimensions(null, { width: 1, height: 1 })).toBe(false);
  });
});

describe('wheel', () => {
  it('zooms in for a negative delta and out for a positive one, bounded', () => {
    expect(wheelFactor(-100, 0)).toBeGreaterThan(1);
    expect(wheelFactor(100, 0)).toBeLessThan(1);
    expect(wheelFactor(0, 0)).toBe(1);
    expect(wheelFactor(-1e9, 0)).toBe(wheelFactor(-240, 0));
    expect(wheelFactor(-3, 1)).toBeCloseTo(wheelFactor(-48, 0));
  });
});

const PYRAMID: Pyramid = { width: 5424, height: 5424, tileSize: 512, levels: 5 };

describe('tile levels and placements', () => {
  it('chooses the level that matches the zoom', () => {
    expect(levelFor(1, 1, 5)).toBe(4);
    expect(levelFor(4, 1, 5)).toBe(4);
    expect(levelFor(0.6, 1, 5)).toBe(4);
    expect(levelFor(0.5, 1, 5)).toBe(3);
    expect(levelFor(0.3, 1, 5)).toBe(3);
    expect(levelFor(0.01, 1, 5)).toBe(0);
    // A dense screen needs a finer level for the same CSS zoom.
    expect(levelFor(0.25, 2, 5)).toBe(3);
  });

  it('asks for tiles only when the zoom exceeds the picture on screen', () => {
    expect(exceedsResolution(0.3, 1, 2048, 5424)).toBe(false);
    expect(exceedsResolution(0.5, 1, 2048, 5424)).toBe(true);
    expect(exceedsResolution(0.3, 2, 2048, 5424)).toBe(true);
    expect(exceedsResolution(1, 1, 0, 5424)).toBe(false);
  });

  it('lists only the tiles that meet the area, tiling it without gaps', () => {
    const view = { scale: 1, x: 0, y: 0 };
    const tiles = visibleTiles(view, { width: 1024, height: 768 }, PYRAMID, 1);
    expect(tiles.every((tile) => tile.z === 4)).toBe(true);
    // The area is 1024 x 768 at the centre of a 5424 square: columns and rows 4..6 meet it.
    const columns = new Set(tiles.map((tile) => tile.x));
    const rows = new Set(tiles.map((tile) => tile.y));
    expect([...columns].sort()).toEqual([4, 5, 6]);
    expect([...rows].sort()).toEqual([4, 5, 6]);
    // Tile (4,4) starts at image pixel 2048; the image centre (2712) is at the area centre (512, 384).
    const first = tiles.find((tile) => tile.x === 4 && tile.y === 4);
    expect(first).toMatchObject({ left: 512 - (2712 - 2048), top: 384 - (2712 - 2048), width: 512, height: 512 });
    // Neighbors touch.
    const right = tiles.find((tile) => tile.x === 5 && tile.y === 4);
    expect(right?.left).toBe((first?.left ?? 0) + 512);
  });

  it('draws a coarser level at a smaller zoom and clips the last tile to the image', () => {
    const view = { scale: 0.25, x: 0, y: 0 };
    const area = { width: 2000, height: 2000 };
    const tiles = visibleTiles(view, area, PYRAMID, 1);
    expect(tiles.every((tile) => tile.z === 2)).toBe(true);
    // Level 2 is 1356 pixels (3 x 3 tiles); drawn at 1 screen pixel per level pixel * 1.
    const last = tiles.find((tile) => tile.x === 2 && tile.y === 2);
    expect(last?.width).toBe(1356 - 1024);
  });

  it('lists no tile for an image panned out of the area', () => {
    expect(visibleTiles({ scale: 1, x: 99999, y: 0 }, AREA, PYRAMID, 1)).toEqual([]);
  });
});

describe('LruCache', () => {
  it('is bounded and drops the least recently used entry', () => {
    const cache = new LruCache<number>(3);
    cache.set('a', 1);
    cache.set('b', 2);
    cache.set('c', 3);
    expect(cache.get('a')).toBe(1); // a is now the most recent
    cache.set('d', 4);
    expect(cache.size).toBe(3);
    expect(cache.has('b')).toBe(false);
    expect([cache.has('a'), cache.has('c'), cache.has('d')]).toEqual([true, true, true]);
    cache.clear();
    expect(cache.size).toBe(0);
  });
});
