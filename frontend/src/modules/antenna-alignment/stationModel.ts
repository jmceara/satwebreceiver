// SPDX-License-Identifier: GPL-3.0-or-later

import { parseCoordinate } from './dms';

/** What the altitude is measured from (`altitudeReference` of `antenna.station`). */
export type AltitudeReference = 'msl' | 'ellipsoid';

/** The station as the form holds it: every field is the text the operator typed. */
export interface StationForm {
  readonly name: string;
  readonly latitude: string;
  readonly longitude: string;
  readonly altitude: string;
  readonly altitudeReference: AltitudeReference;
  readonly timeZone: string;
  readonly notes: string;
}

export type StationField = keyof StationForm;

export const EMPTY_STATION: StationForm = {
  name: '',
  latitude: '',
  longitude: '',
  altitude: '',
  altitudeReference: 'msl',
  timeZone: '',
  notes: '',
};

/** The limits of the server (`swr-config`), repeated so a mistake is shown before the request. */
export const LIMITS = { nameChars: 64, notesChars: 500, altitudeMin: -500, altitudeMax: 9000 } as const;

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

/** The form of the `antenna.station` object of the configuration (empty when none is stored). */
export function formFromStation(station: unknown): StationForm {
  if (!isRecord(station)) return EMPTY_STATION;
  const text = (key: string) => (typeof station[key] === 'string' ? station[key] : '');
  const number = (key: string) => (typeof station[key] === 'number' ? String(station[key]) : '');
  return {
    name: text('name'),
    latitude: number('latitude'),
    longitude: number('longitude'),
    altitude: number('altitudeM'),
    altitudeReference: station.altitudeReference === 'ellipsoid' ? 'ellipsoid' : 'msl',
    timeZone: text('timeZone'),
    notes: text('notes'),
  };
}

export type StationProblem = 'invalid' | 'required' | 'tooLong';

export type StationResult =
  | { readonly ok: true; readonly station: Record<string, unknown> }
  | { readonly ok: false; readonly problems: Partial<Record<StationField, StationProblem>> };

/**
 * The `antenna.station` object for a form, or the problems by field. A station with no coordinates is saved as
 * an empty object: nothing is invented.
 */
export function stationFromForm(form: StationForm): StationResult {
  const problems: Partial<Record<StationField, StationProblem>> = {};
  const station: Record<string, unknown> = {};
  const name = form.name.trim();
  if (name.length > LIMITS.nameChars) problems.name = 'tooLong';
  else if (name !== '') station.name = name;
  const notes = form.notes.trim();
  if (notes.length > LIMITS.notesChars) problems.notes = 'tooLong';
  else if (notes !== '') station.notes = notes;

  const hasLatitude = form.latitude.trim() !== '';
  const hasLongitude = form.longitude.trim() !== '';
  if (hasLatitude || hasLongitude) {
    const latitude = hasLatitude ? parseCoordinate(form.latitude, 'latitude') : null;
    const longitude = hasLongitude ? parseCoordinate(form.longitude, 'longitude') : null;
    if (!hasLatitude) problems.latitude = 'required';
    else if (latitude === null) problems.latitude = 'invalid';
    if (!hasLongitude) problems.longitude = 'required';
    else if (longitude === null) problems.longitude = 'invalid';
    if (latitude !== null && longitude !== null) {
      station.latitude = latitude;
      station.longitude = longitude;
    }
  }

  if (form.altitude.trim() !== '') {
    const altitude = Number(form.altitude.trim().replace(',', '.'));
    if (!Number.isFinite(altitude) || altitude < LIMITS.altitudeMin || altitude > LIMITS.altitudeMax) {
      problems.altitude = 'invalid';
    } else {
      station.altitudeM = altitude;
      station.altitudeReference = form.altitudeReference;
    }
  }

  const zone = form.timeZone.trim();
  if (zone !== '') {
    if (!/^[A-Za-z0-9_+-]+(?:\/[A-Za-z0-9_+-]+)*$/u.test(zone) || zone.length > 64) problems.timeZone = 'invalid';
    else station.timeZone = zone;
  }
  return Object.keys(problems).length > 0 ? { ok: false, problems } : { ok: true, station };
}

/** Maps the path the server reports (`antenna.station.latitude`) to a form field. */
export function fieldOfPath(path: string): StationField | null {
  switch (path.replace(/^antenna\.station\./u, '')) {
    case 'name':
      return 'name';
    case 'latitude':
      return 'latitude';
    case 'longitude':
      return 'longitude';
    case 'altitudeM':
    case 'altitudeReference':
      return 'altitude';
    case 'timeZone':
      return 'timeZone';
    case 'notes':
      return 'notes';
    default:
      return null;
  }
}

/** Whether the stored station can be used by a calculation: both coordinates present. */
export function isRegistered(station: unknown): boolean {
  return isRecord(station) && typeof station.latitude === 'number' && typeof station.longitude === 'number';
}
