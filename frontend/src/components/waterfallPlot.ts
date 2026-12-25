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
 * The image scrolls like the waterfall of a desktop SDR receiver: each new row pushes the image down
 * by its line height and is painted at the top, and the lines not yet received keep the first color
 * of the map, so the image is never stretched while the history fills.
 */

/** Rows kept: more than the image lines of a tall screen, so the image is always full once enough rows came. */
export const DEFAULT_HISTORY = 2048;
/** Rows added per second, from which the operator chooses; `0` adds every frame (one row per spectrum frame). */
export const ROW_RATE_CHOICES = [0, 30, 20, 10, 5, 2, 1] as const;
export const DEFAULT_ROW_RATE = 0;
/** Frequency zoom factors of both plots; the span shown is the span of the receiver divided by the factor. */
export const ZOOM_CHOICES = [1, 2, 4, 8, 16] as const;
/** Image lines per row, from which the operator chooses: a taller line scrolls faster and shows less time. */
export const LINE_HEIGHT_CHOICES = [1, 2, 3, 4] as const;
export const DEFAULT_LINE_HEIGHT = 1;

/** The level range painted: `minDb` is the first color, `maxDb` the last. */
export interface LevelRange {
  readonly minDb: number;
  readonly maxDb: number;
}
export const DEFAULT_LEVEL_RANGE: LevelRange = { minDb: -90, maxDb: -40 };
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
 * times the bins of a row. With a row rate, a row is added only when `1 / rowsPerSecond` has passed
 * since the last one; with `0` every frame is a row. `version` changes with every change and
 * `pushed` counts the rows added, so a painter knows whether only new rows came (it scrolls) or
 * something else changed (it repaints).
 */
export class WaterfallHistory {
  private rows: (WaterfallRow | undefined)[];
  private head = 0;
  private stored = 0;
  private lastMicros = Number.NEGATIVE_INFINITY;
  private versionValue = 0;
  private pushedValue = 0;
  private rate: number;

  constructor(capacity: number = DEFAULT_HISTORY, rowsPerSecond: number = DEFAULT_ROW_RATE) {
    this.rows = new Array<WaterfallRow | undefined>(Math.max(1, capacity));
    this.rate = rowsPerSecond <= 0 ? 0 : Math.max(0.1, rowsPerSecond);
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
  /** Rows added since the history was created. */
  get pushed(): number {
    return this.pushedValue;
  }
  get rowsPerSecond(): number {
    return this.rate;
  }

  /** Changes the most rows added per second (`0`: every frame). */
  setRowsPerSecond(value: number): void {
    this.rate = value <= 0 ? 0 : Math.max(0.1, value);
  }

  /** Adds the frame as the newest row unless it comes sooner than the row rate allows. Returns whether it was kept. */
  push(frame: SpectrumFrame): boolean {
    const interval = this.rate <= 0 ? 0 : 1e6 / this.rate;
    // A clock that goes back (a new capture session) restarts the pacing instead of freezing it.
    if (frame.captureMicros < this.lastMicros) this.lastMicros = Number.NEGATIVE_INFINITY;
    // One microsecond of slack: frame timestamps are quantized.
    if (interval > 0 && frame.captureMicros - this.lastMicros < interval - 1) return false;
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
    this.pushedValue += 1;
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
export type ColorMapName = 'receiver' | 'classic' | 'viridis' | 'heat' | 'grayscale';
/** The maps a person may pick; `station` is the one dashboard style C draws with. */
export const COLOR_MAPS: readonly ColorMapName[] = ['receiver', 'classic', 'viridis', 'heat', 'grayscale'];
export const DEFAULT_COLOR_MAP: ColorMapName = 'receiver';

type Stop = readonly [number, number, number];
const STOPS: Record<ColorMapName | 'station', readonly Stop[]> = {
  // The map of a desktop SDR receiver: the noise in deep blue, signals through cyan and yellow to red.
  receiver: [
    [0, 0, 40],
    [0, 20, 150],
    [0, 110, 255],
    [0, 230, 255],
    [255, 255, 0],
    [255, 120, 0],
    [220, 0, 0],
  ],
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
  // The map of the approved mockup of dashboard style C (task 414): dark teal to a pale rose.
  station: [
    [10, 18, 44],
    [24, 57, 80],
    [38, 96, 116],
    [52, 135, 152],
    [148, 174, 188],
    [244, 213, 224],
  ],
};

/** Entries of a color table. */
export const COLOR_STEPS = 256;

/** The table of a map: `COLOR_STEPS` colors as packed words (little endian bytes R, G, B, A). */
export function colorTable(name: ColorMapName | 'station'): Uint32Array {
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

/** The CSS color of an entry of a table (for the color bar of the display dialog). */
export function cssColorOf(word: number): string {
  return `rgb(${String(word & 255)}, ${String((word >>> 8) & 255)}, ${String((word >>> 16) & 255)})`;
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

/**
 * Paints one row into `lines` image lines from line `y` (clipped to the image). Each pixel column takes the
 * strongest bin of the row under it (a narrow signal is never dropped when the bins outnumber the pixels), or the
 * nearest bin when the pixels outnumber the bins; pixels outside the row, and a missing row, take the first color of
 * the map. Allocates nothing.
 */
export function paintRow(
  pixels: Uint32Array,
  width: number,
  height: number,
  y: number,
  lines: number,
  row: WaterfallRow | undefined,
  window: FrequencyWindow,
  range: LevelRange,
  table: Uint32Array,
): void {
  const first = Math.max(0, y);
  const last = Math.min(height, y + lines);
  if (first >= last || width <= 0) return;
  const background = table[0] ?? 0;
  const offset = first * width;
  if (row === undefined) {
    pixels.fill(background, offset, offset + width);
  } else {
    const count = row.bins.length;
    const rowStart = row.centerHz - row.spanHz / 2;
    const binsPerHertz = count / row.spanHz;
    const binsPerPixel = ((window.endHz - window.startHz) / width) * binsPerHertz;
    const startBin = (window.startHz - rowStart) * binsPerHertz;
    const scale = (COLOR_STEPS - 1) / (range.maxDb - range.minDb);
    const { bins, floorDb, stepDb } = row;
    for (let x = 0; x < width; x += 1) {
      const from = startBin + x * binsPerPixel;
      const low = Math.floor(from);
      const high = Math.max(low + 1, Math.floor(from + binsPerPixel));
      if (high <= 0 || low >= count) {
        pixels[offset + x] = background;
        continue;
      }
      let value = 0;
      for (let bin = Math.max(0, low); bin < Math.min(count, high); bin += 1) {
        const v = bins[bin] ?? 0;
        if (v > value) value = v;
      }
      const fraction = (floorDb + value * stepDb - range.minDb) * scale;
      const index = fraction <= 0 ? 0 : fraction >= COLOR_STEPS - 1 ? COLOR_STEPS - 1 : Math.round(fraction);
      pixels[offset + x] = table[index] ?? background;
    }
  }
  for (let line = first + 1; line < last; line += 1) pixels.copyWithin(line * width, offset, offset + width);
}

/** Rows that fill an image of `height` lines at `lineHeight` lines per row. */
export function rowsInImage(height: number, lineHeight: number): number {
  return Math.ceil(height / Math.max(1, lineHeight));
}

/**
 * Paints the whole image: the newest row at the top, each row `lineHeight` lines tall, the lines not yet received in
 * the first color of the map. The image is full from the first frame on: the few rows received are never stretched
 * over the height.
 */
export function paintWaterfall(
  pixels: Uint32Array,
  width: number,
  height: number,
  history: WaterfallHistory,
  lineHeight: number,
  window: FrequencyWindow,
  range: LevelRange,
  table: Uint32Array,
): void {
  const step = Math.max(1, lineHeight);
  const rows = rowsInImage(height, step);
  for (let age = 0; age < rows; age += 1) {
    paintRow(pixels, width, height, age * step, step, history.at(age), window, range, table);
  }
}

/**
 * Scrolls the image down by `added` rows and paints the new rows at the top: a new row costs one copy of the image
 * and one row painted, whatever the height. `added` at or above the rows of the image repaints it all.
 */
export function scrollWaterfall(
  pixels: Uint32Array,
  width: number,
  height: number,
  history: WaterfallHistory,
  added: number,
  lineHeight: number,
  window: FrequencyWindow,
  range: LevelRange,
  table: Uint32Array,
): void {
  const step = Math.max(1, lineHeight);
  if (added <= 0) return;
  if (added >= rowsInImage(height, step)) {
    paintWaterfall(pixels, width, height, history, step, window, range, table);
    return;
  }
  const shift = added * step * width;
  pixels.copyWithin(shift, 0, width * height - shift);
  for (let age = 0; age < added; age += 1) {
    paintRow(pixels, width, height, age * step, step, history.at(age), window, range, table);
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

/** Row ages at which the time scale is labeled: about one label every 48 pixels, over the rows received. */
export function timeTickAges(stored: number, areaHeight: number, lineHeight: number): number[] {
  const step = Math.max(1, lineHeight);
  const rows = Math.min(stored, rowsInImage(areaHeight, step));
  if (rows <= 0) return [];
  const every = Math.max(1, Math.round(48 / step));
  const ages: number[] = [];
  for (let age = 0; age < rows; age += every) ages.push(age);
  return ages;
}

/**
 * Draws the margins in the plot background, the frequency scale (the same geometry as the spectrum) and the time
 * scale with clock times; transparent inside the plot, where the image is.
 */
export function drawWaterfallAxes(
  ctx: CanvasRenderingContext2D,
  window: FrequencyWindow | null,
  history: WaterfallHistory,
  lineHeight: number,
  options: WaterfallAxesOptions,
  area: PlotArea = plotArea(options.width, options.height),
): void {
  const { width, height, colors } = options;
  const step = Math.max(1, lineHeight);
  ctx.clearRect(0, 0, width, height);
  ctx.fillStyle = colors.background;
  ctx.fillRect(0, 0, width, area.y);
  ctx.fillRect(0, area.y + area.height, width, height - area.y - area.height);
  ctx.fillRect(0, area.y, area.x, area.height);
  ctx.fillRect(area.x + area.width, area.y, width - area.x - area.width, area.height);
  ctx.font = '11px ui-monospace, Menlo, Consolas, monospace';
  ctx.lineWidth = 1;

  ctx.textAlign = 'right';
  ctx.textBaseline = 'middle';
  ctx.fillStyle = colors.label;
  for (const age of timeTickAges(history.length, area.height, step)) {
    const row = history.at(age);
    if (row === undefined) continue;
    const y = Math.round(area.y + (age + 0.5) * step) + 0.5;
    if (y > area.y + area.height) break;
    ctx.strokeStyle = colors.axis;
    ctx.beginPath();
    ctx.moveTo(area.x - 4, y);
    ctx.lineTo(area.x, y);
    ctx.stroke();
    ctx.fillText(options.formatClock(row.timeMicros), area.x - 6, y);
  }

  if (window !== null) {
    const target = Math.max(2, Math.floor(area.width / 90));
    const tickStep = niceStep(window.endHz - window.startHz, target);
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
      ctx.fillText(frequencyLabel(hertz, tickStep, options.formatNumber), x, area.y + area.height + 6);
    }
    ctx.textAlign = 'right';
    ctx.fillText(options.unitFrequency, area.x + area.width, area.y + area.height + 18);
  }
  ctx.strokeStyle = colors.axis;
  ctx.strokeRect(area.x + 0.5, area.y + 0.5, area.width - 1, area.height - 1);
}
