// SPDX-License-Identifier: GPL-3.0-or-later

import type { SpectrumFrame } from '../api/spectrumFrame';
import {
  frequencyLabel,
  frequencyTicks,
  niceStep,
  plotArea,
  xOfFrequency,
  type FrequencyWindow,
  type PlotArea,
  type PlotColors,
} from './spectrumPlot';

/**
 * The waterfall: the bounded history of spectrum rows, the color maps, the zoom mapping and the
 * routines that paint the image and its scales. The history keeps the quantized bins of the frames
 * (one byte per bin), so the range, the color map and the zoom can change over rows already received.
 */

/** Rows kept, from which the operator chooses. */
export const HISTORY_CHOICES = [100, 200, 500, 1000] as const;
export const DEFAULT_HISTORY = 200;
/** Rows added per second, from which the operator chooses (never above the spectrum rate). */
export const ROW_RATE_CHOICES = [1, 2, 5, 10, 20, 30] as const;
export const DEFAULT_ROW_RATE = 5;
/** Frequency zoom factors; the span shown is the span of the row divided by the factor. */
export const ZOOM_CHOICES = [1, 2, 4, 8] as const;
/** Time zoom: the rows shown (`0` is all of the history). */
export const TIME_CHOICES = [0, 100, 50, 25] as const;

/** The level range painted: `minDb` is the first color, `maxDb` the last. */
export interface LevelRange {
  readonly minDb: number;
  readonly maxDb: number;
}
export const DEFAULT_LEVEL_RANGE: LevelRange = { minDb: -100, maxDb: -30 };
export const LEVEL_LIMITS = { min: -140, max: 0 } as const;
/** The least width of the range, so the maximum is always above the minimum. */
export const MIN_LEVEL_SPAN_DB = 10;

/** One row of the history. */
export interface WaterfallRow {
  readonly centerHz: number;
  readonly spanHz: number;
  readonly floorDb: number;
  readonly stepDb: number;
  /** Capture time, microseconds since the Unix epoch. */
  readonly timeMicros: number;
  readonly bins: Uint8Array;
}

/**
 * The rows received, newest first, in a ring of fixed capacity: memory never exceeds the capacity
 * times the bins of a row. A row is added only when `1 / rowsPerSecond` has passed since the last
 * one, which bounds the update rate by the spectrum rate. `version` changes with every change, so
 * a painter knows whether it has something new.
 */
export class WaterfallHistory {
  private rows: (WaterfallRow | undefined)[];
  private head = 0;
  private stored = 0;
  private lastMicros = Number.NEGATIVE_INFINITY;
  private versionValue = 0;
  private rate: number;

  constructor(capacity: number = DEFAULT_HISTORY, rowsPerSecond: number = DEFAULT_ROW_RATE) {
    this.rows = new Array<WaterfallRow | undefined>(Math.max(1, capacity));
    this.rate = Math.max(0.1, rowsPerSecond);
  }

  get capacity(): number {
    return this.rows.length;
  }
  get length(): number {
    return this.stored;
  }
  get version(): number {
    return this.versionValue;
  }
  get rowsPerSecond(): number {
    return this.rate;
  }

  /** Changes the most rows added per second. */
  setRowsPerSecond(value: number): void {
    this.rate = Math.max(0.1, value);
  }

  /** Adds the frame as the newest row unless it comes sooner than the row rate allows. Returns whether it was kept. */
  push(frame: SpectrumFrame): boolean {
    const interval = 1e6 / this.rate;
    // A clock that goes back (a new capture session) restarts the pacing instead of freezing it.
    if (frame.captureMicros < this.lastMicros) this.lastMicros = Number.NEGATIVE_INFINITY;
    // One microsecond of slack: frame timestamps are quantized.
    if (frame.captureMicros - this.lastMicros < interval - 1) return false;
    this.lastMicros = frame.captureMicros;
    this.head = (this.head + 1) % this.rows.length;
    const previous = this.rows[this.head];
    const bins =
      previous !== undefined && previous.bins.length === frame.bins.length
        ? previous.bins
        : new Uint8Array(frame.bins.length);
    bins.set(frame.bins);
    this.rows[this.head] = {
      centerHz: frame.centerHz,
      spanHz: frame.spanHz,
      floorDb: frame.floorDb,
      stepDb: frame.stepDb,
      timeMicros: frame.captureMicros,
      bins,
    };
    this.stored = Math.min(this.stored + 1, this.rows.length);
    this.versionValue += 1;
    return true;
  }

  /** The row `age` rows before the newest (`0` is the newest), or `undefined` past the history. */
  at(age: number): WaterfallRow | undefined {
    if (age < 0 || age >= this.stored) return undefined;
    return this.rows[(this.head - age + this.rows.length * 2) % this.rows.length];
  }

  /** Keeps the newest rows that fit the new capacity. */
  resize(capacity: number): void {
    const next = Math.max(1, capacity);
    if (next === this.rows.length) return;
    const keep = Math.min(this.stored, next);
    const rows = new Array<WaterfallRow | undefined>(next);
    for (let age = keep - 1; age >= 0; age -= 1) rows[keep - 1 - age] = this.at(age);
    this.rows = rows;
    this.head = keep === 0 ? 0 : keep - 1;
    this.stored = keep;
    this.versionValue += 1;
  }

  clear(): void {
    this.rows.fill(undefined);
    this.head = 0;
    this.stored = 0;
    this.lastMicros = Number.NEGATIVE_INFINITY;
    this.versionValue += 1;
  }
}

/** Color maps of the data palette (the same in both themes: a color encodes a level, not a surface). */
export type ColorMapName = 'classic' | 'viridis' | 'heat' | 'grayscale';
export const COLOR_MAPS: readonly ColorMapName[] = ['classic', 'viridis', 'heat', 'grayscale'];
export const DEFAULT_COLOR_MAP: ColorMapName = 'viridis';

type Stop = readonly [number, number, number];
const STOPS: Record<ColorMapName, readonly Stop[]> = {
  classic: [
    [0, 0, 24],
    [0, 40, 160],
    [0, 190, 220],
    [250, 230, 40],
    [235, 40, 30],
  ],
  viridis: [
    [68, 1, 84],
    [59, 82, 139],
    [33, 145, 140],
    [94, 201, 98],
    [253, 231, 37],
  ],
  heat: [
    [0, 0, 0],
    [120, 0, 0],
    [230, 80, 0],
    [255, 210, 40],
    [255, 255, 255],
  ],
  grayscale: [
    [0, 0, 0],
    [255, 255, 255],
  ],
};

/** Entries of a color table. */
export const COLOR_STEPS = 256;

/** The table of a map: `COLOR_STEPS` colors as packed words (little endian bytes R, G, B, A). */
export function colorTable(name: ColorMapName): Uint32Array {
  const stops = STOPS[name];
  const table = new Uint32Array(COLOR_STEPS);
  for (let i = 0; i < COLOR_STEPS; i += 1) {
    const position = (i / (COLOR_STEPS - 1)) * (stops.length - 1);
    const lower = Math.min(stops.length - 2, Math.floor(position));
    const fraction = position - lower;
    const a = stops[lower] ?? [0, 0, 0];
    const b = stops[lower + 1] ?? a;
    const channel = (k: 0 | 1 | 2) => Math.round(a[k] + (b[k] - a[k]) * fraction);
    table[i] = ((255 << 24) | (channel(2) << 16) | (channel(1) << 8) | channel(0)) >>> 0;
  }
  return table;
}

/** Index in a color table of a level: below the range the first color, above it the last. */
export function colorIndex(levelDb: number, range: LevelRange): number {
  const fraction = (levelDb - range.minDb) / (range.maxDb - range.minDb);
  if (!(fraction > 0)) return 0;
  if (fraction >= 1) return COLOR_STEPS - 1;
  return Math.round(fraction * (COLOR_STEPS - 1));
}

/** Keeps a level range valid: inside the limits and at least `MIN_LEVEL_SPAN_DB` wide; `changed` is the edge the operator moved. */
export function clampRange(range: LevelRange, changed: 'min' | 'max'): LevelRange {
  const minDb = Math.min(LEVEL_LIMITS.max - MIN_LEVEL_SPAN_DB, Math.max(LEVEL_LIMITS.min, range.minDb));
  const maxDb = Math.min(LEVEL_LIMITS.max, Math.max(LEVEL_LIMITS.min + MIN_LEVEL_SPAN_DB, range.maxDb));
  if (maxDb - minDb >= MIN_LEVEL_SPAN_DB) return { minDb, maxDb };
  return changed === 'min'
    ? { minDb, maxDb: minDb + MIN_LEVEL_SPAN_DB }
    : { minDb: maxDb - MIN_LEVEL_SPAN_DB, maxDb };
}

/** The frequency zoom: a factor and the position of the window inside the span (`0` the lower edge, `1` the upper). */
export interface FrequencyZoom {
  readonly factor: number;
  readonly position: number;
}
export const NO_ZOOM: FrequencyZoom = { factor: 1, position: 0.5 };

/** The window shown: `1 / factor` of the full window, placed by `position`. */
export function zoomWindow(full: FrequencyWindow, zoom: FrequencyZoom): FrequencyWindow {
  const factor = Math.max(1, zoom.factor);
  const span = (full.endHz - full.startHz) / factor;
  const free = full.endHz - full.startHz - span;
  const startHz = full.startHz + Math.min(1, Math.max(0, zoom.position)) * free;
  return { startHz, endHz: startHz + span };
}

/** The bin of a row under a frequency, or `-1` when the frequency is outside the row. */
export function rowBinAt(row: WaterfallRow, hertz: number): number {
  const count = row.bins.length;
  const startHz = row.centerHz - row.spanHz / 2;
  const offset = (hertz - startHz) / row.spanHz;
  if (!(offset >= 0 && offset < 1)) return -1;
  return Math.min(count - 1, Math.floor(offset * count));
}

/** Rows shown: the choice (`0` is all), never more than there are. */
export function visibleRows(stored: number, choice: number): number {
  return choice <= 0 ? stored : Math.min(stored, choice);
}

/**
 * Paints the rows into `pixels` (`width * height` packed colors), newest at the top. Each pixel
 * column takes the bin of its row under its frequency (rows with another center or span are placed
 * by frequency, and pixels outside a row stay at the lowest color); each row covers
 * `height / shown` pixel rows. Allocates nothing.
 */
export function paintRows(
  pixels: Uint32Array,
  width: number,
  height: number,
  history: WaterfallHistory,
  shown: number,
  window: FrequencyWindow,
  range: LevelRange,
  table: Uint32Array,
): void {
  const background = table[0] ?? 0;
  pixels.fill(background, 0, width * height);
  if (shown <= 0 || width <= 0 || height <= 0) return;
  const hertzPerPixel = (window.endHz - window.startHz) / width;
  const scale = (COLOR_STEPS - 1) / (range.maxDb - range.minDb);
  let previousRow = -1;
  for (let y = 0; y < height; y += 1) {
    const age = Math.min(shown - 1, Math.floor((y * shown) / height));
    const offset = y * width;
    if (age === previousRow) {
      // The same row again (time zoomed in): copy the pixel row above.
      pixels.copyWithin(offset, offset - width, offset);
      continue;
    }
    previousRow = age;
    const row = history.at(age);
    if (row === undefined) continue;
    const count = row.bins.length;
    const rowStart = row.centerHz - row.spanHz / 2;
    const binsPerHertz = count / row.spanHz;
    for (let x = 0; x < width; x += 1) {
      const bin = Math.floor((window.startHz + (x + 0.5) * hertzPerPixel - rowStart) * binsPerHertz);
      if (bin < 0 || bin >= count) continue;
      const level = row.floorDb + (row.bins[bin] ?? 0) * row.stepDb;
      const fraction = (level - range.minDb) * scale;
      const index = fraction <= 0 ? 0 : fraction >= COLOR_STEPS - 1 ? COLOR_STEPS - 1 : Math.round(fraction);
      pixels[offset + x] = table[index] ?? background;
    }
  }
}

/** What the scale routine needs. */
export interface WaterfallAxesOptions {
  readonly width: number;
  readonly height: number;
  readonly colors: PlotColors;
  readonly formatNumber: (value: number, digits: number) => string;
  /** Formats a capture time (microseconds since the epoch) as a clock time. */
  readonly formatClock: (micros: number) => string;
  readonly unitFrequency: string;
}

/** Row ages at which the time scale is labeled, spread over the rows shown. */
export function timeTickAges(shown: number, areaHeight: number): number[] {
  if (shown <= 0) return [];
  const target = Math.max(2, Math.floor(areaHeight / 48));
  const step = Math.max(1, Math.ceil(shown / target));
  const ages: number[] = [];
  for (let age = 0; age < shown; age += step) ages.push(age);
  return ages;
}

/** Draws the frequency scale (the same geometry as the spectrum) and the time scale with clock times, over the image and transparent inside the plot. */
export function drawWaterfallAxes(
  ctx: CanvasRenderingContext2D,
  window: FrequencyWindow | null,
  history: WaterfallHistory,
  shown: number,
  options: WaterfallAxesOptions,
  area: PlotArea = plotArea(options.width, options.height),
): void {
  const { width, height, colors } = options;
  ctx.clearRect(0, 0, width, height);
  ctx.font = '11px ui-monospace, Menlo, Consolas, monospace';
  ctx.lineWidth = 1;

  ctx.textAlign = 'right';
  ctx.textBaseline = 'middle';
  ctx.fillStyle = colors.label;
  for (const age of timeTickAges(shown, area.height)) {
    const row = history.at(age);
    if (row === undefined) continue;
    const y = Math.round(area.y + ((age + 0.5) / shown) * area.height) + 0.5;
    ctx.strokeStyle = colors.axis;
    ctx.beginPath();
    ctx.moveTo(area.x - 4, y);
    ctx.lineTo(area.x, y);
    ctx.stroke();
    ctx.fillText(options.formatClock(row.timeMicros), area.x - 6, y);
  }

  if (window !== null) {
    const target = Math.max(2, Math.floor(area.width / 90));
    const step = niceStep(window.endHz - window.startHz, target);
    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';
    for (const hertz of frequencyTicks(window, target)) {
      const x = Math.round(xOfFrequency(area, window, hertz)) + 0.5;
      ctx.strokeStyle = colors.axis;
      ctx.beginPath();
      ctx.moveTo(x, area.y + area.height);
      ctx.lineTo(x, area.y + area.height + 4);
      ctx.stroke();
      ctx.fillStyle = colors.label;
      ctx.fillText(frequencyLabel(hertz, step, options.formatNumber), x, area.y + area.height + 6);
    }
    ctx.textAlign = 'right';
    ctx.fillText(options.unitFrequency, area.x + area.width, area.y + area.height + 18);
  }
  ctx.strokeStyle = colors.axis;
  ctx.strokeRect(area.x + 0.5, area.y + 0.5, area.width - 1, area.height - 1);
}
