// SPDX-License-Identifier: GPL-3.0-or-later

import type { PointingQuery, SatelliteProfileView } from '../../api/types';
import { estimateBeamwidthDeg } from './antennaModel';

/** How often the angles are read again while "Update every 10 seconds" is on, in milliseconds. */
export const POLL_MS = 10_000;

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

/** The tabs of the module the page links to when something must be set there. */
export type PointingTab = 'station' | 'satellite' | 'orbit';

/** The tab the operator must go to for a blocking answer of the API, by error code; `null` for any other error. */
export function tabForError(code: string): PointingTab | null {
  switch (code) {
    case 'pointing.station_not_registered':
      return 'station';
    case 'pointing.no_target':
      return 'satellite';
    case 'pointing.no_position':
    case 'pointing.no_orbital_elements':
      return 'orbit';
    default:
      return null;
  }
}

/** The diameter in meters of the registered antenna when it is a dish with a positive diameter. */
export function dishDiameterM(antenna: unknown): number | null {
  if (!isRecord(antenna) || antenna.type !== 'dish') return null;
  const diameter = antenna.diameterM;
  return typeof diameter === 'number' && Number.isFinite(diameter) && diameter > 0 ? diameter : null;
}

/** The first transmission frequency, in hertz, of the built-in profile with this identifier; `null` when there is none. */
export function firstFrequencyHz(profiles: readonly SatelliteProfileView[], satelliteId: string): number | null {
  const found = profiles.find((view) => view.profile.id === satelliteId);
  const frequency = found?.profile.transmissions[0]?.frequencyHz.value;
  return typeof frequency === 'number' && Number.isFinite(frequency) && frequency > 0 ? frequency : null;
}

/** The beamwidth estimate the tolerance band is drawn from, or why there is none. */
export type Tolerance =
  | {
      readonly ok: true;
      /** The estimated half-power beamwidth, degrees. */
      readonly beamwidthDeg: number;
      /** Half of it: the band is drawn this far each side of the pointing. */
      readonly halfDeg: number;
      readonly frequencyMhz: number;
    }
  | { readonly ok: false; readonly reason: 'noDish' | 'noFrequency' };

/**
 * The tolerance of the pointing: half of the estimated half-power beamwidth of the registered dish at the first
 * transmission frequency of the satellite. Nothing is assumed: without a dish diameter or a known frequency there is none.
 */
export function toleranceOf(antenna: unknown, frequencyHz: number | null): Tolerance {
  const diameter = dishDiameterM(antenna);
  if (diameter === null) return { ok: false, reason: 'noDish' };
  if (frequencyHz === null) return { ok: false, reason: 'noFrequency' };
  const frequencyMhz = frequencyHz / 1e6;
  const beamwidthDeg = estimateBeamwidthDeg(diameter, frequencyMhz);
  if (beamwidthDeg === null) return { ok: false, reason: 'noFrequency' };
  return { ok: true, beamwidthDeg, halfDeg: beamwidthDeg / 2, frequencyMhz };
}

/** The request for the satellite being looked at (`''` leaves the choice to the target saved in the configuration) and an optional UTC time. */
export function pointingQuery(satellite: string, at: string | undefined): PointingQuery {
  return {
    ...(satellite === '' ? {} : { satellite }),
    ...(at === undefined ? {} : { at }),
  };
}
