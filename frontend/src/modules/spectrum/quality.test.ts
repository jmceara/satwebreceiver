// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { Marker, NamedMarker } from './markers';
import { bandAround, bandBetweenMarkers, bandFor, parseNumber, widthAccepted } from './quality';

const A: Marker = { id: 'A', frequencyHz: 137_100_000 };
const B: Marker = { id: 'B', frequencyHz: 137_140_000 };
const PROFILE: NamedMarker[] = [{ name: 'Example', frequencyHz: 137_912_500 }];

describe('the band of the signal quality', () => {
  it('between two markers is centered between them and as wide as their distance, whatever their order', () => {
    expect(bandBetweenMarkers([A, B])).toEqual({ centerHz: 137_120_000, bandwidthHz: 40_000 });
    expect(bandBetweenMarkers([B, A])).toEqual({ centerHz: 137_120_000, bandwidthHz: 40_000 });
  });

  it('needs both markers, apart', () => {
    expect(bandBetweenMarkers([])).toBeNull();
    expect(bandBetweenMarkers([A])).toBeNull();
    expect(bandBetweenMarkers([A, { id: 'B', frequencyHz: A.frequencyHz }])).toBeNull();
  });

  it('around a center needs a positive center and width', () => {
    expect(bandAround(137_912_500, 100_000)).toEqual({ centerHz: 137_912_500, bandwidthHz: 100_000 });
    for (const [center, width] of [[null, 1], [1, null], [0, 1], [1, 0], [-1, 1], [Number.NaN, 1], [1, Number.POSITIVE_INFINITY]] as const) {
      expect(bandAround(center, width)).toBeNull();
    }
  });

  it('takes the center from the source and the width from the operator, except between markers', () => {
    expect(bandFor({ kind: 'markers' }, [A, B], PROFILE, null, 5_000)).toEqual({ centerHz: 137_120_000, bandwidthHz: 40_000 });
    expect(bandFor({ kind: 'profile', index: 0 }, [], PROFILE, null, 50_000)).toEqual({ centerHz: 137_912_500, bandwidthHz: 50_000 });
    expect(bandFor({ kind: 'profile', index: 3 }, [], PROFILE, null, 50_000)).toBeNull();
    expect(bandFor({ kind: 'custom' }, [], PROFILE, 137_500_000, 20_000)).toEqual({ centerHz: 137_500_000, bandwidthHz: 20_000 });
    expect(bandFor({ kind: 'custom' }, [], PROFILE, null, 20_000)).toBeNull();
  });

  it('reads typed numbers with a point or a comma and refuses what is not a number', () => {
    expect(parseNumber('137.5')).toBe(137.5);
    expect(parseNumber(' 137,5 ')).toBe(137.5);
    expect(parseNumber('')).toBeNull();
    expect(parseNumber('abc')).toBeNull();
    expect(parseNumber('Infinity')).toBeNull();
  });

  it('accepts widths from 1 kHz to 20 MHz', () => {
    expect(widthAccepted(1_000)).toBe(true);
    expect(widthAccepted(20_000_000)).toBe(true);
    expect(widthAccepted(999)).toBe(false);
    expect(widthAccepted(20_000_001)).toBe(false);
    expect(widthAccepted(null)).toBe(false);
  });
});
