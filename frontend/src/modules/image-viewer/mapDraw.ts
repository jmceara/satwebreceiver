// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The drawing of the map layers over the viewer (task 246), pure and without React so it can be tested with a recording
 * context. The lines are in the pixels of the image the server projected them for; the picture is a layer the size of the
 * original, centred in the area, moved by `view.x`/`view.y` and scaled about its centre (`layerTransform`). The lines are
 * drawn on a canvas the size of the area under that same transform, so they follow zoom and pan, stay crisp at any zoom and
 * keep a width in screen pixels. Never part of the picture: it is a separate element that never takes the pointer.
 */
import type { GeoreferencedOverlay, MapLayer, MapLayerId } from '../../api/overlay';
import type { Size, View } from '../../components/viewTransform';

/** One line in the pixels of the original (a pixel is the square `[i, i + 1)`, so a pixel centre is `i + 0.5`). */
export interface PreparedLine {
  readonly coords: Float32Array;
  readonly minX: number;
  readonly minY: number;
  readonly maxX: number;
  readonly maxY: number;
}

export interface PreparedLayer {
  readonly id: MapLayerId;
  readonly lines: readonly PreparedLine[];
}

/**
 * The layers in the pixels of the original, with the bounding box of every line: done once per answer, so a frame only
 * compares boxes. `image` is the size of the original the view refers to and `overlay.widthPx` the size the lines were made
 * for; they differ for a reduced rendition, and the lines are scaled. The server gives a pixel centre as a whole number, the
 * view a pixel as a square from its corner, hence the half pixel.
 */
export function prepareLayers(
  layers: readonly MapLayer[],
  source: Pick<GeoreferencedOverlay, 'widthPx' | 'heightPx'>,
  image: Size,
): readonly PreparedLayer[] {
  const scaleX = image.width / source.widthPx;
  const scaleY = image.height / source.heightPx;
  return layers.map((layer) => ({
    id: layer.id,
    lines: layer.lines.map((line) => {
      const coords = new Float32Array(line.length);
      let minX = Infinity;
      let minY = Infinity;
      let maxX = -Infinity;
      let maxY = -Infinity;
      for (let index = 0; index < line.length; index += 2) {
        const x = ((line[index] ?? 0) + 0.5) * scaleX;
        const y = ((line[index + 1] ?? 0) + 0.5) * scaleY;
        coords[index] = x;
        coords[index + 1] = y;
        if (x < minX) minX = x;
        if (x > maxX) maxX = x;
        if (y < minY) minY = y;
        if (y > maxY) maxY = y;
      }
      return { coords, minX, minY, maxX, maxY };
    }),
  }));
}

/** Where a point of the original (in its pixels) falls in the area, in CSS pixels from the top left corner of the area. */
export function toScreen(view: View, area: Size, image: Size, x: number, y: number): { readonly x: number; readonly y: number } {
  return {
    x: area.width / 2 + view.x + (x - image.width / 2) * view.scale,
    y: area.height / 2 + view.y + (y - image.height / 2) * view.scale,
  };
}

/** Whether the box of a line meets the area (with a margin for the width of the stroke). */
export function meetsArea(line: PreparedLine, view: View, area: Size, image: Size, margin = 4): boolean {
  const first = toScreen(view, area, image, line.minX, line.minY);
  const last = toScreen(view, area, image, line.maxX, line.maxY);
  return last.x >= -margin && last.y >= -margin && first.x <= area.width + margin && first.y <= area.height + margin;
}

/** The lines of a layer that meet the area. */
export function visibleLines(layer: PreparedLayer, view: View, area: Size, image: Size): readonly PreparedLine[] {
  return layer.lines.filter((line) => meetsArea(line, view, area, image));
}

/** Stroke of a layer in screen pixels: the width at the usual zoom and at a high one, whether it is dashed. */
interface LayerStyle {
  readonly width: readonly [number, number];
  readonly dash: readonly number[];
}

/** From this zoom (screen pixels per original pixel) the lines are drawn a little wider. */
export const HIGH_ZOOM = 2;
/** The halo is this many pixels wider than the line, each side. */
export const HALO_PX = 1;
/** The halo is partly transparent, so the picture stays readable under it. */
export const HALO_ALPHA = 0.6;

const STYLES: Readonly<Record<MapLayerId, LayerStyle>> = {
  borders: { width: [1.5, 2], dash: [] },
  states: { width: [1, 1.5], dash: [] },
  grid: { width: [1, 1], dash: [4, 4] },
};

/** The width in screen pixels of a layer at a zoom: it does not grow with the zoom, it only steps up when it is high. */
export function lineWidth(layer: MapLayerId, scale: number): number {
  const [usual, high] = STYLES[layer].width;
  return scale >= HIGH_ZOOM ? high : usual;
}

/** The colours of the lines and of their halo, read from the tokens of the design system (`--map-*` in tokens.css). */
export interface MapPalette {
  readonly halo: string;
  readonly colours: Readonly<Record<MapLayerId, string>>;
}

const FALLBACK_PALETTE: MapPalette = { halo: '#0B0E14', colours: { borders: '#FFFFFF', states: '#FFD66B', grid: '#8FD3FF' } };

export function readPalette(element: Element): MapPalette {
  const style = getComputedStyle(element);
  const token = (name: string, fallback: string) => {
    const value = style.getPropertyValue(name).trim();
    return value === '' ? fallback : value;
  };
  return {
    halo: token('--map-halo', FALLBACK_PALETTE.halo),
    colours: {
      borders: token('--map-borders', FALLBACK_PALETTE.colours.borders),
      states: token('--map-states', FALLBACK_PALETTE.colours.states),
      grid: token('--map-grid', FALLBACK_PALETTE.colours.grid),
    },
  };
}

/** The part of a 2D context the drawing uses. */
export type MapContext = Pick<
  CanvasRenderingContext2D,
  'beginPath' | 'moveTo' | 'lineTo' | 'stroke' | 'setLineDash' | 'lineJoin' | 'lineCap' | 'lineWidth' | 'strokeStyle' | 'globalAlpha'
>;

/**
 * Draws the layers that meet the area, in order (a later layer over an earlier one); each layer is one path stroked twice,
 * the halo wider and partly transparent under the line, so the line reads on light and on dark pictures. Returns how many
 * lines were drawn. The context is expected in CSS pixels (the caller scales for the density of the screen).
 */
export function drawLayers(context: MapContext, layers: readonly PreparedLayer[], view: View, area: Size, image: Size, palette: MapPalette): number {
  let drawn = 0;
  const centreX = area.width / 2 + view.x - (image.width / 2) * view.scale;
  const centreY = area.height / 2 + view.y - (image.height / 2) * view.scale;
  context.lineJoin = 'round';
  context.lineCap = 'round';
  for (const layer of layers) {
    const lines = visibleLines(layer, view, area, image);
    if (lines.length === 0) continue;
    context.beginPath();
    for (const line of lines) {
      const { coords } = line;
      context.moveTo(centreX + (coords[0] ?? 0) * view.scale, centreY + (coords[1] ?? 0) * view.scale);
      for (let index = 2; index < coords.length; index += 2) {
        context.lineTo(centreX + (coords[index] ?? 0) * view.scale, centreY + (coords[index + 1] ?? 0) * view.scale);
      }
    }
    drawn += lines.length;
    context.setLineDash([...STYLES[layer.id].dash]);
    const width = lineWidth(layer.id, view.scale);
    context.globalAlpha = HALO_ALPHA;
    context.strokeStyle = palette.halo;
    context.lineWidth = width + 2 * HALO_PX;
    context.stroke();
    context.globalAlpha = 1;
    context.strokeStyle = palette.colours[layer.id];
    context.lineWidth = width;
    context.stroke();
  }
  context.setLineDash([]);
  return drawn;
}
