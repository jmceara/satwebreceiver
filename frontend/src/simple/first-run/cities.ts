// SPDX-License-Identifier: GPL-3.0-or-later

import type { Language } from '../../i18n/language';
import type { Place } from '../settings/stationDocument';
import { CITY_ROWS } from './cityList';

/** Farther than this a city does not help to recognise a place. */
const NEAR_KM = 350;
/** Two places closer than this are the same: the list has hundredths of a degree. */
const SAME_DEG = 0.006;
const SUGGESTIONS = 5;
const KM_PER_DEGREE = 111;

export interface City extends Place {
  readonly country: string;
  readonly names: Readonly<Record<Language, string>>;
}

export const CITIES: readonly City[] = CITY_ROWS.trim()
  .split('\n')
  .map((row): City => {
    const [country = '', name = '', latitude, longitude] = row.split(';');
    const [portuguese = '', english = portuguese] = name.split('=');
    return { country, names: { 'pt-BR': portuguese, en: english }, latitude: Number(latitude), longitude: Number(longitude) };
  });

/** Without accents, case and the dot of an abbreviation: "sao paulo" finds São Paulo. */
const plain = (text: string) =>
  text
    .normalize('NFD')
    .replace(/[\u0300-\u036f.]/g, '')
    .trim()
    .toLowerCase();

/** The cities with the typed text in their name, in either language; names that start with it come first. */
export function findCities(text: string): City[] {
  const wanted = plain(text);
  if (wanted.length < 2) return [];
  const names = (city: City) => [plain(city.names['pt-BR']), plain(city.names.en)];
  const found = CITIES.filter((city) => names(city).some((name) => name.includes(wanted)));
  const starts = (city: City) => names(city).some((name) => name.startsWith(wanted));
  return [...found.filter(starts), ...found.filter((city) => !starts(city))].slice(0, SUGGESTIONS);
}

/** The city a place is, or the closest one within {@link NEAR_KM}. */
export function cityAt(place: Place): { readonly city: City; readonly exact: boolean } | null {
  let closest: City | null = null;
  let distance = NEAR_KM;
  for (const city of CITIES) {
    const east = (((city.longitude - place.longitude + 540) % 360) - 180) * Math.cos((place.latitude * Math.PI) / 180);
    const km = Math.hypot(east, city.latitude - place.latitude) * KM_PER_DEGREE;
    if (km < distance) {
      closest = city;
      distance = km;
    }
  }
  if (closest === null) return null;
  const exact = Math.abs(closest.latitude - place.latitude) < SAME_DEG && Math.abs(closest.longitude - place.longitude) < SAME_DEG;
  return { city: closest, exact };
}
