// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { decodeSpectrumFrame, type SpectrumFrame } from '../../api/spectrumFrame';
import { encodeFrame } from '../../test/spectrumFixtures';
import { autoScale, DEFAULT_DISPLAY, parseDisplay, waterfallLevels } from './displaySettings';

/** A frame with the noise floor estimate of the server, or one of an older server without it (the median is used). */
function frameOf(bins: number[], noiseFloorDb?: number): SpectrumFrame {
  const frame = decodeSpectrumFrame(encodeFrame(noiseFloorDb === undefined ? { bins, version: 1 } : { bins, noiseFloorDb }));
  if (frame === null) throw new Error('frame not decoded');
  return frame;
}

describe('the stored display settings', () => {
  it('reads what was stored and replaces each value that is not valid by its default', () => {
    const stored = parseDisplay({
      scale: { referenceDb: -30, rangeDb: 70 },
      smoothing: { attackMs: 10, decayMs: 99_999 },
      palette: 'custom',
      customColors: { background: '#000000', trace: 'red' },
      fill: false,
      colorMap: 'nope',
      levels: { minDb: -50, maxDb: -55 },
      rowsPerSecond: 7,
      lineHeight: 2,
      scaleChosen: true,
    });
    expect(stored.scale).toEqual({ referenceDb: -30, rangeDb: 70 });
    expect(stored.smoothing).toEqual(DEFAULT_DISPLAY.smoothing);
    expect(stored.palette).toBe('custom');
    expect(stored.customColors.background).toBe('#000000');
    expect(stored.customColors.trace).toBe(DEFAULT_DISPLAY.customColors.trace);
    expect(stored.fill).toBe(false);
    expect(stored.colorMap).toBe(DEFAULT_DISPLAY.colorMap);
    expect(stored.levels.maxDb - stored.levels.minDb).toBeGreaterThanOrEqual(10);
    expect(stored.rowsPerSecond).toBe(DEFAULT_DISPLAY.rowsPerSecond);
    expect(stored.lineHeight).toBe(2);
    expect(stored.scaleChosen).toBe(true);
    expect(parseDisplay('garbage')).toBe(DEFAULT_DISPLAY);
    expect(parseDisplay({ scale: { referenceDb: 500, rangeDb: 70 } }).scale).toEqual(DEFAULT_DISPLAY.scale);
  });

  it('gives the waterfall the spectrum scale when its levels follow it', () => {
    const settings = { ...DEFAULT_DISPLAY, scale: { referenceDb: -20, rangeDb: 80 }, levelsFollowScale: true };
    expect(waterfallLevels(settings)).toEqual({ minDb: -100, maxDb: -20 });
    expect(waterfallLevels({ ...settings, levelsFollowScale: false })).toEqual(settings.levels);
  });
});

describe('the automatic scale', () => {
  it('puts the top above the peak and the bottom under the noise, and the waterfall around the noise', () => {
    // Floor -120 dB, step 0.5 dB: noise at 100 (-70 dB), one signal at 150 (-45 dB).
    const bins = new Array<number>(64).fill(100);
    bins[20] = 150;
    const fit = autoScale(frameOf(bins));
    expect(fit.scale.referenceDb).toBe(-30);
    expect(fit.scale.referenceDb - fit.scale.rangeDb).toBe(-90);
    expect(fit.levels.minDb).toBe(-75);
    expect(fit.levels.maxDb).toBe(-45);
  });

  it('uses the noise floor the frame carries, and keeps a wide enough waterfall range', () => {
    const fit = autoScale(frameOf(new Array<number>(16).fill(100), -80));
    expect(fit.levels.minDb).toBe(-85);
    expect(fit.levels.maxDb).toBe(-60);
    expect(fit.scale.rangeDb).toBeGreaterThanOrEqual(20);
  });
});
