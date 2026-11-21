// SPDX-License-Identifier: GPL-3.0-or-later

import { binLevelDb, type SpectrumFrame } from '../api/spectrumFrame';
import type { PlotColors } from './spectrumPalette';

/**
 * Geometry and drawing of the spectrum plot: the pure mapping between frequency, power and pixels,
 * the axis ticks and the draw routine. Nothing here allocates per frame: the routine walks the bins
 * of the frame once and reuses the path of the canvas.
 */

/** The vertical scale: the level at the top of the plot and how many decibels it covers. */
export interface PowerScale {
  /** Level at the top edge, dBFS. */
  readonly referenceDb: number;
  /** Decibels from the top edge to the bottom edge. */
  readonly rangeDb: number;
}

export const DEFAULT_SCALE: PowerScale = { referenceDb: 0, rangeDb: 100 };
export const REFERENCE_LIMITS = { min: -60, max: 20 } as const;
export const RANGE_LIMITS = { min: 20, max: 140 } as const;

/** Peak level from which a frame is reported as close to full scale (possible overload), dBFS. */
export const NEAR_FULL_SCALE_DB = -3;

export type { PlotColors } from './spectrumPalette';

/** Pixel margins around the plot area, where the axis labels go. */
export interface PlotMargins {
  readonly left: number;
  readonly right: number;
  readonly top: number;
  readonly bottom: number;
}

export const MARGINS: PlotMargins = { left: 62, right: 14, top: 10, bottom: 30 };

export interface PlotArea {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

export function plotArea(width: number, height: number, margins: PlotMargins = MARGINS): PlotArea {
  return {
    x: margins.left,
    y: margins.top,
    width: Math.max(1, width - margins.left - margins.right),
    height: Math.max(1, height - margins.top - margins.bottom),
  };
}

/** The frequency window shown: the center of the device and its span. */
export interface FrequencyWindow {
  readonly startHz: number;
  readonly endHz: number;
}

export function frequencyWindow(centerHz: number, spanHz: number): FrequencyWindow {
  return { startHz: centerHz - spanHz / 2, endHz: centerHz + spanHz / 2 };
}

/** Horizontal pixel of a frequency, relative to the canvas. */
export function xOfFrequency(area: PlotArea, window: FrequencyWindow, hertz: number): number {
  return area.x + ((hertz - window.startHz) / (window.endHz - window.startHz)) * area.width;
}

/** Frequency under a horizontal pixel of the canvas. */
export function frequencyOfX(area: PlotArea, window: FrequencyWindow, x: number): number {
  return window.startHz + ((x - area.x) / area.width) * (window.endHz - window.startHz);
}

/** Vertical pixel of a level, relative to the canvas; levels outside the scale fall outside the area. */
export function yOfLevel(area: PlotArea, scale: PowerScale, levelDb: number): number {
  return area.y + ((scale.referenceDb - levelDb) / scale.rangeDb) * area.height;
}

/** The step (1, 2 or 5 times a power of ten) that gives about `target` intervals over `range`. */
export function niceStep(range: number, target: number): number {
  const raw = range / Math.max(1, target);
  const magnitude = 10 ** Math.floor(Math.log10(raw));
  const fraction = raw / magnitude;
  const factor = fraction < 1.5 ? 1 : fraction < 3.5 ? 2 : fraction < 7.5 ? 5 : 10;
  return factor * magnitude;
}

/** Multiples of a nice step inside `[from, to]`, ascending. */
export function ticks(from: number, to: number, target: number): number[] {
  if (!(to > from)) return [];
  const step = niceStep(to - from, target);
  const first = Math.ceil(from / step - 1e-9) * step;
  const result: number[] = [];
  for (let value = first; value <= to + step * 1e-9; value += step) {
    result.push(Math.abs(value) < step * 1e-9 ? 0 : value);
    if (result.length > 100) break;
  }
  return result;
}

/** Ticks of the frequency axis, hertz. */
export function frequencyTicks(window: FrequencyWindow, target: number): number[] {
  return ticks(window.startHz, window.endHz, target);
}

/** Ticks of the power axis, dBFS. */
export function powerTicks(scale: PowerScale, target: number): number[] {
  return ticks(scale.referenceDb - scale.rangeDb, scale.referenceDb, target);
}

/**
 * Label of a frequency on the axis, in megahertz with as many decimals as the tick step needs
 * (the step tells how fine the labels are).
 */
export function frequencyLabel(hertz: number, stepHz: number, formatNumber: (value: number, digits: number) => string): string {
  const stepMhz = stepHz / 1e6;
  let decimals = 0;
  while (decimals < 6 && Math.abs(stepMhz * 10 ** decimals - Math.round(stepMhz * 10 ** decimals)) > 1e-6) decimals += 1;
  return formatNumber(hertz / 1e6, decimals);
}

/** Level, dBFS, of the loudest bin of a frame. */
export function frameMaxLevel(frame: SpectrumFrame): number {
  let max = 0;
  const { bins } = frame;
  for (let i = 0; i < bins.length; i += 1) {
    const value = bins[i] ?? 0;
    if (value > max) max = value;
  }
  return binLevelDb(frame, max);
}

/** Whether a frame is close to full scale: the loudest bin is at or above `NEAR_FULL_SCALE_DB`. */
export function isNearFullScale(frame: SpectrumFrame): boolean {
  return frameMaxLevel(frame) >= NEAR_FULL_SCALE_DB;
}

/** The bin of the frame whose frequency is closest to `hertz`, or `-1` when it is out of the span. */
export function binOfFrequency(frame: SpectrumFrame, hertz: number): number {
  const window = frequencyWindow(frame.centerHz, frame.spanHz);
  if (hertz < window.startHz || hertz > window.endHz) return -1;
  const count = frame.bins.length;
  const index = Math.round(((hertz - window.startHz) / frame.spanHz) * count - 0.5);
  return Math.min(count - 1, Math.max(0, index));
}

/** What the draw routines need besides the frame. */
export interface DrawOptions {
  readonly width: number;
  readonly height: number;
  readonly scale: PowerScale;
  readonly colors: PlotColors;
  /** Formats a number with a fixed count of decimals in the interface language. */
  readonly formatNumber: (value: number, digits: number) => string;
  /** Axis unit labels (translated). */
  readonly unitFrequency: string;
  readonly unitPower: string;
  /** The center frequency of the receiver, drawn as a dashed line when it is in the window (default: the middle of the window). */
  readonly deviceCenterHz?: number | null | undefined;
  /** Whether the area under the trace is filled (default: yes). */
  readonly fill?: boolean | undefined;
}

/**
 * Draws the axes layer: background, grid, axis labels, the border and the center of the device.
 * It changes only with the size, the scale, the frequency window and the theme, so it has its own
 * canvas and is not redrawn for each frame. The canvas is scaled so that one unit is one CSS pixel.
 */
export function drawAxes(ctx: CanvasRenderingContext2D, window: FrequencyWindow | null, options: DrawOptions): void {
  const { width, height, scale, colors } = options;
  const area = plotArea(width, height);

  ctx.clearRect(0, 0, width, height);
  ctx.fillStyle = colors.background;
  ctx.fillRect(0, 0, width, height);

  ctx.font = '11px ui-monospace, Menlo, Consolas, monospace';
  ctx.lineWidth = 1;

  // Power axis and horizontal grid.
  ctx.textAlign = 'right';
  ctx.textBaseline = 'middle';
  for (const level of powerTicks(scale, Math.max(2, Math.floor(area.height / 40)))) {
    const y = Math.round(yOfLevel(area, scale, level)) + 0.5;
    ctx.strokeStyle = colors.grid;
    ctx.beginPath();
    ctx.moveTo(area.x, y);
    ctx.lineTo(area.x + area.width, y);
    ctx.stroke();
    ctx.fillStyle = colors.label;
    ctx.fillText(options.formatNumber(level, 0), area.x - 6, y);
  }
  ctx.save();
  ctx.translate(12, area.y + area.height / 2);
  ctx.rotate(-Math.PI / 2);
  ctx.textAlign = 'center';
  ctx.fillStyle = colors.label;
  ctx.fillText(options.unitPower, 0, 0);
  ctx.restore();

  // Frequency axis and vertical grid.
  if (window !== null) {
    const target = Math.max(2, Math.floor(area.width / 90));
    const frequencyStep = niceStep(window.endHz - window.startHz, target);
    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';
    for (const hertz of frequencyTicks(window, target)) {
      const x = Math.round(xOfFrequency(area, window, hertz)) + 0.5;
      ctx.strokeStyle = colors.grid;
      ctx.beginPath();
      ctx.moveTo(x, area.y);
      ctx.lineTo(x, area.y + area.height);
      ctx.stroke();
      ctx.fillStyle = colors.label;
      ctx.fillText(frequencyLabel(hertz, frequencyStep, options.formatNumber), x, area.y + area.height + 6);
    }
    ctx.textAlign = 'right';
    ctx.fillText(options.unitFrequency, area.x + area.width, area.y + area.height + 18);

    // The center of the device.
    const centerHz = options.deviceCenterHz ?? (window.startHz + window.endHz) / 2;
    if (centerHz >= window.startHz && centerHz <= window.endHz) {
      const centre = Math.round(xOfFrequency(area, window, centerHz)) + 0.5;
      ctx.strokeStyle = colors.marker;
      ctx.setLineDash([4, 4]);
      ctx.beginPath();
      ctx.moveTo(centre, area.y);
      ctx.lineTo(centre, area.y + area.height);
      ctx.stroke();
      ctx.setLineDash([]);
    }
  }

  // The plot border.
  ctx.strokeStyle = colors.axis;
  ctx.strokeRect(area.x + 0.5, area.y + 0.5, area.width - 1, area.height - 1);
}

/** A trace to draw: one level, dBFS, per bin, over the span of the frames it came from. */
export interface LevelTrace {
  readonly levels: ArrayLike<number>;
  readonly centerHz: number;
  readonly spanHz: number;
  readonly fftBins: number;
}

/** The levels of a frame, dBFS, as a trace (allocates: for tests and one-off use, not for each frame drawn). */
export function traceOfFrame(frame: SpectrumFrame): LevelTrace {
  const levels = new Float32Array(frame.bins.length);
  for (let i = 0; i < levels.length; i += 1) levels[i] = binLevelDb(frame, frame.bins[i] ?? 0);
  return { levels, centerHz: frame.centerHz, spanHz: frame.spanHz, fftBins: frame.fftBins };
}

/** Walks the bins of a trace as a path, in the window shown (default: the span of the trace). */
function tracePath(ctx: CanvasRenderingContext2D, trace: LevelTrace, area: PlotArea, view: FrequencyWindow, scale: PowerScale): void {
  const hertzToPixel = area.width / (view.endHz - view.startHz);
  const count = trace.levels.length;
  const fft = Math.max(trace.fftBins, count);
  const binHertz = trace.spanHz / count;
  const firstHz = trace.centerHz + (0.5 / count - 0.5) * trace.spanHz - (0.5 * trace.spanHz) / fft;
  const pixelsPerDb = area.height / scale.rangeDb;
  const { levels } = trace;
  ctx.beginPath();
  for (let i = 0; i < count; i += 1) {
    const x = area.x + (firstHz + i * binHertz - view.startHz) * hertzToPixel;
    const level = levels[i] ?? Number.NEGATIVE_INFINITY;
    // A level below the plot stays just below it, so the fill and the line never run to infinity.
    const y = area.y + Math.min(scale.rangeDb + 1, scale.referenceDb - level) * pixelsPerDb;
    if (i === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  }
}

/**
 * Draws the trace layer: a line over the bins with a vertical gradient under it (strong at the top, faint at the
 * noise), clipped to the plot area. Walks the bins once.
 */
export function drawTrace(
  ctx: CanvasRenderingContext2D,
  trace: LevelTrace | null,
  options: DrawOptions,
  view: FrequencyWindow | null = trace === null ? null : frequencyWindow(trace.centerHz, trace.spanHz),
): void {
  const { width, height, scale, colors } = options;
  ctx.clearRect(0, 0, width, height);
  if (trace === null || view === null || trace.levels.length === 0 || !(view.endHz > view.startHz)) return;
  const area = plotArea(width, height);
  ctx.save();
  ctx.beginPath();
  ctx.rect(area.x, area.y, area.width, area.height);
  ctx.clip();
  tracePath(ctx, trace, area, view, scale);
  if (options.fill !== false) {
    const count = trace.levels.length;
    const hertzToPixel = area.width / (view.endHz - view.startHz);
    const binHertz = trace.spanHz / count;
    const fft = Math.max(trace.fftBins, count);
    const firstHz = trace.centerHz + (0.5 / count - 0.5) * trace.spanHz - (0.5 * trace.spanHz) / fft;
    const bottom = area.y + area.height;
    ctx.lineTo(area.x + (firstHz + (count - 1) * binHertz - view.startHz) * hertzToPixel, bottom);
    ctx.lineTo(area.x + (firstHz - view.startHz) * hertzToPixel, bottom);
    ctx.closePath();
    const gradient = typeof ctx.createLinearGradient === 'function' ? ctx.createLinearGradient(0, area.y, 0, bottom) : null;
    if (gradient) {
      gradient.addColorStop(0, colors.fillTop);
      gradient.addColorStop(1, colors.fillBottom);
      ctx.fillStyle = gradient;
    } else {
      ctx.fillStyle = colors.fillBottom;
    }
    ctx.fill();
    tracePath(ctx, trace, area, view, scale);
  }
  ctx.strokeStyle = colors.trace;
  ctx.lineWidth = 1.25;
  ctx.lineJoin = 'round';
  ctx.stroke();
  ctx.restore();
}

/** A held-peak trace: a trace with a version that changes when its levels change. */
export interface PeakTrace extends LevelTrace {
  readonly version: number;
}

/** Draws the held-peak line over the trace layer (call after `drawTrace`, which clears it). */
export function drawPeakTrace(
  ctx: CanvasRenderingContext2D,
  peak: PeakTrace | null,
  options: DrawOptions,
  view: FrequencyWindow | null = peak === null ? null : frequencyWindow(peak.centerHz, peak.spanHz),
): void {
  if (peak === null || view === null || peak.levels.length === 0 || !(view.endHz > view.startHz)) return;
  const { width, height, scale, colors } = options;
  const area = plotArea(width, height);
  ctx.save();
  ctx.beginPath();
  ctx.rect(area.x, area.y, area.width, area.height);
  ctx.clip();
  tracePath(ctx, peak, area, view, scale);
  ctx.strokeStyle = colors.peak;
  ctx.lineWidth = 1;
  ctx.lineJoin = 'round';
  ctx.stroke();
  ctx.restore();
}
