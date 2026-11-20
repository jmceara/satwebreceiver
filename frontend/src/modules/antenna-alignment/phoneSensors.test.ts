// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import {
  CALIBRATION_KEY,
  DEFAULT_CALIBRATION,
  HeadingFilter,
  ValueFilter,
  boresightOf,
  calibratedTilt,
  clearCalibration,
  compassQuality,
  loadCalibration,
  magneticFromTrue,
  normalizeDeg,
  parseDeclination,
  saveCalibration,
  shortestTurn,
  tiltGuidance,
  turnGuidance,
  type CalibrationStore,
  type OrientationSample,
} from './phoneSensors';

const sample = (alpha: number, beta: number, gamma: number): OrientationSample => ({ alpha, beta, gamma, absolute: true, accuracyDeg: null });

function memoryStore(initial?: string): CalibrationStore & { readonly data: Map<string, string> } {
  const data = new Map<string, string>(initial === undefined ? [] : [[CALIBRATION_KEY, initial]]);
  return {
    data,
    getItem: (key) => data.get(key) ?? null,
    setItem: (key, value) => {
      data.set(key, value);
    },
    removeItem: (key) => {
      data.delete(key);
    },
  };
}

describe('angles and the shortest turn', () => {
  it('brings an angle into [0, 360)', () => {
    expect(normalizeDeg(-10)).toBe(350);
    expect(normalizeDeg(370)).toBe(10);
    expect(normalizeDeg(360)).toBe(0);
  });

  it('turns the short way across 0 and 360', () => {
    expect(shortestTurn(350, 10)).toBe(20);
    expect(shortestTurn(10, 350)).toBe(-20);
    expect(shortestTurn(0, 180)).toBe(180);
    expect(shortestTurn(90, 90)).toBe(0);
    expect(shortestTurn(359, 1)).toBe(2);
  });

  it('says on target inside the tolerance and where to turn outside it', () => {
    expect(turnGuidance(247, 247, 3)).toEqual({ state: 'on', deltaDeg: 0 });
    expect(turnGuidance(245, 247, 3).state).toBe('on');
    expect(turnGuidance(235, 247, 3)).toEqual({ state: 'right', deltaDeg: 12 });
    expect(turnGuidance(260, 247, 3)).toEqual({ state: 'left', deltaDeg: -13 });
    // Across north: from 355 to 5 is a right turn of 10, not a left turn of 350.
    expect(turnGuidance(355, 5, 3)).toEqual({ state: 'right', deltaDeg: 10 });
  });

  it('says raise, lower or on target for the tilt', () => {
    expect(tiltGuidance(31, 38, 3)).toEqual({ state: 'raise', deltaDeg: 7 });
    expect(tiltGuidance(45, 38, 3)).toEqual({ state: 'lower', deltaDeg: -7 });
    expect(tiltGuidance(37, 38, 3).state).toBe('on');
  });
});

describe('the heading and the tilt of the edge along the boresight', () => {
  it('reads the top edge of a flat phone as the heading of the compass, with no tilt', () => {
    // A phone flat on a table with its top edge to the east: the specification gives alpha = 270.
    const east = boresightOf(sample(270, 0, 0), 'top');
    expect(east.headingDeg).toBeCloseTo(90, 6);
    expect(east.tiltDeg).toBeCloseTo(0, 6);
    expect(boresightOf(sample(0, 0, 0), 'top').headingDeg).toBeCloseTo(0, 6);
    expect(boresightOf(sample(90, 0, 0), 'top').headingDeg).toBeCloseTo(270, 6);
  });

  it('reads the tilt of the top edge as beta', () => {
    const raised = boresightOf(sample(0, 38, 0), 'top');
    expect(raised.tiltDeg).toBeCloseTo(38, 6);
    expect(raised.headingDeg).toBeCloseTo(0, 6);
    expect(boresightOf(sample(0, -10, 0), 'top').tiltDeg).toBeCloseTo(-10, 6);
  });

  it('follows the chosen edge: the bottom edge points the other way and tilts the other way', () => {
    const bottom = boresightOf(sample(0, 20, 0), 'bottom');
    expect(bottom.headingDeg).toBeCloseTo(180, 6);
    expect(bottom.tiltDeg).toBeCloseTo(-20, 6);
  });

  it('reads the right and left edges from gamma and the heading', () => {
    // Flat phone, alpha 0: the right edge points east, the left edge west.
    expect(boresightOf(sample(0, 0, 0), 'right').headingDeg).toBeCloseTo(90, 6);
    expect(boresightOf(sample(0, 0, 0), 'left').headingDeg).toBeCloseTo(270, 6);
    // Tilting the right edge down (gamma > 0) lowers it.
    expect(boresightOf(sample(0, 0, 25), 'right').tiltDeg).toBeCloseTo(-25, 6);
    expect(boresightOf(sample(0, 0, 25), 'left').tiltDeg).toBeCloseTo(25, 6);
  });

  it('has no heading when the edge is nearly vertical', () => {
    expect(boresightOf(sample(0, 90, 0), 'top').headingDeg).toBeNull();
    expect(boresightOf(sample(0, 90, 0), 'top').tiltDeg).toBeCloseTo(90, 6);
    expect(boresightOf(sample(0, 80, 0), 'top').headingDeg).not.toBeNull();
  });
});

describe('the smoothing', () => {
  it('averages across north and not through south', () => {
    const filter = new HeadingFilter(0.5);
    filter.step(359);
    const next = filter.step(1);
    expect(next === 0 || next < 1 || next > 359).toBe(true);
    expect(Math.abs(shortestTurn(next, 0))).toBeLessThan(1);
  });

  it('starts at the first reading and moves a share of each new one towards it', () => {
    const filter = new HeadingFilter(0.25);
    expect(filter.step(100)).toBeCloseTo(100, 6);
    const second = filter.step(140);
    expect(second).toBeGreaterThan(100);
    expect(second).toBeLessThan(140);
    // Repeated readings converge.
    let value = second;
    for (let index = 0; index < 60; index += 1) value = filter.step(140);
    expect(value).toBeCloseTo(140, 3);
  });

  it('starts again after a reset', () => {
    const filter = new HeadingFilter();
    filter.step(10);
    filter.reset();
    expect(filter.step(200)).toBeCloseTo(200, 6);
  });

  it('smooths a plain value the same way', () => {
    const filter = new ValueFilter(0.5);
    expect(filter.step(10)).toBe(10);
    expect(filter.step(20)).toBe(15);
    filter.reset();
    expect(filter.step(40)).toBe(40);
  });
});

describe('the calibration maths', () => {
  it('removes the level reference from the tilt', () => {
    expect(calibratedTilt(33.5, { ...DEFAULT_CALIBRATION, tiltZeroDeg: 1.5 })).toBe(32);
    expect(calibratedTilt(10, DEFAULT_CALIBRATION)).toBe(10);
  });

  it('turns a true azimuth into a magnetic one with an east-positive declination', () => {
    expect(magneticFromTrue(225.6, -21.4)).toBeCloseTo(247, 6);
    expect(magneticFromTrue(10, 15)).toBe(355);
    expect(magneticFromTrue(350, -15)).toBe(5);
  });

  it('grades the compass from the accuracy the platform reports, and does not guess without one', () => {
    expect(compassQuality(5)).toBe('good');
    expect(compassQuality(15)).toBe('good');
    expect(compassQuality(25)).toBe('fair');
    expect(compassQuality(45)).toBe('poor');
    expect(compassQuality(null)).toBe('unknown');
    expect(compassQuality(-1)).toBe('unknown');
    expect(compassQuality(Number.NaN)).toBe('unknown');
  });

  it('reads a declination typed with a point or a comma and refuses anything else', () => {
    expect(parseDeclination('-21.4')).toBe(-21.4);
    expect(parseDeclination(' 3,5 ')).toBe(3.5);
    expect(parseDeclination('')).toBeNull();
    expect(parseDeclination('abc')).toBeNull();
    expect(parseDeclination('120')).toBeNull();
  });
});

describe('the calibration kept in the browser', () => {
  it('starts from the defaults and keeps what was saved', () => {
    const store = memoryStore();
    expect(loadCalibration(store)).toEqual(DEFAULT_CALIBRATION);
    saveCalibration({ edge: 'left', tiltZeroDeg: 1.2, declinationDeg: -21.4 }, store);
    expect(loadCalibration(store)).toEqual({ edge: 'left', tiltZeroDeg: 1.2, declinationDeg: -21.4 });
  });

  it('resets to the defaults', () => {
    const store = memoryStore();
    saveCalibration({ edge: 'right', tiltZeroDeg: 4, declinationDeg: 2 }, store);
    clearCalibration(store);
    expect(store.data.size).toBe(0);
    expect(loadCalibration(store)).toEqual(DEFAULT_CALIBRATION);
  });

  it('ignores what is not valid', () => {
    expect(loadCalibration(memoryStore('not json'))).toEqual(DEFAULT_CALIBRATION);
    expect(loadCalibration(memoryStore('[1,2]'))).toEqual(DEFAULT_CALIBRATION);
    expect(loadCalibration(memoryStore(JSON.stringify({ edge: 'diagonal', tiltZeroDeg: 500, declinationDeg: 'x' })))).toEqual(DEFAULT_CALIBRATION);
  });

  it('works without a store: nothing is kept and nothing fails', () => {
    expect(loadCalibration(null)).toEqual(DEFAULT_CALIBRATION);
    expect(() => {
      saveCalibration(DEFAULT_CALIBRATION, null);
      clearCalibration(null);
    }).not.toThrow();
  });

  it('survives a store that throws', () => {
    const broken: CalibrationStore = {
      getItem: () => {
        throw new Error('blocked');
      },
      setItem: () => {
        throw new Error('full');
      },
      removeItem: () => {
        throw new Error('blocked');
      },
    };
    expect(loadCalibration(broken)).toEqual(DEFAULT_CALIBRATION);
    expect(() => {
      saveCalibration(DEFAULT_CALIBRATION, broken);
      clearCalibration(broken);
    }).not.toThrow();
  });
});
