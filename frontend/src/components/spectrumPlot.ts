// SPDX-License-Identifier: GPL-3.0-or-later

import { binLevelDb, type SpectrumFrame } from '../api/spectrumFrame';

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

/** Colors of the plot, read from the theme tokens (`--spectrum-*`). */
export interface PlotColors {
  readonly trace: string;
  readonly fill: string;
  readonly grid: string;
  readonly axis: string;
  readonly label: string;
  readonly background: string;
  readonly marker: string;
  readonly peak: string;
}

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
    const centre = Math.round(xOfFrequency(area, window, (window.startHz + window.endHz) / 2)) + 0.5;
    ctx.strokeStyle = colors.marker;
    ctx.setLineDash([4, 4]);
    ctx.beginPath();
    ctx.moveTo(centre, area.y);
    ctx.lineTo(centre, area.y + area.height);
    ctx.stroke();
    ctx.setLineDash([]);
  }

  // The plot border.
  ctx.strokeStyle = colors.axis;
  ctx.strokeRect(area.x + 0.5, area.y + 0.5, area.width - 1, area.height - 1);
}

/**
 * Draws the trace layer: a polyline over the bins with a translucent fill under it, clipped to the
 * plot area. Walks the bins once and allocates nothing (the path belongs to the canvas).
 */
export function drawTrace(ctx: CanvasRenderingContext2D, frame: SpectrumFrame | null, options: DrawOptions): void {
  const { width, height, scale, colors } = options;
  ctx.clearRect(0, 0, width, height);
  if (frame === null) return;
  const area = plotArea(width, height);
  const startHz = frame.centerHz - frame.spanHz / 2;
  const hertzToPixel = area.width / frame.spanHz;
  const count = frame.bins.length;
  const fft = Math.max(frame.fftBins, count);
  const binHertz = frame.spanHz / count;
  const firstHz = frame.centerHz + (0.5 / count - 0.5) * frame.spanHz - (0.5 * frame.spanHz) / fft;
  const pixelsPerDb = area.height / scale.rangeDb;
  const { floorDb, stepDb, bins } = frame;

  ctx.save();
  ctx.beginPath();
  ctx.rect(area.x, area.y, area.width, area.height);
  ctx.clip();
  ctx.beginPath();
  for (let i = 0; i < count; i += 1) {
    const x = area.x + (firstHz + i * binHertz - startHz) * hertzToPixel;
    const y = area.y + (scale.referenceDb - (floorDb + (bins[i] ?? 0) * stepDb)) * pixelsPerDb;
    if (i === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  }
  ctx.strokeStyle = colors.trace;
  ctx.lineWidth = 1.5;
  ctx.lineJoin = 'round';
  ctx.stroke();
  const bottom = area.y + area.height;
  ctx.lineTo(area.x + (firstHz + (count - 1) * binHertz - startHz) * hertzToPixel, bottom);
  ctx.lineTo(area.x + (firstHz - startHz) * hertzToPixel, bottom);
  ctx.closePath();
  ctx.fillStyle = colors.fill;
  ctx.fill();
  ctx.restore();
}

/** A held-peak trace: one level, dBFS, per bin, over the same span as the frames it came from. */
export interface PeakTrace {
  readonly levels: ArrayLike<number>;
  readonly centerHz: number;
  readonly spanHz: number;
  readonly fftBins: number;
  readonly version: number;
}

/** Draws the held-peak line over the trace layer (call after `drawTrace`, which clears it). */
export function drawPeakTrace(ctx: CanvasRenderingContext2D, peak: PeakTrace | null, options: DrawOptions): void {
  if (peak === null || peak.levels.length === 0) return;
  const { width, height, scale, colors } = options;
  const area = plotArea(width, height);
  const startHz = peak.centerHz - peak.spanHz / 2;
  const hertzToPixel = area.width / peak.spanHz;
  const count = peak.levels.length;
  const fft = Math.max(peak.fftBins, count);
  const binHertz = peak.spanHz / count;
  const firstHz = peak.centerHz + (0.5 / count - 0.5) * peak.spanHz - (0.5 * peak.spanHz) / fft;
  const pixelsPerDb = area.height / scale.rangeDb;
  ctx.save();
  ctx.beginPath();
  ctx.rect(area.x, area.y, area.width, area.height);
  ctx.clip();
  ctx.beginPath();
  for (let i = 0; i < count; i += 1) {
    const x = area.x + (firstHz + i * binHertz - startHz) * hertzToPixel;
    const y = area.y + (scale.referenceDb - (peak.levels[i] ?? Number.NEGATIVE_INFINITY)) * pixelsPerDb;
    if (i === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  }
  ctx.strokeStyle = colors.peak;
  ctx.lineWidth = 1;
  ctx.lineJoin = 'round';
  ctx.stroke();
  ctx.restore();
}
