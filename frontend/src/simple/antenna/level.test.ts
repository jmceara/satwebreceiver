// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { AlignmentSignal } from '../../api/types';
import { SYMBOLS_PER_FRAME } from '../../modules/antenna-alignment/fieldQuality';
import { aimOf, bearing, compassPoint, heightWord, isRight } from './aim';
import { levelOf, NO_LEVEL } from './level';

const decoder = (corrections: number | null, state = 'available') =>
  ({ decoder: { state, channelErrorRatePercent: { value: corrections === null ? null : (100 * corrections) / SYMBOLS_PER_FRAME } } }) as unknown as AlignmentSignal;

describe('the strength of the signal', () => {
  it('never lets the word, the percentage and the corrections disagree', () => {
    for (let corrections = 0; corrections <= 2_100; corrections += 1) {
      const level = levelOf(decoder(corrections), true);
      expect(level.word === 'none').toBe(level.percent === 0);
      expect(level.corrections === null).toBe(level.word === 'none');
      expect(level.word === 'good' || level.word === 'excellent').toBe(corrections < 500);
      expect(level.percent >= 79).toBe(corrections < 500);
      expect(level.word === 'excellent').toBe(level.percent >= 90);
      expect(level.percent).toBeLessThanOrEqual(100);
    }
    expect(levelOf(decoder(499), null)).toEqual({ percent: 79, corrections: 499, word: 'good' });
    expect(levelOf(decoder(500), null)).toEqual({ percent: 78, corrections: 500, word: 'weak' });
  });

  it('is no signal without a figure or without the frames', () => {
    expect(levelOf(null, null)).toBe(NO_LEVEL);
    expect(levelOf(decoder(null), true)).toBe(NO_LEVEL);
    expect(levelOf(decoder(100), false)).toBe(NO_LEVEL);
    expect(levelOf(decoder(100, 'notRunning'), true)).toBe(NO_LEVEL);
  });
});

describe('the direction and the height', () => {
  it('correct the compass to the north of the map and turn by the shortest side', () => {
    // São Paulo and GOES-19: 313 degrees from true north, where a compass reads 335.
    expect(aimOf({ compass: 335, tilt: 48 }, -22, { azimuth: 313, elevation: 48 })).toEqual({ turn: 0, lift: 0 });
    expect(aimOf({ compass: 350, tilt: 40 }, 0, { azimuth: 10, elevation: 48 })).toEqual({ turn: -20, lift: -8 });
    expect(aimOf({ compass: 10, tilt: 50 }, 0, { azimuth: 350, elevation: 48 })).toEqual({ turn: 20, lift: 2 });
  });

  it('do not flicker at the limit', () => {
    expect(isRight('turn', 4, false)).toBe(false);
    expect(isRight('turn', -3, false)).toBe(true);
    expect(isRight('turn', 5, true)).toBe(true);
    expect(isRight('turn', 6, true)).toBe(false);
    expect(isRight('lift', 5, true)).toBe(false);
  });

  it('have plain words', () => {
    expect([0, 44, 359, 313, 180].map(compassPoint)).toEqual(['north', 'northEast', 'north', 'northWest', 'south']);
    expect([5, 30, 48, 60, 80].map(heightWord)).toEqual(['horizon', 'low', 'half', 'high', 'overhead']);
    expect([bearing(-1), bearing(360), bearing(359.6)]).toEqual([359, 0, 0]);
  });
});
