// SPDX-License-Identifier: GPL-3.0-or-later

import type { Pointing, SatelliteProfileView } from '../../api/types';
import { firstFrequencyHz, toleranceOf, type Tolerance } from './pointingModel';
import {
  FALLBACK_TOLERANCE_DEG,
  calibratedTilt,
  magneticFromTrue,
  tiltGuidance,
  turnGuidance,
  type PhoneCalibration,
  type TiltGuidance,
  type TurnGuidance,
} from './phoneSensors';
import type { SensorReading } from './useOrientation';

export interface PhonePointingInputs {
  /** The angles of the satellite being looked at; `null` while there are none. */
  readonly data: Pointing | null;
  readonly calibration: PhoneCalibration;
  /** The live sensor reading; `null` while the sensors do not read. */
  readonly reading: SensorReading | null;
  /** The `antenna` object of the configuration (the dish the tolerance is estimated from). */
  readonly antenna: unknown;
  readonly profiles: readonly SatelliteProfileView[];
}

/** What the Phone tab and its full-screen view say about where to point and how far the phone is from it. */
export interface PhonePointing {
  readonly trueAzimuth: number | null;
  readonly serverDeclination: Pointing['magneticDeclination'] | null;
  /** The azimuth a compass reads at the target; the server's when it has a declination, else the one typed in this browser. */
  readonly magneticTarget: number | null;
  readonly magneticFrom: 'server' | 'browser' | null;
  readonly elevationTarget: number | null;
  readonly tolerance: Tolerance | null;
  /** The tolerance of both axes: the beamwidth estimate when there is one, otherwise the labelled default. */
  readonly toleranceDeg: number;
  readonly heading: number | null;
  readonly tilt: number | null;
  readonly turn: TurnGuidance | null;
  readonly lift: TiltGuidance | null;
}

/** The pointing model of the phone alignment: target angles, tolerance and the guidance for both axes (tasks 259 and 334). */
export function phonePointing({ data, calibration, reading, antenna, profiles }: PhonePointingInputs): PhonePointing {
  const trueAzimuth = data !== null && data.azimuth.defined ? data.azimuth.trueDeg : null;
  const serverDeclination = data?.magneticDeclination ?? null;
  let magneticTarget: number | null = null;
  let magneticFrom: 'server' | 'browser' | null = null;
  if (data !== null && data.azimuth.magneticDeg !== null) {
    magneticTarget = data.azimuth.magneticDeg;
    magneticFrom = 'server';
  } else if (trueAzimuth !== null && calibration.declinationDeg !== null) {
    magneticTarget = magneticFromTrue(trueAzimuth, calibration.declinationDeg);
    magneticFrom = 'browser';
  }
  const elevationTarget = data === null ? null : data.elevation.usedDeg;
  const tolerance = data === null ? null : toleranceOf(antenna, firstFrequencyHz(profiles, data.satellite.id));
  const toleranceDeg = tolerance !== null && tolerance.ok ? tolerance.halfDeg : FALLBACK_TOLERANCE_DEG;
  const heading = reading?.headingDeg ?? null;
  const tilt = reading === null ? null : calibratedTilt(reading.tiltDeg, calibration);
  const turn = heading !== null && magneticTarget !== null ? turnGuidance(heading, magneticTarget, toleranceDeg) : null;
  const lift = tilt !== null && elevationTarget !== null ? tiltGuidance(tilt, elevationTarget, toleranceDeg) : null;
  return { trueAzimuth, serverDeclination, magneticTarget, magneticFrom, elevationTarget, tolerance, toleranceDeg, heading, tilt, turn, lift };
}
