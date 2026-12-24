// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import {
  MIN_SIDE,
  clampRect,
  moveRect,
  nudgeRect,
  placeAt,
  resizeRect,
  setField,
  snapLinesFor,
  type Rect,
} from './watermarkGeometry';

const RECT: Rect = { x: 0.4, y: 0.4, width: 0.2, height: 0.1 };
const inside = (rect: Rect) =>
  rect.x >= 0 && rect.y >= 0 && rect.x + rect.width <= 1 + 1e-9 && rect.y + rect.height <= 1 + 1e-9;

describe('moveRect', () => {
  it('moves by the fractions it is given', () => {
    const { rect } = moveRect(RECT, 0.1, -0.05);
    expect(rect.x).toBeCloseTo(0.5);
    expect(rect.y).toBeCloseTo(0.35);
    expect(rect.width).toBe(0.2);
  });

  it('never leaves the image', () => {
    for (const [dx, dy] of [[5, 0], [-5, 0], [0, 5], [0, -5], [-3, 7]] as const) {
      expect(inside(moveRect(RECT, dx, dy).rect)).toBe(true);
    }
    expect(moveRect(RECT, 5, 5).rect).toMatchObject({ x: 0.8, y: 0.9 });
  });

  it('snaps to the margin and the centre and reports the guide', () => {
    const lines = snapLinesFor(0.02, 1);
    const near = moveRect({ ...RECT, x: 0.1 }, -0.085, 0.0, lines);
    expect(near.rect.x).toBeCloseTo(0.02);
    expect(near.guides.x).toEqual([0.02]);
    const centred = moveRect(RECT, 0.005, 0.0, lines);
    expect(centred.rect.x + centred.rect.width / 2).toBeCloseTo(0.5);
    expect(centred.guides.x).toEqual([0.5]);
    expect(centred.guides.y).toEqual([]);
    const right = moveRect({ ...RECT, x: 0.7 }, 0.09, 0, lines);
    expect(right.rect.x + right.rect.width).toBeCloseTo(0.98);
    // Far from every line: free.
    expect(moveRect(RECT, 0.2, 0.2, lines).guides).toEqual({ x: [], y: [] });
  });

  it('turns a margin of the shorter side into the fraction of each axis', () => {
    const wide = snapLinesFor(0.02, 2);
    expect(wide.edgesX[0]).toBeCloseTo(0.01);
    expect(wide.edgesY[0]).toBeCloseTo(0.02);
    const tall = snapLinesFor(0.02, 0.5);
    expect(tall.edgesX[0]).toBeCloseTo(0.02);
    expect(tall.edgesY[0]).toBeCloseTo(0.01);
  });
});

describe('resizeRect', () => {
  const free = { lock: false };
  const locked = { lock: true };

  it('resizes from each corner and edge, the opposite side staying', () => {
    expect(resizeRect(RECT, 'se', 0.1, 0.05, free).rect).toMatchObject({ x: 0.4, y: 0.4 });
    const se = resizeRect(RECT, 'se', 0.1, 0.05, free).rect;
    expect(se.width).toBeCloseTo(0.3);
    expect(se.height).toBeCloseTo(0.15);
    const nw = resizeRect(RECT, 'nw', -0.1, -0.05, free).rect;
    expect(nw.x).toBeCloseTo(0.3);
    expect(nw.y).toBeCloseTo(0.35);
    expect(nw.x + nw.width).toBeCloseTo(0.6);
    expect(nw.y + nw.height).toBeCloseTo(0.5);
    const east = resizeRect(RECT, 'e', 0.1, 0.9, free).rect;
    expect(east.height).toBeCloseTo(0.1);
    expect(east.width).toBeCloseTo(0.3);
    const north = resizeRect(RECT, 'n', 0.9, -0.1, free).rect;
    expect(north.width).toBeCloseTo(0.2);
    expect(north.height).toBeCloseTo(0.2);
    expect(north.y).toBeCloseTo(0.3);
  });

  it('keeps the shape when it is locked, from a corner and from an edge', () => {
    const ratio = RECT.width / RECT.height;
    const corner = resizeRect(RECT, 'se', 0.1, 0.0, locked).rect;
    expect(corner.width / corner.height).toBeCloseTo(ratio);
    expect(corner.width).toBeCloseTo(0.3);
    expect([corner.x, corner.y]).toEqual([0.4, 0.4]);
    const upper = resizeRect(RECT, 'nw', -0.1, 0.0, locked).rect;
    expect(upper.width / upper.height).toBeCloseTo(ratio);
    expect(upper.x + upper.width).toBeCloseTo(0.6);
    expect(upper.y + upper.height).toBeCloseTo(0.5);
    const edge = resizeRect(RECT, 'e', 0.2, 0.0, locked).rect;
    expect(edge.width / edge.height).toBeCloseTo(ratio);
    expect(edge.width).toBeCloseTo(0.4);
    // The other axis is scaled about its centre.
    expect(edge.y + edge.height / 2).toBeCloseTo(0.45);
  });

  it('never leaves the image nor gets smaller than the least side, locked or not', () => {
    for (const options of [free, locked]) {
      for (const handle of ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'] as const) {
        for (const [dx, dy] of [[9, 9], [-9, -9], [9, -9], [-9, 9]] as const) {
          const { rect } = resizeRect(RECT, handle, dx, dy, options);
          expect(inside(rect), `${handle} ${String(dx)} ${String(dy)}`).toBe(true);
          expect(rect.width).toBeGreaterThanOrEqual(MIN_SIDE - 1e-9);
          expect(rect.height).toBeGreaterThanOrEqual(MIN_SIDE - 1e-9);
        }
      }
    }
  });

  it('snaps the dragged edge to the margin when it is free', () => {
    const lines = snapLinesFor(0.02, 1);
    const result = resizeRect(RECT, 'e', 0.37, 0, { lock: false, lines });
    expect(result.rect.x + result.rect.width).toBeCloseTo(0.98);
    expect(result.guides.x).toEqual([0.98]);
  });
});

describe('the keyboard', () => {
  it('moves with the arrows and resizes with Shift', () => {
    const moved = nudgeRect(RECT, 'ArrowRight', { shift: false, large: false });
    expect(moved?.rect.x).toBeCloseTo(0.405);
    const bigger = nudgeRect(RECT, 'ArrowRight', { shift: true, large: false });
    expect(bigger?.rect.width).toBeCloseTo(0.205);
    expect(bigger?.rect.x).toBe(0.4);
    const smaller = nudgeRect(RECT, 'ArrowUp', { shift: true, large: true });
    expect(smaller?.rect.height).toBeCloseTo(0.05);
    expect(nudgeRect(RECT, 'a', { shift: false, large: false })).toBeNull();
  });

  it('clamps at the edges', () => {
    const edge = { x: 0, y: 0, width: 0.2, height: 0.1 };
    expect(nudgeRect(edge, 'ArrowLeft', { shift: false, large: true })?.rect.x).toBe(0);
    const small = { ...edge, width: MIN_SIDE };
    expect(nudgeRect(small, 'ArrowLeft', { shift: true, large: true })?.rect.width).toBe(MIN_SIDE);
  });
});

describe('the numeric fields and the nine places', () => {
  it('keep the rectangle inside the image', () => {
    expect(setField(RECT, 'x', 2).x).toBeCloseTo(0.8);
    expect(setField(RECT, 'x', -1).x).toBe(0);
    expect(setField(RECT, 'width', 5).width).toBeCloseTo(0.6);
    expect(setField(RECT, 'height', 0).height).toBe(MIN_SIDE);
    expect(setField(RECT, 'y', Number.NaN)).toBe(RECT);
  });

  it('puts the rectangle against the margin or at the centre', () => {
    const lines = snapLinesFor(0.02, 1);
    expect(placeAt(RECT, 0, 0, lines)).toMatchObject({ x: 0.02, y: 0.02 });
    const corner = placeAt(RECT, 2, 2, lines);
    expect(corner.x + corner.width).toBeCloseTo(0.98);
    expect(corner.y + corner.height).toBeCloseTo(0.98);
    const centre = placeAt(RECT, 1, 1, lines);
    expect(centre.x + centre.width / 2).toBeCloseTo(0.5);
    expect(centre.y + centre.height / 2).toBeCloseTo(0.5);
  });

  it('clamps a rectangle that is out of range', () => {
    expect(clampRect({ x: 2, y: -1, width: 3, height: 0 })).toEqual({ x: 0, y: 0, width: 1, height: MIN_SIDE });
  });
});
