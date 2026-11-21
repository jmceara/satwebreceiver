// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type RefObject } from 'react';

import type { SpectrumFrame } from '../api/spectrumFrame';
import { PlotView, viewWindow } from './plotView';
import { plotColorsOf, themePlotColors, type CustomColors, type PaletteName } from './spectrumPalette';
import {
  drawAxes,
  drawPeakTrace,
  drawTrace,
  frequencyWindow,
  MARGINS,
  plotArea,
  RANGE_LIMITS,
  REFERENCE_LIMITS,
  type DrawOptions,
  type FrequencyWindow,
  type PeakTrace,
  type PlotColors,
  type PowerScale,
} from './spectrumPlot';
import { TraceSmoother, type Smoothing } from './spectrumSmoothing';

/** Colors of the plot in the theme scheme (kept for the plots that only follow the theme). */
export function readPlotColors(element: Element): PlotColors {
  return themePlotColors(element);
}

/** Decibels the keyboard moves the reference level by, and the range by. */
const REFERENCE_KEY_STEP_DB = 5;
const RANGE_KEY_STEP_DB = 10;

/** Keeps a scale inside its limits. */
export function clampScale(scale: PowerScale): PowerScale {
  return {
    referenceDb: Math.round(Math.min(REFERENCE_LIMITS.max, Math.max(REFERENCE_LIMITS.min, scale.referenceDb))),
    rangeDb: Math.round(Math.min(RANGE_LIMITS.max, Math.max(RANGE_LIMITS.min, scale.rangeDb))),
  };
}

interface SpectrumCanvasProps {
  /** The latest frame; read at each animation frame, so only the newest is ever drawn. */
  readonly frameRef: RefObject<SpectrumFrame | null>;
  readonly scale: PowerScale;
  /** Time constants of the trace smoothing (zero follows the frames). */
  readonly smoothing: Smoothing;
  readonly palette: PaletteName;
  readonly customColors: CustomColors;
  /** Whether the area under the trace is filled. */
  readonly fill: boolean;
  /** The frequency view shared with the waterfall (zoom and pan); none shows the span of the receiver. */
  readonly view?: PlotView | undefined;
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
  /** Changes the scale from the level axis (drag, wheel, keys); without it the axis is not a control. */
  readonly onScaleChange?: ((scale: PowerScale) => void) | undefined;
  /** Accessible name and value text of the level axis control (translated). */
  readonly scaleLabel?: string | undefined;
  readonly scaleValueText?: string | undefined;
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
 * view or the colors change) and the trace. Drawing is decoupled from the arrival of frames: a
 * loop on `requestAnimationFrame` takes the newest frame as the target of the smoother and draws
 * the smoothed trace while it moves, so the trace glides between frames instead of jumping; once
 * it has settled nothing is drawn until the next frame. The loop ends with the component; a hidden
 * page gets no animation frames at all. The level scale on the left is a control: drag it to move
 * the reference level, turn the wheel over it to change the range, or use the arrow and page keys.
 */
export function SpectrumCanvas({
  frameRef,
  scale,
  smoothing,
  palette,
  customColors,
  fill,
  view,
  peak = null,
  fallbackWindow,
  label,
  frequencyUnit,
  powerUnit,
  formatNumber,
  onScaleChange,
  scaleLabel,
  scaleValueText,
}: SpectrumCanvasProps) {
  const axesRef = useRef<HTMLCanvasElement | null>(null);
  const traceRef = useRef<HTMLCanvasElement | null>(null);
  const axisRef = useRef<HTMLDivElement | null>(null);
  const [ownView] = useState(() => new PlotView());
  const plotView = view ?? ownView;
  // What the loop reads: the latest props, so the loop is created once per component.
  const current = { scale, smoothing, palette, customColors, fill, view: plotView, peak, fallbackWindow, formatNumber, frequencyUnit, powerUnit };
  const inputs = useRef(current);
  useEffect(() => {
    inputs.current = current;
  });

  useEffect(() => {
    const axes = axesRef.current;
    const trace = traceRef.current;
    if (axes === null || trace === null) return;
    const axesContext = axes.getContext('2d');
    const traceContext = trace.getContext('2d');
    if (axesContext === null || traceContext === null) return;

    const smoother = new TraceSmoother();
    let colors = plotColorsOf(inputs.current.palette, inputs.current.customColors, axes);
    let colorsKey = '';
    let themeChanged = true;
    let handle = 0;
    let lastTime: number | null = null;
    // What the layers show now; the next tick compares against it with no allocation.
    const drawn = {
      smoothed: -1,
      peak: undefined as PeakTrace | null | undefined,
      peakVersion: -1,
      width: 0,
      height: 0,
      ratio: 0,
      reference: Number.NaN,
      range: Number.NaN,
      startHz: Number.NaN,
      endHz: Number.NaN,
      fill: true,
      unitFrequency: '',
      unitPower: '',
      format: undefined as unknown,
    };

    const invalidateColors = () => {
      themeChanged = true;
    };
    const themeObserver = new MutationObserver(invalidateColors);
    themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'class'] });
    const colorScheme = window.matchMedia('(prefers-color-scheme: dark)');
    colorScheme.addEventListener('change', invalidateColors);

    const tick = (time: number) => {
      handle = requestAnimationFrame(tick);
      const now = inputs.current;
      const elapsed = lastTime === null ? 0 : time - lastTime;
      lastTime = time;
      const frame = frameRef.current;
      if (frame !== null) smoother.setFrame(frame);
      smoother.step(elapsed, now.smoothing);

      const key = `${now.palette}|${JSON.stringify(now.customColors)}`;
      const colorsStale = themeChanged || key !== colorsKey;
      if (colorsStale) {
        colors = plotColorsOf(now.palette, now.customColors, axes);
        colorsKey = key;
        themeChanged = false;
      }
      const full = smoother.ready ? frequencyWindow(smoother.centerHz, smoother.spanHz) : now.fallbackWindow;
      const shown = viewWindow(full, now.view);
      const startHz = shown?.startHz ?? Number.NaN;
      const endHz = shown?.endHz ?? Number.NaN;
      const ratio = window.devicePixelRatio || 1;
      const width = Math.floor(axes.clientWidth);
      const height = Math.floor(axes.clientHeight);

      const axesStale =
        colorsStale ||
        width !== drawn.width ||
        height !== drawn.height ||
        ratio !== drawn.ratio ||
        now.scale.referenceDb !== drawn.reference ||
        now.scale.rangeDb !== drawn.range ||
        !Object.is(startHz, drawn.startHz) ||
        !Object.is(endHz, drawn.endHz) ||
        now.frequencyUnit !== drawn.unitFrequency ||
        now.powerUnit !== drawn.unitPower ||
        now.formatNumber !== drawn.format;
      const peakVersion = now.peak?.version ?? -1;
      if (
        !axesStale &&
        smoother.version === drawn.smoothed &&
        now.fill === drawn.fill &&
        now.peak === drawn.peak &&
        peakVersion === drawn.peakVersion
      ) {
        return;
      }

      const size = fit(axes, axesContext);
      fit(trace, traceContext);
      const options: DrawOptions = {
        width: size.width,
        height: size.height,
        scale: now.scale,
        colors,
        formatNumber: now.formatNumber,
        unitFrequency: now.frequencyUnit,
        unitPower: now.powerUnit,
        deviceCenterHz: full === null ? null : (full.startHz + full.endHz) / 2,
        fill: now.fill,
      };
      if (axesStale) {
        drawAxes(axesContext, shown, options);
        drawn.width = width;
        drawn.height = height;
        drawn.ratio = ratio;
        drawn.reference = now.scale.referenceDb;
        drawn.range = now.scale.rangeDb;
        drawn.startHz = startHz;
        drawn.endHz = endHz;
        drawn.unitFrequency = now.frequencyUnit;
        drawn.unitPower = now.powerUnit;
        drawn.format = now.formatNumber;
      }
      // Resizing a canvas clears it, and the scale moves the trace: draw it with the axes too.
      drawTrace(traceContext, smoother.ready ? smoother : null, options, shown);
      drawPeakTrace(traceContext, now.peak ?? null, options, shown);
      drawn.smoothed = smoother.version;
      drawn.fill = now.fill;
      drawn.peak = now.peak;
      drawn.peakVersion = peakVersion;
    };
    handle = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(handle);
      themeObserver.disconnect();
      colorScheme.removeEventListener('change', invalidateColors);
    };
  }, [frameRef]);

  // The wheel over the level scale changes the range; a listener that is not passive, so the page does not scroll.
  const scaleChange = useRef(onScaleChange);
  useEffect(() => {
    scaleChange.current = onScaleChange;
  });
  const enabled = onScaleChange !== undefined;
  useEffect(() => {
    const axis = axisRef.current;
    if (axis === null || !enabled) return;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const now = inputs.current.scale;
      const change = event.deltaY > 0 ? RANGE_KEY_STEP_DB : -RANGE_KEY_STEP_DB;
      scaleChange.current?.(clampScale({ referenceDb: now.referenceDb, rangeDb: now.rangeDb + change }));
    };
    axis.addEventListener('wheel', onWheel, { passive: false });
    return () => {
      axis.removeEventListener('wheel', onWheel);
    };
  }, [enabled]);

  const drag = useRef<{ pointer: number; y: number; reference: number } | null>(null);
  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (onScaleChange === undefined) return;
    if (typeof event.currentTarget.setPointerCapture === 'function') event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { pointer: event.pointerId, y: event.clientY, reference: scale.referenceDb };
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const start = drag.current;
    if (start?.pointer !== event.pointerId || onScaleChange === undefined) return;
    const height = plotArea(1, event.currentTarget.parentElement?.clientHeight ?? 1).height;
    const dbPerPixel = scale.rangeDb / Math.max(1, height);
    onScaleChange(clampScale({ referenceDb: start.reference + (event.clientY - start.y) * dbPerPixel, rangeDb: scale.rangeDb }));
  };
  const onPointerUp = () => {
    drag.current = null;
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (onScaleChange === undefined) return;
    const changes: Record<string, Partial<PowerScale>> = {
      ArrowUp: { referenceDb: scale.referenceDb + REFERENCE_KEY_STEP_DB },
      ArrowDown: { referenceDb: scale.referenceDb - REFERENCE_KEY_STEP_DB },
      PageUp: { rangeDb: scale.rangeDb - RANGE_KEY_STEP_DB },
      PageDown: { rangeDb: scale.rangeDb + RANGE_KEY_STEP_DB },
    };
    const change = changes[event.key];
    if (change === undefined) return;
    event.preventDefault();
    onScaleChange(clampScale({ ...scale, ...change }));
  };

  return (
    <div className="spectrum-plot">
      <canvas ref={axesRef} className="spectrum-canvas" role="img" aria-label={label} />
      <canvas ref={traceRef} className="spectrum-canvas spectrum-canvas-trace" />
      {enabled && (
        <div
          ref={axisRef}
          className="spectrum-level-axis"
          style={{ width: MARGINS.left, top: MARGINS.top, bottom: MARGINS.bottom }}
          role="slider"
          tabIndex={0}
          aria-label={scaleLabel}
          aria-valuemin={REFERENCE_LIMITS.min}
          aria-valuemax={REFERENCE_LIMITS.max}
          aria-valuenow={scale.referenceDb}
          aria-valuetext={scaleValueText}
          aria-orientation="vertical"
          title={scaleLabel}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={onPointerUp}
          onKeyDown={onKeyDown}
        />
      )}
    </div>
  );
}
