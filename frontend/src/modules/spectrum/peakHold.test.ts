// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { decodeSpectrumFrame } from '../../api/spectrumFrame';
import { encodeFrame, toneBins } from '../../test/spectrumFixtures';
import { findPeaks, noiseFloorDb, PeakHold } from './peakHold';

function frame(bins: number[], extra: { captureMicros?: number; centerHz?: number } = {}) {
  const decoded = decodeSpectrumFrame(encodeFrame({ bins, ...extra }));
  if (decoded === null) throw new Error('bad frame');
  return decoded;
}

describe('peak hold', () => {
  it('keeps the maximum per bin over a sequence of frames', () => {
    const hold = new PeakHold();
    hold.update(frame(toneBins(16, 3, -30)));
    hold.update(frame(toneBins(16, 9, -40)));
    hold.update(frame(toneBins(16, 3, -50)));
    expect(hold.levels[3]).toBeCloseTo(-30);
    expect(hold.levels[9]).toBeCloseTo(-40);
    expect(hold.levels[0]).toBeCloseTo(-80);
  });

  it('falls by the decay rate times the elapsed capture time, never below the new level', () => {
    const hold = new PeakHold();
    hold.decayDbPerSecond = 10;
    const t0 = 1_700_000_000_000_000;
    hold.update(frame(toneBins(8, 2, -30), { captureMicros: t0 }));
    hold.update(frame(toneBins(8, 5, -80), { captureMicros: t0 + 2_000_000 }));
    expect(hold.levels[2]).toBeCloseTo(-50);
    expect(hold.levels[0]).toBeCloseTo(-80);
  });

  it('resets on a change of center or bin count and on request', () => {
    const hold = new PeakHold();
    hold.update(frame(toneBins(8, 2, -30)));
    hold.update(frame(toneBins(8, 5, -60), { centerHz: 100_000_000 }));
    expect(hold.levels[2]).toBeCloseTo(-80);
    expect(hold.levels[5]).toBeCloseTo(-60);
    hold.update(frame(toneBins(16, 5, -60), { centerHz: 100_000_000 }));
    expect(hold.levels).toHaveLength(16);
    const before = hold.version;
    hold.reset();
    expect(hold.empty).toBe(true);
    expect(hold.version).toBeGreaterThan(before);
  });
});

describe('peak finder', () => {
  const geometry = { centerHz: 100_000_000, spanHz: 1_000_000, fftBins: 100 };
  const levels = (entries: Record<number, number>) => Array.from({ length: 100 }, (_, i) => entries[i] ?? -80);

  it('estimates the noise floor as the median', () => {
    expect(noiseFloorDb(levels({ 10: -20 }))).toBe(-80);
  });

  it('lists the strongest local maxima above the threshold, strongest first, with frequencies', () => {
    const peaks = findPeaks(levels({ 20: -40, 60: -30, 80: -75 }), geometry, { count: 5, minSeparationBins: 3, thresholdDb: 10 });
    expect(peaks.map((peak) => peak.index)).toEqual([60, 20]);
    expect(peaks[0]?.levelDb).toBe(-30);
    expect(peaks[0]?.frequencyHz).toBeCloseTo(100_000_000 + (60.5 / 100 - 0.5) * 1_000_000 - 5_000);
  });

  it('keeps the minimum separation and the count limit', () => {
    const data = levels({ 20: -40, 22: -45, 50: -50, 70: -55 });
    const near = findPeaks(data, geometry, { count: 5, minSeparationBins: 5, thresholdDb: 10 });
    expect(near.map((peak) => peak.index)).toEqual([20, 50, 70]);
    const few = findPeaks(data, geometry, { count: 2, minSeparationBins: 5, thresholdDb: 10 });
    expect(few.map((peak) => peak.index)).toEqual([20, 50]);
  });

  it('finds nothing in a flat spectrum', () => {
    expect(findPeaks(levels({}), geometry, { count: 5, minSeparationBins: 3, thresholdDb: 10 })).toEqual([]);
  });
});
