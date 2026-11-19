// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import type { MapLayer } from '../../api/overlay';
import { layerTransform, pixelAtPoint } from '../../components/viewTransform';
import { color, contrast } from '../../test/tokens';
import {
  drawLayers,
  HALO_ALPHA,
  lineWidth,
  meetsArea,
  prepareLayers,
  readPalette,
  toScreen,
  visibleLines,
  type MapContext,
  type MapPalette,
} from './mapDraw';

const IMAGE = { width: 1000, height: 800 };
const AREA = { width: 400, height: 300 };
const FIT = { scale: 1, x: 0, y: 0 };

const PALETTE: MapPalette = { halo: 'halo', colours: { borders: 'white', states: 'yellow', grid: 'cyan' } };

/** A context that records what is drawn: the path, the strokes with the style they had, and the dash. */
function recorder() {
  const path: string[] = [];
  const strokes: { style: string; width: number; alpha: number; dash: number[]; moves: number; lines: number }[] = [];
  let dash: number[] = [];
  const context = {
    lineJoin: 'miter',
    lineCap: 'butt',
    lineWidth: 1,
    strokeStyle: '',
    globalAlpha: 1,
    beginPath: () => {
      path.length = 0;
    },
    moveTo: (x: number, y: number) => {
      path.push(`M${String(x)},${String(y)}`);
    },
    lineTo: (x: number, y: number) => {
      path.push(`L${String(x)},${String(y)}`);
    },
    setLineDash: (next: number[]) => {
      dash = next;
    },
    stroke: () => {
      strokes.push({
        style: context.strokeStyle as string,
        width: context.lineWidth,
        alpha: context.globalAlpha,
        dash,
        moves: path.filter((step) => step.startsWith('M')).length,
        lines: path.filter((step) => step.startsWith('L')).length,
      });
    },
  } as unknown as MapContext & { path: string[] };
  return { context, path, strokes };
}

/** Three borders lines (one far to the top left, one in the middle, one far to the right), a states line and a grid line. */
const LAYERS: readonly MapLayer[] = [
  {
    id: 'borders',
    lines: [
      [10, 10, 20, 20, 30, 10],
      [495, 395, 500, 400, 505, 405],
      [950, 700, 960, 710],
    ],
  },
  { id: 'states', lines: [[500, 100, 500, 300]] },
  { id: 'grid', lines: [[0, 400, 999, 400]] },
];

const prepared = (source = { widthPx: 1000, heightPx: 800 }) => prepareLayers(LAYERS, source, IMAGE);

describe('the lines in the pixels of the original', () => {
  it('are moved half a pixel: the server gives a pixel centre as a whole number, the view a pixel from its corner', () => {
    const [borders] = prepared();
    const line = borders?.lines[1];
    expect([...(line?.coords ?? [])]).toEqual([495.5, 395.5, 500.5, 400.5, 505.5, 405.5]);
    expect(line).toMatchObject({ minX: 495.5, minY: 395.5, maxX: 505.5, maxY: 405.5 });
  });

  it('are scaled when they were made for a reduced rendition of the original', () => {
    // The lines refer to 500 x 400 pixels; the original is 1000 x 800: every coordinate doubles.
    const [borders] = prepared({ widthPx: 500, heightPx: 400 });
    expect([...(borders?.lines[0]?.coords ?? [])]).toEqual([21, 21, 41, 41, 61, 21]);
    expect(borders?.lines[0]).toMatchObject({ minX: 21, maxX: 61, minY: 21, maxY: 41 });
  });

  it('keep the order and the identifier of the layers', () => {
    expect(prepared().map((layer) => layer.id)).toEqual(['borders', 'states', 'grid']);
  });
});

describe('the transform of the lines', () => {
  it('puts the centre of the image at the centre of the area, and is the exact inverse of the pointer', () => {
    expect(toScreen(FIT, AREA, IMAGE, 500, 400)).toEqual({ x: 200, y: 150 });
    const view = { scale: 2.5, x: 33, y: -17 };
    for (const [x, y] of [
      [0, 0],
      [123, 456],
      [999, 799],
    ] as const) {
      const at = toScreen(view, AREA, IMAGE, x + 0.5, y + 0.5);
      // The same inverse the readout under the pointer uses (relative to the centre of the area).
      expect(pixelAtPoint(view, { x: at.x - AREA.width / 2, y: at.y - AREA.height / 2 }, IMAGE)).toEqual({ x, y });
    }
  });

  it('follows the zoom and the pan of the picture: the same point of the layer of the picture', () => {
    // The layer of the picture is centred in the area, then `translate(x, y) scale(s)` about its own centre.
    expect(layerTransform({ scale: 2, x: 10, y: -20 })).toBe('translate(10px, -20px) scale(2)');
    expect(toScreen({ scale: 2, x: 10, y: -20 }, AREA, IMAGE, 500, 400)).toEqual({ x: 210, y: 130 });
    expect(toScreen({ scale: 2, x: 10, y: -20 }, AREA, IMAGE, 510, 400)).toEqual({ x: 230, y: 130 });
    expect(toScreen({ scale: 0.25, x: 0, y: 0 }, AREA, IMAGE, 0, 0)).toEqual({ x: 75, y: 50 });
  });
});

describe('what meets the area', () => {
  it('skips the lines whose box is outside it, at the fitted view', () => {
    // Area 400 x 300 over a 1000 x 800 picture at 1:1: the visible pixels are x 300..700 and y 250..550.
    const [borders] = prepared();
    const lines = visibleLines(borders ?? { id: 'borders', lines: [] }, FIT, AREA, IMAGE);
    expect(lines).toHaveLength(1);
    expect(lines[0]?.minX).toBe(495.5);
  });

  it('sees what was outside once the view is panned or zoomed to it', () => {
    const [borders] = prepared();
    const layer = borders ?? { id: 'borders' as const, lines: [] };
    // Panned to the top left corner of the picture.
    expect(visibleLines(layer, { scale: 1, x: 300, y: 250 }, AREA, IMAGE).map((line) => line.minX)).toEqual([10.5]);
    // Zoomed out far enough to hold all the picture.
    expect(visibleLines(layer, { scale: 0.3, x: 0, y: 0 }, AREA, IMAGE)).toHaveLength(3);
  });

  it('keeps a line that touches the edge by the width of its stroke', () => {
    const line = { coords: new Float32Array([0, 0, 1, 1]), minX: 500, minY: 400, maxX: 501, maxY: 401 };
    // At 1:1 the point (500, 400) is the centre of the area (200, 150): move the view so it is just off the left edge.
    expect(meetsArea(line, { scale: 1, x: -(200 + 3), y: 0 }, AREA, IMAGE)).toBe(true);
    expect(meetsArea(line, { scale: 1, x: -(200 + 10), y: 0 }, AREA, IMAGE)).toBe(false);
  });
});

describe('the width of a line', () => {
  it('does not grow with the zoom: it is the same from far out to near, and steps up once at a high zoom', () => {
    for (const scale of [0.05, 0.2, 0.5, 1, 1.9]) expect(lineWidth('borders', scale)).toBe(1.5);
    for (const scale of [2, 4, 8]) expect(lineWidth('borders', scale)).toBe(2);
    expect(lineWidth('states', 0.1)).toBe(1);
    expect(lineWidth('states', 8)).toBe(1.5);
    expect(lineWidth('grid', 0.1)).toBe(1);
    expect(lineWidth('grid', 8)).toBe(1);
  });
});

describe('the drawing', () => {
  it('draws the lines that meet the area and counts them', () => {
    const { context, strokes } = recorder();
    // At 1:1 only the middle line of the borders and the states line and the grid line are in the area.
    expect(drawLayers(context, prepared(), FIT, AREA, IMAGE, PALETTE)).toBe(3);
    // Every layer drawn is stroked twice: its halo, then the line.
    expect(strokes).toHaveLength(6);
  });

  it('draws nothing, and strokes nothing, when no line meets the area', () => {
    const { context, strokes } = recorder();
    const far = { scale: 1, x: 5000, y: 5000 };
    expect(drawLayers(context, prepared(), far, AREA, IMAGE, PALETTE)).toBe(0);
    expect(strokes).toHaveLength(0);
  });

  it('draws every line when the whole picture is in the area', () => {
    const { context } = recorder();
    expect(drawLayers(context, prepared(), { scale: 0.3, x: 0, y: 0 }, AREA, IMAGE, PALETTE)).toBe(5);
    expect(drawLayers(context, [], FIT, AREA, IMAGE, PALETTE)).toBe(0);
  });

  it('strokes a wider, partly transparent halo under the line of the palette, with the line at the same width in every zoom', () => {
    for (const scale of [0.3, 1]) {
      const { context, strokes } = recorder();
      drawLayers(context, prepared().slice(0, 1), { scale, x: 0, y: 0 }, AREA, IMAGE, PALETTE);
      expect(strokes).toEqual([
        expect.objectContaining({ style: 'halo', width: 1.5 + 2, alpha: HALO_ALPHA }),
        expect.objectContaining({ style: 'white', width: 1.5, alpha: 1 }),
      ]);
    }
    const high = recorder();
    drawLayers(high.context, prepared().slice(0, 1), { scale: 4, x: 0, y: 0 }, AREA, IMAGE, PALETTE);
    expect(high.strokes.map((stroke) => stroke.width)).toEqual([4, 2]);
  });

  it('draws the layers in order, each with its colour, and dashes only the graticule', () => {
    const { context, strokes } = recorder();
    drawLayers(context, prepared(), FIT, AREA, IMAGE, PALETTE);
    expect(strokes.filter((stroke) => stroke.alpha === 1).map((stroke) => [stroke.style, stroke.dash.length > 0])).toEqual([
      ['white', false],
      ['yellow', false],
      ['cyan', true],
    ]);
  });

  it('writes the points of the path in the area: the origin and the scale of the picture', () => {
    const { context, path } = recorder();
    const layer = prepareLayers([{ id: 'borders', lines: [[500, 400, 510, 410]] }], { widthPx: 1000, heightPx: 800 }, IMAGE);
    drawLayers(context, layer, { scale: 2, x: 10, y: -20 }, AREA, IMAGE, PALETTE);
    // The pixel (500, 400) has its centre at (500.5, 400.5): half a screen pixel over 2 from the centre of the area, then moved.
    expect(path).toEqual(['M211,131', 'L231,151']);
  });

  it('puts the lines of a reduced rendition where the same lines of the original fall', () => {
    const original = recorder();
    const reduced = recorder();
    const view = { scale: 1.5, x: 12, y: 8 };
    // 5 pixels of a rendition at half the size are 10 of the original; the half pixel scales too.
    drawLayers(
      original.context,
      prepareLayers([{ id: 'borders', lines: [[100, 100, 200, 120]] }], { widthPx: 1000, heightPx: 800 }, IMAGE),
      view,
      AREA,
      IMAGE,
      PALETTE,
    );
    drawLayers(
      reduced.context,
      prepareLayers([{ id: 'borders', lines: [[50, 50, 100, 60]] }], { widthPx: 500, heightPx: 400 }, IMAGE),
      view,
      AREA,
      IMAGE,
      PALETTE,
    );
    const [first, last] = original.path;
    const [firstReduced, lastReduced] = reduced.path;
    // 50 on the rendition is 100.5 - 0.5 apart from the original's 100.5: within one original pixel of the same place.
    const at = (step: string | undefined) => (step ?? '').slice(1).split(',').map(Number);
    expect(Math.abs((at(first)[0] ?? 0) - (at(firstReduced)[0] ?? 0))).toBeLessThanOrEqual(1.5);
    expect(Math.abs((at(last)[1] ?? 0) - (at(lastReduced)[1] ?? 0))).toBeLessThanOrEqual(1.5);
  });

  it('does not leave a dash set for what is drawn next', () => {
    const { context } = recorder();
    const setLineDash = vi.spyOn(context, 'setLineDash');
    drawLayers(context, prepared(), FIT, AREA, IMAGE, PALETTE);
    expect(setLineDash).toHaveBeenLastCalledWith([]);
  });
});

describe('the colours of the lines', () => {
  it('are read from the tokens of the design system, with the documented values as a fallback', () => {
    const element = document.createElement('div');
    document.body.append(element);
    expect(readPalette(element)).toEqual({ halo: '#0B0E14', colours: { borders: '#FFFFFF', states: '#FFD66B', grid: '#8FD3FF' } });
    element.style.setProperty('--map-borders', '#123456');
    element.style.setProperty('--map-halo', '#654321');
    const read = readPalette(element);
    expect(read.colours.borders).toBe('#123456');
    expect(read.halo).toBe('#654321');
    element.remove();
  });

  it.each(['light', 'dark'] as const)(
    'stand out from their halo by at least 7:1 in the %s theme, so they read on a light and on a dark picture',
    (theme) => {
      const halo = color(theme, '--map-halo');
      for (const token of ['--map-borders', '--map-states', '--map-grid']) {
        expect(contrast(color(theme, token), halo), token).toBeGreaterThanOrEqual(7);
      }
    },
  );
});
