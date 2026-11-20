// SPDX-License-Identifier: GPL-3.0-or-later

import type { SatelliteProfileView, SatelliteStatus } from '../../api/types';

/** Orbit kinds of an operator satellite: the values `antenna.pointing` accepts. */
export const POINTING_ORBITS = ['geostationary', 'other'] as const;
export type PointingOrbit = (typeof POINTING_ORBITS)[number];

/** The limits of the server (`swr-config`), repeated so a mistake is shown before the request. */
export const POINTING_LIMITS = {
  satellites: 16,
  nameChars: 64,
  notesChars: 500,
  noradMax: 999_999_999,
} as const;

/** Where the data of a satellite comes from. */
export type PointingSource = 'builtin' | 'operator';

/** A satellite that can be pointed at: a verified built-in profile or one the operator defined. */
export interface PointingCandidate {
  readonly id: string;
  readonly name: string;
  readonly source: PointingSource;
  readonly orbit: PointingOrbit;
  /** East positive, degrees; only for a geostationary satellite. */
  readonly longitudeDegrees: number | null;
  readonly noradId: number | null;
  /** The notes of the profile or of the operator. */
  readonly notes: string;
  /** Operational status: known only for a built-in profile (verified), never invented. */
  readonly status: SatelliteStatus | null;
  /** The verified source of the longitude and its date, for a built-in profile. */
  readonly longitudeSource: { readonly source: string; readonly verifiedOn: string } | null;
  readonly noradSource: { readonly source: string; readonly verifiedOn: string } | null;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

/** The `antenna.pointing` object of the configuration (empty when none is stored). */
export interface StoredPointing {
  readonly target: string | null;
  readonly satellites: readonly PointingCandidate[];
}

/** Reads the operator satellites of a stored `antenna.pointing`; entries that cannot be read are left out. */
export function readPointing(pointing: unknown): StoredPointing {
  if (!isRecord(pointing)) return { target: null, satellites: [] };
  const list = Array.isArray(pointing.satellites) ? pointing.satellites : [];
  const satellites: PointingCandidate[] = [];
  for (const item of list) {
    if (!isRecord(item) || typeof item.id !== 'string' || typeof item.name !== 'string') continue;
    const orbit: PointingOrbit = item.orbit === 'other' ? 'other' : 'geostationary';
    satellites.push({
      id: item.id,
      name: item.name,
      source: 'operator',
      orbit,
      longitudeDegrees: typeof item.longitudeDegrees === 'number' ? item.longitudeDegrees : null,
      noradId: typeof item.noradId === 'number' ? item.noradId : null,
      notes: typeof item.notes === 'string' ? item.notes : '',
      status: null,
      longitudeSource: null,
      noradSource: null,
    });
  }
  return { target: typeof pointing.target === 'string' ? pointing.target : null, satellites };
}

/** The built-in profiles as candidates. */
export function builtinCandidates(profiles: readonly SatelliteProfileView[]): PointingCandidate[] {
  return profiles.map(({ profile }) => {
    const geostationary = profile.orbit.type === 'geostationary';
    const longitude = profile.orbit.type === 'geostationary' ? profile.orbit.longitudeDegrees : null;
    return {
      id: profile.id,
      name: profile.name,
      source: 'builtin' as const,
      orbit: geostationary ? ('geostationary' as const) : ('other' as const),
      longitudeDegrees: longitude === null ? null : longitude.value,
      noradId: profile.noradId?.value ?? null,
      notes: profile.pointingNotes ?? '',
      status: profile.status.value,
      longitudeSource: longitude === null ? null : { source: longitude.source, verifiedOn: longitude.verifiedOn },
      noradSource: profile.noradId === undefined ? null : { source: profile.noradId.source, verifiedOn: profile.noradId.verifiedOn },
    };
  });
}

/**
 * Every satellite the operator can point at: the built-in profiles first, then the operator's own. An operator
 * satellite whose identifier a built-in profile already has is never listed (`shadowed` names it).
 */
export function candidates(
  profiles: readonly SatelliteProfileView[],
  pointing: unknown,
): { readonly list: PointingCandidate[]; readonly shadowed: string[] } {
  const builtin = builtinCandidates(profiles);
  const ids = new Set(builtin.map((c) => c.id));
  const own = readPointing(pointing).satellites;
  return {
    list: [...builtin, ...own.filter((c) => !ids.has(c.id))],
    shadowed: own.filter((c) => ids.has(c.id)).map((c) => c.id),
  };
}

const EARTH_RADIUS_KM = 6378.137;
const GEOSTATIONARY_RADIUS_KM = 42164.17;

/**
 * The elevation, in degrees, of a geostationary satellite at `satelliteLongitude` seen from a station at the given
 * latitude and longitude (all in degrees, east positive). A spherical Earth, the altitude of the station ignored:
 * enough to say whether the satellite is above or below the horizon, not a pointing angle (tasks 111 and 112).
 */
export function geostationaryElevationDeg(stationLatitude: number, stationLongitude: number, satelliteLongitude: number): number {
  const rad = Math.PI / 180;
  const cosGamma = Math.cos(stationLatitude * rad) * Math.cos((satelliteLongitude - stationLongitude) * rad);
  const sinGamma = Math.sqrt(Math.max(0, 1 - cosGamma * cosGamma));
  if (sinGamma < 1e-9) return cosGamma > 0 ? 90 : -90;
  return Math.atan2(cosGamma - EARTH_RADIUS_KM / GEOSTATIONARY_RADIUS_KM, sinGamma) / rad;
}

/** Visibility of a satellite from the station: `unknown` when it cannot be told (no station, or an orbit that needs orbital data). */
export type Visibility =
  | { readonly state: 'unknown'; readonly reason: 'noStation' | 'orbit' }
  | { readonly state: 'visible' | 'belowHorizon'; readonly elevationDeg: number };

export interface StationPosition {
  readonly latitude: number;
  readonly longitude: number;
}

/** The registered station of a stored `antenna.station`, or `null` while it has no location. */
export function stationPosition(station: unknown): StationPosition | null {
  if (!isRecord(station)) return null;
  const { latitude, longitude } = station;
  return typeof latitude === 'number' && typeof longitude === 'number' ? { latitude, longitude } : null;
}

export function visibilityOf(candidate: PointingCandidate, station: StationPosition | null): Visibility {
  if (candidate.orbit !== 'geostationary' || candidate.longitudeDegrees === null) {
    return { state: 'unknown', reason: 'orbit' };
  }
  if (station === null) return { state: 'unknown', reason: 'noStation' };
  const elevationDeg = geostationaryElevationDeg(station.latitude, station.longitude, candidate.longitudeDegrees);
  return { state: elevationDeg < 0 ? 'belowHorizon' : 'visible', elevationDeg };
}

/** An operator satellite as the form holds it: numbers are the text the operator typed. */
export interface PointingForm {
  readonly id: string;
  readonly name: string;
  readonly orbit: PointingOrbit;
  readonly longitude: string;
  readonly norad: string;
  readonly notes: string;
}

export const EMPTY_POINTING_FORM: PointingForm = { id: '', name: '', orbit: 'geostationary', longitude: '', norad: '', notes: '' };

export type PointingField = 'id' | 'name' | 'longitude' | 'norad' | 'notes' | 'list';
export type PointingProblem = 'required' | 'invalidId' | 'duplicateId' | 'invalidLongitude' | 'invalidNorad' | 'tooLong' | 'tooMany';

export type PointingResult =
  | { readonly ok: true; readonly satellite: Record<string, unknown> }
  | { readonly ok: false; readonly problems: Partial<Record<PointingField, PointingProblem>> };

const IDENTIFIER = /^[a-z0-9][a-z0-9-]{0,63}$/u;

export function formFromCandidate(candidate: PointingCandidate): PointingForm {
  return {
    id: candidate.id,
    name: candidate.name,
    orbit: candidate.orbit,
    longitude: candidate.longitudeDegrees === null ? '' : String(candidate.longitudeDegrees),
    norad: candidate.noradId === null ? '' : String(candidate.noradId),
    notes: candidate.notes,
  };
}

/**
 * The object of an operator satellite for a form, or the problems by field. `taken` are the identifiers already used
 * (the built-in profiles and the other operator satellites): an identifier is unique among all of them.
 */
export function satelliteFromForm(form: PointingForm, taken: readonly string[]): PointingResult {
  const problems: Partial<Record<PointingField, PointingProblem>> = {};
  const satellite: Record<string, unknown> = {};
  const id = form.id.trim();
  if (id === '') problems.id = 'required';
  else if (!IDENTIFIER.test(id)) problems.id = 'invalidId';
  else if (taken.includes(id)) problems.id = 'duplicateId';
  else satellite.id = id;
  const name = form.name.trim();
  if (name === '') problems.name = 'required';
  else if (name.length > POINTING_LIMITS.nameChars) problems.name = 'tooLong';
  else satellite.name = name;
  satellite.orbit = form.orbit;
  if (form.orbit === 'geostationary') {
    const text = form.longitude.trim().replace(',', '.');
    const value = Number(text);
    if (text === '') problems.longitude = 'required';
    else if (!Number.isFinite(value) || value < -180 || value > 180) problems.longitude = 'invalidLongitude';
    else satellite.longitudeDegrees = value;
  } else {
    const text = form.norad.trim();
    const value = Number(text);
    if (text === '') problems.norad = 'required';
    else if (!/^\d+$/u.test(text) || value < 1 || value > POINTING_LIMITS.noradMax) problems.norad = 'invalidNorad';
    else satellite.noradId = value;
  }
  const notes = form.notes.trim();
  if (notes.length > POINTING_LIMITS.notesChars) problems.notes = 'tooLong';
  else if (notes !== '') satellite.notes = notes;
  return Object.keys(problems).length > 0 ? { ok: false, problems } : { ok: true, satellite };
}

/** The `antenna.pointing` object to store: the target (when there is one) and the operator satellites. */
export function pointingObject(target: string | null, satellites: readonly Record<string, unknown>[]): Record<string, unknown> {
  const pointing: Record<string, unknown> = {};
  if (target !== null) pointing.target = target;
  if (satellites.length > 0) pointing.satellites = satellites;
  return pointing;
}

/**
 * The keys of a stored `antenna.pointing` other than the target and the satellites (the magnetic
 * declination and its source, task 111), which this page does not edit and must not lose when it saves.
 */
export function otherPointingKeys(pointing: unknown): Record<string, unknown> {
  if (!isRecord(pointing)) return {};
  return Object.fromEntries(Object.entries(pointing).filter(([key]) => key !== 'target' && key !== 'satellites'));
}

/** The stored object of an operator satellite (what `satelliteFromForm` makes), for a candidate read back. */
export function storedSatellite(candidate: PointingCandidate): Record<string, unknown> {
  const satellite: Record<string, unknown> = { id: candidate.id, name: candidate.name, orbit: candidate.orbit };
  if (candidate.orbit === 'geostationary' && candidate.longitudeDegrees !== null) satellite.longitudeDegrees = candidate.longitudeDegrees;
  if (candidate.orbit === 'other' && candidate.noradId !== null) satellite.noradId = candidate.noradId;
  if (candidate.notes !== '') satellite.notes = candidate.notes;
  return satellite;
}

/** Maps the path the server reports (`antenna.pointing.satellites.0.noradId`) to a form field. */
export function fieldOfPath(path: string): PointingField | null {
  const parts = path.replace(/^antenna\.pointing\.?/u, '').split('.');
  if (parts[0] === 'satellites' && parts.length === 2) return 'list';
  const key = parts[0] === 'satellites' ? parts[2] : parts[0];
  switch (key) {
    case 'id':
    case 'name':
    case 'notes':
      return key;
    case 'longitudeDegrees':
      return 'longitude';
    case 'noradId':
      return 'norad';
    default:
      return 'list';
  }
}
