// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { formatDms, parseCoordinate } from './dms';

describe('degrees, minutes and seconds', () => {
  it('formats with the hemisphere letter', () => {
    expect(formatDms(-23.5, 'latitude')).toBe('23°30\'0.000"S');
    expect(formatDms(46.625, 'longitude')).toBe('46°37\'30.000"E');
    expect(formatDms(-46.625, 'longitude')).toBe('46°37\'30.000"W');
  });

  it('carries a rounded second into the minute', () => {
    expect(formatDms(10 + 59 / 60 + 59.9999 / 3600, 'latitude')).toBe('11°0\'0.000"N');
  });

  it('reads decimal degrees and the usual DMS spellings', () => {
    expect(parseCoordinate('-23.5', 'latitude')).toBeCloseTo(-23.5, 12);
    expect(parseCoordinate('23,5', 'latitude')).toBeCloseTo(23.5, 12);
    expect(parseCoordinate('23°30\'0"S', 'latitude')).toBeCloseTo(-23.5, 12);
    expect(parseCoordinate('23 30 0 s', 'latitude')).toBeCloseTo(-23.5, 12);
    expect(parseCoordinate('-23:30:00', 'latitude')).toBeCloseTo(-23.5, 12);
    expect(parseCoordinate('46°37\'30"W', 'longitude')).toBeCloseTo(-46.625, 12);
  });

  it('refuses what is not a coordinate of the axis', () => {
    expect(parseCoordinate('', 'latitude')).toBeNull();
    expect(parseCoordinate('abc', 'latitude')).toBeNull();
    expect(parseCoordinate('91', 'latitude')).toBeNull();
    expect(parseCoordinate('181', 'longitude')).toBeNull();
    expect(parseCoordinate('10°E', 'latitude')).toBeNull();
    expect(parseCoordinate('10°N', 'longitude')).toBeNull();
    expect(parseCoordinate('23°75\'0"N', 'latitude')).toBeNull();
    expect(parseCoordinate('-10°S', 'latitude')).toBeNull();
  });

  it('round-trips within the displayed precision', () => {
    for (const value of [0, -0.0005, 12.345678, -89.9999, 179.99999, -122.4194]) {
      const axis = Math.abs(value) <= 90 ? 'latitude' : 'longitude';
      const back = parseCoordinate(formatDms(value, axis, 4), axis);
      expect(back).not.toBeNull();
      expect(Math.abs((back ?? 0) - value)).toBeLessThan(1e-6);
    }
  });
});
