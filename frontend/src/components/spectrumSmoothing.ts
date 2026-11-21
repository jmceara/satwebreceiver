// SPDX-License-Identifier: GPL-3.0-or-later

import { binLevelDb, type SpectrumFrame } from '../api/spectrumFrame';

/**
 * Smoothing of the trace in the browser, like the attack and decay of a desktop SDR receiver: each bin of the drawn
 * trace moves toward the level of the latest frame with a time constant, short when the level rises (attack) and
 * longer when it falls (decay). It runs at the display rate, so the trace moves smoothly between frames that arrive
 * a dozen times a second. It changes only what is drawn; the measurements use the frames as received.
 */

/** Time constants of the smoothing, milliseconds; `0` follows the frames as they come. */
export interface Smoothing {
  readonly attackMs: number;
  readonly decayMs: number;
}

export const SMOOTHING_LIMITS = { min: 0, max: 2000 } as const;

/** Named choices of the display dialog. */
export const SMOOTHING_PRESETS = {
  off: { attackMs: 0, decayMs: 0 },
  light: { attackMs: 40, decayMs: 200 },
  medium: { attackMs: 80, decayMs: 500 },
  strong: { attackMs: 150, decayMs: 1200 },
} as const satisfies Record<string, Smoothing>;
export type SmoothingPreset = keyof typeof SMOOTHING_PRESETS;
export const DEFAULT_SMOOTHING: Smoothing = SMOOTHING_PRESETS.medium;

/** The preset whose constants these are, or `custom`. */
export function presetOf(smoothing: Smoothing): SmoothingPreset | 'custom' {
  for (const [name, preset] of Object.entries(SMOOTHING_PRESETS)) {
    if (preset.attackMs === smoothing.attackMs && preset.decayMs === smoothing.decayMs) return name as SmoothingPreset;
  }
  return 'custom';
}

/** Below this difference, decibels, a bin has reached its target. */
const SETTLED_DB = 0.01;

/**
 * The smoothed trace of a receiver: the target (the levels of the latest frame, dBFS) and the levels drawn. A frame of
 * another geometry (bins, center or span) replaces the trace at once, so a retune never sweeps across the plot.
 * Allocates only when the number of bins changes.
 */
export class TraceSmoother {
  private target = new Float32Array(0);
  private drawn = new Float32Array(0);
  private frame: SpectrumFrame | null = null;
  private settled = true;
  private versionValue = 0;
  centerHz = 0;
  spanHz = 0;
  fftBins = 0;

  /** The levels to draw, dBFS, one per bin. */
  get levels(): Float32Array {
    return this.drawn;
  }
  /** Changes whenever the levels change. */
  get version(): number {
    return this.versionValue;
  }
  /** Whether a frame was received. */
  get ready(): boolean {
    return this.frame !== null;
  }

  /** Takes the levels of a frame as the new target; does nothing for the frame already taken. */
  setFrame(frame: SpectrumFrame): void {
    if (frame === this.frame) return;
    const count = frame.bins.length;
    const reshaped = count !== this.target.length || frame.centerHz !== this.centerHz || frame.spanHz !== this.spanHz;
    if (count !== this.target.length) {
      this.target = new Float32Array(count);
      this.drawn = new Float32Array(count);
    }
    for (let i = 0; i < count; i += 1) this.target[i] = binLevelDb(frame, frame.bins[i] ?? 0);
    if (reshaped || this.frame === null) this.drawn.set(this.target);
    this.frame = frame;
    this.centerHz = frame.centerHz;
    this.spanHz = frame.spanHz;
    this.fftBins = frame.fftBins;
    this.settled = reshaped;
    this.versionValue += 1;
  }

  /**
   * Moves the drawn levels toward the target for `elapsedMs`. Returns whether anything moved (nothing to redraw
   * otherwise). A time constant of zero jumps to the target.
   */
  step(elapsedMs: number, smoothing: Smoothing): boolean {
    if (this.settled || this.frame === null) return false;
    const elapsed = Math.max(0, elapsedMs);
    const attack = smoothing.attackMs <= 0 ? 1 : 1 - Math.exp(-elapsed / smoothing.attackMs);
    const decay = smoothing.decayMs <= 0 ? 1 : 1 - Math.exp(-elapsed / smoothing.decayMs);
    let moving = false;
    const { target, drawn } = this;
    for (let i = 0; i < drawn.length; i += 1) {
      const current = drawn[i] ?? 0;
      const difference = (target[i] ?? 0) - current;
      if (Math.abs(difference) <= SETTLED_DB) {
        drawn[i] = target[i] ?? 0;
        continue;
      }
      drawn[i] = current + difference * (difference > 0 ? attack : decay);
      moving = true;
    }
    this.settled = !moving;
    this.versionValue += 1;
    return true;
  }

  /** Forgets the trace (another receiver). */
  reset(): void {
    this.frame = null;
    this.target = new Float32Array(0);
    this.drawn = new Float32Array(0);
    this.settled = true;
    this.versionValue += 1;
  }
}
