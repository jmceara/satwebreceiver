// SPDX-License-Identifier: GPL-3.0-or-later

import { MAX_ROWS, MAX_Y, MIN_ROWS, type Place, type WidgetSize } from './types';

/**
 * The pure grid functions of the widget engine (ADR-044 decision 2). Widgets never overlap; a moved or
 * resized widget pushes the ones below it down and then every widget moves up to the first free row.
 * Each function gives the same result for the same input and never changes its argument.
 */

export function overlaps(a: Place, b: Place): boolean {
  return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
}

/** Reading order: by row, then by column. */
export function readingOrder(places: readonly Place[]): Place[] {
  return [...places].sort((a, b) => a.y - b.y || a.x - b.x || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
}

export function bottomOf(places: readonly Place[]): number {
  return places.reduce((bottom, place) => Math.max(bottom, place.y + place.h), 0);
}

function clamp(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value));
}

/**
 * Vertical compaction. `fixedId` is placed where it is (the widget being moved) and the others are
 * pushed below it when they overlap it; then each one moves up to the first free row.
 */
export function compact(places: readonly Place[], fixedId?: string): Place[] {
  const order = readingOrder(places);
  const fixed = fixedId === undefined ? undefined : order.find((place) => place.id === fixedId);
  const placed: Place[] = fixed === undefined ? [] : [fixed];
  for (const place of order) {
    if (place === fixed) continue;
    let y = place.y;
    for (;;) {
      const candidate = { ...place, y };
      const hit = placed.find((other) => overlaps(candidate, other));
      if (hit === undefined) break;
      y = hit.y + hit.h;
    }
    while (y > 0 && !placed.some((other) => overlaps({ ...place, y: y - 1 }, other))) y -= 1;
    placed.push({ ...place, y: Math.min(y, MAX_Y) });
  }
  return readingOrder(placed);
}

/** Moves a widget to a cell; `x` and `y` are clamped to the grid. */
export function moveItem(places: readonly Place[], id: string, x: number, y: number, columns: number): Place[] {
  const current = places.find((place) => place.id === id);
  if (current === undefined) return [...places];
  const moved = { ...current, x: clamp(Math.round(x), 0, Math.max(0, columns - current.w)), y: clamp(Math.round(y), 0, MAX_Y) };
  const next = places.map((place) => (place.id === id ? moved : place));
  return compact(compact(next, id));
}

/** Sizes a widget from its top-left corner, inside its minimum and the grid. */
export function resizeItem(
  places: readonly Place[],
  id: string,
  w: number,
  h: number,
  columns: number,
  size: Pick<WidgetSize, 'minW' | 'minH'>,
): Place[] {
  const current = places.find((place) => place.id === id);
  if (current === undefined) return [...places];
  const width = clamp(Math.round(w), Math.min(size.minW, columns), columns);
  const height = clamp(Math.round(h), Math.max(MIN_ROWS, size.minH), MAX_ROWS);
  const resized = { ...current, w: width, h: height, x: Math.min(current.x, columns - width) };
  const next = places.map((place) => (place.id === id ? resized : place));
  return compact(compact(next, id));
}

/** Adds a place at the bottom of the grid. */
export function appendItem(places: readonly Place[], item: Pick<Place, 'id' | 'w' | 'h'>, columns: number): Place[] {
  const w = clamp(item.w, 1, columns);
  const h = clamp(item.h, MIN_ROWS, MAX_ROWS);
  return [...places, { id: item.id, x: 0, y: Math.min(bottomOf(places), MAX_Y), w, h }];
}

export function removeItem(places: readonly Place[], id: string): Place[] {
  return compact(places.filter((place) => place.id !== id));
}

/**
 * Packs items in the order given: each one goes to the first free spot, scanning rows and columns,
 * that is not before the spot of the previous one.
 */
export function packInOrder(items: readonly Pick<Place, 'id' | 'w' | 'h'>[], columns: number): Place[] {
  const placed: Place[] = [];
  let cursorY = 0;
  let cursorX = 0;
  for (const item of items) {
    const w = clamp(item.w, 1, columns);
    const h = clamp(item.h, MIN_ROWS, MAX_ROWS);
    search: for (let y = cursorY; y <= MAX_Y; y += 1) {
      for (let x = y === cursorY ? cursorX : 0; x + w <= columns; x += 1) {
        const candidate = { id: item.id, x, y, w, h };
        if (placed.some((other) => overlaps(candidate, other))) continue;
        placed.push(candidate);
        cursorY = y;
        cursorX = x;
        break search;
      }
    }
  }
  return placed;
}

/**
 * The grid of a smaller class that follows the `pc` grid: on the tablet a quarter or a half of the width becomes a
 * half and anything else the full width (not below the minimum), packed in reading order with the tablet height; the phone is one column in reading order with the phone
 * default height of each widget.
 */
export function deriveGrid(pc: readonly Place[], target: 'tablet' | 'phone', sizeOf: (id: string, target: 'tablet' | 'phone') => WidgetSize): Place[] {
  const order = readingOrder(pc);
  if (target === 'phone') {
    return packInOrder(
      order.map((place) => ({ id: place.id, w: 1, h: sizeOf(place.id, 'phone').h })),
      1,
    );
  }
  return packInOrder(
    order.map((place) => ({
      id: place.id,
      w: Math.max(Math.min(sizeOf(place.id, 'tablet').minW, 6), place.w <= 3 || place.w === 6 ? 3 : 6),
      h: sizeOf(place.id, 'tablet').h,
    })),
    6,
  );
}

/** Where a widget is drawn on the two half columns of a phone. */
export interface PairedPlace extends Place {
  /** The pair shares one row: 1 on the left, 2 on the right; `null`: the full width. */
  readonly half: 1 | 2 | null;
}

/**
 * The one column of the phone with two consecutive small cards side by side. It changes only how the page is drawn: the
 * stored grid keeps one column, and edit mode draws it as it is stored.
 */
export function pairSmall(places: readonly Place[], isSmall: (id: string) => boolean): PairedPlace[] {
  const order = readingOrder(places);
  const result: PairedPlace[] = [];
  let y = 0;
  for (let index = 0; index < order.length; index += 1) {
    const place = order[index];
    if (place === undefined) break;
    const next = order[index + 1];
    if (next !== undefined && isSmall(place.id) && isSmall(next.id)) {
      const h = Math.max(place.h, next.h);
      result.push({ ...place, y, h, half: 1 }, { ...next, y, h, half: 2 });
      index += 1;
      y += h;
    } else {
      result.push({ ...place, y, half: null });
      y += place.h;
    }
  }
  return result;
}

/** Moves a widget `delta` positions in reading order and packs the grid again in that order. */
export function moveInOrder(places: readonly Place[], id: string, delta: number, columns: number): Place[] {
  const order = readingOrder(places);
  const from = order.findIndex((place) => place.id === id);
  if (from < 0) return [...places];
  const to = clamp(from + delta, 0, order.length - 1);
  if (to === from) return [...places];
  const [item] = order.splice(from, 1);
  if (item === undefined) return [...places];
  order.splice(to, 0, item);
  return packInOrder(order, columns);
}

/** A grid made valid: inside the columns, rows within limits, one place for each id, no overlap. */
export function normalizeGrid(places: readonly Place[], columns: number): Place[] {
  const seen = new Set<string>();
  const clean: Place[] = [];
  for (const place of places) {
    if (seen.has(place.id)) continue;
    seen.add(place.id);
    const w = clamp(Math.round(place.w), 1, columns);
    clean.push({
      id: place.id,
      w,
      h: clamp(Math.round(place.h), MIN_ROWS, MAX_ROWS),
      x: clamp(Math.round(place.x), 0, columns - w),
      y: clamp(Math.round(place.y), 0, MAX_Y),
    });
  }
  return compact(clean);
}

export function samePlaces(a: readonly Place[], b: readonly Place[]): boolean {
  if (a.length !== b.length) return false;
  const byId = new Map(b.map((place) => [place.id, place]));
  return a.every((place) => {
    const other = byId.get(place.id);
    return other !== undefined && other.x === place.x && other.y === place.y && other.w === place.w && other.h === place.h;
  });
}
