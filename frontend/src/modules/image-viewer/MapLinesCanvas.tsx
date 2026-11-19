// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef } from 'react';

import type { Size, View } from '../../components/viewTransform';
import { drawLayers, readPalette, type MapPalette, type PreparedLayer } from './mapDraw';

export interface MapLinesCanvasProps {
  readonly layers: readonly PreparedLayer[];
  readonly view: View;
  /** The area of the viewer, in CSS pixels. */
  readonly area: Size;
  /** The size of the original the view and the lines refer to. */
  readonly image: Size;
}

/**
 * The map layers over the picture and its tiles: a canvas the size of the area, redrawn once per display frame when the
 * view, the area or the layers change. It never takes the pointer (`pointer-events: none`), so panning, zooming and the
 * readout under the pointer work through it, and it is decoration: the state of the layers is said in text by the card.
 */
export function MapLinesCanvas({ layers, view, area, image }: MapLinesCanvasProps) {
  const canvas = useRef<HTMLCanvasElement | null>(null);
  const latest = useRef({ layers, view, area, image });
  const palette = useRef<MapPalette | null>(null);
  const frame = useRef<number | null>(null);
  const draw = useRef<() => void>(() => undefined);

  useEffect(() => {
    const element = canvas.current;
    if (element === null) return undefined;
    draw.current = () => {
      frame.current = null;
      const { layers: shown, view: at, area: size, image: original } = latest.current;
      const density = window.devicePixelRatio > 0 ? window.devicePixelRatio : 1;
      const width = Math.max(1, Math.round(size.width * density));
      const height = Math.max(1, Math.round(size.height * density));
      if (element.width !== width) element.width = width;
      if (element.height !== height) element.height = height;
      const context = element.getContext('2d');
      if (context === null) return;
      palette.current ??= readPalette(element);
      context.setTransform(density, 0, 0, density, 0, 0);
      context.clearRect(0, 0, size.width, size.height);
      drawLayers(context, shown, at, size, original, palette.current);
    };
    const schedule = () => {
      if (frame.current === null)
        frame.current = window.requestAnimationFrame(() => {
          draw.current();
        });
    };
    schedule();
    // A change of theme changes the tokens: they are read again at the next frame.
    const invalidate = () => {
      palette.current = null;
      schedule();
    };
    const themes = new MutationObserver(invalidate);
    themes.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'class'] });
    const scheme = typeof window.matchMedia === 'function' ? window.matchMedia('(prefers-color-scheme: dark)') : null;
    scheme?.addEventListener('change', invalidate);
    return () => {
      themes.disconnect();
      scheme?.removeEventListener('change', invalidate);
      if (frame.current !== null) window.cancelAnimationFrame(frame.current);
      frame.current = null;
    };
  }, []);

  // Every change is drawn at the next frame; several changes within a frame cost one drawing.
  useEffect(() => {
    latest.current = { layers, view, area, image };
    if (frame.current === null && canvas.current !== null) {
      frame.current = window.requestAnimationFrame(() => {
        draw.current();
      });
    }
  }, [layers, view, area, image]);

  return <canvas ref={canvas} className="viewer-map" aria-hidden="true" data-testid="viewer-map" />;
}
