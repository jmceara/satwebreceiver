// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { appendItem, compact, deriveGrid, moveInOrder, moveItem, normalizeGrid, overlaps, packInOrder, pairSmall, removeItem, resizeItem } from './grid';
import { sizesFor } from './registry';
import type { Place } from './types';

const p = (id: string, x: number, y: number, w: number, h: number): Place => ({ id, x, y, w, h });

function noOverlap(places: readonly Place[]) {
  for (const [index, a] of places.entries()) {
    for (const b of places.slice(index + 1)) expect(overlaps(a, b), `${a.id} and ${b.id}`).toBe(false);
  }
}

describe('compaction', () => {
  it('moves every widget up to the first free row and is deterministic', () => {
    const input = [p('a', 0, 3, 4, 2), p('b', 4, 5, 4, 2), p('c', 0, 9, 12, 2)];
    const first = compact(input);
    expect(first).toEqual([p('a', 0, 0, 4, 2), p('b', 4, 0, 4, 2), p('c', 0, 2, 12, 2)]);
    expect(compact(input)).toEqual(first);
    expect(compact(first)).toEqual(first);
  });

  it('pushes the widgets below the fixed one that overlap it', () => {
    const result = compact([p('a', 0, 0, 6, 4), p('b', 0, 1, 6, 4)], 'b');
    expect(result.find((place) => place.id === 'b')?.y).toBe(1);
    expect(result.find((place) => place.id === 'a')?.y).toBeGreaterThanOrEqual(5);
    noOverlap(result);
  });
});

describe('move', () => {
  const layout = [p('a', 0, 0, 6, 4), p('b', 6, 0, 6, 4), p('c', 0, 4, 12, 3)];

  it('swaps places when a widget is dropped on another one', () => {
    const result = moveItem(layout, 'a', 6, 0, 12);
    noOverlap(result);
    expect(result.find((place) => place.id === 'a')).toMatchObject({ x: 6, y: 0 });
    expect(result.find((place) => place.id === 'b')?.y).toBeGreaterThan(0);
  });

  it('keeps a widget inside the columns and the grid', () => {
    expect(moveItem(layout, 'a', 99, -5, 12).find((place) => place.id === 'a')).toMatchObject({ x: 6, y: 0 });
    expect(moveItem(layout, 'c', 3, 0, 12).find((place) => place.id === 'c')?.x).toBe(0);
  });

  it('ignores an unknown id', () => {
    expect(moveItem(layout, 'zz', 1, 1, 12)).toEqual(layout);
  });
});

describe('resize', () => {
  const layout = [p('a', 0, 0, 6, 4), p('b', 6, 0, 6, 4), p('c', 0, 4, 12, 3)];

  it('never goes below the minimum size or above the grid', () => {
    const small = resizeItem(layout, 'a', 1, 1, 12, { minW: 3, minH: 3 });
    expect(small.find((place) => place.id === 'a')).toMatchObject({ w: 3, h: 3 });
    const large = resizeItem(layout, 'a', 40, 40, 12, { minW: 3, minH: 3 });
    expect(large.find((place) => place.id === 'a')).toMatchObject({ x: 0, w: 12, h: 12 });
  });

  it('pushes the widgets below down and keeps the grid free of overlaps', () => {
    const result = resizeItem(layout, 'a', 6, 8, 12, { minW: 2, minH: 2 });
    noOverlap(result);
    expect(result.find((place) => place.id === 'c')?.y).toBeGreaterThanOrEqual(8);
  });

  it('shifts a widget left when it grows past the right edge', () => {
    const result = resizeItem([p('a', 10, 0, 2, 3)], 'a', 5, 3, 12, { minW: 2, minH: 2 });
    expect(result[0]).toMatchObject({ x: 7, w: 5 });
  });
});

describe('add, remove and order', () => {
  it('appends at the bottom, and removing closes the gap', () => {
    const added = appendItem([p('a', 0, 0, 12, 3)], { id: 'b', w: 20, h: 40 }, 12);
    expect(added[1]).toEqual(p('b', 0, 3, 12, 12));
    expect(removeItem(added, 'a')).toEqual([p('b', 0, 0, 12, 12)]);
  });

  it('moves a widget earlier or later in reading order', () => {
    const layout = packInOrder([{ id: 'a', w: 6, h: 3 }, { id: 'b', w: 6, h: 3 }, { id: 'c', w: 12, h: 3 }], 12);
    const later = moveInOrder(layout, 'a', 1, 12);
    expect(later.find((place) => place.id === 'b')).toMatchObject({ x: 0, y: 0 });
    expect(later.find((place) => place.id === 'a')).toMatchObject({ x: 6, y: 0 });
    expect(moveInOrder(layout, 'a', -1, 12)).toEqual(layout);
    noOverlap(later);
  });
});

describe('the grids of the other device classes follow the computer grid', () => {
  const pc = [p('a', 0, 0, 8, 6), p('b', 8, 0, 4, 6), p('c', 0, 6, 12, 4)];
  const sizes = {
    a: sizesFor(8, 6, 4, 5),
    b: sizesFor(4, 6, 3, 4),
    c: sizesFor(12, 4, 6, 3),
  };
  const sizeOf = (id: string, target: 'tablet' | 'phone') => sizes[id as keyof typeof sizes][target];

  it('pairs the quarters and the halves on the tablet and gives any other width the whole row, in reading order', () => {
    const tablet = deriveGrid(pc, 'tablet', sizeOf);
    expect(tablet).toEqual([p('a', 0, 0, 6, 6), p('b', 0, 6, 6, 6), p('c', 0, 12, 6, 4)]);
    noOverlap(tablet);
    const cards = [p('a', 0, 0, 3, 3), p('b', 3, 0, 3, 3), p('c', 6, 0, 6, 3)];
    expect(deriveGrid(cards, 'tablet', () => ({ w: 3, h: 3, minW: 1, minH: 1 })).map((place) => [place.id, place.x, place.w])).toEqual([['a', 0, 3], ['b', 3, 3], ['c', 0, 3]]);
  });

  it('puts two small cards side by side on the phone, and a lone one over the whole row', () => {
    const phone = [p('a', 0, 0, 1, 3), p('b', 0, 3, 1, 3), p('c', 0, 6, 1, 3), p('d', 0, 9, 1, 5)];
    expect(pairSmall(phone, (id) => id !== 'd').map((place) => [place.id, place.half, place.y])).toEqual([['a', 1, 0], ['b', 2, 0], ['c', null, 3], ['d', null, 6]]);
  });

  it('is one column with the phone height of each widget for the phone', () => {
    expect(deriveGrid(pc, 'phone', sizeOf)).toEqual([p('a', 0, 0, 1, 6), p('b', 0, 6, 1, 6), p('c', 0, 12, 1, 4)]);
  });
});

describe('normalizing a stored grid', () => {
  it('makes it valid: bounds, rows, one place for each id, no overlap', () => {
    const result = normalizeGrid([p('a', 10, 0, 6, 1), p('a', 0, 0, 2, 2), p('b', -3, 0, 4, 40), p('c', 0, 0, 4, 4)], 12);
    expect(result.map((place) => place.id).sort()).toEqual(['a', 'b', 'c']);
    for (const place of result) {
      expect(place.x).toBeGreaterThanOrEqual(0);
      expect(place.x + place.w).toBeLessThanOrEqual(12);
      expect(place.h).toBeGreaterThanOrEqual(2);
      expect(place.h).toBeLessThanOrEqual(12);
    }
    noOverlap(result);
  });
});
