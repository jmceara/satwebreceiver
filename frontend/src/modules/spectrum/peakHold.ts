// SPDX-License-Identifier: GPL-3.0-or-later

import { binFrequencyHz, binLevelDb, type SpectrumFrame } from '../../api/spectrumFrame';

/** Peak hold and peak identification over spectrum frames; pure, independent of rendering. */

/** The maximum level per bin since the last reset, in dBFS, at the resolution of the received bins. */
export class PeakHold {
  levels = new Float32Array(0);
  centerHz = Number.NaN;
  spanHz = Number.NaN;
  fftBins = 0;
  /** Incremented at every change, so a drawing layer can tell whether it is up to date. */
  version = 0;
  /** Decay in decibels per second; `0` holds the peaks until a reset. */
  decayDbPerSecond = 0;
  private lastMicros: number | null = null;

  /** Whether frames are being folded in (the owner turns it on with the display). */
  collecting = false;

  /** Starts or stops collecting, clearing the trace either way. */
  start(collect: boolean): void {
    this.reset();
    this.collecting = collect;
  }

  setDecay(decibelsPerSecond: number): void {
    this.decayDbPerSecond = decibelsPerSecond;
  }

  /** Clears the trace. */
  reset(): void {
    this.levels = new Float32Array(0);
    this.centerHz = Number.NaN;
    this.spanHz = Number.NaN;
    this.fftBins = 0;
    this.lastMicros = null;
    this.version += 1;
  }

  get empty(): boolean {
    return this.levels.length === 0;
  }

  /**
   * Folds a frame in. A change of center frequency, span or bin count resets the trace first, since
   * the bins no longer stand for the same frequencies. With decay, the held level first falls by
   * the rate times the capture time elapsed since the previous frame.
   */
  update(frame: SpectrumFrame): void {
    const count = frame.bins.length;
    if (
      this.levels.length !== count ||
      this.centerHz !== frame.centerHz ||
      this.spanHz !== frame.spanHz ||
      this.fftBins !== frame.fftBins
    ) {
      this.reset();
      this.levels = new Float32Array(count).fill(Number.NEGATIVE_INFINITY);
      this.centerHz = frame.centerHz;
      this.spanHz = frame.spanHz;
      this.fftBins = frame.fftBins;
    }
    const elapsed = this.lastMicros === null ? 0 : Math.max(0, (frame.captureMicros - this.lastMicros) / 1e6);
    const fall = this.decayDbPerSecond * elapsed;
    this.lastMicros = frame.captureMicros;
    const { levels } = this;
    for (let i = 0; i < count; i += 1) {
      const level = binLevelDb(frame, frame.bins[i] ?? 0);
      const held = (levels[i] ?? Number.NEGATIVE_INFINITY) - fall;
      levels[i] = level > held ? level : held;
    }
    this.version += 1;
  }
}

export interface Peak {
  readonly index: number;
  readonly frequencyHz: number;
  readonly levelDb: number;
}

export interface PeakOptions {
  /** How many peaks at most. */
  readonly count: number;
  /** Peaks must be at least this far, in bins, from a stronger one. */
  readonly minSeparationBins: number;
  /** A peak must stand this many decibels above the noise floor estimate. */
  readonly thresholdDb: number;
}

/** Noise floor estimate: the median level of the bins (signals occupy a minority of the span). */
export function noiseFloorDb(levels: ArrayLike<number>): number {
  const sorted = Array.from(levels)
    .filter((value) => Number.isFinite(value))
    .sort((a, b) => a - b);
  if (sorted.length === 0) return Number.NaN;
  return sorted[Math.floor(sorted.length / 2)] ?? Number.NaN;
}

/**
 * The strongest local maxima of `levels`, strongest first: above the noise floor estimate plus the
 * threshold, and at least `minSeparationBins` from any stronger one already chosen.
 */
export function findPeaks(
  levels: ArrayLike<number>,
  geometry: Pick<SpectrumFrame, 'centerHz' | 'spanHz' | 'fftBins'>,
  options: PeakOptions,
): Peak[] {
  const count = levels.length;
  const floor = noiseFloorDb(levels);
  if (Number.isNaN(floor)) return [];
  const limit = floor + options.thresholdDb;
  const candidates: number[] = [];
  for (let i = 0; i < count; i += 1) {
    const value = levels[i] ?? Number.NEGATIVE_INFINITY;
    if (!(value >= limit)) continue;
    const left = i > 0 ? (levels[i - 1] ?? Number.NEGATIVE_INFINITY) : Number.NEGATIVE_INFINITY;
    const right = i < count - 1 ? (levels[i + 1] ?? Number.NEGATIVE_INFINITY) : Number.NEGATIVE_INFINITY;
    if (value > left && value >= right) candidates.push(i);
  }
  candidates.sort((a, b) => (levels[b] ?? 0) - (levels[a] ?? 0) || a - b);
  const chosen: number[] = [];
  for (const index of candidates) {
    if (chosen.length >= options.count) break;
    if (chosen.every((other) => Math.abs(other - index) >= options.minSeparationBins)) chosen.push(index);
  }
  const bins = { length: count };
  return chosen.map((index) => ({
    index,
    frequencyHz: binFrequencyHz({ ...geometry, bins }, index),
    levelDb: levels[index] ?? Number.NaN,
  }));
}
