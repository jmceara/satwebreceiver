// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The maths of the phone coarse alignment (task 259): the heading and the tilt of the edge of the phone that
 * lies along the boresight, the smoothing of the heading, the calibration offsets and the turn instructions.
 * No browser API is used here, so every rule is tested without a phone.
 */

import { normalizeDegrees, shortestTurnDegrees } from '../../components/indicatorGeometry';

/** The edge of the phone that points along the boresight of the antenna when it lies on it. */
export type MountEdge = 'top' | 'bottom' | 'left' | 'right';

export const MOUNT_EDGES: readonly MountEdge[] = ['top', 'bottom', 'left', 'right'];

/** One reading of the orientation of the phone, in the angles of the W3C Device Orientation specification. */
export interface OrientationSample {
  /** Rotation about the vertical axis, degrees, counter-clockwise; from magnetic north when `absolute`. */
  readonly alpha: number;
  /** Front-back tilt, degrees. */
  readonly beta: number;
  /** Left-right tilt, degrees. */
  readonly gamma: number;
  /** True when `alpha` is measured from magnetic north; false when it is from an arbitrary start. */
  readonly absolute: boolean;
  /** The compass accuracy the platform reports, degrees; `null` when the platform gives none. */
  readonly accuracyDeg: number | null;
}

/** The boresight as the sensors see it: `headingDeg` is `null` when the edge is too close to the vertical to have one. */
export interface Boresight {
  readonly headingDeg: number | null;
  /** Elevation of the edge above the horizon, degrees: positive up. */
  readonly tiltDeg: number;
}

const RAD = Math.PI / 180;
/** Under this horizontal component of the edge (about 5 degrees from the vertical) the heading is not defined. */
const MIN_HORIZONTAL = Math.sin(5 * RAD);

/** An angle brought into [0, 360). */
export const normalizeDeg = normalizeDegrees;

/** The shortest signed turn from `from` to `to` in degrees, in (-180, 180]: positive is clockwise (to the right). */
export const shortestTurn = shortestTurnDegrees;

/** The direction of each edge in the frame of the phone (x to the right, y to the top of the screen). */
const EDGE_VECTOR: Record<MountEdge, readonly [number, number, number]> = {
  top: [0, 1, 0],
  bottom: [0, -1, 0],
  right: [1, 0, 0],
  left: [-1, 0, 0],
};

/**
 * The heading and the elevation of an edge of the phone. The rotation of the specification (Z alpha, X beta, Y gamma)
 * takes the phone frame to the Earth frame (east, north, up); the edge is turned with it and read as a direction.
 */
export function boresightOf(sample: OrientationSample, edge: MountEdge): Boresight {
  const a = sample.alpha * RAD;
  const b = sample.beta * RAD;
  const g = sample.gamma * RAD;
  const [ca, sa, cb, sb, cg, sg] = [Math.cos(a), Math.sin(a), Math.cos(b), Math.sin(b), Math.cos(g), Math.sin(g)];
  // The rows of Rx(beta) Ry(gamma), then Rz(alpha) on the left.
  const m = [
    [cg, 0, sg],
    [sb * sg, cb, -sb * cg],
    [-cb * sg, sb, cb * cg],
  ] as const;
  const [vx, vy, vz] = EDGE_VECTOR[edge];
  const px = m[0][0] * vx + m[0][1] * vy + m[0][2] * vz;
  const py = m[1][0] * vx + m[1][1] * vy + m[1][2] * vz;
  const pz = m[2][0] * vx + m[2][1] * vy + m[2][2] * vz;
  const east = ca * px - sa * py;
  const north = sa * px + ca * py;
  const up = pz;
  const horizontal = Math.hypot(east, north);
  const tiltDeg = Math.atan2(up, horizontal) / RAD;
  return {
    headingDeg: horizontal < MIN_HORIZONTAL ? null : normalizeDeg(Math.atan2(east, north) / RAD),
    tiltDeg,
  };
}

/**
 * The smoothing of the heading: an exponential moving average on the unit vector of the angle, so a reading
 * that crosses north (359 then 1) averages to 0 and not to 180. `weight` is the share of each new reading
 * (0 to 1): 0.25 follows a turn of the phone within about a second at 10 readings per second and still removes
 * the jitter of the sensor.
 */
export class HeadingFilter {
  private x = 0;
  private y = 0;
  private started = false;

  constructor(private readonly weight = 0.25) {}

  /** Adds a reading and returns the smoothed heading in [0, 360). */
  step(headingDeg: number): number {
    const x = Math.sin(headingDeg * RAD);
    const y = Math.cos(headingDeg * RAD);
    if (!this.started) {
      this.x = x;
      this.y = y;
      this.started = true;
    } else {
      this.x += this.weight * (x - this.x);
      this.y += this.weight * (y - this.y);
    }
    return normalizeDeg(Math.atan2(this.x, this.y) / RAD);
  }

  reset(): void {
    this.started = false;
  }
}

/** The smoothing of a plain value (the tilt): the same exponential average. */
export class ValueFilter {
  private value = 0;
  private started = false;

  constructor(private readonly weight = 0.25) {}

  step(next: number): number {
    if (!this.started) {
      this.value = next;
      this.started = true;
    } else {
      this.value += this.weight * (next - this.value);
    }
    return this.value;
  }

  reset(): void {
    this.started = false;
  }
}

/** How good the compass is, from the accuracy the platform reports. */
export type CompassQuality = 'good' | 'fair' | 'poor' | 'unknown';

/** Accuracy limits in degrees: up to 15 is good, up to 30 is fair, above is poor; no accuracy is not guessed. */
export const COMPASS_GOOD_DEG = 15;
export const COMPASS_FAIR_DEG = 30;

export function compassQuality(accuracyDeg: number | null): CompassQuality {
  if (accuracyDeg === null || !Number.isFinite(accuracyDeg) || accuracyDeg < 0) return 'unknown';
  if (accuracyDeg <= COMPASS_GOOD_DEG) return 'good';
  return accuracyDeg <= COMPASS_FAIR_DEG ? 'fair' : 'poor';
}

/** The offsets of this browser. They are kept in the browser only. */
export interface PhoneCalibration {
  /** The edge of the phone along the boresight. */
  readonly edge: MountEdge;
  /** The tilt read on a level reference, subtracted from every tilt, degrees. */
  readonly tiltZeroDeg: number;
  /** The magnetic declination typed here, east positive; used only when the server has none. `null` when none. */
  readonly declinationDeg: number | null;
}

export const DEFAULT_CALIBRATION: PhoneCalibration = { edge: 'top', tiltZeroDeg: 0, declinationDeg: null };

/** The tilt with the level reference removed. */
export function calibratedTilt(rawTiltDeg: number, calibration: PhoneCalibration): number {
  return rawTiltDeg - calibration.tiltZeroDeg;
}

/** The magnetic azimuth for a true one and an east-positive declination. */
export function magneticFromTrue(trueDeg: number, declinationDeg: number): number {
  return normalizeDeg(trueDeg - declinationDeg);
}

/** Where to turn the antenna: `on` inside the tolerance. */
export type TurnState = 'on' | 'right' | 'left';

export interface TurnGuidance {
  readonly state: TurnState;
  /** Signed turn to the target, degrees: positive is clockwise. */
  readonly deltaDeg: number;
}

export function turnGuidance(currentDeg: number, targetDeg: number, toleranceDeg: number): TurnGuidance {
  const deltaDeg = shortestTurn(currentDeg, targetDeg);
  if (Math.abs(deltaDeg) <= toleranceDeg) return { state: 'on', deltaDeg };
  return { state: deltaDeg > 0 ? 'right' : 'left', deltaDeg };
}

/** Where to tilt the antenna: `on` inside the tolerance. */
export type TiltState = 'on' | 'raise' | 'lower';

export interface TiltGuidance {
  readonly state: TiltState;
  readonly deltaDeg: number;
}

export function tiltGuidance(currentDeg: number, targetDeg: number, toleranceDeg: number): TiltGuidance {
  const deltaDeg = targetDeg - currentDeg;
  if (Math.abs(deltaDeg) <= toleranceDeg) return { state: 'on', deltaDeg };
  return { state: deltaDeg > 0 ? 'raise' : 'lower', deltaDeg };
}

/** The tolerance used when no beamwidth estimate exists (no dish diameter or no frequency); the page says so. */
export const FALLBACK_TOLERANCE_DEG = 3;

// ---- the calibration kept in the browser ----------------------------------------------------------

/** The name of the key under which the calibration is kept. */
export const CALIBRATION_KEY = 'swr.antenna.phoneCalibration';

/** The part of `Storage` the calibration uses. */
export interface CalibrationStore {
  getItem: (key: string) => string | null;
  setItem: (key: string, value: string) => void;
  removeItem: (key: string) => void;
}

function browserStore(): CalibrationStore | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    // Storage can be blocked by the browser: the calibration then lives only while the page is open.
    return null;
  }
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

/** The calibration kept in this browser; the defaults when there is none or it is not valid. */
export function loadCalibration(store: CalibrationStore | null = browserStore()): PhoneCalibration {
  if (store === null) return DEFAULT_CALIBRATION;
  try {
    const text = store.getItem(CALIBRATION_KEY);
    if (text === null) return DEFAULT_CALIBRATION;
    const value: unknown = JSON.parse(text);
    if (!isRecord(value)) return DEFAULT_CALIBRATION;
    const edge = MOUNT_EDGES.find((candidate) => candidate === value.edge) ?? DEFAULT_CALIBRATION.edge;
    const tilt = value.tiltZeroDeg;
    const declination = value.declinationDeg;
    return {
      edge,
      tiltZeroDeg: typeof tilt === 'number' && Number.isFinite(tilt) && Math.abs(tilt) <= 90 ? tilt : 0,
      declinationDeg:
        typeof declination === 'number' && Number.isFinite(declination) && Math.abs(declination) <= 90 ? declination : null,
    };
  } catch {
    return DEFAULT_CALIBRATION;
  }
}

export function saveCalibration(calibration: PhoneCalibration, store: CalibrationStore | null = browserStore()): void {
  try {
    store?.setItem(CALIBRATION_KEY, JSON.stringify(calibration));
  } catch {
    // A full or blocked store only means the calibration is not kept for the next visit.
  }
}

export function clearCalibration(store: CalibrationStore | null = browserStore()): void {
  try {
    store?.removeItem(CALIBRATION_KEY);
  } catch {
    // Nothing to remove when the store is blocked.
  }
}

/** A declination typed by the operator: degrees, east positive, comma or point; `null` when it is not a valid one. */
export function parseDeclination(text: string): number | null {
  const trimmed = text.trim().replace(',', '.');
  if (trimmed === '') return null;
  const value = Number(trimmed);
  return Number.isFinite(value) && Math.abs(value) <= 90 ? value : null;
}
