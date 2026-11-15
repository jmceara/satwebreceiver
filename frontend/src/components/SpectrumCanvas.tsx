// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, type RefObject } from 'react';

import type { SpectrumFrame } from '../api/spectrumFrame';
import {
  drawAxes,
  drawPeakTrace,
  drawTrace,
  frequencyWindow,
  type DrawOptions,
  type FrequencyWindow,
  type PeakTrace,
  type PlotColors,
  type PowerScale,
} from './spectrumPlot';

interface SpectrumCanvasProps {
  /** The latest frame; read at each animation frame, so only the newest is ever drawn. */
  readonly frameRef: RefObject<SpectrumFrame | null>;
  readonly scale: PowerScale;
  /** The held-peak trace to draw over the live one, or none; redrawn when its `version` changes. */
  readonly peak?: PeakTrace | null;
  /** The window to show before any frame arrives: the center and span the device reports. */
  readonly fallbackWindow: FrequencyWindow | null;
  /** Accessible description of the plot (translated). */
  readonly label: string;
  /** Axis unit names (translated). */
  readonly frequencyUnit: string;
  readonly powerUnit: string;
  /** Formats a number with a fixed count of decimals in the interface language; keep it stable between renders. */
  readonly formatNumber: (value: number, digits: number) => string;
}

/** Colors of the plot, read from the `--spectrum-*` tokens of the active theme. */
export function readPlotColors(element: Element): PlotColors {
  const style = getComputedStyle(element);
  const read = (name: string, fallback: string) => style.getPropertyValue(name).trim() || fallback;
  return {
    trace: read('--spectrum-trace', 'currentColor'),
    fill: read('--spectrum-fill', 'rgba(128,128,128,.2)'),
    grid: read('--spectrum-grid', 'rgba(128,128,128,.3)'),
    axis: read('--spectrum-axis', 'currentColor'),
    label: read('--spectrum-label', 'currentColor'),
    background: read('--spectrum-background', 'transparent'),
    marker: read('--spectrum-marker', 'currentColor'),
    peak: read('--spectrum-peak', 'currentColor'),
  };
}

/** Sizes a canvas to its CSS size at the device pixel ratio; returns the CSS size. */
function fit(canvas: HTMLCanvasElement, context: CanvasRenderingContext2D): { width: number; height: number } {
  const ratio = window.devicePixelRatio || 1;
  const width = Math.max(1, Math.floor(canvas.clientWidth));
  const height = Math.max(1, Math.floor(canvas.clientHeight));
  if (canvas.width !== Math.round(width * ratio) || canvas.height !== Math.round(height * ratio)) {
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(height * ratio);
  }
  context.setTransform(ratio, 0, 0, ratio, 0, 0);
  return { width, height };
}

/**
 * The plot: two stacked canvases, the axes (drawn only when the size, the scale, the frequency
 * window or the theme change) and the trace. Drawing is decoupled from the arrival of frames: a
 * loop on `requestAnimationFrame` draws the frame in `frameRef` when it is not the one already
 * drawn, so frames arriving faster than the display are skipped and only the newest is drawn. The
 * loop ends with the component; a hidden page gets no animation frames at all.
 */
export function SpectrumCanvas({
  frameRef,
  scale,
  peak = null,
  fallbackWindow,
  label,
  frequencyUnit,
  powerUnit,
  formatNumber,
}: SpectrumCanvasProps) {
  const axesRef = useRef<HTMLCanvasElement | null>(null);
  const traceRef = useRef<HTMLCanvasElement | null>(null);
  // What the loop reads: the latest props, so the loop is created once per component.
  const inputs = useRef({ scale, peak, fallbackWindow, formatNumber, unitFrequency: frequencyUnit, unitPower: powerUnit });
  useEffect(() => {
    inputs.current = { scale, peak, fallbackWindow, formatNumber, unitFrequency: frequencyUnit, unitPower: powerUnit };
  });

  useEffect(() => {
    const axes = axesRef.current;
    const trace = traceRef.current;
    if (axes === null || trace === null) return;
    const axesContext = axes.getContext('2d');
    const traceContext = trace.getContext('2d');
    if (axesContext === null || traceContext === null) return;

    let colors = readPlotColors(axes);
    let colorsChanged = true;
    let handle = 0;
    // What the layers show now; the next tick compares against it with no allocation.
    const drawn = {
      frame: undefined as SpectrumFrame | null | undefined,
      peak: undefined as PeakTrace | null | undefined,
      peakVersion: -1,
      width: 0,
      height: 0,
      ratio: 0,
      reference: Number.NaN,
      range: Number.NaN,
      startHz: Number.NaN,
      endHz: Number.NaN,
      unitFrequency: '',
      unitPower: '',
      format: undefined as unknown,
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
      const frame = frameRef.current;
      const window_ = frame === null ? current.fallbackWindow : frequencyWindow(frame.centerHz, frame.spanHz);
      const startHz = window_?.startHz ?? Number.NaN;
      const endHz = window_?.endHz ?? Number.NaN;
      const ratio = window.devicePixelRatio || 1;
      const width = Math.floor(axes.clientWidth);
      const height = Math.floor(axes.clientHeight);

      const axesStale =
        colorsChanged ||
        width !== drawn.width ||
        height !== drawn.height ||
        ratio !== drawn.ratio ||
        current.scale.referenceDb !== drawn.reference ||
        current.scale.rangeDb !== drawn.range ||
        !Object.is(startHz, drawn.startHz) ||
        !Object.is(endHz, drawn.endHz) ||
        current.unitFrequency !== drawn.unitFrequency ||
        current.unitPower !== drawn.unitPower ||
        current.formatNumber !== drawn.format;
      const peakVersion = current.peak?.version ?? -1;
      if (!axesStale && frame === drawn.frame && current.peak === drawn.peak && peakVersion === drawn.peakVersion) return;

      const size = fit(axes, axesContext);
      fit(trace, traceContext);
      const options: DrawOptions = {
        width: size.width,
        height: size.height,
        scale: current.scale,
        colors,
        formatNumber: current.formatNumber,
        unitFrequency: current.unitFrequency,
        unitPower: current.unitPower,
      };
      if (axesStale) {
        drawAxes(axesContext, window_, options);
        drawn.width = width;
        drawn.height = height;
        drawn.ratio = ratio;
        drawn.reference = current.scale.referenceDb;
        drawn.range = current.scale.rangeDb;
        drawn.startHz = startHz;
        drawn.endHz = endHz;
        drawn.unitFrequency = current.unitFrequency;
        drawn.unitPower = current.unitPower;
        drawn.format = current.formatNumber;
        colorsChanged = false;
      }
      // Resizing a canvas clears it, and the scale moves the trace: draw it with the axes too.
      drawTrace(traceContext, frame, options);
      drawPeakTrace(traceContext, current.peak ?? null, options);
      drawn.frame = frame;
      drawn.peak = current.peak;
      drawn.peakVersion = peakVersion;
    };
    handle = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(handle);
      themeObserver.disconnect();
      colorScheme.removeEventListener('change', invalidateColors);
    };
  }, [frameRef]);

  return (
    <div className="spectrum-plot" role="img" aria-label={label}>
      <canvas ref={axesRef} className="spectrum-canvas" />
      <canvas ref={traceRef} className="spectrum-canvas spectrum-canvas-trace" />
    </div>
  );
}
