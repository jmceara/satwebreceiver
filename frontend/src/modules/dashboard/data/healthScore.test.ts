// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { bandOf, computeHealth, type HealthInputs } from './healthScore';

const GOOD: HealthInputs = {
  running: 1,
  packetsReceived: 1000,
  packetsLost: 0,
  lockedShare: 1,
  merDb: 12,
  syncLosses: 0,
  computer: ['ok', 'ok', 'ok', 'ok'],
};

describe('computeHealth', () => {
  it('is 100 when nothing takes a point', () => {
    const result = computeHealth(GOOD);
    expect(result.score).toBe(100);
    expect(result.band).toBe('good');
    expect(result.parts.map((part) => part.points)).toEqual([0, 0, 0, 0, 0]);
  });

  it('takes 1.2 points for each percent of packets lost, up to 40', () => {
    expect(computeHealth({ ...GOOD, packetsReceived: 900, packetsLost: 100 }).parts[0]?.points).toBe(12);
    expect(computeHealth({ ...GOOD, packetsReceived: 10, packetsLost: 990 }).parts[0]?.points).toBe(40);
  });

  it('takes up to 20 points for the part of the time not locked', () => {
    expect(computeHealth({ ...GOOD, lockedShare: 0.5 }).parts[1]?.points).toBe(10);
    expect(computeHealth({ ...GOOD, lockedShare: 0 }).parts[1]?.points).toBe(20);
  });

  it('takes 2.2 points for each dB under the 9 dB reference, up to 20', () => {
    expect(computeHealth({ ...GOOD, merDb: 7 }).parts[2]?.points).toBe(4);
    expect(computeHealth({ ...GOOD, merDb: -5 }).parts[2]?.points).toBe(20);
    expect(computeHealth({ ...GOOD, merDb: 9 }).parts[2]?.points).toBe(0);
  });

  it('does not count the margin without a MER', () => {
    const result = computeHealth({ ...GOOD, merDb: null });
    expect(result.parts[2]?.points).toBeNull();
    expect(result.score).toBe(100);
  });

  it('takes 1.6 points for each synchronisation loss, up to 10', () => {
    expect(computeHealth({ ...GOOD, syncLosses: 2 }).parts[3]?.points).toBe(3);
    expect(computeHealth({ ...GOOD, syncLosses: 40 }).parts[3]?.points).toBe(10);
  });

  it('takes 4 points for a warning and 10 for an error of the computer, up to 10', () => {
    expect(computeHealth({ ...GOOD, computer: ['warning', 'ok'] }).parts[4]?.points).toBe(4);
    expect(computeHealth({ ...GOOD, computer: ['warning', 'warning', 'warning'] }).parts[4]?.points).toBe(10);
    expect(computeHealth({ ...GOOD, computer: ['error'] }).parts[4]?.points).toBe(10);
    expect(computeHealth({ ...GOOD, computer: [] }).parts[4]?.points).toBeNull();
  });

  it('adds up the rounded parts and never goes below 0', () => {
    const result = computeHealth({ running: 1, packetsReceived: 0, packetsLost: 100, lockedShare: 0, merDb: -20, syncLosses: 50, computer: ['error'] });
    expect(result.parts.map((part) => part.points)).toEqual([40, 20, 20, 10, 10]);
    expect(result.score).toBe(0);
    expect(result.band).toBe('poor');
  });

  it('shows no score without a running pipeline, or without data for the loss or the lock', () => {
    expect(computeHealth({ ...GOOD, running: 0 })).toMatchObject({ score: null, reason: 'noPipeline' });
    expect(computeHealth({ ...GOOD, running: null })).toMatchObject({ score: null, reason: 'noPipeline' });
    expect(computeHealth({ ...GOOD, packetsReceived: 0, packetsLost: 0 })).toMatchObject({ score: null, reason: 'noLoss' });
    expect(computeHealth({ ...GOOD, packetsReceived: null })).toMatchObject({ score: null, reason: 'noLoss' });
    expect(computeHealth({ ...GOOD, lockedShare: null })).toMatchObject({ score: null, reason: 'noLock' });
  });

  it('draws the bands at 85 and 50', () => {
    expect([100, 85, 84, 50, 49, 0].map(bandOf)).toEqual(['good', 'good', 'fair', 'fair', 'poor', 'poor']);
  });
});
