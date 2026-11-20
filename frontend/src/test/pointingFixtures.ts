// SPDX-License-Identifier: GPL-3.0-or-later

import type { Pointing } from '../api/types';

/** A recorded answer of `GET /api/v1/antenna/pointing`: a built-in geostationary satellite, nominal position, visible, linear polarization. */
export const POINTING: Pointing = {
  satellite: { id: 'example-geo-1', name: 'Example Geostationary 1', kind: 'builtin', orbit: 'geostationary', noradId: 41866 },
  time: '2026-11-19T12:00:00Z',
  position: { source: 'nominal', nominalLongitudeDeg: -75.2, elements: null },
  azimuth: { defined: true, trueDeg: 51.2345, magneticDeg: null },
  magneticDeclination: null,
  rangeKm: 36_871.4,
  elevation: {
    geometricDeg: 34.5678,
    apparentDeg: null,
    usedDeg: 34.5678,
    refraction: { enabled: false, model: 'Saemundsson 1986, 1010 hPa, 10 C', deg: 0.02 },
  },
  visibility: { state: 'visible', maskDeg: 5, lowElevationWarning: false, lowElevationThresholdDeg: 10 },
  skew: { state: 'available', reason: null, deg: -12.3456, polarization: 'vertical' },
  warnings: [],
};

/** A copy of `POINTING` with some sections replaced (a shallow merge by section). */
export function pointingWith(patch: Partial<Pointing>): Pointing {
  return { ...POINTING, ...patch };
}

/** Orbital elements as the pointing API reports them. */
export const POINTING_ELEMENTS = {
  noradId: 25544,
  epoch: '2026-11-09T12:00:00Z',
  ageSeconds: 10 * 86_400,
  ageState: 'warning' as const,
  warnAfterDays: 7,
  source: 'upload',
  fetchedAt: '2026-11-18T12:00:00Z',
};
