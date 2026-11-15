// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef } from 'react';

import { readPlotColors } from './SpectrumCanvas';
import { MARGINS, frequencyWindow, plotArea, type FrequencyWindow } from './spectrumPlot';
import {
  colorTable,
  drawWaterfallAxes,
  paintRows,
  visibleRows,
  zoomWindow,
  type ColorMapName,
  type FrequencyZoom,
  type LevelRange,
  type WaterfallAxesOptions,
  type WaterfallHistory,
} from './waterfallPlot';

interface WaterfallCanvasProps {
  readonly history: WaterfallHistory;
  readonly colorMap: ColorMapName;
  readonly range: LevelRange;
  readonly zoom: FrequencyZoom;
  /** Rows shown (`0` is all of the history). */
  readonly timeRows: number;
  /** The window to show before any row arrives: the center and span the device reports. */
  readonly fallbackWindow: FrequencyWindow | null;
  /** Accessible description of the plot (translated). */
  readonly label: string;
  readonly frequencyUnit: string;
  readonly formatNumber: (value: number, digits: number) => string;
  readonly formatClock: (micros: number) => string;
}

/**
 * The waterfall: a canvas with the image (the rows of the history, newest at the top) under a
 * canvas with the scales. A loop on `requestAnimationFrame` repaints only when the history, the
 * view, the size or the theme changed, so a paused waterfall costs nothing and rows arriving
 * faster than the display are drawn together. The plot area has the margins of the spectrum, so
 * the frequency scales line up.
 */
export function WaterfallCanvas(props: WaterfallCanvasProps) {
  const axesRef = useRef<HTMLCanvasElement | null>(null);
  const imageRef = useRef<HTMLCanvasElement | null>(null);
  const inputs = useRef(props);
  useEffect(() => {
    inputs.current = props;
  });

  useEffect(() => {
    const axes = axesRef.current;
    const image = imageRef.current;
    if (axes === null || image === null) return;
    const axesContext = axes.getContext('2d');
    const imageContext = image.getContext('2d');
    if (axesContext === null || imageContext === null) return;

    let colors = readPlotColors(axes);
    let colorsChanged = true;
    let handle = 0;
    let table = colorTable(inputs.current.colorMap);
    let tableName = inputs.current.colorMap;
    let buffer: ImageData | null = null;
    let pixels: Uint32Array | null = null;
    const drawn = {
      version: -1,
      history: undefined as unknown,
      width: 0,
      height: 0,
      ratio: 0,
      colorMap: '',
      minDb: Number.NaN,
      maxDb: Number.NaN,
      factor: 0,
      position: Number.NaN,
      timeRows: -1,
      startHz: Number.NaN,
      endHz: Number.NaN,
      unit: '',
      format: undefined as unknown,
      clock: undefined as unknown,
    };

    const invalidateColors = () => {
      colors = readPlotColors(axes);
      colorsChanged = true;
    };
    const themeObserver = new MutationObserver(invalidateColors);
    themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'class'] });
    const colorScheme = window.matchMedia('(prefers-color-scheme: dark)');
    colorScheme.addEventListener('change', invalidateColors);

    const tick = () => {
      handle = requestAnimationFrame(tick);
      const current = inputs.current;
      const { history } = current;
      const newest = history.at(0);
      const full = newest === undefined ? current.fallbackWindow : frequencyWindow(newest.centerHz, newest.spanHz);
      const view = full === null ? null : zoomWindow(full, current.zoom);
      const startHz = view?.startHz ?? Number.NaN;
      const endHz = view?.endHz ?? Number.NaN;
      const ratio = window.devicePixelRatio || 1;
      const width = Math.floor(axes.clientWidth);
      const height = Math.floor(axes.clientHeight);

      const stale =
        colorsChanged ||
        history !== drawn.history ||
        history.version !== drawn.version ||
        width !== drawn.width ||
        height !== drawn.height ||
        ratio !== drawn.ratio ||
        current.colorMap !== drawn.colorMap ||
        current.range.minDb !== drawn.minDb ||
        current.range.maxDb !== drawn.maxDb ||
        current.zoom.factor !== drawn.factor ||
        current.zoom.position !== drawn.position ||
        current.timeRows !== drawn.timeRows ||
        !Object.is(startHz, drawn.startHz) ||
        !Object.is(endHz, drawn.endHz) ||
        current.frequencyUnit !== drawn.unit ||
        current.formatNumber !== drawn.format ||
        current.formatClock !== drawn.clock;
      if (!stale || width < 1 || height < 1) return;

      // The scales canvas at the device pixel ratio.
      const pixelWidth = Math.round(width * ratio);
      const pixelHeight = Math.round(height * ratio);
      if (axes.width !== pixelWidth || axes.height !== pixelHeight) {
        axes.width = pixelWidth;
        axes.height = pixelHeight;
      }
      axesContext.setTransform(ratio, 0, 0, ratio, 0, 0);

      const area = plotArea(width, height);
      const areaWidth = Math.floor(area.width);
      const areaHeight = Math.floor(area.height);
      if (image.width !== areaWidth || image.height !== areaHeight || buffer === null) {
        image.width = areaWidth;
        image.height = areaHeight;
        buffer = imageContext.createImageData(areaWidth, areaHeight);
        pixels = new Uint32Array(buffer.data.buffer);
      }
      if (tableName !== current.colorMap) {
        table = colorTable(current.colorMap);
        tableName = current.colorMap;
      }
      const shown = visibleRows(history.length, current.timeRows);
      if (view !== null && pixels !== null) {
        paintRows(pixels, areaWidth, areaHeight, history, shown, view, current.range, table);
        imageContext.putImageData(buffer, 0, 0);
      }
      const options: WaterfallAxesOptions = {
        width,
        height,
        colors,
        formatNumber: current.formatNumber,
        formatClock: current.formatClock,
        unitFrequency: current.frequencyUnit,
      };
      drawWaterfallAxes(axesContext, view, history, shown, options, area);

      drawn.version = history.version;
      drawn.history = history;
      drawn.width = width;
      drawn.height = height;
      drawn.ratio = ratio;
      drawn.colorMap = current.colorMap;
      drawn.minDb = current.range.minDb;
      drawn.maxDb = current.range.maxDb;
      drawn.factor = current.zoom.factor;
      drawn.position = current.zoom.position;
      drawn.timeRows = current.timeRows;
      drawn.startHz = startHz;
      drawn.endHz = endHz;
      drawn.unit = current.frequencyUnit;
      drawn.format = current.formatNumber;
      drawn.clock = current.formatClock;
      colorsChanged = false;
    };
    handle = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(handle);
      themeObserver.disconnect();
      colorScheme.removeEventListener('change', invalidateColors);
    };
  }, []);

  return (
    <div className="spectrum-plot waterfall-plot" role="img" aria-label={props.label}>
      <canvas
        ref={imageRef}
        className="waterfall-image"
        style={{
          left: MARGINS.left,
          top: MARGINS.top,
          width: `calc(100% - ${String(MARGINS.left + MARGINS.right)}px)`,
          height: `calc(100% - ${String(MARGINS.top + MARGINS.bottom)}px)`,
        }}
      />
      <canvas ref={axesRef} className="spectrum-canvas waterfall-axes" />
    </div>
  );
}
