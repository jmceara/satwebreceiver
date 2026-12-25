// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, type ReactNode } from 'react';

import { viewWindow, type PlotView } from './plotView';
import { plotColorsOf, type CustomColors, type PaletteName } from './spectrumPalette';
import { MARGINS, frequencyWindow, plotArea, type FrequencyWindow } from './spectrumPlot';
import {
  colorTable,
  drawWaterfallAxes,
  paintWaterfall,
  scrollWaterfall,
  type ColorMapName,
  type LevelRange,
  type WaterfallAxesOptions,
  type WaterfallHistory,
} from './waterfallPlot';

interface WaterfallCanvasProps {
  readonly history: WaterfallHistory;
  readonly colorMap: ColorMapName | 'station';
  readonly range: LevelRange;
  /** Image lines per row. */
  readonly lineHeight: number;
  /** The frequency view shared with the spectrum (zoom and pan). */
  readonly view: PlotView;
  /** The colors of the margins and the scales: the scheme of the spectrum. */
  readonly palette: PaletteName;
  readonly customColors: CustomColors;
  /** The window to show before any row arrives: the center and span the device reports. */
  readonly fallbackWindow: FrequencyWindow | null;
  /** Accessible description of the plot (translated). */
  readonly label: string;
  readonly frequencyUnit: string;
  readonly formatNumber: (value: number, digits: number) => string;
  readonly formatClock: (micros: number) => string;
  /** Layer drawn over the plot area (the markers). */
  readonly children?: ReactNode;
}

/**
 * The waterfall: a canvas with the image (the rows of the history, newest at the top) under a
 * canvas with the scales. A loop on `requestAnimationFrame` looks at the history: when only new
 * rows came it scrolls the image down and paints them at the top; when the view, the colors, the
 * range or the size changed it repaints the image from the history. The lines not yet received
 * keep the first color of the map, so the image is whole from the first frame. The plot area has
 * the margins of the spectrum, so the frequency scales line up.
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

    let themeChanged = true;
    let colorsKey = '';
    let colors = plotColorsOf(inputs.current.palette, inputs.current.customColors, axes);
    let handle = 0;
    let table = colorTable(inputs.current.colorMap);
    let tableName = inputs.current.colorMap;
    let buffer: ImageData | null = null;
    let pixels: Uint32Array | null = null;
    const drawn = {
      version: -1,
      pushed: -1,
      history: undefined as unknown,
      width: 0,
      height: 0,
      ratio: 0,
      colorMap: '',
      minDb: Number.NaN,
      maxDb: Number.NaN,
      lineHeight: 0,
      startHz: Number.NaN,
      endHz: Number.NaN,
      unit: '',
      format: undefined as unknown,
      clock: undefined as unknown,
    };

    const invalidateColors = () => {
      themeChanged = true;
    };
    const themeObserver = new MutationObserver(invalidateColors);
    themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'class'] });
    const colorScheme = window.matchMedia('(prefers-color-scheme: dark)');
    colorScheme.addEventListener('change', invalidateColors);

    const tick = () => {
      handle = requestAnimationFrame(tick);
      const current = inputs.current;
      const { history } = current;
      const key = `${current.palette}|${JSON.stringify(current.customColors)}`;
      const colorsStale = themeChanged || key !== colorsKey;
      if (colorsStale) {
        colors = plotColorsOf(current.palette, current.customColors, axes);
        colorsKey = key;
        themeChanged = false;
      }
      const newest = history.at(0);
      const full = newest === undefined ? current.fallbackWindow : frequencyWindow(newest.centerHz, newest.spanHz);
      const view = viewWindow(full, current.view);
      const startHz = view?.startHz ?? Number.NaN;
      const endHz = view?.endHz ?? Number.NaN;
      const ratio = window.devicePixelRatio || 1;
      const width = Math.floor(axes.clientWidth);
      const height = Math.floor(axes.clientHeight);

      const viewStale =
        colorsStale ||
        history !== drawn.history ||
        width !== drawn.width ||
        height !== drawn.height ||
        ratio !== drawn.ratio ||
        current.colorMap !== drawn.colorMap ||
        current.range.minDb !== drawn.minDb ||
        current.range.maxDb !== drawn.maxDb ||
        current.lineHeight !== drawn.lineHeight ||
        current.frequencyUnit !== drawn.unit ||
        current.formatNumber !== drawn.format ||
        current.formatClock !== drawn.clock;
      // A new row of the same window scrolls; a new window (a retune, a zoom, a drag) repaints.
      const windowChanged = !Object.is(startHz, drawn.startHz) || !Object.is(endHz, drawn.endHz);
      const added = history.pushed - drawn.pushed;
      const onlyNewRows = added > 0 && history.version - drawn.version === added;
      if ((!viewStale && !windowChanged && history.version === drawn.version) || width < 1 || height < 1) return;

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
      let repaint = viewStale || windowChanged || !onlyNewRows;
      if (image.width !== areaWidth || image.height !== areaHeight || buffer === null) {
        image.width = areaWidth;
        image.height = areaHeight;
        buffer = imageContext.createImageData(areaWidth, areaHeight);
        pixels = new Uint32Array(buffer.data.buffer);
        repaint = true;
      }
      if (tableName !== current.colorMap) {
        table = colorTable(current.colorMap);
        tableName = current.colorMap;
      }
      if (pixels !== null) {
        if (view === null) {
          pixels.fill(table[0] ?? 0);
        } else if (repaint) {
          paintWaterfall(pixels, areaWidth, areaHeight, history, current.lineHeight, view, current.range, table);
        } else {
          scrollWaterfall(pixels, areaWidth, areaHeight, history, added, current.lineHeight, view, current.range, table);
        }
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
      drawWaterfallAxes(axesContext, view, history, current.lineHeight, options, area);

      drawn.version = history.version;
      drawn.pushed = history.pushed;
      drawn.history = history;
      drawn.width = width;
      drawn.height = height;
      drawn.ratio = ratio;
      drawn.colorMap = current.colorMap;
      drawn.minDb = current.range.minDb;
      drawn.maxDb = current.range.maxDb;
      drawn.lineHeight = current.lineHeight;
      drawn.startHz = startHz;
      drawn.endHz = endHz;
      drawn.unit = current.frequencyUnit;
      drawn.format = current.formatNumber;
      drawn.clock = current.formatClock;
    };
    handle = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(handle);
      themeObserver.disconnect();
      colorScheme.removeEventListener('change', invalidateColors);
    };
  }, []);

  return (
    <div className="spectrum-plot waterfall-plot">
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
      <canvas ref={axesRef} className="spectrum-canvas waterfall-axes" role="img" aria-label={props.label} />
      {props.children}
    </div>
  );
}
