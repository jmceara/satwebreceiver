// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The geometry of the watermark editor (task 396): a rectangle given as fractions of the image (0 to 1),
 * moved and resized by the mouse, a finger or the keys. Nothing here knows the size of the stage in
 * pixels except where a ratio of pixels is asked for (`stageAspect`): the stored value is always relative.
 */

/** The rectangle of the mark, as fractions of the image. */
export interface Rect {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

/** Smallest side of the rectangle, as a fraction of the image (the server's `MIN_WATERMARK_SIDE`). */
export const MIN_SIDE = 0.02;

export type Handle = 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w' | 'nw';

export const HANDLES: readonly Handle[] = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'];

/** The lines the rectangle snaps to, as fractions of each axis. */
export interface SnapLines {
  /** Where an edge lands: the safe margin on each side. */
  readonly edgesX: readonly [number, number];
  readonly edgesY: readonly [number, number];
  /** Where the centre lands. */
  readonly centreX: number;
  readonly centreY: number;
  /** How near a line has to be, as a fraction of the axis. */
  readonly threshold: number;
}

/** The guides to draw: the fractions of the lines the rectangle is snapped to now. */
export interface Guides {
  readonly x: readonly number[];
  readonly y: readonly number[];
}

export const NO_GUIDES: Guides = { x: [], y: [] };

/** The lines of an image whose margin is `margin` of its shorter side, on a stage of `stageAspect` (width / height). */
export function snapLinesFor(margin: number, stageAspect: number, threshold = 0.015): SnapLines {
  // A fraction of the shorter side, as a fraction of each axis.
  const marginX = stageAspect >= 1 ? margin / stageAspect : margin;
  const marginY = stageAspect >= 1 ? margin : margin * stageAspect;
  return {
    edgesX: [marginX, 1 - marginX],
    edgesY: [marginY, 1 - marginY],
    centreX: 0.5,
    centreY: 0.5,
    threshold,
  };
}

const clamp = (value: number, low: number, high: number) => Math.min(Math.max(value, low), Math.max(low, high));

/** Rounds to a tenth of a percent: the precision the fields show and the document keeps. */
export const round = (value: number) => Math.round(value * 1000) / 1000;

/** `rect` inside the image, with sides of at least `MIN_SIDE`. */
export function clampRect(rect: Rect): Rect {
  const width = clamp(rect.width, MIN_SIDE, 1);
  const height = clamp(rect.height, MIN_SIDE, 1);
  return {
    x: clamp(rect.x, 0, 1 - width),
    y: clamp(rect.y, 0, 1 - height),
    width,
    height,
  };
}

/** The nearest of the lines a span of one axis can snap to; `null` when none is near. */
function snapAxis(
  start: number,
  size: number,
  edges: readonly [number, number],
  centre: number,
  threshold: number,
): { readonly delta: number; readonly line: number } | null {
  const candidates = [
    { delta: edges[0] - start, line: edges[0] },
    { delta: edges[1] - (start + size), line: edges[1] },
    { delta: centre - (start + size / 2), line: centre },
  ].filter((candidate) => Math.abs(candidate.delta) <= threshold);
  candidates.sort((a, b) => Math.abs(a.delta) - Math.abs(b.delta));
  return candidates[0] ?? null;
}

export interface Moved {
  readonly rect: Rect;
  readonly guides: Guides;
}

/** `start` moved by a fraction of the image on each axis, kept inside it and snapped to the lines. */
export function moveRect(start: Rect, dx: number, dy: number, lines?: SnapLines): Moved {
  let rect = clampRect({ ...start, x: start.x + dx, y: start.y + dy });
  if (lines === undefined) return { rect, guides: NO_GUIDES };
  const snapX = snapAxis(rect.x, rect.width, lines.edgesX, lines.centreX, lines.threshold);
  const snapY = snapAxis(rect.y, rect.height, lines.edgesY, lines.centreY, lines.threshold);
  rect = clampRect({ ...rect, x: rect.x + (snapX?.delta ?? 0), y: rect.y + (snapY?.delta ?? 0) });
  return { rect, guides: { x: snapX === null ? [] : [snapX.line], y: snapY === null ? [] : [snapY.line] } };
}

export interface ResizeOptions {
  /** Keep the shape of the rectangle (the default of the editor; Shift toggles it). One scale for both sides keeps it in pixels too. */
  readonly lock: boolean;
  readonly lines?: SnapLines | undefined;
}

/** `start` resized by dragging `handle` by a fraction of the image on each axis. */
export function resizeRect(start: Rect, handle: Handle, dx: number, dy: number, options: ResizeOptions): Moved {
  let left = start.x;
  let right = start.x + start.width;
  let top = start.y;
  let bottom = start.y + start.height;
  const guidesX: number[] = [];
  const guidesY: number[] = [];
  const near = (value: number, targets: readonly number[]): number | null => {
    const lines = options.lines;
    if (lines === undefined) return null;
    const found = targets.filter((target) => Math.abs(target - value) <= lines.threshold);
    found.sort((a, b) => Math.abs(a - value) - Math.abs(b - value));
    return found[0] ?? null;
  };
  const edgesX = options.lines === undefined ? [] : [...options.lines.edgesX, options.lines.centreX];
  const edgesY = options.lines === undefined ? [] : [...options.lines.edgesY, options.lines.centreY];
  if (handle.includes('w')) left += dx;
  if (handle.includes('e')) right += dx;
  if (handle.includes('n')) top += dy;
  if (handle.includes('s')) bottom += dy;
  const lockedShape = options.lock && start.height > 0;
  // The snap applies to a free edge; with the shape locked a corner is placed by the shape, not the lines.
  if (!lockedShape) {
    for (const [name, value] of [['left', left], ['right', right]] as const) {
      const moving = name === 'left' ? handle.includes('w') : handle.includes('e');
      const target = moving ? near(value, edgesX) : null;
      if (target === null) continue;
      guidesX.push(target);
      if (name === 'left') left = target;
      else right = target;
    }
    for (const [name, value] of [['top', top], ['bottom', bottom]] as const) {
      const moving = name === 'top' ? handle.includes('n') : handle.includes('s');
      const target = moving ? near(value, edgesY) : null;
      if (target === null) continue;
      guidesY.push(target);
      if (name === 'top') top = target;
      else bottom = target;
    }
  }
  if (!lockedShape) {
    left = clamp(left, 0, right - MIN_SIDE);
    right = clamp(right, left + MIN_SIDE, 1);
    top = clamp(top, 0, bottom - MIN_SIDE);
    bottom = clamp(bottom, top + MIN_SIDE, 1);
    return { rect: { x: left, y: top, width: right - left, height: bottom - top }, guides: { x: guidesX, y: guidesY } };
  }
  return { rect: resizeLocked(start, handle, left, right, top, bottom), guides: NO_GUIDES };
}

/**
 * The resize that keeps the shape: the scale comes from the edge or corner dragged (the larger change for a corner),
 * the opposite edge or corner stays, and the scale is bounded by the image and by `MIN_SIDE`.
 */
function resizeLocked(
  start: Rect,
  handle: Handle,
  left: number,
  right: number,
  top: number,
  bottom: number,
): Rect {
  const widthScale = (right - left) / start.width;
  const heightScale = (bottom - top) / start.height;
  const horizontal = handle.includes('e') || handle.includes('w');
  const vertical = handle.includes('n') || handle.includes('s');
  let scale: number;
  if (horizontal && vertical) scale = Math.abs(widthScale - 1) >= Math.abs(heightScale - 1) ? widthScale : heightScale;
  else scale = horizontal ? widthScale : heightScale;
  // The anchor: the edge or corner opposite the handle; an axis not dragged is scaled about its centre.
  const centreX = start.x + start.width / 2;
  const centreY = start.y + start.height / 2;
  const roomX = handle.includes('e') ? 1 - start.x : handle.includes('w') ? start.x + start.width : 2 * Math.min(centreX, 1 - centreX);
  const roomY = handle.includes('s') ? 1 - start.y : handle.includes('n') ? start.y + start.height : 2 * Math.min(centreY, 1 - centreY);
  const high = Math.min(roomX / start.width, roomY / start.height);
  const low = Math.max(MIN_SIDE / start.width, MIN_SIDE / start.height);
  scale = clamp(scale, low, high);
  const width = start.width * scale;
  const height = start.height * scale;
  const x = handle.includes('w') ? start.x + start.width - width : handle.includes('e') ? start.x : centreX - width / 2;
  const y = handle.includes('n') ? start.y + start.height - height : handle.includes('s') ? start.y : centreY - height / 2;
  return clampRect({ x, y, width, height });
}

/** The change a key makes: arrows move, Shift + arrows resize (right and down grow), Ctrl or Command takes a larger step. */
export const KEY_STEP = 0.005;
export const KEY_STEP_LARGE = 0.05;

export interface KeyEffect {
  readonly rect: Rect;
}

/** `null` when the key is not one of the editor's. */
export function nudgeRect(
  rect: Rect,
  key: string,
  modifiers: { readonly shift: boolean; readonly large: boolean },
): KeyEffect | null {
  const step = modifiers.large ? KEY_STEP_LARGE : KEY_STEP;
  const arrows: Record<string, readonly [number, number]> = {
    ArrowLeft: [-1, 0],
    ArrowRight: [1, 0],
    ArrowUp: [0, -1],
    ArrowDown: [0, 1],
  };
  const direction = arrows[key];
  if (direction === undefined) return null;
  const [dx, dy] = direction;
  if (!modifiers.shift) return { rect: moveRect(rect, dx * step, dy * step).rect };
  return { rect: clampRect({ ...rect, width: rect.width + dx * step, height: rect.height + dy * step }) };
}

/** `rect` with one number changed, as the numeric fields do: the rectangle stays inside the image. */
export function setField(rect: Rect, field: keyof Rect, value: number): Rect {
  if (!Number.isFinite(value)) return rect;
  switch (field) {
    case 'x':
      return { ...rect, x: clamp(value, 0, 1 - rect.width) };
    case 'y':
      return { ...rect, y: clamp(value, 0, 1 - rect.height) };
    case 'width':
      return { ...rect, width: clamp(value, MIN_SIDE, 1 - rect.x) };
    case 'height':
      return { ...rect, height: clamp(value, MIN_SIDE, 1 - rect.y) };
  }
}

/** Where a column and a row of the nine places put a rectangle of this size: against the margin, or centred. */
export function placeAt(rect: Rect, column: 0 | 1 | 2, row: 0 | 1 | 2, lines: SnapLines): Rect {
  const x = column === 0 ? lines.edgesX[0] : column === 2 ? lines.edgesX[1] - rect.width : (1 - rect.width) / 2;
  const y = row === 0 ? lines.edgesY[0] : row === 2 ? lines.edgesY[1] - rect.height : (1 - rect.height) / 2;
  return clampRect({ ...rect, x, y });
}
