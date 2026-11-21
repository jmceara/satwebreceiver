// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { decodeSpectrumFrame, type SpectrumFrame } from '../api/spectrumFrame';
import { encodeFrame } from '../test/spectrumFixtures';
import {
  COLOR_MAPS,
  COLOR_STEPS,
  WaterfallHistory,
  clampRange,
  colorIndex,
  colorTable,
  paintWaterfall,
  rowsInImage,
  scrollWaterfall,
  rowBinAt,
  timeTickAges,
  zoomWindow,
} from './waterfallPlot';

function frame(micros: number, bins: number[], extra: { centerHz?: number; spanHz?: number } = {}): SpectrumFrame {
  const decoded = decodeSpectrumFrame(encodeFrame({ bins, captureMicros: micros, ...extra }));
  if (decoded === null) throw new Error('frame did not decode');
  return decoded;
}

const SECOND = 1_000_000;

describe('color maps', () => {
  it('has a table of 256 opaque colors for every map, from the first stop to the last', () => {
    for (const name of COLOR_MAPS) {
      const table = colorTable(name);
      expect(table).toHaveLength(COLOR_STEPS);
      for (const word of table) expect(word >>> 24).toBe(255);
    }
    const gray = colorTable('grayscale');
    expect(gray[0]).toBe(0xff000000);
    expect(gray[255]).toBe(0xffffffff);
    expect((gray[128] ?? 0) & 0xff).toBeGreaterThan(120);
    expect((gray[128] ?? 0) & 0xff).toBeLessThan(136);
  });

  it('maps a level to an index, clamped to the range', () => {
    const range = { minDb: -100, maxDb: -40 };
    expect(colorIndex(-120, range)).toBe(0);
    expect(colorIndex(-100, range)).toBe(0);
    expect(colorIndex(-70, range)).toBe(128);
    expect(colorIndex(-40, range)).toBe(255);
    expect(colorIndex(0, range)).toBe(255);
    expect(colorIndex(Number.NaN, range)).toBe(0);
  });

  it('keeps the range valid and at least 10 dB wide', () => {
    expect(clampRange({ minDb: -50, maxDb: -55 }, 'min')).toEqual({ minDb: -50, maxDb: -40 });
    expect(clampRange({ minDb: -50, maxDb: -55 }, 'max')).toEqual({ minDb: -65, maxDb: -55 });
    expect(clampRange({ minDb: -300, maxDb: 40 }, 'min')).toEqual({ minDb: -140, maxDb: 0 });
  });
});

describe('the history', () => {
  it('is bounded: the oldest rows are dropped and the newest is at age 0', () => {
    const history = new WaterfallHistory(3, 1000);
    for (let i = 0; i < 5; i += 1) history.push(frame(i * 10_000, [i, i, i, i]));
    expect(history.length).toBe(3);
    expect(history.capacity).toBe(3);
    expect(history.at(0)?.bins[0]).toBe(4);
    expect(history.at(2)?.bins[0]).toBe(2);
    expect(history.at(3)).toBeUndefined();
  });

  it('does not keep the message of the frame: a row is a copy', () => {
    const history = new WaterfallHistory(2, 1000);
    const source = frame(0, [1, 2, 3, 4]);
    history.push(source);
    source.bins.fill(9);
    expect(Array.from(history.at(0)?.bins ?? [])).toEqual([1, 2, 3, 4]);
  });

  it('adds rows no faster than the row rate, whatever the frame rate', () => {
    const history = new WaterfallHistory(100, 2);
    let kept = 0;
    // 20 frames per second for 5 seconds.
    for (let i = 0; i < 100; i += 1) if (history.push(frame(i * 50_000, [0, 0]))) kept += 1;
    expect(kept).toBe(10);
    history.setRowsPerSecond(10);
    expect(history.push(frame(100 * 50_000, [0, 0]))).toBe(true);
    expect(history.push(frame(100 * 50_000 + 50_000, [0, 0]))).toBe(false);
  });

  it('restarts the pacing when the capture clock goes back', () => {
    const history = new WaterfallHistory(10, 1);
    history.push(frame(100 * SECOND, [0]));
    expect(history.push(frame(1 * SECOND, [0]))).toBe(true);
  });

  it('takes every frame as a row with a rate of zero, and counts the rows added', () => {
    const history = new WaterfallHistory(100, 0);
    for (let i = 0; i < 10; i += 1) expect(history.push(frame(i, [0]))).toBe(true);
    expect(history.pushed).toBe(10);
    history.clear();
    expect(history.pushed).toBe(10);
    expect(history.length).toBe(0);
  });

  it('resizes keeping the newest rows, and clears', () => {
    const history = new WaterfallHistory(5, 1000);
    for (let i = 0; i < 5; i += 1) history.push(frame(i * 10_000, [i]));
    const before = history.version;
    history.resize(2);
    expect(history.length).toBe(2);
    expect(history.at(0)?.bins[0]).toBe(4);
    expect(history.at(1)?.bins[0]).toBe(3);
    expect(history.version).toBeGreaterThan(before);
    history.push(frame(100_000, [7]));
    expect(history.at(0)?.bins[0]).toBe(7);
    expect(history.at(1)?.bins[0]).toBe(4);
    history.resize(6);
    expect(history.at(1)?.bins[0]).toBe(4);
    history.clear();
    expect(history.length).toBe(0);
    expect(history.at(0)).toBeUndefined();
  });
});

describe('zoom', () => {
  const full = { startHz: 136_300_000, endHz: 138_700_000 };

  it('shows 1/factor of the window, placed by the position', () => {
    expect(zoomWindow(full, { factor: 1, position: 0.3 })).toEqual(full);
    const mid = zoomWindow(full, { factor: 4, position: 0.5 });
    expect(mid.endHz - mid.startHz).toBeCloseTo(600_000);
    expect((mid.startHz + mid.endHz) / 2).toBeCloseTo(137_500_000);
    expect(zoomWindow(full, { factor: 4, position: 0 }).startHz).toBe(full.startHz);
    expect(zoomWindow(full, { factor: 4, position: 1 }).endHz).toBeCloseTo(full.endHz);
    expect(zoomWindow(full, { factor: 4, position: 9 }).endHz).toBeCloseTo(full.endHz);
  });

  it('finds the bin of a row under a frequency', () => {
    const history = new WaterfallHistory(1, 1000);
    history.push(frame(0, [0, 0, 0, 0], { centerHz: 100_000_000, spanHz: 4_000_000 }));
    const row = history.at(0);
    if (row === undefined) throw new Error('no row');
    expect(rowBinAt(row, 98_500_000)).toBe(0);
    expect(rowBinAt(row, 100_500_000)).toBe(2);
    expect(rowBinAt(row, 101_999_999)).toBe(3);
    expect(rowBinAt(row, 102_000_000)).toBe(-1);
    expect(rowBinAt(row, 97_000_000)).toBe(-1);
  });
});

describe('painting', () => {
  const table = colorTable('grayscale');
  const range = { minDb: -120, maxDb: -20 };
  const whole = { startHz: 136_300_000, endHz: 138_700_000 };

  it('draws the newest row at the top and places each pixel by frequency', () => {
    const history = new WaterfallHistory(4, 1000);
    // Floor -120 dB and step 0.5: value 0 is -120 dB (black), 200 is -20 dB (white).
    history.push(frame(0, [0, 0, 0, 0]));
    history.push(frame(10_000, [0, 200, 0, 200]));
    const pixels = new Uint32Array(4 * 2);
    paintWaterfall(pixels, 4, 2, history, 1, whole, range, table);
    expect(Array.from(pixels.slice(0, 4))).toEqual([table[0], table[255], table[0], table[255]]);
    expect(Array.from(pixels.slice(4, 8))).toEqual([table[0], table[0], table[0], table[0]]);
  });

  it('zooms in frequency over the bins received', () => {
    const history = new WaterfallHistory(1, 1000);
    history.push(frame(0, [0, 200, 0, 0, 0, 0, 0, 0]));
    const pixels = new Uint32Array(2);
    // Inside the second bin only: 136.6 to 136.9 MHz.
    paintWaterfall(pixels, 2, 1, history, 1, { startHz: 136_600_000, endHz: 136_900_000 }, range, table);
    expect(Array.from(pixels)).toEqual([table[255], table[255]]);
  });

  it('keeps the strongest bin of a pixel when the bins outnumber the pixels', () => {
    const history = new WaterfallHistory(1, 1000);
    // Eight bins on two pixels: a narrow signal in the third bin still lights the first pixel.
    history.push(frame(0, [0, 0, 200, 0, 0, 0, 0, 0]));
    const pixels = new Uint32Array(2);
    paintWaterfall(pixels, 2, 1, history, 1, whole, range, table);
    expect(Array.from(pixels)).toEqual([table[255], table[0]]);
  });

  it('never stretches the rows received: each is one line tall and the lines not yet received keep the first color', () => {
    const history = new WaterfallHistory(4, 1000);
    history.push(frame(0, [200, 200]));
    const pixels = new Uint32Array(2 * 4);
    paintWaterfall(pixels, 2, 4, history, 1, whole, range, table);
    expect(Array.from(pixels.slice(0, 2))).toEqual([table[255], table[255]]);
    expect(Array.from(pixels.slice(2))).toEqual(new Array<number>(6).fill(table[0] ?? 0));
  });

  it('draws a row over the chosen line height', () => {
    const history = new WaterfallHistory(4, 1000);
    history.push(frame(0, [200, 200]));
    const pixels = new Uint32Array(2 * 4);
    paintWaterfall(pixels, 2, 4, history, 3, whole, range, table);
    expect(Array.from(pixels.slice(0, 6))).toEqual(new Array<number>(6).fill(table[255] ?? 0));
    expect(Array.from(pixels.slice(6))).toEqual([table[0], table[0]]);
  });

  it('scrolls the image down and paints only the new rows at the top', () => {
    const history = new WaterfallHistory(8, 0);
    history.push(frame(0, [200, 0]));
    const pixels = new Uint32Array(2 * 3);
    paintWaterfall(pixels, 2, 3, history, 1, whole, range, table);
    history.push(frame(1, [0, 200]));
    scrollWaterfall(pixels, 2, 3, history, 1, 1, whole, range, table);
    expect(Array.from(pixels.slice(0, 2))).toEqual([table[0], table[255]]);
    expect(Array.from(pixels.slice(2, 4))).toEqual([table[255], table[0]]);
    expect(Array.from(pixels.slice(4, 6))).toEqual([table[0], table[0]]);
    // The same image as a whole repaint.
    const repainted = new Uint32Array(2 * 3);
    paintWaterfall(repainted, 2, 3, history, 1, whole, range, table);
    expect(Array.from(pixels)).toEqual(Array.from(repainted));
  });

  it('labels the time scale over the rows received only', () => {
    expect(timeTickAges(0, 300, 1)).toEqual([]);
    const ages = timeTickAges(100, 300, 1);
    expect(ages[0]).toBe(0);
    expect(ages.length).toBeGreaterThanOrEqual(2);
    expect(ages.every((age) => age < 100)).toBe(true);
    // Taller lines: fewer rows fill the image, labels stay about 48 pixels apart.
    expect(timeTickAges(1000, 300, 4).every((age) => age * 4 < 300)).toBe(true);
    expect(rowsInImage(300, 4)).toBe(75);
  });
});
