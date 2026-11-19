// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The view transform of the Image Viewer (task 091): pure functions, no element and no React, so one
 * controller can drive one image (this task) or two (the comparison of task 172).
 *
 * The scale is **screen pixels per original pixel**: 1 is "100 %", one image pixel on one CSS pixel,
 * whatever rendition is on screen. `x` and `y` are how far the centre of the image is from the centre
 * of the area, in CSS pixels. The scale is never below the fitted scale ("fit") and never above
 * `MAX_ZOOM`; the image is never moved entirely out of the area.
 */

/** Size of something, in pixels. */
export interface Size {
  readonly width: number;
  readonly height: number;
}

/** A point, in CSS pixels, relative to the centre of the area. */
export interface Point {
  readonly x: number;
  readonly y: number;
}

/** Where the image is: scale and offset of its centre from the centre of the area. */
export interface View {
  readonly scale: number;
  readonly x: number;
  readonly y: number;
}

/** The largest zoom: eight screen pixels for one original pixel (800 %). */
export const MAX_ZOOM = 8;
/** What one zoom-in or zoom-out step multiplies the scale by (buttons and keys). */
export const ZOOM_STEP = 1.25;
/** CSS pixels one arrow-key press moves the image. */
export const PAN_STEP = 64;

/** The scale at which the whole image fits the area; the image is not enlarged past its own pixels. */
export function fitScale(area: Size, image: Size): number {
  if (area.width <= 0 || area.height <= 0 || image.width <= 0 || image.height <= 0) return 1;
  return Math.min(1, area.width / image.width, area.height / image.height);
}

/** The largest scale for this image: `MAX_ZOOM`, never below the fitted scale. */
export function maxScale(area: Size, image: Size): number {
  return Math.max(MAX_ZOOM, fitScale(area, image));
}

/** The view that shows the whole image, centred. */
export function fitView(area: Size, image: Size): View {
  return { scale: fitScale(area, image), x: 0, y: 0 };
}

function limit(offset: number, imageSide: number, areaSide: number): number {
  const slack = (imageSide - areaSide) / 2;
  // An image that fits the area on this axis stays centred; a larger one cannot leave a gap.
  return slack <= 0 ? 0 : Math.min(slack, Math.max(-slack, offset));
}

/** The view with its scale inside the limits and the image kept in the area. */
export function clampView(view: View, area: Size, image: Size): View {
  const min = fitScale(area, image);
  const scale = Math.min(maxScale(area, image), Math.max(min, Number.isFinite(view.scale) ? view.scale : min));
  return {
    scale,
    x: limit(Number.isFinite(view.x) ? view.x : 0, image.width * scale, area.width),
    y: limit(Number.isFinite(view.y) ? view.y : 0, image.height * scale, area.height),
  };
}

/**
 * The view after the scale is multiplied by `factor` about `point`: the image point under `point`
 * stays under it (unless a limit stops the zoom or the pan).
 */
export function zoomAt(view: View, factor: number, point: Point, area: Size, image: Size): View {
  const requested = Math.min(maxScale(area, image), Math.max(fitScale(area, image), view.scale * factor));
  const ratio = requested / view.scale;
  return clampView(
    { scale: requested, x: point.x - (point.x - view.x) * ratio, y: point.y - (point.y - view.y) * ratio },
    area,
    image,
  );
}

/** The view moved by `dx` and `dy` CSS pixels, kept in the area. */
export function panBy(view: View, dx: number, dy: number, area: Size, image: Size): View {
  return clampView({ ...view, x: view.x + dx, y: view.y + dy }, area, image);
}

/** The view at 100 % (one original pixel for one CSS pixel), about the centre of the area. */
export function actualView(view: View, area: Size, image: Size): View {
  return zoomAt(view, 1 / view.scale, { x: 0, y: 0 }, area, image);
}

/** Whether `a` is the view that shows the whole image. */
export function isFit(view: View, area: Size, image: Size): boolean {
  return view.scale <= fitScale(area, image) + 1e-9;
}

/** The zoom as a whole percentage of the original pixels. */
export function percentOf(view: View): number {
  return Math.round(view.scale * 100);
}

/** Whether the next image can keep the view of the previous one: the same dimensions. */
export function sameDimensions(a: Size | null, b: Size | null): boolean {
  return a !== null && b !== null && a.width === b.width && a.height === b.height;
}

/**
 * The pixel of the original under `point` (CSS pixels from the centre of the area), `null` outside
 * the image. The layer is centred in the area, then moved by `view.x`, `view.y` and scaled about its
 * own centre ([`layerTransform`](#layerTransform)), so the inverse is exact (task 244).
 */
export function pixelAtPoint(view: View, point: Point, image: Size): { readonly x: number; readonly y: number } | null {
  if (!(view.scale > 0) || image.width <= 0 || image.height <= 0) return null;
  const x = Math.floor((point.x - view.x) / view.scale + image.width / 2);
  const y = Math.floor((point.y - view.y) / view.scale + image.height / 2);
  return x >= 0 && y >= 0 && x < image.width && y < image.height ? { x, y } : null;
}

/** The CSS `transform` of a layer centred in the area, drawn at the original size of the image. */
export function layerTransform(view: View): string {
  return `translate(${String(view.x)}px, ${String(view.y)}px) scale(${String(view.scale)})`;
}

/**
 * The scale factor of one wheel event: smooth for a trackpad, steady for a mouse wheel. `deltaMode`
 * is the one of the event (0 pixels, 1 lines, 2 pages).
 */
export function wheelFactor(deltaY: number, deltaMode: number): number {
  const pixels = deltaMode === 1 ? deltaY * 16 : deltaMode === 2 ? deltaY * 400 : deltaY;
  const bounded = Math.max(-240, Math.min(240, pixels));
  return Math.exp(-bounded * 0.0025);
}

// ---- the tiles ---------------------------------------------------------------------------------

/** The tile pyramid of an image: the numbers of the manifest the plan needs. */
export interface Pyramid {
  readonly width: number;
  readonly height: number;
  readonly tileSize: number;
  readonly levels: number;
}

/** One tile to draw: where it is in the pyramid and the rectangle it covers in the area, in CSS pixels. */
export interface TilePlacement {
  readonly z: number;
  readonly x: number;
  readonly y: number;
  readonly left: number;
  readonly top: number;
  readonly width: number;
  readonly height: number;
}

/**
 * The pyramid level to draw at `scale` screen pixels per original pixel on a screen of `density`
 * device pixels per CSS pixel: the smallest level that still has at least one of its pixels for
 * every device pixel, never past the last.
 */
export function levelFor(scale: number, density: number, levels: number): number {
  const wanted = Math.max(1e-6, scale * Math.max(1, density));
  const steps = wanted >= 1 ? 0 : Math.floor(-Math.log2(wanted) + 1e-9);
  return Math.max(0, levels - 1 - steps);
}

/** Whether `scale` shows more than a picture of `shownWidth` pixels has, for an original `originalWidth` wide. */
export function exceedsResolution(scale: number, density: number, shownWidth: number, originalWidth: number): boolean {
  if (originalWidth <= 0 || shownWidth <= 0) return false;
  return scale * Math.max(1, density) > shownWidth / originalWidth + 1e-9;
}

/**
 * The tiles of the level that matches `view`, limited to those that meet the area, with the
 * rectangle each covers. The rectangles are rounded outward to whole device pixels so neighbors
 * leave no seam.
 */
export function visibleTiles(view: View, area: Size, pyramid: Pyramid, density: number): TilePlacement[] {
  const z = levelFor(view.scale, density, pyramid.levels);
  const divisor = 2 ** (pyramid.levels - 1 - z);
  const levelWidth = Math.max(1, Math.ceil(pyramid.width / divisor));
  const levelHeight = Math.max(1, Math.ceil(pyramid.height / divisor));
  const columns = Math.ceil(levelWidth / pyramid.tileSize);
  const rows = Math.ceil(levelHeight / pyramid.tileSize);
  // Screen pixels per level pixel; the level pixel at (u, v) is at the image point (u, v) * divisor.
  const k = view.scale * divisor;
  const originX = area.width / 2 + view.x - (pyramid.width * view.scale) / 2;
  const originY = area.height / 2 + view.y - (pyramid.height * view.scale) / 2;
  const first = (origin: number, tiles: number) => Math.max(0, Math.min(tiles - 1, Math.floor((0 - origin) / k / pyramid.tileSize)));
  const last = (origin: number, extent: number, tiles: number) =>
    Math.max(0, Math.min(tiles - 1, Math.floor((extent - origin) / k / pyramid.tileSize)));
  const x0 = first(originX, columns);
  const x1 = last(originX, area.width, columns);
  const y0 = first(originY, rows);
  const y1 = last(originY, area.height, rows);
  const d = Math.max(1, density);
  const snapDown = (value: number) => Math.floor(value * d) / d;
  const snapUp = (value: number) => Math.ceil(value * d) / d;
  const tiles: TilePlacement[] = [];
  for (let y = y0; y <= y1; y += 1) {
    for (let x = x0; x <= x1; x += 1) {
      const left = originX + x * pyramid.tileSize * k;
      const top = originY + y * pyramid.tileSize * k;
      const right = originX + Math.min(levelWidth, (x + 1) * pyramid.tileSize) * k;
      const bottom = originY + Math.min(levelHeight, (y + 1) * pyramid.tileSize) * k;
      if (right <= 0 || bottom <= 0 || left >= area.width || top >= area.height) continue;
      tiles.push({
        z,
        x,
        y,
        left: snapDown(left),
        top: snapDown(top),
        width: snapUp(right) - snapDown(left),
        height: snapUp(bottom) - snapDown(top),
      });
    }
  }
  return tiles;
}

/** A bounded in-memory cache: at most `capacity` entries, the least recently used dropped first. */
export class LruCache<V> {
  private readonly entries = new Map<string, V>();

  constructor(readonly capacity: number) {}

  get size(): number {
    return this.entries.size;
  }

  has(key: string): boolean {
    return this.entries.has(key);
  }

  /** The value, marked as the most recently used. */
  get(key: string): V | undefined {
    const value = this.entries.get(key);
    if (value !== undefined) {
      this.entries.delete(key);
      this.entries.set(key, value);
    }
    return value;
  }

  set(key: string, value: V): void {
    this.entries.delete(key);
    this.entries.set(key, value);
    while (this.entries.size > this.capacity) {
      const oldest = this.entries.keys().next();
      if (oldest.done === true) break;
      this.entries.delete(oldest.value);
    }
  }

  delete(key: string): void {
    this.entries.delete(key);
  }

  clear(): void {
    this.entries.clear();
  }
}
